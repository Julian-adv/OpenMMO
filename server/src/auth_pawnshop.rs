//! Pawnshop escrow (doc/PAWNSHOP.md). A row is both the stored lot and the
//! ledger of its sale, so it has no foreign keys and is never deleted.

use super::{unix_now, AuthError, AuthService, CharacterSaveData, ItemRow};
use onlinerpg_shared::pawnshop::{
    PawnListing, PawnRefusal, PawnSale, PawnSort, PawnTerms, PAWN_PAGE_SIZE, PAWN_SALES_SHOWN,
};
use rusqlite::{
    params, Connection, OptionalExtension, Row, ToSql, Transaction, TransactionBehavior,
};

const DAY_SECS: i64 = 24 * 60 * 60;
const COLUMNS: &str = "id, item_def_id, quantity, enchant, cape_color, cape_texture, price, tax,
    seller_name, expires_at, account_name, item_id";

type PawnResult<T> = Result<Result<T, PawnRefusal>, AuthError>;

/// A lot leaving a bag for the shop.
pub struct NewPawnListing {
    pub item_def_id: String,
    pub quantity: u32,
    pub enchant: i32,
    pub cape_color: Option<String>,
    pub cape_texture: Option<String>,
    /// Lasting id of a single non-stackable item (doc/ITEM_IDS.md).
    pub item_id: Option<u64>,
    pub price: i64,
}

/// An open lot with what the viewer's own copy of it leaves out.
#[derive(Clone)]
pub struct StoredPawnListing {
    pub listing: PawnListing,
    pub item_id: Option<u64>,
}

