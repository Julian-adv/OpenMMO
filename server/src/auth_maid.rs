//! Maid office records (doc/MAID_HIRE.md): applicants, offers and contracts.
//! A contract's escrow comes out of the estate's tax account when it is
//! signed and goes back, less the wages paid, when it ends.

use super::{AuthError, AuthService, CharacterSaveData, ItemRow};
use crate::metrics::{GoldSink, GoldSinkRecord, MaidContractSummary, MaidHireMetrics};
use onlinerpg_shared::inventory::EquipSlot;
use onlinerpg_shared::maid::{
    base_wage, is_uniform_slot, office_fee, MaidEndReason, MaidRecord, MaidShift,
    UniformWardrobeItem, OFFER_LAPSE_MS, OFFICIAL_REHIRE_MS, UNIFORM_WARDROBE,
};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use std::collections::HashMap;

type WardrobeItemRecord = (
    i64,
    Option<u64>,
    String,
    i32,
    Option<String>,
    Option<String>,
    bool,
);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MaidContractRow {
    pub id: i64,
    pub estate_id: i64,
    pub estate_name: String,
    pub owner_account: String,
    pub owner_name: String,
    pub maid_character_id: i64,
    pub maid_name: String,
    pub official: bool,
    pub shift: i64,
    pub days: u32,
    /// Number of the contract's first shift (`maid::shift_number`).
    pub first_shift: i64,
    pub escrow: i64,
    pub fee: i64,
    pub shifts_done: u32,
    pub shifts_absent: u32,
    pub absent_streak: u32,
    /// The last shift paid; shifts up to it are never paid again.
    pub settled_through: i64,
    /// The shift under way, and how it is going.
    pub cur_shift: i64,
    pub clocked_in: bool,
    pub guests: u32,
    pub served: u32,
    pub guests_total: u32,
    pub served_total: u32,
    pub paid_total: i64,
    pub shift_uniform_slots: String,
}

impl MaidContractRow {
    pub fn maid_shift(&self) -> MaidShift {
        MaidShift::from_code(self.shift)
    }

    pub fn last_shift(&self) -> i64 {
        self.first_shift + 2 * (i64::from(self.days) - 1)
    }

    pub fn uniform_slots(&self) -> Vec<EquipSlot> {
        self.shift_uniform_slots
            .split(',')
            .filter_map(|s| s.parse::<EquipSlot>().ok())
            .collect()
    }

    pub fn set_uniform_slots(&mut self, slots: &[EquipSlot]) {
        self.shift_uniform_slots = slots
            .iter()
            .map(EquipSlot::as_str)
            .collect::<Vec<_>>()
            .join(",");
    }

    pub fn has_uniform(&self) -> bool {
        !self.shift_uniform_slots.is_empty()
    }
}

