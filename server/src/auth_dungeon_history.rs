use super::{AuthError, AuthService};
use crate::game_state::GameState;
use rusqlite::{params, Connection, TransactionBehavior};

impl AuthService {
    pub(super) fn ensure_dungeon_chest_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS character_dungeon_chests (
                character_id INTEGER NOT NULL,
                entrance_id TEXT NOT NULL,
                opened_game_seconds INTEGER NOT NULL,
                PRIMARY KEY (character_id, entrance_id),
                FOREIGN KEY (character_id) REFERENCES characters(id) ON DELETE CASCADE
            );
            CREATE TABLE IF NOT EXISTS account_dungeon_chests (
                account_name TEXT PRIMARY KEY REFERENCES accounts(player_name) ON DELETE CASCADE,
                night INTEGER NOT NULL,
                opens INTEGER NOT NULL
            );",
        )
    }

    pub(super) fn ensure_dungeon_discovery_schema(
        conn: &Connection,
    ) -> Result<(), rusqlite::Error> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS character_dungeon_discoveries (
                character_id INTEGER NOT NULL,
                entrance_id TEXT NOT NULL,
                PRIMARY KEY (character_id, entrance_id),
                FOREIGN KEY (character_id) REFERENCES characters(id) ON DELETE CASCADE
            )",
            [],
        )?;
        Ok(())
    }

    pub(super) fn ensure_dungeon_kill_schema(conn: &Connection) -> Result<(), rusqlite::Error> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS character_dungeon_kills (
                character_id INTEGER NOT NULL,
                entrance_id TEXT NOT NULL,
                kills INTEGER NOT NULL,
                PRIMARY KEY (character_id, entrance_id),
                FOREIGN KEY (character_id) REFERENCES characters(id) ON DELETE CASCADE
            )",
            [],
        )?;
        Ok(())
    }

    /// Kills toward dungeon titles, by entrance id.
    pub fn load_dungeon_kills(&self, character_id: i64) -> Result<Vec<(String, u32)>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT entrance_id, kills FROM character_dungeon_kills WHERE character_id = ?1",
        )?;
        let kills = stmt
            .query_map(params![character_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(kills)
    }

    /// Totals only grow, so a late write never lowers one.
    pub fn save_dungeon_kills(
        &self,
        rows: &std::collections::HashMap<(i64, String), u32>,
    ) -> Result<(), AuthError> {
        let conn = self.open_connection()?;
        let tx = conn.unchecked_transaction()?;
        {
            // Skip characters deleted before the save.
            let mut upsert = tx.prepare(
                "INSERT INTO character_dungeon_kills (character_id, entrance_id, kills) \
                 SELECT ?1, ?2, ?3 WHERE EXISTS (SELECT 1 FROM characters WHERE id = ?1) \
                 ON CONFLICT(character_id, entrance_id) \
                 DO UPDATE SET kills = MAX(kills, excluded.kills)",
            )?;
            for ((character_id, entrance_id), kills) in rows {
                upsert.execute(params![character_id, entrance_id, kills])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn dungeon_chest_opens_on(
        conn: &Connection,
        character_id: i64,
    ) -> Result<Vec<(String, i64)>, rusqlite::Error> {
        let mut stmt = conn.prepare(
            "SELECT entrance_id, opened_game_seconds FROM character_dungeon_chests \
             WHERE character_id = ?1",
        )?;
        let opens = stmt
            .query_map(params![character_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(opens)
    }

    fn dungeon_discoveries_on(
        conn: &Connection,
        character_id: i64,
    ) -> Result<Vec<String>, rusqlite::Error> {
        let mut stmt = conn.prepare(
            "SELECT entrance_id FROM character_dungeon_discoveries WHERE character_id = ?1",
        )?;
        let ids = stmt
            .query_map(params![character_id], |row| row.get(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ids)
    }

    /// Load chest claims and map discoveries at login.
    #[allow(clippy::type_complexity)]
    pub fn load_dungeon_history(
        &self,
        character_id: i64,
    ) -> Result<(Vec<(String, i64)>, Vec<String>), AuthError> {
        let conn = self.open_connection()?;
        Ok((
            Self::dungeon_chest_opens_on(&conn, character_id)?,
            Self::dungeon_discoveries_on(&conn, character_id)?,
        ))
    }

    /// Include claims made before the account counter was introduced.
    fn legacy_chest_count(
        conn: &Connection,
        account: &str,
        night: i64,
    ) -> Result<u32, rusqlite::Error> {
        let mut stmt = conn.prepare(
            "SELECT d.opened_game_seconds FROM characters c
             JOIN character_dungeon_chests d ON d.character_id = c.id
             WHERE c.account_name = ?1",
        )?;
        let mut rows = stmt.query([account])?;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            if GameState::night_epoch(row.get(0)?) == night {
                count += 1;
            }
        }
        Ok(count)
    }

    /// Return the account's nightly opening number, or None for an empty chest.
    pub fn record_dungeon_chest_open(
        &self,
        character_id: i64,
        entrance_id: &str,
        opened_game_seconds: i64,
    ) -> Result<Option<u32>, AuthError> {
        let night = GameState::night_epoch(opened_game_seconds);
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let sql = "SELECT c.account_name, d.opened_game_seconds, a.night, COALESCE(a.opens, 0)
                   FROM characters c
                   LEFT JOIN character_dungeon_chests d
                     ON d.character_id = c.id AND d.entrance_id = ?2
                   LEFT JOIN account_dungeon_chests a ON a.account_name = c.account_name
                   WHERE c.id = ?1";
        let (account, last_open, last_night, opens): (String, Option<i64>, Option<i64>, u32) =
            tx.query_row(sql, params![character_id, entrance_id], |row| {
                row.try_into()
            })?;
        if last_open.is_some_and(|t| GameState::night_epoch(t) >= night) {
            return Ok(None);
        }
        let number = match last_night {
            Some(n) if n > night => return Ok(None),
            Some(n) if n == night => opens + 1,
            Some(_) => 1,
            None => Self::legacy_chest_count(&tx, &account, night)? + 1,
        };
        tx.execute(
            "INSERT INTO character_dungeon_chests \
                 (character_id, entrance_id, opened_game_seconds) \
             VALUES (?1, ?2, ?3) \
             ON CONFLICT(character_id, entrance_id) \
             DO UPDATE SET opened_game_seconds = excluded.opened_game_seconds",
            params![character_id, entrance_id, opened_game_seconds],
        )?;
        tx.execute(
            "INSERT INTO account_dungeon_chests (account_name, night, opens) VALUES (?1, ?2, ?3)
             ON CONFLICT(account_name) DO UPDATE SET night = excluded.night, opens = excluded.opens",
            params![account, night, number],
        )?;
        tx.commit()?;
        Ok(Some(number))
    }

    pub(super) fn insert_dungeon_discoveries(
        conn: &Connection,
        rows: &[(i64, String)],
    ) -> Result<(), rusqlite::Error> {
        if rows.is_empty() {
            return Ok(());
        }
        // Skip characters deleted before the batch was saved.
        let mut insert = conn.prepare(
            "INSERT OR IGNORE INTO character_dungeon_discoveries \
                 (character_id, entrance_id) \
                 SELECT ?1, ?2 WHERE EXISTS (SELECT 1 FROM characters WHERE id = ?1)",
        )?;
        for (character_id, entrance_id) in rows {
            insert.execute(params![character_id, entrance_id])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::temp_auth;

    /// EnterGame refuses the session when this load errs, so a missing table
    /// must surface as an error — never as a valid empty history.
    #[test]
    fn dungeon_history_load_fails_when_storage_is_unavailable() {
        let (auth, _) = temp_auth("auth_dungeon_history");
        let (opens, discoveries) = auth.load_dungeon_history(1).unwrap();
        assert!(opens.is_empty());
        assert!(discoveries.is_empty());

        for table in ["character_dungeon_chests", "character_dungeon_discoveries"] {
            let (auth, db_path) = temp_auth("auth_dungeon_history");
            let conn = Connection::open(db_path).unwrap();
            conn.execute(&format!("DROP TABLE {table}"), []).unwrap();

            assert!(auth.load_dungeon_history(1).is_err());
        }
    }
}
