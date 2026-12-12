use super::{AuthError, AuthService, CharacterSaveData, ItemRow};
use crate::metrics::{GoldSink, GoldSinkRecord, MercenaryContractSummary, MercenaryHireMetrics};
use crate::npc_defs::npc_defs;
use onlinerpg_shared::character::CharacterClass;
use onlinerpg_shared::mercenary::{
    clamp_rate, contract_wage, level_allowed, office_fee, MercenaryEndReason, MercenaryRecord,
    CONTRACT_DURATION_MS, LEVEL_TOO_HIGH, OFFER_LAPSE_MS, OFFICIAL_REHIRE_MS, TOTAL_TICKS,
};
use rusqlite::{params, Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::cmp::Reverse;
use std::collections::HashMap;

const MAX_ROSTER_APPLICANTS: i64 = 200;

#[derive(Clone, Debug, PartialEq)]
pub struct MercenaryContractRow {
    pub id: i64,
    pub employer_account: String,
    pub employer_character_id: i64,
    pub employer_name: String,
    pub employer_level: u32,
    pub mercenary_character_id: i64,
    pub mercenary_name: String,
    pub mercenary_class: CharacterClass,
    pub mercenary_level: u32,
    pub official: bool,
    pub hourly_rate: i64,
    pub escrow: i64,
    pub fee: i64,
    pub started_ms: i64,
    pub ends_ms: i64,
    pub total_ticks: u32,
    pub escorted_ticks: u32,
    pub paid_total: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MercenaryApplicant {
    pub character_id: i64,
    pub name: String,
    pub class: CharacterClass,
    pub female: bool,
    pub level: u32,
    pub guard: u8,
    pub weapon_def_id: Option<String>,
    pub weapon_enchant: i32,
    pub hourly_rate: i64,
    pub intro: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MercenaryOfferRow {
    pub id: i64,
    pub employer_character_id: i64,
    pub employer_name: String,
    pub employer_level: u32,
    pub mercenary_character_id: i64,
    pub hourly_rate: i64,
    pub offered_ms: i64,
    pub expires_ms: i64,
}

pub enum MercenaryPay {
    Burn,
    Offline,
    Online(Box<(CharacterSaveData, Vec<ItemRow>)>),
}

pub struct MercenaryRosterData {
    pub officials: Vec<MercenaryApplicant>,
    pub applicants: Vec<MercenaryApplicant>,
    pub records: HashMap<i64, MercenaryRecord>,
    pub listing: Option<(i64, String)>,
    pub offers: Vec<MercenaryOfferRow>,
}

const CONTRACT_COLUMNS: &str = "c.id, c.employer_account, c.employer_character_id,
    e.character_name, e.level, c.mercenary_character_id, m.character_name,
    m.class, m.level, c.official, c.hourly_rate, c.escrow, c.fee,
    c.started_ms, c.ends_ms, c.total_ticks, c.escorted_ticks, c.paid_total";

const CONTRACT_JOINS: &str = "FROM mercenary_contracts c
    JOIN characters e ON e.id = c.employer_character_id
    JOIN characters m ON m.id = c.mercenary_character_id";

const OFFER_COLUMNS: &str = "o.id, o.employer_character_id, e.character_name, e.level,
    o.mercenary_character_id, o.hourly_rate, o.offered_ms, o.expires_ms";

const OFFER_JOINS: &str = "FROM mercenary_offers o
    JOIN characters e ON e.id = o.employer_character_id";

fn parse_class(raw: &str) -> CharacterClass {
    raw.parse().unwrap_or(CharacterClass::Knight)
}

fn contract_row(row: &rusqlite::Row<'_>) -> Result<MercenaryContractRow, rusqlite::Error> {
    let class_str: String = row.get(7)?;
    Ok(MercenaryContractRow {
        id: row.get(0)?,
        employer_account: row.get(1)?,
        employer_character_id: row.get(2)?,
        employer_name: row.get(3)?,
        employer_level: row.get::<_, u32>(4)?.max(1),
        mercenary_character_id: row.get(5)?,
        mercenary_name: row.get(6)?,
        mercenary_class: parse_class(&class_str),
        mercenary_level: row.get::<_, u32>(8)?.max(1),
        official: row.get::<_, i64>(9)? != 0,
        hourly_rate: row.get(10)?,
        escrow: row.get(11)?,
        fee: row.get(12)?,
        started_ms: row.get(13)?,
        ends_ms: row.get(14)?,
        total_ticks: row.get(15)?,
        escorted_ticks: row.get(16)?,
        paid_total: row.get(17)?,
    })
}

fn offer_row(row: &rusqlite::Row<'_>) -> Result<MercenaryOfferRow, rusqlite::Error> {
    Ok(MercenaryOfferRow {
        id: row.get(0)?,
        employer_character_id: row.get(1)?,
        employer_name: row.get(2)?,
        employer_level: row.get::<_, u32>(3)?.max(1),
        mercenary_character_id: row.get(4)?,
        hourly_rate: row.get(5)?,
        offered_ms: row.get(6)?,
        expires_ms: row.get(7)?,
    })
}

fn has_active_contract(
    tx: &Transaction<'_>,
    employer_cid: i64,
    merc_cid: i64,
) -> Result<bool, rusqlite::Error> {
    tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM mercenary_contracts WHERE ended_ms IS NULL
           AND (employer_character_id=?1 OR mercenary_character_id=?1
             OR employer_character_id=?2 OR mercenary_character_id=?2))",
        params![employer_cid, merc_cid],
        |row| row.get(0),
    )
}

fn now_ms() -> i64 {
    super::unix_now() * 1000
}

impl AuthService {
    pub(super) fn ensure_mercenary_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS mercenary_applicants (
                account_name TEXT PRIMARY KEY
                    REFERENCES accounts(player_name) ON DELETE CASCADE,
                character_id INTEGER NOT NULL UNIQUE
                    REFERENCES characters(id) ON DELETE CASCADE,
                hourly_rate INTEGER NOT NULL,
                intro TEXT NOT NULL DEFAULT '',
                listed_at INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS mercenary_offers (
                id INTEGER PRIMARY KEY,
                employer_character_id INTEGER NOT NULL
                    REFERENCES characters(id) ON DELETE CASCADE,
                mercenary_character_id INTEGER NOT NULL
                    REFERENCES characters(id) ON DELETE CASCADE,
                hourly_rate INTEGER NOT NULL,
                offered_ms INTEGER NOT NULL,
                expires_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_mercenary_offers_merc
                ON mercenary_offers(mercenary_character_id, expires_ms);
            CREATE TABLE IF NOT EXISTS mercenary_contracts (
                id INTEGER PRIMARY KEY,
                employer_account TEXT NOT NULL,
                employer_character_id INTEGER NOT NULL,
                mercenary_character_id INTEGER NOT NULL,
                official INTEGER NOT NULL DEFAULT 0,
                hourly_rate INTEGER NOT NULL,
                escrow INTEGER NOT NULL,
                fee INTEGER NOT NULL DEFAULT 0,
                started_ms INTEGER NOT NULL,
                ends_ms INTEGER NOT NULL,
                total_ticks INTEGER NOT NULL,
                escorted_ticks INTEGER NOT NULL DEFAULT 0,
                paid_total INTEGER NOT NULL DEFAULT 0,
                ended_ms INTEGER,
                end_reason TEXT
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_mercenary_active_employer
                ON mercenary_contracts(employer_character_id) WHERE ended_ms IS NULL;
            CREATE UNIQUE INDEX IF NOT EXISTS idx_mercenary_active_merc
                ON mercenary_contracts(mercenary_character_id) WHERE ended_ms IS NULL;
            CREATE INDEX IF NOT EXISTS idx_mercenary_official_employer
                ON mercenary_contracts(employer_account) WHERE official = 1;
            CREATE INDEX IF NOT EXISTS idx_mercenary_contracts_merc_all
                ON mercenary_contracts(mercenary_character_id);
            CREATE INDEX IF NOT EXISTS idx_mercenary_contracts_rehire
                ON mercenary_contracts(employer_character_id, mercenary_character_id, ended_ms DESC)
                WHERE ended_ms IS NOT NULL;
            CREATE INDEX IF NOT EXISTS idx_mercenary_contracts_ended
                ON mercenary_contracts(ended_ms DESC, id DESC)
                WHERE ended_ms IS NOT NULL;",
        )?;
        Ok(())
    }

    pub fn active_mercenary_contracts(&self) -> Result<Vec<MercenaryContractRow>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {CONTRACT_COLUMNS} {CONTRACT_JOINS} WHERE c.ended_ms IS NULL ORDER BY c.id"
        ))?;
        let rows = stmt.query_map([], contract_row)?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn mercenary_apply(
        &self,
        character_id: i64,
        level: u32,
        hourly_rate: i64,
        intro: &str,
    ) -> Result<i64, AuthError> {
        let rate = clamp_rate(level, hourly_rate);
        let conn = self.open_connection()?;
        let account_name: String = conn.query_row(
            "SELECT account_name FROM characters WHERE id=?1",
            [character_id],
            |row| row.get(0),
        )?;
        conn.execute(
            "INSERT INTO mercenary_applicants (account_name, character_id, hourly_rate, intro, listed_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(account_name) DO UPDATE SET
                character_id=excluded.character_id,
                hourly_rate=excluded.hourly_rate,
                intro=excluded.intro,
                listed_at=excluded.listed_at",
            params![account_name, character_id, rate, intro, super::unix_now()],
        )?;
        Ok(rate)
    }

    pub fn mercenary_withdraw(&self, character_id: i64) -> Result<bool, AuthError> {
        let conn = self.open_connection()?;
        let removed = conn.execute(
            "DELETE FROM mercenary_applicants WHERE character_id=?1",
            [character_id],
        )? > 0;
        conn.execute(
            "DELETE FROM mercenary_offers WHERE mercenary_character_id=?1",
            [character_id],
        )?;
        Ok(removed)
    }

    #[cfg(test)]
    pub fn mercenary_listing(&self, character_id: i64) -> Result<Option<(i64, String)>, AuthError> {
        let conn = self.open_connection()?;
        Self::mercenary_listing_on(&conn, character_id).map_err(Into::into)
    }

    fn mercenary_listing_on(
        conn: &Connection,
        character_id: i64,
    ) -> Result<Option<(i64, String)>, rusqlite::Error> {
        conn.query_row(
            "SELECT hourly_rate, intro FROM mercenary_applicants WHERE character_id=?1",
            [character_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()
    }

    fn attach_main_hand_weapons(
        conn: &Connection,
        officials: &mut [MercenaryApplicant],
        applicants: &mut [MercenaryApplicant],
    ) -> Result<(), rusqlite::Error> {
        let mut ids: Vec<i64> = officials
            .iter()
            .chain(applicants.iter())
            .map(|r| r.character_id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return Ok(());
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql = format!(
            "SELECT character_id, item_def_id, enchant FROM items
             WHERE equip_slot = 'main_hand' AND character_id IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(&ids), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i32>(2)?,
            ))
        })?;
        let mut weapons = HashMap::new();
        for row in rows {
            let (cid, def_id, enchant) = row?;
            weapons.insert(cid, (def_id, enchant));
        }
        for row in officials.iter_mut().chain(applicants.iter_mut()) {
            if let Some((def_id, enchant)) = weapons.get(&row.character_id) {
                row.weapon_def_id = Some(def_id.clone());
                row.weapon_enchant = *enchant;
            }
        }
        Ok(())
    }

    fn first_official_hire_on(conn: &Connection, character_id: i64) -> rusqlite::Result<bool> {
        conn.query_row(
            "SELECT NOT EXISTS(
                SELECT 1 FROM mercenary_contracts
                WHERE employer_account = c.account_name AND official = 1
             ) FROM characters c WHERE c.id = ?1",
            [character_id],
            |row| row.get(0),
        )
    }

    pub fn first_official_hire(&self, character_id: i64) -> Result<bool, AuthError> {
        let conn = self.open_connection()?;
        Ok(Self::first_official_hire_on(&conn, character_id)?)
    }

    pub fn mercenary_roster_data(
        &self,
        official_names: &[String],
        viewer_cid: i64,
    ) -> Result<MercenaryRosterData, AuthError> {
        let conn = self.open_connection()?;
        let mut officials = Self::official_mercenary_profiles_on(&conn, official_names)?;
        if Self::first_official_hire_on(&conn, viewer_cid)? {
            for entry in &mut officials {
                entry.hourly_rate = 0;
            }
        }
        let mut applicants = Self::mercenary_applicants_on(&conn)?;
        Self::attach_main_hand_weapons(&conn, &mut officials, &mut applicants)?;
        let mut ids: Vec<i64> = officials
            .iter()
            .chain(&applicants)
            .map(|a| a.character_id)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let records = Self::mercenary_records_on(&conn, &ids)?;
        let listing = Self::mercenary_listing_on(&conn, viewer_cid)?;
        let offers = Self::mercenary_offers_on(&conn, viewer_cid)?;
        Ok(MercenaryRosterData {
            officials,
            applicants,
            records,
            listing,
            offers,
        })
    }

    fn mercenary_applicants_on(
        conn: &Connection,
    ) -> Result<Vec<MercenaryApplicant>, rusqlite::Error> {
        let mut stmt = conn.prepare(
            "SELECT a.character_id, c.character_name, c.class, c.gender, c.level,
                    c.attr_guard, a.hourly_rate, a.intro
             FROM mercenary_applicants a
             JOIN characters c ON c.id = a.character_id
             WHERE c.deletion_due_at IS NULL
             ORDER BY a.listed_at DESC, a.character_id
             LIMIT ?1",
        )?;
        let rows = stmt.query_map([MAX_ROSTER_APPLICANTS], |row| {
            let class_str: String = row.get(2)?;
            let gender: String = row.get(3)?;
            let level = row.get::<_, u32>(4)?.max(1);
            let rate: i64 = row.get(6)?;
            Ok(MercenaryApplicant {
                character_id: row.get(0)?,
                name: row.get(1)?,
                class: parse_class(&class_str),
                female: gender == "female",
                level,
                guard: row.get::<_, i64>(5)?.clamp(0, 255) as u8,
                weapon_def_id: None,
                weapon_enchant: 0,
                hourly_rate: clamp_rate(level, rate),
                intro: row.get(7)?,
            })
        })?;
        rows.collect()
    }

    fn official_mercenary_profiles_on(
        conn: &Connection,
        names: &[String],
    ) -> Result<Vec<MercenaryApplicant>, rusqlite::Error> {
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let placeholders = vec!["?"; names.len()].join(",");
        let sql = format!(
            "SELECT id, character_name, class, gender, level, attr_guard
             FROM characters
             WHERE character_name IN ({placeholders})"
        );
        let mut stmt = conn.prepare(&sql)?;
        let mut by_name: HashMap<String, MercenaryApplicant> = HashMap::new();
        let rows = stmt.query_map(rusqlite::params_from_iter(names), |row| {
            let class_str: String = row.get(2)?;
            let gender: String = row.get(3)?;
            let level = row.get::<_, u32>(4)?.max(1);
            let name: String = row.get(1)?;
            let hourly_rate = npc_defs()
                .mercenary_rate(&name)
                .ok_or(rusqlite::Error::InvalidQuery)?;
            Ok(MercenaryApplicant {
                character_id: row.get(0)?,
                name,
                class: parse_class(&class_str),
                female: gender == "female",
                level,
                guard: row.get::<_, i64>(5)?.clamp(0, 255) as u8,
                weapon_def_id: None,
                weapon_enchant: 0,
                hourly_rate,
                intro: String::new(),
            })
        })?;
        for row in rows {
            let entry = row?;
            by_name.insert(entry.name.clone(), entry);
        }
        Ok(names
            .iter()
            .filter_map(|name| by_name.remove(name))
            .collect())
    }

    fn mercenary_records_on(
        conn: &Connection,
        character_ids: &[i64],
    ) -> Result<HashMap<i64, MercenaryRecord>, rusqlite::Error> {
        if character_ids.is_empty() {
            return Ok(HashMap::new());
        }
        let placeholders = vec!["?"; character_ids.len()].join(",");
        let sql = format!(
            "SELECT mercenary_character_id,
                    COUNT(*),
                    SUM(CASE WHEN end_reason = 'completed' THEN 1 ELSE 0 END),
                    SUM(CASE WHEN end_reason = 'mercenary_quit' THEN 1 ELSE 0 END),
                    COALESCE(SUM(escorted_ticks), 0),
                    COALESCE(SUM(total_ticks), 0)
             FROM mercenary_contracts
             WHERE ended_ms IS NOT NULL AND mercenary_character_id IN ({placeholders})
             GROUP BY mercenary_character_id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(character_ids), |row| {
            Ok((
                row.get::<_, i64>(0)?,
                MercenaryRecord {
                    contracts: row.get(1)?,
                    completed: row.get(2)?,
                    quit: row.get(3)?,
                    escorted_ticks: row.get(4)?,
                    total_ticks: row.get(5)?,
                },
            ))
        })?;
        let mut out = HashMap::new();
        for row in rows {
            let (id, rec) = row?;
            out.insert(id, rec);
        }
        Ok(out)
    }

    pub fn create_mercenary_offer(
        &self,
        employer_character_id: i64,
        mercenary_character_id: i64,
        employer_level: u32,
        employer_gold: i64,
    ) -> Result<Result<MercenaryOfferRow, &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();
        tx.execute("DELETE FROM mercenary_offers WHERE expires_ms <= ?1", [now])?;

        let employer: Option<(String, String)> = tx
            .query_row(
                "SELECT account_name, character_name FROM characters WHERE id=?1",
                [employer_character_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((employer_account, employer_name)) = employer else {
            return Ok(Err("Character not found."));
        };

        let listed: Option<(String, u32, i64)> = tx
            .query_row(
                "SELECT c.account_name, c.level, a.hourly_rate
                 FROM mercenary_applicants a
                 JOIN characters c ON c.id = a.character_id
                 WHERE a.character_id=?1",
                [mercenary_character_id],
                |row| Ok((row.get(0)?, row.get::<_, u32>(1)?.max(1), row.get(2)?)),
            )
            .optional()?;
        let Some((merc_account, merc_level, raw_rate)) = listed else {
            return Ok(Err("That mercenary is no longer on the roster."));
        };
        if merc_account == employer_account {
            return Ok(Err("You cannot hire a character of your own account."));
        }
        if !level_allowed(employer_level, merc_level) {
            return Ok(Err(LEVEL_TOO_HIGH));
        }
        if has_active_contract(&tx, employer_character_id, mercenary_character_id)? {
            return Ok(Err(
                "Either you or that mercenary is already under contract.",
            ));
        }
        let rate = clamp_rate(merc_level, raw_rate);
        if employer_gold < rate + office_fee(rate) {
            return Ok(Err("You do not have enough gold to hire that mercenary."));
        }
        tx.execute(
            "DELETE FROM mercenary_offers
             WHERE employer_character_id=?1 AND mercenary_character_id=?2",
            params![employer_character_id, mercenary_character_id],
        )?;
        let expires_ms = now + OFFER_LAPSE_MS as i64;
        tx.execute(
            "INSERT INTO mercenary_offers
               (employer_character_id, mercenary_character_id, hourly_rate, offered_ms, expires_ms)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                employer_character_id,
                mercenary_character_id,
                rate,
                now,
                expires_ms
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.commit()?;
        Ok(Ok(MercenaryOfferRow {
            id,
            employer_character_id,
            employer_name,
            employer_level,
            mercenary_character_id,
            hourly_rate: rate,
            offered_ms: now,
            expires_ms,
        }))
    }

    #[cfg(test)]
    pub fn mercenary_offers_for(
        &self,
        mercenary_character_id: i64,
    ) -> Result<Vec<MercenaryOfferRow>, AuthError> {
        let conn = self.open_connection()?;
        Self::mercenary_offers_on(&conn, mercenary_character_id).map_err(Into::into)
    }

    fn mercenary_offers_on(
        conn: &Connection,
        mercenary_character_id: i64,
    ) -> Result<Vec<MercenaryOfferRow>, rusqlite::Error> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {OFFER_COLUMNS} {OFFER_JOINS}
             WHERE o.mercenary_character_id=?1 AND o.expires_ms > ?2
             ORDER BY o.id DESC"
        ))?;
        let rows = stmt.query_map(params![mercenary_character_id, now_ms()], offer_row)?;
        rows.collect()
    }

    pub fn get_mercenary_offer(
        &self,
        offer_id: i64,
        mercenary_character_id: i64,
    ) -> Result<Option<MercenaryOfferRow>, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn
            .query_row(
                &format!(
                    "SELECT {OFFER_COLUMNS} {OFFER_JOINS}
                     WHERE o.id=?1 AND o.mercenary_character_id=?2 AND o.expires_ms > ?3"
                ),
                params![offer_id, mercenary_character_id, now_ms()],
                offer_row,
            )
            .optional()?)
    }

    pub fn delete_mercenary_offer(
        &self,
        offer_id: i64,
        mercenary_character_id: i64,
    ) -> Result<bool, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn.execute(
            "DELETE FROM mercenary_offers WHERE id=?1 AND mercenary_character_id=?2",
            params![offer_id, mercenary_character_id],
        )? > 0)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sign_mercenary_contract(
        &self,
        employer_character_id: i64,
        mercenary_character_id: i64,
        employer_level: u32,
        hourly_rate: i64,
        official: bool,
        offer_id: Option<i64>,
        employer_save: (CharacterSaveData, Vec<ItemRow>),
    ) -> Result<Result<MercenaryContractRow, &'static str>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now = now_ms();

        let employer_account: Option<String> = tx
            .query_row(
                "SELECT account_name FROM characters WHERE id=?1",
                [employer_character_id],
                |row| row.get(0),
            )
            .optional()?;
        let Some(employer_account) = employer_account else {
            return Ok(Err("Employer character not found."));
        };

        let merc: Option<(String, u32, String)> = tx
            .query_row(
                "SELECT account_name, level, character_name FROM characters WHERE id=?1",
                [mercenary_character_id],
                |row| Ok((row.get(0)?, row.get::<_, u32>(1)?.max(1), row.get(2)?)),
            )
            .optional()?;
        let Some((merc_account, merc_level, merc_name)) = merc else {
            return Ok(Err("That mercenary is no longer on the roster."));
        };

        if merc_account == employer_account {
            return Ok(Err("You cannot hire a character of your own account."));
        }
        if !level_allowed(employer_level, merc_level) {
            return Ok(Err(LEVEL_TOO_HIGH));
        }

        if let Some(oid) = offer_id {
            let valid_offer: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mercenary_offers
                   WHERE id=?1 AND employer_character_id=?2
                     AND mercenary_character_id=?3 AND expires_ms > ?4)",
                params![oid, employer_character_id, mercenary_character_id, now],
                |row| row.get(0),
            )?;
            if !valid_offer {
                return Ok(Err("That offer has expired."));
            }
        }

        if has_active_contract(&tx, employer_character_id, mercenary_character_id)? {
            return Ok(Err(
                "Either you or that mercenary is already under contract.",
            ));
        }

        if official {
            let recent: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM mercenary_contracts
                   WHERE employer_character_id=?1 AND mercenary_character_id=?2
                     AND ended_ms > ?3)",
                params![
                    employer_character_id,
                    mercenary_character_id,
                    now - OFFICIAL_REHIRE_MS as i64
                ],
                |row| row.get(0),
            )?;
            if recent {
                return Ok(Err(
                    "That mercenary just finished a contract with you. Try again tomorrow.",
                ));
            }
        }

        let escrow = if official {
            let Some(rate) = npc_defs().mercenary_rate(&merc_name) else {
                return Ok(Err("That mercenary is no longer on the roster."));
            };
            let price = if Self::first_official_hire_on(&tx, employer_character_id)? {
                0
            } else {
                rate
            };
            if price != hourly_rate {
                return Ok(Err("That offer has expired."));
            }
            price
        } else {
            clamp_rate(merc_level, hourly_rate)
        };
        let fee = if official { 0 } else { office_fee(escrow) };

        let (character, rows) = employer_save;
        Self::write_character_states(&tx, std::slice::from_ref(&character))?;
        Self::replace_inventories(&tx, [(character.character_id, rows.as_slice())])?;

        if fee > 0 {
            Self::write_gold_sinks(
                &tx,
                &[GoldSinkRecord {
                    timestamp: super::unix_now(),
                    sink: GoldSink::MercenaryOfficeFee,
                    quantity: 1,
                    gold: fee,
                }],
            )?;
        }

        let ends_ms = now + CONTRACT_DURATION_MS as i64;
        tx.execute(
            "INSERT INTO mercenary_contracts
               (employer_account, employer_character_id, mercenary_character_id, official,
                hourly_rate, escrow, fee, started_ms, ends_ms, total_ticks)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                employer_account,
                employer_character_id,
                mercenary_character_id,
                official,
                escrow,
                escrow,
                fee,
                now,
                ends_ms,
                TOTAL_TICKS
            ],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM mercenary_offers
             WHERE employer_character_id=?1 OR mercenary_character_id=?2",
            params![employer_character_id, mercenary_character_id],
        )?;
        let row = tx.query_row(
            &format!("SELECT {CONTRACT_COLUMNS} {CONTRACT_JOINS} WHERE c.id=?1"),
            [id],
            contract_row,
        )?;
        tx.commit()?;
        Ok(Ok(row))
    }

    pub fn save_mercenary_ticks_batch(&self, updates: &[(i64, u32)]) -> Result<(), AuthError> {
        if updates.is_empty() {
            return Ok(());
        }
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut stmt = tx.prepare(
                "UPDATE mercenary_contracts SET escorted_ticks=?2 WHERE id=?1 AND ended_ms IS NULL",
            )?;
            for &(contract_id, escorted_ticks) in updates {
                stmt.execute(params![contract_id, escorted_ticks])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn apply_mercenary_pay(
        tx: &Transaction<'_>,
        character_id: i64,
        amount: i64,
        pay: MercenaryPay,
        burn_sink: Option<GoldSink>,
    ) -> Result<(), rusqlite::Error> {
        if amount <= 0 {
            return Ok(());
        }
        match pay {
            MercenaryPay::Burn => {
                if let Some(sink) = burn_sink {
                    Self::write_gold_sinks(
                        tx,
                        &[GoldSinkRecord {
                            timestamp: super::unix_now(),
                            sink,
                            quantity: 1,
                            gold: amount,
                        }],
                    )?;
                }
            }
            MercenaryPay::Offline => {
                tx.execute(
                    "UPDATE characters SET gold = gold + ?2 WHERE id = ?1",
                    params![character_id, amount],
                )?;
            }
            MercenaryPay::Online(save) => {
                let (character, rows) = *save;
                Self::write_character_states(tx, std::slice::from_ref(&character))?;
                Self::replace_inventories(tx, [(character.character_id, rows.as_slice())])?;
            }
        }
        Ok(())
    }

    pub fn end_mercenary_contract(
        &self,
        contract_id: i64,
        escorted_ticks: u32,
        reason: MercenaryEndReason,
        employer_pay: MercenaryPay,
        mercenary_pay: MercenaryPay,
    ) -> Result<Option<(i64, i64)>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let open: Option<(i64, i64, i64, u32)> = tx
            .query_row(
                "SELECT employer_character_id, mercenary_character_id, escrow, total_ticks
                 FROM mercenary_contracts
                 WHERE id=?1 AND ended_ms IS NULL",
                [contract_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )
            .optional()?;
        let Some((employer_cid, merc_cid, escrow, total_ticks)) = open else {
            return Ok(None);
        };
        let clamped_ticks = escorted_ticks.min(total_ticks);
        let wage = if reason == MercenaryEndReason::MercenaryQuit {
            0
        } else {
            contract_wage(escrow, clamped_ticks, total_ticks)
        };
        let refund = escrow.saturating_sub(wage);

        tx.execute(
            "UPDATE mercenary_contracts
             SET escorted_ticks=?2, paid_total=?3, ended_ms=?4, end_reason=?5
             WHERE id=?1 AND ended_ms IS NULL",
            params![contract_id, clamped_ticks, wage, now_ms(), reason.code()],
        )?;

        Self::apply_mercenary_pay(
            &tx,
            merc_cid,
            wage,
            mercenary_pay,
            Some(GoldSink::MercenaryWage),
        )?;
        Self::apply_mercenary_pay(&tx, employer_cid, refund, employer_pay, None)?;

        tx.commit()?;
        Ok(Some((wage, refund)))
    }

    pub fn mercenary_hire_metrics(
        &self,
        until: i64,
        recent_limit: usize,
    ) -> Result<MercenaryHireMetrics, AuthError> {
        const SUMMARY_COLUMNS: &str = "c.id,
            NULLIF(e.character_name, ''),
            e.level,
            NULLIF(m.character_name, ''),
            NULLIF(m.class, ''),
            m.level,
            c.official, c.escrow, c.fee,
            c.total_ticks, c.escorted_ticks, c.paid_total,
            c.started_ms, c.ends_ms, c.ended_ms, NULLIF(c.end_reason, '')";
        const SUMMARY_JOINS: &str = "FROM mercenary_contracts c
            LEFT JOIN characters e ON e.id = c.employer_character_id
            LEFT JOIN characters m ON m.id = c.mercenary_character_id";

        let parse_summary =
            |row: &rusqlite::Row| -> rusqlite::Result<(i64, MercenaryContractSummary)> {
                let mercenary_class = row
                    .get_ref(4)?
                    .as_str_or_null()?
                    .and_then(|raw| raw.parse().ok());
                let started_ms: i64 = row.get(12)?;
                let ends_ms: i64 = row.get(13)?;
                let ended_ms: Option<i64> = row.get(14)?;
                Ok((
                    started_ms,
                    MercenaryContractSummary {
                        id: row.get(0)?,
                        employer_name: row.get(1)?,
                        employer_level: row.get::<_, Option<u32>>(2)?.map(|level| level.max(1)),
                        mercenary_name: row.get(3)?,
                        mercenary_class,
                        mercenary_level: row.get::<_, Option<u32>>(5)?.map(|level| level.max(1)),
                        official: row.get::<_, i64>(6)? != 0,
                        escrow: row.get(7)?,
                        fee: row.get(8)?,
                        total_ticks: row.get(9)?,
                        escorted_ticks: row.get(10)?,
                        paid_total: row.get(11)?,
                        started_at: started_ms / 1000,
                        ends_at: ends_ms / 1000,
                        ended_at: ended_ms.map(|ms| ms / 1000),
                        end_reason: row.get(15)?,
                    },
                ))
            };

        let mut conn = self.open_connection()?;
        let tx = conn.transaction()?;
        let total_contracts: u64 =
            tx.query_row("SELECT COUNT(*) FROM mercenary_contracts", [], |row| {
                row.get(0)
            })?;
        let applicants: u64 =
            tx.query_row("SELECT COUNT(*) FROM mercenary_applicants", [], |row| {
                row.get(0)
            })?;
        let mut active_rows = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {SUMMARY_COLUMNS}, c.employer_account {SUMMARY_JOINS}
                 WHERE c.ended_ms IS NULL"
            ))?;
            let rows = stmt.query_map([], |row| {
                let (started_ms, summary) = parse_summary(row)?;
                let employer_account: String = row.get(16)?;
                Ok((started_ms, summary, employer_account))
            })?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        let recent_ended = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {SUMMARY_COLUMNS} {SUMMARY_JOINS}
                 WHERE c.ended_ms IS NOT NULL
                 ORDER BY c.ended_ms DESC, c.id DESC
                 LIMIT ?1"
            ))?;
            let rows = stmt.query_map([recent_limit as i64], |row| Ok(parse_summary(row)?.1))?;
            rows.collect::<Result<Vec<_>, _>>()?
        };
        drop(tx);
        drop(conn);

        active_rows.sort_unstable_by_key(|&(started_ms, ref summary, _)| {
            Reverse((started_ms, summary.id))
        });
        let active_with_accounts = active_rows
            .into_iter()
            .map(|(_, summary, account)| (summary, account))
            .collect();
        Ok(MercenaryHireMetrics::from_active(
            until,
            total_contracts,
            applicants,
            active_with_accounts,
            recent_ended,
            |summary| summary.official,
        ))
    }
}