/// Who a settled shift's wage goes to.
pub enum MaidPay {
    /// An official maid's wage is burned.
    Burn,
    /// Straight into the character row of a maid who is not in the world.
    Offline,
    /// A maid in the world: her save, carrying the wage, is written with it.
    Online(Box<(CharacterSaveData, Vec<ItemRow>)>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaidSettlement {
    pub contract_id: i64,
    pub shift: i64,
    pub clocked_in: bool,
    pub guests: u32,
    pub served: u32,
    pub wage: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaidApplicant {
    pub character_id: i64,
    pub name: String,
    pub level: u32,
    pub female: bool,
    pub intro: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MaidOfferRow {
    pub id: i64,
    pub owner_character_id: i64,
    pub maid_character_id: i64,
    pub shift: i64,
    pub days: u32,
    pub offered_ms: i64,
    pub estate_name: String,
    pub owner_name: String,
}

const CONTRACT_COLUMNS: &str = "c.id, c.estate_id, COALESCE(e.name, o.character_name, ''), \
    c.owner_account, COALESCE(o.character_name, ''), c.maid_character_id, \
    COALESCE(m.character_name, ''), c.official, c.shift, c.days, c.first_shift, c.escrow, c.fee, \
    c.shifts_done, c.shifts_absent, c.absent_streak, c.settled_through, c.cur_shift, \
    c.clocked_in, c.guests, c.served, c.guests_total, c.served_total, c.paid_total, \
    c.shift_uniform_slots";

const CONTRACT_JOINS: &str = "FROM maid_contracts c \
    LEFT JOIN land_estates e ON e.id=c.estate_id \
    LEFT JOIN characters o ON o.id=e.owner_id \
    LEFT JOIN characters m ON m.id=c.maid_character_id";

fn contract_row(row: &rusqlite::Row) -> rusqlite::Result<MaidContractRow> {
    Ok(MaidContractRow {
        id: row.get(0)?,
        estate_id: row.get(1)?,
        estate_name: row.get(2)?,
        owner_account: row.get(3)?,
        owner_name: row.get(4)?,
        maid_character_id: row.get(5)?,
        maid_name: row.get(6)?,
        official: row.get(7)?,
        shift: row.get(8)?,
        days: row.get(9)?,
        first_shift: row.get(10)?,
        escrow: row.get(11)?,
        fee: row.get(12)?,
        shifts_done: row.get(13)?,
        shifts_absent: row.get(14)?,
        absent_streak: row.get(15)?,
        settled_through: row.get(16)?,
        cur_shift: row.get(17)?,
        clocked_in: row.get(18)?,
        guests: row.get(19)?,
        served: row.get(20)?,
        guests_total: row.get(21)?,
        served_total: row.get(22)?,
        paid_total: row.get(23)?,
        shift_uniform_slots: row.get(24)?,
    })
}

fn now_ms() -> i64 {
    super::unix_now() * 1000
}

impl AuthService {
    pub(super) fn ensure_maid_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS maid_applicants (
                account_name TEXT PRIMARY KEY
                    REFERENCES accounts(player_name) ON DELETE CASCADE,
                character_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                intro TEXT NOT NULL DEFAULT '',
                listed_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS maid_offers (
                id INTEGER PRIMARY KEY,
                owner_character_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                maid_character_id INTEGER NOT NULL REFERENCES characters(id) ON DELETE CASCADE,
                shift INTEGER NOT NULL,
                days INTEGER NOT NULL,
                offered_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS maid_contracts (
                id INTEGER PRIMARY KEY,
                estate_id INTEGER NOT NULL,
                owner_account TEXT NOT NULL,
                maid_character_id INTEGER NOT NULL,
                official INTEGER NOT NULL DEFAULT 0,
                shift INTEGER NOT NULL,
                days INTEGER NOT NULL,
                first_shift INTEGER NOT NULL,
                escrow INTEGER NOT NULL,
                fee INTEGER NOT NULL DEFAULT 0,
                shifts_done INTEGER NOT NULL DEFAULT 0,
                shifts_absent INTEGER NOT NULL DEFAULT 0,
                absent_streak INTEGER NOT NULL DEFAULT 0,
                settled_through INTEGER NOT NULL,
                cur_shift INTEGER NOT NULL,
                clocked_in INTEGER NOT NULL DEFAULT 0,
                guests INTEGER NOT NULL DEFAULT 0,
                served INTEGER NOT NULL DEFAULT 0,
                guests_total INTEGER NOT NULL DEFAULT 0,
                served_total INTEGER NOT NULL DEFAULT 0,
                paid_total INTEGER NOT NULL DEFAULT 0,
                shift_uniform_slots TEXT NOT NULL DEFAULT '',
                created_ms INTEGER NOT NULL,
                ended_ms INTEGER,
                end_reason TEXT
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_maid_contracts_estate_shift
                ON maid_contracts(estate_id, shift) WHERE ended_ms IS NULL;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_maid_contracts_maid
                ON maid_contracts(maid_character_id) WHERE ended_ms IS NULL;
            CREATE INDEX IF NOT EXISTS idx_maid_contracts_maid_all
                ON maid_contracts(maid_character_id);
            CREATE INDEX IF NOT EXISTS idx_maid_contracts_ended
                ON maid_contracts(ended_ms DESC, id DESC) WHERE ended_ms IS NOT NULL;",
        )?;
        let cols = Self::table_columns(conn, "maid_contracts")?;
        if !cols.contains("shift_uniform_slots") {
            conn.execute(
                "ALTER TABLE maid_contracts ADD COLUMN shift_uniform_slots TEXT NOT NULL DEFAULT ''",
                [],
            )?;
        }
        Ok(())
    }

    pub fn active_maid_contracts(&self) -> Result<Vec<MaidContractRow>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {CONTRACT_COLUMNS} {CONTRACT_JOINS} WHERE c.ended_ms IS NULL ORDER BY c.id"
        ))?;
        let rows = stmt.query_map([], contract_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn maid_estate_plots(&self, estate_id: i64) -> Result<Vec<(i32, i32, u8)>, AuthError> {
        let conn = self.open_connection()?;
        Ok(super::family::estate_plots(&conn, estate_id)?)
    }

    /// Sign a contract: escrow and fee come out of the owner's estate tax
    /// account. `Ok(Err)` is a reason to show the owner.
    pub fn sign_maid_contract(
        &self,
        owner_character_id: i64,
        maid_character_id: i64,
        shift: MaidShift,
        days: u32,
        first_shift: i64,
        official: bool,
    ) -> Result<Result<MaidContractRow, &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(estate_id) = Self::homestead_id(&tx, owner_character_id)? else {
            return Ok(Err("Claim a homestead before hiring a maid."));
        };
        let (treasury, missed, owner_account): (i64, u32, String) = tx.query_row(
            "SELECT treasury, missed, account_name FROM land_estates WHERE id=?1",
            [estate_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        if missed > 0 {
            return Ok(Err("Pay the estate's overdue tax before hiring a maid."));
        }
        let maid_account: Option<String> = tx
            .query_row(
                "SELECT account_name FROM characters WHERE id=?1",
                [maid_character_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(maid_account) = maid_account else {
            return Ok(Err("That maid is no longer on the roster."));
        };
        if maid_account == owner_account {
            return Ok(Err("You cannot hire a character of your own account."));
        }
        let busy: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM maid_contracts WHERE ended_ms IS NULL
               AND (maid_character_id=?1 OR (estate_id=?2 AND shift=?3)))",
            params![maid_character_id, estate_id, shift.code()],
            |row| row.get(0),
        )?;
        if busy {
            return Ok(Err(
                "That maid is already hired, or your estate already has a maid for that shift.",
            ));
        }
        if official {
            let recent: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM maid_contracts WHERE estate_id=?1
                   AND maid_character_id=?2 AND ended_ms > ?3)",
                params![
                    estate_id,
                    maid_character_id,
                    now_ms() - OFFICIAL_REHIRE_MS as i64
                ],
                |row| row.get(0),
            )?;
            if recent {
                return Ok(Err(
                    "She has only just come back from your estate. Hire her again tomorrow.",
                ));
            }
        }
        let escrow = i64::from(days) * base_wage(official);
        let fee = if official { 0 } else { office_fee(escrow) };
        if treasury < escrow + fee {
            return Ok(Err(
                "Your estate's tax account does not hold the wages for those days.",
            ));
        }
        tx.execute(
            "UPDATE land_estates SET treasury=treasury-?2 WHERE id=?1",
            params![estate_id, escrow + fee],
        )?;
        if fee > 0 {
            Self::write_gold_sinks(
                &tx,
                &[GoldSinkRecord {
                    timestamp: super::unix_now(),
                    sink: GoldSink::MaidOfficeFee,
                    quantity: 1,
                    gold: fee,
                }],
            )?;
        }
        tx.execute(
            "INSERT INTO maid_contracts (estate_id, owner_account, maid_character_id, official,
               shift, days, first_shift, escrow, fee, settled_through, cur_shift, created_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
            params![
                estate_id,
                owner_account,
                maid_character_id,
                official,
                shift.code(),
                days,
                first_shift,
                escrow,
                fee,
                first_shift - 2,
                now_ms()
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM maid_offers WHERE maid_character_id=?1",
            [maid_character_id],
        )?;
        let row = tx.query_row(
            &format!("SELECT {CONTRACT_COLUMNS} {CONTRACT_JOINS} WHERE c.id=?1"),
            [id],
            contract_row,
        )?;
        tx.commit()?;
        Ok(Ok(row))
    }

    /// Save how the shift under way is going.
    pub fn save_maid_shift(&self, row: &MaidContractRow) -> Result<(), AuthError> {
        let conn = self.open_connection()?;
        conn.execute(
            "UPDATE maid_contracts SET cur_shift=?2, clocked_in=?3, guests=?4, served=?5,
               shift_uniform_slots=?6
             WHERE id=?1 AND ended_ms IS NULL",
            params![
                row.id,
                row.cur_shift,
                row.clocked_in,
                row.guests,
                row.served,
                row.shift_uniform_slots
            ],
        )?;
        Ok(())
    }

    /// Pay one finished shift out of the escrow. False when it was already
    /// paid. The wage is burned, credited to an offline row, or written with
    /// the online maid's save.
    pub fn settle_maid_shift(
        &self,
        settlement: &MaidSettlement,
        pay: MaidPay,
    ) -> Result<bool, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let paid = tx.execute(
            "UPDATE maid_contracts SET escrow=escrow-?3, settled_through=?2,
               shifts_done=shifts_done+(?4), shifts_absent=shifts_absent+(1-?4),
               absent_streak=CASE WHEN ?4 THEN 0 ELSE absent_streak+1 END,
               guests_total=guests_total+?5, served_total=served_total+?6,
               paid_total=paid_total+?3, clocked_in=0, guests=0, served=0,
               shift_uniform_slots=''
             WHERE id=?1 AND settled_through < ?2 AND ended_ms IS NULL",
            params![
                settlement.contract_id,
                settlement.shift,
                settlement.wage,
                settlement.clocked_in,
                settlement.guests,
                settlement.served
            ],
        )? == 1;
        if !paid {
            return Ok(false);
        }
        if settlement.wage > 0 {
            match pay {
                MaidPay::Burn => Self::write_gold_sinks(
                    &tx,
                    &[GoldSinkRecord {
                        timestamp: super::unix_now(),
                        sink: GoldSink::MaidWage,
                        quantity: 1,
                        gold: settlement.wage,
                    }],
                )?,
                MaidPay::Offline => {
                    tx.execute(
                        "UPDATE characters SET gold=gold+?2 WHERE id=(
                           SELECT maid_character_id FROM maid_contracts WHERE id=?1)",
                        params![settlement.contract_id, settlement.wage],
                    )?;
                }
                MaidPay::Online(save) => {
                    let (character, rows) = *save;
                    Self::write_character_states(&tx, std::slice::from_ref(&character))?;
                    Self::replace_inventories(&tx, [(character.character_id, rows.as_slice())])?;
                }
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// End a contract: the escrow left goes back to the estate's tax
    /// account, unless the estate was foreclosed. Returns the refund, or
    /// `None` when it had already ended.
    pub fn end_maid_contract(
        &self,
        contract_id: i64,
        reason: MaidEndReason,
    ) -> Result<Option<i64>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let open: Option<(i64, i64)> = tx
            .query_row(
                "SELECT estate_id, escrow FROM maid_contracts WHERE id=?1 AND ended_ms IS NULL",
                [contract_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((estate_id, escrow)) = open else {
            return Ok(None);
        };
        let refund = if reason == MaidEndReason::Foreclosed {
            0
        } else {
            tx.execute(
                "UPDATE land_estates SET treasury=treasury+?2 WHERE id=?1",
                params![estate_id, escrow],
            )? as i64
                * escrow
        };
        tx.execute(
            "UPDATE maid_contracts SET ended_ms=?2, end_reason=?3, escrow=0 WHERE id=?1",
            params![contract_id, now_ms(), reason.code()],
        )?;
        tx.commit()?;
        Ok(Some(refund))
    }

    pub fn character_account(&self, character_id: i64) -> Result<Option<String>, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn
            .query_row(
                "SELECT account_name FROM characters WHERE id=?1",
                [character_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn maid_apply(&self, character_id: i64, intro: &str) -> Result<(), AuthError> {
        let conn = self.open_connection()?;
        conn.execute(
            "INSERT INTO maid_applicants (account_name, character_id, intro, listed_at)
             SELECT account_name, id, ?2, ?3 FROM characters WHERE id=?1
             ON CONFLICT(account_name) DO UPDATE SET character_id=excluded.character_id,
               intro=excluded.intro, listed_at=excluded.listed_at",
            params![character_id, intro, super::unix_now()],
        )?;
        Ok(())
    }

    pub fn maid_withdraw(&self, character_id: i64) -> Result<(), AuthError> {
        let conn = self.open_connection()?;
        conn.execute(
            "DELETE FROM maid_applicants WHERE character_id=?1",
            [character_id],
        )?;
        conn.execute(
            "DELETE FROM maid_offers WHERE maid_character_id=?1",
            [character_id],
        )?;
        Ok(())
    }

    /// Applicants, and the official maids named, as roster entries.
    pub fn maid_candidates(
        &self,
        official_names: &[String],
    ) -> Result<Vec<(MaidApplicant, bool)>, AuthError> {
        let conn = self.open_connection()?;
        let mut out = Vec::new();
        let read = |row: &rusqlite::Row| {
            Ok(MaidApplicant {
                character_id: row.get(0)?,
                name: row.get(1)?,
                level: row.get(2)?,
                female: row.get::<_, String>(3)? == "female",
                intro: row.get(4)?,
            })
        };
        {
            let mut stmt = conn.prepare(
                "SELECT id, character_name, level, gender, '' FROM characters
                 WHERE character_name=?1 COLLATE NOCASE AND account_name LIKE 'npc_%'",
            )?;
            for name in official_names {
                if let Some(entry) = stmt.query_row([name], read).optional()? {
                    out.push((entry, true));
                }
            }
        }
        let mut stmt = conn.prepare(
            "SELECT c.id, c.character_name, c.level, c.gender, a.intro
             FROM maid_applicants a JOIN characters c ON c.id=a.character_id
             ORDER BY a.listed_at DESC",
        )?;
        for entry in stmt.query_map([], read)? {
            out.push((entry?, false));
        }
        Ok(out)
    }

    pub fn maid_applicant_intro(&self, character_id: i64) -> Result<Option<String>, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn
            .query_row(
                "SELECT intro FROM maid_applicants WHERE character_id=?1",
                [character_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Every maid's record over all her contracts.
    pub fn maid_records(&self) -> Result<HashMap<i64, MaidRecord>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT maid_character_id, SUM(shifts_done), SUM(shifts_absent), SUM(guests_total),
               SUM(served_total), SUM(end_reason='owner_ended')
             FROM maid_contracts GROUP BY maid_character_id",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                MaidRecord {
                    shifts: row.get(1)?,
                    absent: row.get(2)?,
                    guests: row.get(3)?,
                    served: row.get(4)?,
                    ended_by_owner: row.get::<_, Option<u32>>(5)?.unwrap_or(0),
                },
            ))
        })?;
        Ok(rows.collect::<Result<HashMap<_, _>, _>>()?)
    }

    /// Record an offer to an applicant. `Ok(Err)` is a reason for the owner.
    pub fn make_maid_offer(
        &self,
        owner_character_id: i64,
        maid_character_id: i64,
        shift: MaidShift,
        days: u32,
    ) -> Result<Result<(), &'static str>, AuthError> {
        let conn = self.open_connection()?;
        let listed: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM maid_applicants WHERE character_id=?1)",
            [maid_character_id],
            |row| row.get(0),
        )?;
        if !listed {
            return Ok(Err("That maid is no longer on the roster."));
        }
        if Self::homestead_id(&conn, owner_character_id)?.is_none() {
            return Ok(Err("Claim a homestead before hiring a maid."));
        }
        conn.execute(
            "DELETE FROM maid_offers WHERE owner_character_id IN (
               SELECT id FROM characters WHERE account_name=(
                 SELECT account_name FROM characters WHERE id=?1))
             AND maid_character_id=?2",
            params![owner_character_id, maid_character_id],
        )?;
        conn.execute(
            "INSERT INTO maid_offers (owner_character_id, maid_character_id, shift, days, offered_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                owner_character_id,
                maid_character_id,
                shift.code(),
                days,
                now_ms()
            ],
        )?;
        Ok(Ok(()))
    }

    /// Offers waiting for this maid, lapsed ones dropped.
    pub fn maid_offers_for(&self, maid_character_id: i64) -> Result<Vec<MaidOfferRow>, AuthError> {
        let conn = self.open_connection()?;
        conn.execute(
            "DELETE FROM maid_offers WHERE offered_ms < ?1",
            [now_ms() - OFFER_LAPSE_MS as i64],
        )?;
        let mut stmt = conn.prepare(
            "SELECT f.id, f.owner_character_id, f.maid_character_id, f.shift, f.days,
               f.offered_ms, COALESCE(e.name, o.character_name, ''), COALESCE(o.character_name, '')
             FROM maid_offers f JOIN characters o ON o.id=f.owner_character_id
             LEFT JOIN land_estates e ON e.account_name=o.account_name AND e.grade=1
             WHERE f.maid_character_id=?1 ORDER BY f.offered_ms DESC",
        )?;
        let rows = stmt.query_map([maid_character_id], |row| {
            Ok(MaidOfferRow {
                id: row.get(0)?,
                owner_character_id: row.get(1)?,
                maid_character_id: row.get(2)?,
                shift: row.get(3)?,
                days: row.get(4)?,
                offered_ms: row.get(5)?,
                estate_name: row.get(6)?,
                owner_name: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    /// Take an offer off the table to answer it.
    pub fn take_maid_offer(
        &self,
        offer_id: i64,
        maid_character_id: i64,
    ) -> Result<Option<MaidOfferRow>, AuthError> {
        let offer = self
            .maid_offers_for(maid_character_id)?
            .into_iter()
            .find(|offer| offer.id == offer_id);
        if offer.is_some() {
            let conn = self.open_connection()?;
            conn.execute("DELETE FROM maid_offers WHERE id=?1", [offer_id])?;
        }
        Ok(offer)
    }

    pub fn maid_return_destination(
        &self,
        character_id: i64,
    ) -> Result<Result<super::family::EstateDestination, &'static str>, AuthError> {
        let conn = self.open_connection()?;
        let estate_id: Option<i64> = conn
            .query_row(
                "SELECT estate_id FROM maid_contracts
                 WHERE maid_character_id=?1 AND ended_ms IS NULL",
                [character_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(estate_id) = estate_id else {
            return Ok(Err("You are not under a maid contract."));
        };
        Ok(Ok(super::family::estate_destination(&conn, estate_id)?))
    }

    pub fn estate_wardrobe_slots(&self, estate_id: i64) -> Result<Vec<EquipSlot>, AuthError> {
        let conn = self.open_connection()?;
        let defs = crate::item_defs::item_defs();
        let mut stmt = conn.prepare(
            "SELECT DISTINCT i.item_def_id FROM items i
             JOIN estate_chests c ON c.id = i.chest_id
             WHERE c.estate_id = ?1 AND c.item_def_id = ?2 AND i.quantity > 0",
        )?;
        let item_ids: Vec<String> = stmt
            .query_map(params![estate_id, UNIFORM_WARDROBE], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        let mut slots = Vec::new();
        for def_id in item_ids {
            if let Some(slot) = defs
                .get(&def_id)
                .and_then(|d| d.equip_slot)
                .filter(|&s| is_uniform_slot(s))
            {
                if !slots.contains(&slot) {
                    slots.push(slot);
                }
            }
        }
        slots.sort_by_key(|s| s.as_str());
        Ok(slots)
    }

    pub fn wardrobe_uniform_items(
        &self,
        wardrobe_id: i64,
    ) -> Result<Vec<UniformWardrobeItem>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT COALESCE(item_id, id), item_def_id, enchant, cape_color, cape_texture
             FROM items WHERE chest_id = ?1 AND quantity > 0 ORDER BY id",
        )?;
        let rows = stmt
            .query_map([wardrobe_id], |row| {
                Ok(UniformWardrobeItem {
                    item_id: row.get::<_, i64>(0)? as u64,
                    item_def_id: row.get(1)?,
                    enchant: row.get(2)?,
                    cape_color: row.get(3)?,
                    cape_texture: row.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn borrow_uniform_item(
        &self,
        wardrobe_id: i64,
        requested_id: u64,
        maid_character_id: i64,
        contract_id: i64,
        required_slots: &[EquipSlot],
        held_slots: &[EquipSlot],
        equip: bool,
        fallback_item_id: u64,
    ) -> Result<Result<(u64, EquipSlot, ItemRow), &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let found: Option<WardrobeItemRecord> = tx
            .query_row(
                "SELECT id, item_id, item_def_id, enchant, cape_color, cape_texture, locked
                 FROM items
                 WHERE chest_id = ?1 AND quantity > 0 AND COALESCE(item_id, id) = ?2",
                params![wardrobe_id, requested_id as i64],
                |row| {
                    Ok((
                        row.get(0)?,
                        row.get::<_, Option<u64>>(1)?,
                        row.get(2)?,
                        row.get(3)?,
                        row.get(4)?,
                        row.get(5)?,
                        row.get(6)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            row_id,
            existing_item_id,
            item_def_id,
            enchant,
            cape_color,
            cape_texture,
            locked,
        )) = found
        else {
            return Ok(Err("That uniform piece is no longer in the wardrobe."));
        };
        let Some(slot) = crate::item_defs::item_defs()
            .get(&item_def_id)
            .and_then(|d| d.equip_slot)
            .filter(|slot| required_slots.contains(slot))
        else {
            return Ok(Err("That item is not part of this shift's uniform."));
        };
        if held_slots.contains(&slot) {
            return Ok(Err("You already borrowed a uniform piece for that slot."));
        }
        let equip_slot = equip.then(|| slot.as_str());
        let lasting_id = existing_item_id.unwrap_or(fallback_item_id);
        tx.execute(
            "UPDATE items
             SET chest_id = NULL, character_id = ?2, equip_slot = ?3,
                 item_id = ?4, lent_contract_id = ?5, lent_wardrobe_id = ?6
             WHERE id = ?1 AND chest_id = ?6",
            params![
                row_id,
                maid_character_id,
                equip_slot,
                lasting_id as i64,
                contract_id,
                wardrobe_id,
            ],
        )?;
        tx.execute(
            "UPDATE estate_chests SET revision = revision + 1 WHERE id = ?1",
            [wardrobe_id],
        )?;
        tx.commit()?;
        Ok(Ok((
            lasting_id,
            slot,
            ItemRow {
                locked,
                lent: true,
                item_def_id,
                quantity: 1,
                equip_slot: equip_slot.map(str::to_string),
                enchant,
                cape_color,
                cape_texture,
                item_id: Some(lasting_id),
            },
        )))
    }

    pub fn borrow_uniform_batch(
        &self,
        wardrobe_id: i64,
        maid_character_id: i64,
        contract_id: i64,
        needed_slots: &[EquipSlot],
        fallback_start_id: u64,
    ) -> Result<Vec<(u64, EquipSlot, ItemRow)>, AuthError> {
        if needed_slots.is_empty() {
            return Ok(Vec::new());
        }
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let rows: Vec<WardrobeItemRecord> = {
            let mut stmt = tx.prepare(
                "SELECT id, item_id, item_def_id, enchant, cape_color, cape_texture, locked
                 FROM items
                 WHERE chest_id = ?1 AND quantity > 0
                 ORDER BY id ASC",
            )?;
            let mapped = stmt.query_map([wardrobe_id], |row| {
                Ok((
                    row.get(0)?,
                    row.get::<_, Option<u64>>(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                    row.get(5)?,
                    row.get(6)?,
                ))
            })?;
            mapped.collect::<Result<_, _>>()?
        };
        let defs = crate::item_defs::item_defs();
        let mut taken = Vec::new();
        let mut borrowed = Vec::new();
        let mut next_fallback = fallback_start_id;
        for (row_id, existing_item_id, item_def_id, enchant, cape_color, cape_texture, locked) in
            rows
        {
            let Some(slot) = defs
                .get(&item_def_id)
                .and_then(|d| d.equip_slot)
                .filter(|slot| needed_slots.contains(slot) && !taken.contains(slot))
            else {
                continue;
            };
            taken.push(slot);
            let lasting_id = existing_item_id.unwrap_or_else(|| {
                let id = next_fallback;
                next_fallback += 1;
                id
            });
            let slot_str = slot.as_str();
            tx.execute(
                "UPDATE items
                 SET chest_id = NULL, character_id = ?2, equip_slot = ?3,
                     item_id = ?4, lent_contract_id = ?5, lent_wardrobe_id = ?6
                 WHERE id = ?1 AND chest_id = ?6",
                params![
                    row_id,
                    maid_character_id,
                    slot_str,
                    lasting_id as i64,
                    contract_id,
                    wardrobe_id,
                ],
            )?;
            borrowed.push((
                lasting_id,
                slot,
                ItemRow {
                    locked,
                    lent: true,
                    item_def_id,
                    quantity: 1,
                    equip_slot: Some(slot_str.to_string()),
                    enchant,
                    cape_color,
                    cape_texture,
                    item_id: Some(lasting_id),
                },
            ));
        }
        if !borrowed.is_empty() {
            tx.execute(
                "UPDATE estate_chests SET revision = revision + 1 WHERE id = ?1",
                [wardrobe_id],
            )?;
        }
        tx.commit()?;
        Ok(borrowed)
    }

    pub fn return_uniform_item(
        &self,
        item_id: u64,
        maid_character_id: i64,
        contract_id: i64,
    ) -> Result<Option<i64>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let wardrobe_id: Option<i64> = tx
            .query_row(
                "SELECT lent_wardrobe_id FROM items
                 WHERE item_id = ?1 AND character_id = ?2 AND lent_contract_id = ?3",
                params![item_id as i64, maid_character_id, contract_id],
                |row| row.get(0),
            )
            .optional()?
            .flatten();
        let Some(wardrobe_id) = wardrobe_id else {
            return Ok(None);
        };
        let wardrobe_exists: bool = tx
            .query_row(
                "SELECT 1 FROM estate_chests WHERE id = ?1",
                [wardrobe_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if wardrobe_exists {
            tx.execute(
                "UPDATE items
                 SET character_id = NULL, equip_slot = NULL, chest_id = ?4,
                     lent_contract_id = NULL, lent_wardrobe_id = NULL
                 WHERE item_id = ?1 AND character_id = ?2 AND lent_contract_id = ?3",
                params![item_id as i64, maid_character_id, contract_id, wardrobe_id],
            )?;
            tx.execute(
                "UPDATE estate_chests SET revision = revision + 1 WHERE id = ?1",
                [wardrobe_id],
            )?;
        } else {
            tx.execute(
                "DELETE FROM items
                 WHERE item_id = ?1 AND character_id = ?2 AND lent_contract_id = ?3",
                params![item_id as i64, maid_character_id, contract_id],
            )?;
        }
        tx.commit()?;
        Ok(Some(wardrobe_id))
    }

    pub fn reclaim_contract_uniforms(&self, contract_id: i64) -> Result<Vec<u64>, AuthError> {
        let mut conn = self.open_connection()?;
        let any_lent: bool = conn
            .query_row(
                "SELECT 1 FROM items
                 WHERE lent_contract_id = ?1 AND lent_wardrobe_id IS NOT NULL
                 LIMIT 1",
                [contract_id],
                |_| Ok(()),
            )
            .optional()?
            .is_some();
        if !any_lent {
            return Ok(Vec::new());
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let items: Vec<(u64, i64, bool)> = {
            let mut stmt = tx.prepare(
                "SELECT COALESCE(i.item_id, i.id), i.lent_wardrobe_id, ec.id IS NOT NULL
                 FROM items i
                 LEFT JOIN estate_chests ec ON ec.id = i.lent_wardrobe_id
                 WHERE i.lent_contract_id = ?1 AND i.lent_wardrobe_id IS NOT NULL",
            )?;
            let rows = stmt.query_map([contract_id], |row| {
                Ok((row.get::<_, i64>(0)? as u64, row.get(1)?, row.get(2)?))
            })?;
            rows.collect::<Result<_, _>>()?
        };
        if items.is_empty() {
            return Ok(Vec::new());
        }
        tx.execute(
            "UPDATE items
             SET character_id = NULL, equip_slot = NULL, chest_id = lent_wardrobe_id,
                 lent_contract_id = NULL, lent_wardrobe_id = NULL
             WHERE lent_contract_id = ?1
               AND lent_wardrobe_id IN (SELECT id FROM estate_chests)",
            [contract_id],
        )?;
        tx.execute(
            "DELETE FROM items
             WHERE lent_contract_id = ?1 AND lent_wardrobe_id IS NOT NULL",
            [contract_id],
        )?;
        let mut wardrobes: Vec<i64> = items
            .iter()
            .filter_map(|(_, w, exists)| exists.then_some(*w))
            .collect();
        wardrobes.sort_unstable();
        wardrobes.dedup();
        for wardrobe_id in wardrobes {
            tx.execute(
                "UPDATE estate_chests SET revision = revision + 1 WHERE id = ?1",
                [wardrobe_id],
            )?;
        }
        tx.commit()?;
        Ok(items.into_iter().map(|(id, _, _)| id).collect())
    }

    pub fn maid_hire_metrics(
        &self,
        until: i64,
        recent_limit: usize,
    ) -> Result<MaidHireMetrics, AuthError> {
        const SUMMARY_COLUMNS: &str = "c.id,
            NULLIF(COALESCE(o.character_name, (
                SELECT ch.character_name FROM characters ch
                WHERE ch.account_name = c.owner_account
                ORDER BY ch.id LIMIT 1
            )), ''),
            NULLIF(e.name, ''),
            NULLIF(m.character_name, ''),
            c.official, c.shift, c.days,
            c.shifts_done, c.shifts_absent,
            c.guests_total, c.served_total,
            c.escrow, c.fee, c.paid_total,
            c.created_ms, c.ended_ms, NULLIF(c.end_reason, '')";

        let parse_summary = |row: &rusqlite::Row| {
            let created_ms: i64 = row.get(14)?;
            let ended_ms: Option<i64> = row.get(15)?;
            Ok(MaidContractSummary {
                id: row.get(0)?,
                owner_name: row.get(1)?,
                estate_name: row.get(2)?,
                maid_name: row.get(3)?,
                official: row.get(4)?,
                shift: MaidShift::from_code(row.get(5)?),
                days: row.get(6)?,
                shifts_done: row.get(7)?,
                shifts_absent: row.get(8)?,
                guests_total: row.get(9)?,
                served_total: row.get(10)?,
                escrow: row.get(11)?,
                fee: row.get(12)?,
                paid_total: row.get(13)?,
                created_at: created_ms / 1000,
                ended_at: ended_ms.map(|ms| ms / 1000),
                end_reason: row.get(16)?,
            })
        };

        let mut conn = self.open_connection()?;
        let tx = conn.transaction()?;
        let total_contracts: u64 =
            tx.query_row("SELECT COUNT(*) FROM maid_contracts", [], |row| row.get(0))?;
        let applicants: u64 =
            tx.query_row("SELECT COUNT(*) FROM maid_applicants", [], |row| row.get(0))?;
        let active_with_accounts = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {SUMMARY_COLUMNS}, c.owner_account {CONTRACT_JOINS}
                 WHERE c.ended_ms IS NULL
                 ORDER BY c.created_ms DESC, c.id DESC"
            ))?;
            let rows = stmt.query_map([], |row| {
                Ok((parse_summary(row)?, row.get::<_, String>(17)?))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let recent_ended = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {SUMMARY_COLUMNS} {CONTRACT_JOINS}
                 WHERE c.ended_ms IS NOT NULL
                 ORDER BY c.ended_ms DESC, c.id DESC
                 LIMIT ?1"
            ))?;
            let rows = stmt.query_map([recent_limit as i64], parse_summary)?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        Ok(MaidHireMetrics::from_active(
            until,
            total_contracts,
            applicants,
            active_with_accounts,
            recent_ended,
            |summary| summary.official,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::temp_auth;
    use onlinerpg_shared::maid::{shift_wage, SHIFT_WAGE};

    fn character(auth: &AuthService, account: &str, name: &str) -> i64 {
        let account = auth.login_npc(account).unwrap();
        super::super::tests::create(auth, &account, name)
            .unwrap()
            .id
    }

    fn estate(auth: &AuthService, owner: i64, treasury: i64) -> i64 {
        let conn = auth.open_connection().unwrap();
        conn.execute(
            "INSERT INTO land_estates (owner_id, account_name, grade, treasury, created_at)
             SELECT id, account_name, 1, ?2, 0 FROM characters WHERE id=?1",
            params![owner, treasury],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn treasury(auth: &AuthService, estate_id: i64) -> i64 {
        let conn = auth.open_connection().unwrap();
        conn.query_row(
            "SELECT treasury FROM land_estates WHERE id=?1",
            [estate_id],
            |row| row.get(0),
        )
        .unwrap()
    }

    fn gold(auth: &AuthService, character_id: i64) -> i64 {
        let conn = auth.open_connection().unwrap();
        conn.query_row(
            "SELECT gold FROM characters WHERE id=?1",
            [character_id],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn official_maid_charges_ten_silver_even_without_guests() {
        let (auth, _dir) = temp_auth("official_maid");
        let owner = character(&auth, "npc_owner_acct", "Owner");
        let maid = character(&auth, "npc_maid_acct", "Maid");
        let estate_id = estate(&auth, owner, 10_000);
        let row = auth
            .sign_maid_contract(owner, maid, MaidShift::Day, 10, 10, true)
            .unwrap()
            .unwrap();
        assert_eq!(
            (row.escrow, row.fee, treasury(&auth, estate_id)),
            (10_000, 0, 0)
        );
        let shift = MaidSettlement {
            contract_id: row.id,
            shift: 10,
            clocked_in: true,
            guests: 0,
            served: 0,
            wage: shift_wage(row.official, true, 0, 0),
        };
        assert!(auth.settle_maid_shift(&shift, MaidPay::Burn).unwrap());
        assert_eq!(
            auth.end_maid_contract(row.id, MaidEndReason::OwnerEnded)
                .unwrap(),
            Some(9_000)
        );
        assert_eq!(treasury(&auth, estate_id), 9_000);
    }

    #[test]
    fn escrow_pays_shifts_once_and_the_rest_goes_back() {
        let (auth, _dir) = temp_auth("maid");
        let owner = character(&auth, "npc_owner_acct", "Owner");
        let maid = character(&auth, "npc_maid_acct", "Maid");
        let estate_id = estate(&auth, owner, 100_000);
        assert_eq!(
            auth.sign_maid_contract(owner, owner, MaidShift::Day, 2, 10, false)
                .unwrap(),
            Err("You cannot hire a character of your own account.")
        );
        assert!(auth
            .sign_maid_contract(owner, maid, MaidShift::Day, 9, 10, false)
            .unwrap()
            .is_err());
        let row = auth
            .sign_maid_contract(owner, maid, MaidShift::Day, 2, 10, false)
            .unwrap()
            .unwrap();
        assert_eq!(row.escrow, 2 * SHIFT_WAGE);
        assert_eq!(row.fee, office_fee(2 * SHIFT_WAGE));
        assert_eq!(treasury(&auth, estate_id), 100_000 - 44_000);
        assert!(auth
            .sign_maid_contract(owner, maid, MaidShift::Night, 1, 11, false)
            .unwrap()
            .is_err());

        let shift = MaidSettlement {
            contract_id: row.id,
            shift: 10,
            clocked_in: true,
            guests: 2,
            served: 1,
            wage: SHIFT_WAGE / 2,
        };
        let before = gold(&auth, maid);
        assert!(auth.settle_maid_shift(&shift, MaidPay::Offline).unwrap());
        assert!(!auth.settle_maid_shift(&shift, MaidPay::Offline).unwrap());
        assert_eq!(gold(&auth, maid), before + SHIFT_WAGE / 2);

        let refund = auth
            .end_maid_contract(row.id, MaidEndReason::OwnerEnded)
            .unwrap();
        assert_eq!(refund, Some(SHIFT_WAGE + SHIFT_WAGE / 2));
        assert_eq!(
            treasury(&auth, estate_id),
            100_000 - 44_000 + SHIFT_WAGE + SHIFT_WAGE / 2
        );
        assert_eq!(
            auth.end_maid_contract(row.id, MaidEndReason::OwnerEnded)
                .unwrap(),
            None
        );
        let record = &auth.maid_records().unwrap()[&maid];
        assert_eq!(
            (
                record.shifts,
                record.guests,
                record.served,
                record.ended_by_owner
            ),
            (1, 2, 1, 1)
        );
    }

    #[test]
    fn offers_reach_only_listed_applicants() {
        let (auth, _dir) = temp_auth("maid");
        let owner = character(&auth, "npc_owner_acct", "Owner");
        let maid = character(&auth, "npc_maid_acct", "Maid");
        estate(&auth, owner, 0);
        assert!(auth
            .make_maid_offer(owner, maid, MaidShift::Night, 3)
            .unwrap()
            .is_err());
        auth.maid_apply(maid, "hello").unwrap();
        auth.make_maid_offer(owner, maid, MaidShift::Night, 3)
            .unwrap()
            .unwrap();
        let offers = auth.maid_offers_for(maid).unwrap();
        assert_eq!(offers.len(), 1);
        assert_eq!((offers[0].shift, offers[0].days), (1, 3));
        assert!(auth.take_maid_offer(offers[0].id, owner).unwrap().is_none());
        assert!(auth.take_maid_offer(offers[0].id, maid).unwrap().is_some());
        assert!(auth.maid_offers_for(maid).unwrap().is_empty());
    }
}
