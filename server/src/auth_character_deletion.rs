use super::{unix_now, AuthError, AuthService};
use rusqlite::{params, OptionalExtension};

pub(crate) const INSTANT_DELETION_MAX_LEVEL: u32 = 5;
pub(crate) const SHORT_DELETION_MAX_LEVEL: u32 = 10;

pub(crate) const DELETION_DELAY_SECONDS: i64 = if cfg!(debug_assertions) {
    60
} else {
    24 * 60 * 60
};

pub(crate) const SHORT_DELETION_DELAY_SECONDS: i64 =
    if cfg!(debug_assertions) { 30 } else { 60 * 60 };

pub(crate) fn deletion_delay_seconds(level: u32) -> i64 {
    if level <= INSTANT_DELETION_MAX_LEVEL {
        0
    } else if level <= SHORT_DELETION_MAX_LEVEL {
        SHORT_DELETION_DELAY_SECONDS
    } else {
        DELETION_DELAY_SECONDS
    }
}

impl AuthService {
    #[cfg(test)]
    pub(crate) fn make_character_deletion_due(&self, character_id: i64) {
        self.open_connection()
            .unwrap()
            .execute(
                "UPDATE characters SET deletion_due_at=?2 WHERE id=?1",
                params![character_id, unix_now() - 1],
            )
            .unwrap();
    }

    #[cfg(test)]
    pub(crate) fn set_character_level(&self, character_id: i64, level: u32) {
        self.open_connection()
            .unwrap()
            .execute(
                "UPDATE characters SET level=?2 WHERE id=?1",
                params![character_id, level],
            )
            .unwrap();
    }

    /// `confirm_name` must match the character's name unless cancelling.
    pub fn change_character_deletion(
        &self,
        account: &str,
        character_id: i64,
        cancel: bool,
        confirm_name: &str,
    ) -> Result<Option<i64>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let (due, level, name): (Option<i64>, u32, String) = tx
            .query_row(
                "SELECT deletion_due_at, level, character_name FROM characters WHERE id=?1 AND account_name=?2",
                params![character_id, account],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(AuthError::CharacterNotFound)?;
        if !cancel && confirm_name.trim() != name {
            return Err(AuthError::InvalidInput(
                "Type the character's name exactly to delete it",
            ));
        }
        let now = unix_now();
        if due.is_some_and(|deadline| deadline <= now) {
            return Err(AuthError::InvalidInput(
                "The character deletion deadline has passed",
            ));
        }
        let due = if cancel {
            None
        } else {
            Some(due.unwrap_or(now + deletion_delay_seconds(level)))
        };
        tx.execute(
            "UPDATE characters SET deletion_due_at=?3 WHERE id=?1 AND account_name=?2",
            params![character_id, account, due],
        )?;
        tx.commit()?;
        match due {
            Some(deletion_due_at) => tracing::info!(
                account,
                character_id,
                deletion_due_at,
                "Character deletion scheduled"
            ),
            None => tracing::info!(account, character_id, "Character deletion cancelled"),
        }
        Ok(due)
    }

    pub fn due_character_deletions(&self) -> Result<Vec<(String, i64)>, AuthError> {
        let conn = self.open_connection()?;
        let mut stmt = conn.prepare(
            "SELECT account_name,id FROM characters WHERE deletion_due_at<=?1 ORDER BY deletion_due_at,id",
        )?;
        let rows = stmt.query_map([unix_now()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}
