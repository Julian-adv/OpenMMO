use super::{AuthError, AuthService, CharacterSaveData, ItemRow};
use crate::metrics::{GoldSink, GoldSinkRecord};
use onlinerpg_terrain::coords::{tile_to_region, WORLD_TILES_X};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::Serialize;

const WORLD_PLOTS_X: i32 = WORLD_TILES_X * 2;
pub const LAND_TAX_PER_PLOT: i64 = 2_000;
pub const LAND_INACTIVE_MONTHS: i64 = 16;
pub use onlinerpg_shared::land::LAND_FORECLOSURE_MISSED;

pub(crate) struct EstateCleanup {
    pub id: i64,
    pub plots: Vec<(i32, i32, u8)>,
}

#[derive(Default, Debug)]
pub struct LandAccount {
    pub treasury: i64,
    pub plots: u32,
    pub missed: u32,
    pub free_months: u32,
}

impl LandAccount {
    pub fn monthly_tax(&self) -> i64 {
        i64::from(self.plots) * LAND_TAX_PER_PLOT
    }

    pub fn recovery_cost(&self) -> i64 {
        if self.missed == 0 {
            0
        } else {
            self.monthly_tax() * (i64::from(self.missed) + 1)
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnedLandPlot {
    pub rx: i32,
    pub rz: i32,
    pub index: usize,
    pub owner_name: String,
}

impl AuthService {
    pub fn account_character_ids(&self, character_id: i64) -> Result<Vec<i64>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT id FROM characters
             WHERE account_name=(SELECT account_name FROM characters WHERE id=?1) ORDER BY id",
        )?;
        let ids = stmt.query_map([character_id], |row| row.get(0))?;
        Ok(ids.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn characters_share_account(
        &self,
        character_id: i64,
        owner_id: i64,
    ) -> Result<bool, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM characters c JOIN characters owner
             ON owner.account_name=c.account_name WHERE c.id=?1 AND owner.id=?2)",
            params![character_id, owner_id],
            |row| row.get(0),
        )?)
    }

    pub fn homestead_plots(&self, character_id: i64) -> Result<Vec<(i32, i32, u8)>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT p.tile_x, p.tile_z, p.quadrant FROM land_plots p
             JOIN land_estates e ON e.id=p.estate_id
             WHERE e.account_name=(SELECT account_name FROM characters WHERE id=?1)
               AND e.grade=1 ORDER BY p.rowid",
        )?;
        let plots = stmt
            .query_map([character_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(plots)
    }

    /// Where a Scroll of Estate Return lands: the account's homestead plots
    /// and its hearthbound rugs; empty when the account owns no homestead.
    pub fn homestead_destination(
        &self,
        character_id: i64,
    ) -> Result<super::family::EstateDestination, AuthError> {
        let conn = self.open_connection()?;
        Ok(match Self::homestead_id(&conn, character_id)? {
            Some(estate_id) => super::family::estate_destination(&conn, estate_id)?,
            None => Default::default(),
        })
    }

    pub(super) fn homestead_id(
        conn: &Connection,
        character_id: i64,
    ) -> Result<Option<i64>, AuthError> {
        Ok(conn
            .query_row(
                "SELECT id FROM land_estates
                 WHERE account_name=(SELECT account_name FROM characters WHERE id=?1) AND grade=1",
                [character_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    fn read_estate_account(conn: &Connection, estate_id: i64) -> Result<LandAccount, AuthError> {
        Ok(conn.query_row(
            "SELECT treasury, missed, free_months, (SELECT COUNT(*) FROM land_plots WHERE estate_id=e.id)
             FROM land_estates e WHERE id=?1",
            [estate_id],
            |row| Ok(LandAccount { treasury: row.get(0)?, missed: row.get(1)?, free_months: row.get(2)?, plots: row.get(3)? }),
        ).optional()?.unwrap_or_default())
    }

    pub fn land_account(&self, character_id: i64) -> Result<LandAccount, AuthError> {
        let conn = self.open_connection()?;
        match Self::homestead_id(&conn, character_id)? {
            Some(estate_id) => Self::read_estate_account(&conn, estate_id),
            None => Ok(LandAccount::default()),
        }
    }

    pub fn transfer_land_gold(
        &self,
        character: CharacterSaveData,
        inventory: &[ItemRow],
        amount: i64,
        deposit: bool,
    ) -> Result<Result<(i64, LandAccount), &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(estate_id) = Self::homestead_id(&tx, character.character_id)? else {
            return Ok(Err("Claim a homestead before using its tax account."));
        };
        let outcome =
            Self::transfer_estate_gold(&tx, estate_id, character, inventory, amount, deposit)?;
        if outcome.is_ok() {
            tx.commit()?;
        }
        Ok(outcome)
    }

    /// Move gold between `character` and one estate's tax account inside the
    /// caller's transaction; the caller commits on `Ok(Ok(_))`.
    pub(super) fn transfer_estate_gold(
        tx: &Connection,
        estate_id: i64,
        mut character: CharacterSaveData,
        inventory: &[ItemRow],
        amount: i64,
        deposit: bool,
    ) -> Result<Result<(i64, LandAccount), &'static str>, AuthError> {
        if amount <= 0 {
            return Ok(Err("Enter a positive amount."));
        }
        let mut account = Self::read_estate_account(tx, estate_id)?;
        if account.plots == 0 {
            return Ok(Err("Claim a homestead before using its tax account."));
        }
        if account.missed >= LAND_FORECLOSURE_MISSED {
            return Ok(Err("Your estate has been foreclosed."));
        }
        let (gold, treasury) = if deposit {
            if amount > character.gold {
                return Ok(Err("You do not have enough gold."));
            }
            (
                Some(character.gold - amount),
                account.treasury.checked_add(amount),
            )
        } else {
            if amount > account.treasury {
                return Ok(Err("Your tax account does not have enough gold."));
            }
            (
                character.gold.checked_add(amount),
                Some(account.treasury - amount),
            )
        };
        let (Some(gold), Some(treasury)) = (gold, treasury) else {
            return Ok(Err("That amount is too large."));
        };
        account.treasury = treasury;
        if deposit && account.missed > 0 && account.treasury >= account.recovery_cost() {
            let cost = account.recovery_cost();
            account.treasury -= cost;
            Self::write_gold_sinks(
                tx,
                &[GoldSinkRecord {
                    timestamp: super::unix_now(),
                    sink: GoldSink::LandRecovery,
                    quantity: 1,
                    gold: cost,
                }],
            )?;
            account.missed = 0;
            account.free_months = 1;
        }
        tx.execute(
            "UPDATE land_estates SET treasury=?2, missed=?3, free_months=?4 WHERE id=?1",
            params![
                estate_id,
                account.treasury,
                account.missed,
                account.free_months
            ],
        )?;
        character.gold = gold;
        Self::write_character_states(tx, std::slice::from_ref(&character))?;
        Self::replace_inventories(tx, [(character.character_id, inventory)])?;
        Ok(Ok((gold, account)))
    }

    pub fn collect_land_taxes(&self, month: i64, online: &[i64]) -> Result<(), AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut online_accounts = std::collections::HashSet::new();
        {
            let mut stmt = tx.prepare("SELECT account_name FROM characters WHERE id=?1")?;
            for character_id in online {
                if let Some(account) = stmt
                    .query_row([character_id], |row| row.get::<_, String>(0))
                    .optional()?
                {
                    online_accounts.insert(account);
                }
            }
        }
        tx.execute(
            "INSERT OR IGNORE INTO land_tax_periods SELECT id, ?1 FROM land_estates",
            [month],
        )?;
        let mut stmt = tx.prepare(
            "SELECT e.id, e.account_name, e.treasury, e.missed, e.free_months, t.month,
                    (SELECT MAX(COALESCE(c.last_seen_at, e.created_at))
                     FROM characters c WHERE c.account_name=e.account_name), COUNT(p.estate_id)
             FROM land_estates e JOIN land_tax_periods t ON t.estate_id=e.id
             JOIN land_plots p ON p.estate_id=e.id
             WHERE t.month < ?1 GROUP BY e.id",
        )?;
        let rows = stmt
            .query_map([month], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, u32>(3)?,
                    row.get::<_, u32>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        drop(stmt);
        let now = super::unix_now();
        let month_seconds = crate::game_state::time::REAL_MONTH_DURATION_SECONDS;
        let inactive_secs = LAND_INACTIVE_MONTHS * month_seconds;
        let mut collected = GoldSinkRecord {
            timestamp: now,
            sink: GoldSink::LandTax,
            quantity: 0,
            gold: 0,
        };
        let mut update_estate = tx.prepare(
            "UPDATE land_estates SET treasury=?2, missed=?3, free_months=?4 WHERE id=?1",
        )?;
        let mut update_period =
            tx.prepare("UPDATE land_tax_periods SET month=?2 WHERE estate_id=?1")?;
        for (id, account, mut treasury, mut missed, mut free, last, seen, plots) in rows {
            let tax = plots * LAND_TAX_PER_PLOT;
            let is_online = online_accounts.contains(&account);
            for period in last + 1..=month {
                if missed >= LAND_FORECLOSURE_MISSED {
                    break;
                }
                let inactive =
                    !is_online && now - (month - period) * month_seconds - seen > inactive_secs;
                if free > 0 {
                    free -= 1;
                } else if !inactive && missed == 0 && treasury >= tax {
                    treasury -= tax;
                    collected.quantity += 1;
                    collected.gold += tax;
                } else {
                    missed = missed.saturating_add(1);
                }
            }
            update_estate.execute(params![id, treasury, missed, free])?;
            update_period.execute(params![id, month])?;
        }
        drop(update_estate);
        drop(update_period);
        if collected.quantity > 0 {
            Self::write_gold_sinks(&tx, &[collected])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn foreclosed_estates(&self) -> Result<Vec<EstateCleanup>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare("SELECT id FROM land_estates WHERE missed>=?1")?;
        let ids = stmt
            .query_map([LAND_FORECLOSURE_MISSED], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        Self::estate_cleanup_plots(&conn, ids)
    }

    pub fn estates_for_account(&self, account: &str) -> Result<Vec<EstateCleanup>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare("SELECT id FROM land_estates WHERE account_name=?1")?;
        let ids = stmt
            .query_map([account], |row| row.get(0))?
            .collect::<Result<Vec<i64>, _>>()?;
        Self::estate_cleanup_plots(&conn, ids)
    }

    fn estate_cleanup_plots(
        conn: &Connection,
        ids: Vec<i64>,
    ) -> Result<Vec<EstateCleanup>, AuthError> {
        let mut stmt =
            conn.prepare("SELECT tile_x,tile_z,quadrant FROM land_plots WHERE estate_id=?1")?;
        ids.into_iter()
            .map(|id| {
                let plots = stmt
                    .query_map([id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
                    .collect::<Result<_, _>>()?;
                Ok(EstateCleanup { id, plots })
            })
            .collect()
    }

    pub fn remove_estates(&self, ids: &[i64]) -> Result<Vec<i64>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut removed = Vec::new();
        let mut records = Vec::new();
        for id in ids {
            let owner = tx
                .query_row(
                    "SELECT e.account_name, c.character_name,
                            (SELECT COUNT(*) FROM items i JOIN estate_chests h ON h.id=i.chest_id
                             WHERE h.estate_id=e.id)
                     FROM land_estates e JOIN characters c ON c.id=e.owner_id
                     WHERE e.id=?1",
                    [id],
                    |row| {
                        Ok((
                            row.get::<_, String>(0)?,
                            row.get::<_, String>(1)?,
                            row.get::<_, i64>(2)?,
                        ))
                    },
                )
                .optional()?;
            if let Some(owner) = owner {
                records.push((*id, owner, Self::read_estate_account(&tx, *id)?));
            }
            let mut stmt = tx.prepare("SELECT id FROM estate_chests WHERE estate_id=?1")?;
            removed.extend(
                stmt.query_map([id], |row| row.get::<_, i64>(0))?
                    .collect::<Result<Vec<_>, _>>()?,
            );
            tx.execute("DELETE FROM estate_chests WHERE estate_id=?1", [id])?;
            tx.execute("DELETE FROM land_estates WHERE id=?1", [id])?;
        }
        tx.commit()?;
        for (estate_id, (account, owner, chest_items), land) in records {
            tracing::info!(
                estate_id,
                account,
                owner,
                foreclosed = land.missed >= LAND_FORECLOSURE_MISSED,
                missed = land.missed,
                treasury = land.treasury,
                plots = land.plots,
                chest_items,
                "Estate removed"
            );
        }
        Ok(removed)
    }

    pub fn owned_land_plots(&self) -> Result<Vec<OwnedLandPlot>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT p.tile_x, p.tile_z, p.quadrant, COALESCE(f.name, c.character_name)
             FROM land_plots p
             JOIN land_estates e ON e.id=p.estate_id
             JOIN characters c ON c.id=e.owner_id
             LEFT JOIN families f ON f.id=e.family_id",
        )?;
        let plots = stmt.query_map([], |row| {
            let tx: i32 = row.get(0)?;
            let tz: i32 = row.get(1)?;
            let quadrant: usize = row.get(2)?;
            Ok(OwnedLandPlot {
                rx: tile_to_region(tx),
                rz: tile_to_region(tz),
                index: (tz.rem_euclid(16) * 16 + tx.rem_euclid(16)) as usize * 4 + quadrant,
                owner_name: row.get(3)?,
            })
        })?;
        Ok(plots.collect::<Result<Vec<_>, _>>()?)
    }

    pub(super) fn ensure_land_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS land_estates (
                id INTEGER PRIMARY KEY,
                owner_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                account_name TEXT NOT NULL REFERENCES accounts(player_name) ON DELETE CASCADE,
                name TEXT,
                grade INTEGER NOT NULL CHECK (grade IN (1, 2)),
                source TEXT NOT NULL DEFAULT 'purchase',
                transferable INTEGER NOT NULL DEFAULT 1,
                treasury INTEGER NOT NULL DEFAULT 0,
                missed INTEGER NOT NULL DEFAULT 0,
                free_months INTEGER NOT NULL DEFAULT 1,
                created_at INTEGER NOT NULL,
                UNIQUE (account_name, grade)
            );
            CREATE TABLE IF NOT EXISTS land_plots (
                tile_x INTEGER NOT NULL,
                tile_z INTEGER NOT NULL,
                quadrant INTEGER NOT NULL CHECK (quadrant BETWEEN 0 AND 3),
                estate_id INTEGER NOT NULL REFERENCES land_estates(id) ON DELETE CASCADE,
                PRIMARY KEY (tile_x, tile_z, quadrant)
            );
            CREATE INDEX IF NOT EXISTS idx_land_plots_estate ON land_plots(estate_id);
            CREATE TABLE IF NOT EXISTS land_house_claims (
                house_id TEXT PRIMARY KEY,
                estate_id INTEGER NOT NULL REFERENCES land_estates(id) ON DELETE CASCADE,
                owner_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                previous_owner_id TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_land_house_claims_owner
                ON land_house_claims(owner_id);
            CREATE TABLE IF NOT EXISTS land_tax_periods (
                estate_id INTEGER PRIMARY KEY REFERENCES land_estates(id) ON DELETE CASCADE,
                month INTEGER NOT NULL
            );",
        )
    }

    pub fn claim_homestead(
        &self,
        character: &CharacterSaveData,
        plot: (i32, i32, u8),
        inventory: &[ItemRow],
        month: i64,
        houses: &[(String, String)],
    ) -> Result<Result<i64, &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let estate_id = match Self::validate_homestead_claim(&tx, character.character_id, plot)? {
            Ok(Some(id)) => id,
            Ok(None) => {
                tx.execute(
                    "INSERT INTO land_estates (owner_id, account_name, grade, created_at) SELECT id, account_name, 1, ?2 FROM characters WHERE id=?1",
                    params![character.character_id, super::unix_now()],
                )?;
                tx.last_insert_rowid()
            }
            Err(reason) => return Ok(Err(reason)),
        };
        let (tile_x, tile_z, quadrant) = plot;
        tx.execute(
            "INSERT OR IGNORE INTO land_tax_periods VALUES (?1, ?2)",
            params![estate_id, month],
        )?;
        tx.execute(
            "INSERT INTO land_plots (tile_x, tile_z, quadrant, estate_id) VALUES (?1, ?2, ?3, ?4)",
            params![tile_x, tile_z, quadrant, estate_id],
        )?;
        Self::write_character_states(&tx, std::slice::from_ref(character))?;
        Self::replace_inventories(&tx, [(character.character_id, inventory)])?;
        for (house_id, previous_owner_id) in houses {
            let Ok(previous_id) = previous_owner_id.parse::<i64>() else {
                continue;
            };
            if previous_id <= 0 {
                continue;
            }
            tx.execute(
                "INSERT INTO land_house_claims (house_id,estate_id,owner_id,previous_owner_id)
                 SELECT ?1,?2,?3,?4 WHERE NOT EXISTS(SELECT 1 FROM characters WHERE id=?5)
                 ON CONFLICT(house_id) DO NOTHING",
                params![
                    house_id,
                    estate_id,
                    character.character_id,
                    previous_owner_id,
                    previous_id
                ],
            )?;
        }
        tx.commit()?;
        Ok(Ok(estate_id))
    }

    pub fn pending_estate_house_claims(&self) -> Result<Vec<(String, i64, String)>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT house_id,owner_id,previous_owner_id FROM land_house_claims ORDER BY house_id",
        )?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn complete_estate_house_claim(&self, house_id: &str) -> Result<(), AuthError> {
        self.open_connection()?.execute(
            "DELETE FROM land_house_claims WHERE house_id=?1",
            [house_id],
        )?;
        Ok(())
    }

    pub fn check_homestead_claim(
        &self,
        character_id: i64,
        plot: (i32, i32, u8),
    ) -> Result<Result<(), &'static str>, AuthError> {
        let conn = self.open_connection()?;
        let tx = conn.unchecked_transaction()?;
        Ok(Self::validate_homestead_claim(&tx, character_id, plot)?.map(|_| ()))
    }

    fn validate_homestead_claim(
        conn: &Connection,
        character_id: i64,
        plot: (i32, i32, u8),
    ) -> Result<Result<Option<i64>, &'static str>, AuthError> {
        let (tile_x, tile_z, quadrant) = plot;
        let occupied: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM land_plots WHERE tile_x=?1 AND tile_z=?2 AND quadrant=?3)",
            params![tile_x, tile_z, quadrant],
            |row| row.get(0),
        )?;
        if occupied {
            return Ok(Err("This plot already belongs to someone."));
        }
        let account: String = conn.query_row(
            "SELECT account_name FROM characters WHERE id=?1",
            [character_id],
            |row| row.get(0),
        )?;
        let estate: Option<i64> = conn
            .query_row(
                "SELECT id FROM land_estates WHERE account_name=?1 AND grade=1",
                [&account],
                |row| row.get(0),
            )
            .optional()?;
        let Some(estate_id) = estate else {
            return Ok(Ok(None));
        };
        let mut stmt =
            conn.prepare("SELECT tile_x, tile_z, quadrant FROM land_plots WHERE estate_id=?1")?;
        let plots = stmt
            .query_map([estate_id], |row| {
                Ok((
                    row.get::<_, i32>(0)?,
                    row.get::<_, i32>(1)?,
                    row.get::<_, u8>(2)?,
                ))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        if plots.len() >= 16 {
            return Ok(Err("Your homestead has reached its limit of 16 plots."));
        }
        let cell = |(x, z, q): (i32, i32, u8)| (2 * x + i32::from(q % 2), 2 * z + i32::from(q / 2));
        let (x, z) = cell(plot);
        let offsets: Vec<_> = plots
            .into_iter()
            .map(|p| {
                let (px, pz) = cell(p);
                (
                    (px - x + WORLD_PLOTS_X / 2).rem_euclid(WORLD_PLOTS_X) - WORLD_PLOTS_X / 2,
                    pz - z,
                )
            })
            .collect();
        if !offsets.iter().any(|(dx, dz)| dx.abs() + dz.abs() == 1) {
            return Ok(Err(
                "Choose a plot that shares an edge with your homestead.",
            ));
        }
        let (mut min_x, mut max_x, mut min_z, mut max_z) = (0, 0, 0, 0);
        for (dx, dz) in offsets {
            min_x = min_x.min(dx);
            max_x = max_x.max(dx);
            min_z = min_z.min(dz);
            max_z = max_z.max(dz);
        }
        if max_x - min_x >= 8 || max_z - min_z >= 8 {
            return Ok(Err("Your homestead must fit within an 8 by 8 plot area."));
        }
        Ok(Ok(Some(estate_id)))
    }
}