pub struct PawnAccount {
    pub listings: Vec<PawnListing>,
    pub sales: Vec<PawnSale>,
    pub proceeds: i64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PawnStanding {
    pub sold: u32,
    pub proceeds: i64,
    pub expired: u32,
}

fn stored_listing(
    row: &Row,
    viewer_account: &str,
    now: i64,
) -> rusqlite::Result<StoredPawnListing> {
    Ok(StoredPawnListing {
        listing: PawnListing {
            id: row.get(0)?,
            item_def_id: row.get(1)?,
            quantity: row.get(2)?,
            enchant: row.get(3)?,
            cape_color: row.get(4)?,
            cape_texture: row.get(5)?,
            price: row.get(6)?,
            tax: row.get(7)?,
            seller_name: row.get(8)?,
            secs_left: (row.get::<_, i64>(9)? - now).max(0),
            own: row.get::<_, String>(10)? == viewer_account,
        },
        item_id: row.get(11)?,
    })
}

fn account_of(conn: &Connection, character_id: i64) -> Result<String, AuthError> {
    conn.prepare_cached("SELECT account_name FROM characters WHERE id = ?1")?
        .query_row([character_id], |row| row.get(0))
        .optional()?
        .ok_or(AuthError::CharacterNotFound)
}

fn unpaid_sales(conn: &Connection, account: &str) -> rusqlite::Result<(u32, i64)> {
    conn.prepare_cached(
        "SELECT COUNT(*), COALESCE(SUM(price - tax), 0) FROM pawn_listings
         WHERE account_name = ?1 AND state = 'sold' AND collected_at IS NULL",
    )?
    .query_row([account], |row| Ok((row.get(0)?, row.get(1)?)))
}

impl AuthService {
    pub(super) fn ensure_pawnshop_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS pawn_listings (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                account_name TEXT NOT NULL,
                seller_id INTEGER NOT NULL,
                seller_name TEXT NOT NULL,
                item_def_id TEXT NOT NULL,
                quantity INTEGER NOT NULL CHECK (quantity > 0),
                enchant INTEGER NOT NULL,
                cape_color TEXT,
                cape_texture TEXT,
                item_id INTEGER,
                price INTEGER NOT NULL CHECK (price > 0),
                tax INTEGER NOT NULL CHECK (tax BETWEEN 0 AND price),
                listed_at INTEGER NOT NULL,
                expires_at INTEGER NOT NULL,
                state TEXT NOT NULL DEFAULT 'listed'
                    CHECK (state IN ('listed', 'sold', 'withdrawn')),
                closed_at INTEGER,
                buyer_id INTEGER,
                buyer_name TEXT,
                collected_at INTEGER,
                collected_by INTEGER
            );
            CREATE INDEX IF NOT EXISTS idx_pawn_open_account
                ON pawn_listings(account_name) WHERE state = 'listed';
            CREATE INDEX IF NOT EXISTS idx_pawn_open_id
                ON pawn_listings(id, expires_at) WHERE state = 'listed';
            CREATE INDEX IF NOT EXISTS idx_pawn_open_price
                ON pawn_listings(price, id, expires_at) WHERE state = 'listed';
            CREATE INDEX IF NOT EXISTS idx_pawn_open_item
                ON pawn_listings(item_def_id, expires_at) WHERE state = 'listed';
            CREATE INDEX IF NOT EXISTS idx_pawn_unpaid
                ON pawn_listings(account_name)
                WHERE state = 'sold' AND collected_at IS NULL;",
        )?;
        if !Self::table_columns(conn, "pawn_listings")?.contains("listing_fee") {
            conn.execute_batch(
                "ALTER TABLE pawn_listings ADD COLUMN listing_fee INTEGER NOT NULL DEFAULT 0
                 CHECK (listing_fee BETWEEN 0 AND price - tax)",
            )?;
        }
        Ok(())
    }

    pub fn pawn_standing(&self, character_id: i64) -> Result<PawnStanding, AuthError> {
        let conn = self.open_connection()?;
        let account = account_of(&conn, character_id)?;
        let (sold, proceeds) = unpaid_sales(&conn, &account)?;
        let expired = conn
            .prepare_cached(
                "SELECT COUNT(*) FROM pawn_listings
                 WHERE account_name = ?1 AND state = 'listed' AND expires_at <= ?2",
            )?
            .query_row(params![account, unix_now()], |row| row.get(0))?;
        Ok(PawnStanding {
            sold,
            proceeds,
            expired,
        })
    }

    pub fn pawn_account(&self, character_id: i64) -> Result<PawnAccount, AuthError> {
        let conn = self.open_connection()?;
        let tx = conn.unchecked_transaction()?;
        let account = account_of(&tx, character_id)?;
        let now = unix_now();
        let listings = tx
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM pawn_listings
                 WHERE account_name = ?1 AND state = 'listed' ORDER BY id DESC"
            ))?
            .query_map([&account], |row| {
                Ok(stored_listing(row, &account, now)?.listing)
            })?
            .collect::<Result<_, _>>()?;
        let sales = tx
            .prepare_cached(
                "SELECT item_def_id, quantity, enchant, price, tax FROM pawn_listings
                 WHERE account_name = ?1 AND state = 'sold' AND collected_at IS NULL
                 ORDER BY closed_at DESC, id DESC LIMIT ?2",
            )?
            .query_map(params![account, PAWN_SALES_SHOWN as i64], |row| {
                Ok(PawnSale {
                    item_def_id: row.get(0)?,
                    quantity: row.get(1)?,
                    enchant: row.get(2)?,
                    price: row.get(3)?,
                    tax: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let (_, proceeds) = unpaid_sales(&tx, &account)?;
        Ok(PawnAccount {
            listings,
            sales,
            proceeds,
        })
    }

    /// One page of lots for sale and how many there are in all.
    pub fn browse_pawnshop(
        &self,
        character_id: i64,
        item_def_ids: &[String],
        sort: PawnSort,
        page: u32,
    ) -> Result<(Vec<PawnListing>, u32), AuthError> {
        let conn = self.open_connection()?;
        let tx = conn.unchecked_transaction()?;
        let account = account_of(&tx, character_id)?;
        let now = unix_now();
        let mut filter = String::from("state = 'listed' AND expires_at > ?");
        let mut args: Vec<&dyn ToSql> = vec![&now];
        if !item_def_ids.is_empty() {
            let marks = vec!["?"; item_def_ids.len()].join(",");
            filter.push_str(&format!(" AND item_def_id IN ({marks})"));
            args.extend(item_def_ids.iter().map(|id| id as &dyn ToSql));
        }
        let total = tx
            .prepare_cached(&format!(
                "SELECT COUNT(*) FROM pawn_listings WHERE {filter}"
            ))?
            .query_row(args.as_slice(), |row| row.get(0))?;
        let order = match sort {
            PawnSort::Newest => "id DESC",
            PawnSort::PriceAsc => "price, id",
            PawnSort::PriceDesc => "price DESC, id DESC",
        };
        let offset = u64::from(page) * u64::from(PAWN_PAGE_SIZE);
        args.push(&offset);
        let listings = tx
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM pawn_listings WHERE {filter}
                 ORDER BY {order} LIMIT {PAWN_PAGE_SIZE} OFFSET ?"
            ))?
            .query_map(args.as_slice(), |row| {
                Ok(stored_listing(row, &account, now)?.listing)
            })?
            .collect::<Result<_, _>>()?;
        Ok((listings, total))
    }

    /// A lot still at the shop, expired ones included.
    pub fn pawn_listing(
        &self,
        character_id: i64,
        listing_id: i64,
    ) -> Result<Option<StoredPawnListing>, AuthError> {
        let conn = self.open_connection()?;
        let account = account_of(&conn, character_id)?;
        let now = unix_now();
        let stored = conn
            .prepare_cached(&format!(
                "SELECT {COLUMNS} FROM pawn_listings WHERE id = ?1 AND state = 'listed'"
            ))?
            .query_row([listing_id], |row| stored_listing(row, &account, now))
            .optional()?;
        Ok(stored)
    }

    fn commit_pawn_change(
        tx: Transaction<'_>,
        character: &CharacterSaveData,
        inventory: &[ItemRow],
    ) -> rusqlite::Result<()> {
        Self::write_character_states(&tx, std::slice::from_ref(character))?;
        Self::replace_inventories(&tx, [(character.character_id, inventory)])?;
        tx.commit()
    }

    pub fn list_pawn_item(
        &self,
        character: &CharacterSaveData,
        inventory: &[ItemRow],
        lot: &NewPawnListing,
        terms: &PawnTerms,
    ) -> PawnResult<PawnListing> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let account = account_of(&tx, character.character_id)?;
        let open: u32 = tx
            .prepare_cached(
                "SELECT COUNT(*) FROM pawn_listings WHERE account_name = ?1 AND state = 'listed'",
            )?
            .query_row([&account], |row| row.get(0))?;
        if open >= terms.max_listings {
            return Ok(Err(PawnRefusal::ListingsFull));
        }
        let now = unix_now();
        tx.execute(
            "INSERT INTO pawn_listings
                (account_name, seller_id, seller_name, item_def_id, quantity, enchant,
                 cape_color, cape_texture, item_id, price, tax, listing_fee, listed_at, expires_at)
             VALUES (?1, ?2, (SELECT character_name FROM characters WHERE id = ?2),
                 ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                account,
                character.character_id,
                lot.item_def_id,
                lot.quantity,
                lot.enchant,
                lot.cape_color,
                lot.cape_texture,
                lot.item_id.map(|id| id as i64),
                lot.price,
                terms.sale_tax(lot.price),
                terms.listing_fee(lot.price),
                now,
                now + i64::from(terms.listing_days) * DAY_SECS,
            ],
        )?;
        let listed = tx.query_row(
            &format!("SELECT {COLUMNS} FROM pawn_listings WHERE id = ?1"),
            [tx.last_insert_rowid()],
            |row| stored_listing(row, &account, now),
        )?;
        // A former holder may still have an unsaved copy.
        if let Some(item_id) = lot.item_id {
            tx.execute("DELETE FROM items WHERE item_id = ?1", [item_id as i64])?;
        }
        Self::commit_pawn_change(tx, character, inventory)?;
        Ok(Ok(listed.listing))
    }

    /// Close a sale. `character` and `inventory` are the buyer's afterwards.
    /// Returns the seller account's character ids.
    pub fn buy_pawn_item(
        &self,
        character: &CharacterSaveData,
        inventory: &[ItemRow],
        listing_id: i64,
        price: i64,
    ) -> PawnResult<Vec<i64>> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let account = account_of(&tx, character.character_id)?;
        let sold = tx.execute(
            "UPDATE pawn_listings SET state = 'sold', closed_at = ?2, buyer_id = ?3,
                buyer_name = (SELECT character_name FROM characters WHERE id = ?3)
             WHERE id = ?1 AND state = 'listed' AND expires_at > ?2 AND price = ?4
                AND account_name <> ?5",
            params![
                listing_id,
                unix_now(),
                character.character_id,
                price,
                account
            ],
        )?;
        if sold == 0 {
            return Ok(Err(PawnRefusal::Gone));
        }
        let sellers = tx
            .prepare_cached(
                "SELECT id FROM characters
                 WHERE account_name = (SELECT account_name FROM pawn_listings WHERE id = ?1)",
            )?
            .query_map([listing_id], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Self::commit_pawn_change(tx, character, inventory)?;
        Ok(Ok(sellers))
    }

    /// Hand an unsold lot back to a character of its account.
    pub fn withdraw_pawn_item(
        &self,
        character: &CharacterSaveData,
        inventory: &[ItemRow],
        listing_id: i64,
    ) -> PawnResult<()> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let account = account_of(&tx, character.character_id)?;
        let taken = tx.execute(
            "UPDATE pawn_listings SET state = 'withdrawn', closed_at = ?2
             WHERE id = ?1 AND state = 'listed' AND account_name = ?3",
            params![listing_id, unix_now(), account],
        )?;
        if taken == 0 {
            return Ok(Err(PawnRefusal::Gone));
        }
        Self::commit_pawn_change(tx, character, inventory)?;
        Ok(Ok(()))
    }

    pub fn collect_pawn_proceeds(
        &self,
        mut character: CharacterSaveData,
        inventory: &[ItemRow],
    ) -> PawnResult<i64> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let account = account_of(&tx, character.character_id)?;
        let (sold, proceeds) = unpaid_sales(&tx, &account)?;
        if sold == 0 {
            return Ok(Err(PawnRefusal::NothingToCollect));
        }
        character.gold = character
            .gold
            .checked_add(proceeds)
            .ok_or(AuthError::InvalidInput("Gold balance overflow"))?;
        tx.execute(
            "UPDATE pawn_listings SET collected_at = ?2, collected_by = ?3
             WHERE account_name = ?1 AND state = 'sold' AND collected_at IS NULL",
            params![account, unix_now(), character.character_id],
        )?;
        Self::commit_pawn_change(tx, &character, inventory)?;
        Ok(Ok(proceeds))
    }

    #[cfg(test)]
    pub(crate) fn expire_pawn_listing(&self, listing_id: i64) {
        self.open_connection()
            .unwrap()
            .execute(
                "UPDATE pawn_listings SET expires_at = ?2 WHERE id = ?1",
                params![listing_id, unix_now()],
            )
            .unwrap();
    }

    /// Make every later sale, withdrawal and listing fail, or work again.
    #[cfg(test)]
    pub(crate) fn break_pawnshop(&self, broken: bool) {
        self.open_connection()
            .unwrap()
            .execute_batch(if broken {
                "CREATE TRIGGER pawn_down_i BEFORE INSERT ON pawn_listings
                    BEGIN SELECT RAISE(ABORT, 'down'); END;
                 CREATE TRIGGER pawn_down_u BEFORE UPDATE ON pawn_listings
                    BEGIN SELECT RAISE(ABORT, 'down'); END;"
            } else {
                "DROP TRIGGER pawn_down_i; DROP TRIGGER pawn_down_u;"
            })
            .unwrap();
    }
}

#[test]
fn pawnshop_migration_preserves_existing_sale_terms() {
    let conn = Connection::open_in_memory().unwrap();
    AuthService::ensure_pawnshop_schema(&conn).unwrap();
    conn.execute_batch(
        "ALTER TABLE pawn_listings DROP COLUMN listing_fee;
         INSERT INTO pawn_listings (account_name, seller_id, seller_name, item_def_id,
             quantity, enchant, price, tax, listed_at, expires_at)
         VALUES ('seller', 1, 'Seller', 'apple', 1, 0, 1000, 100, 0, 1);",
    )
    .unwrap();
    AuthService::ensure_pawnshop_schema(&conn).unwrap();
    AuthService::ensure_pawnshop_schema(&conn).unwrap();
    let terms: (i64, i64) = conn
        .query_row("SELECT listing_fee, tax FROM pawn_listings", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    assert_eq!(terms, (0, 100));
}
