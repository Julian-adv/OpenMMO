use super::{valid_character_name, AuthError, AuthService};
use onlinerpg_shared::pet::{Pet, PetKind, ShelterState};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

fn read(conn: &Connection, id: i64) -> Result<ShelterState, AuthError> {
    let row: Option<String> = conn
        .query_row(
            "SELECT state FROM character_pets WHERE character_id=?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    match row {
        None => Ok(ShelterState::default()),
        Some(json) => serde_json::from_str(&json).map_err(|e| AuthError::Database(e.to_string())),
    }
}

impl AuthService {
    pub(super) fn ensure_pets_schema(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS character_pets (
            character_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
            state TEXT NOT NULL
        )",
            [],
        )?;
        Ok(())
    }

    pub fn load_active_pet(&self, id: i64) -> Result<Option<Pet>, AuthError> {
        let conn = self.open_connection()?;
        let state = read(&conn, id)?;
        Ok(state.pet.filter(|_| !state.boarded))
    }

    pub fn pet_shelter(&self, id: i64, args: &str) -> Result<ShelterState, AuthError> {
        let mut conn = self.open_connection()?;
        if args.is_empty() {
            return read(&conn, id);
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = read(&tx, id)?;
        let name = |s: &str| {
            if !valid_character_name(s) || s.chars().count() > 12 || self.is_name_banned_for("", s)
            {
                return Err(AuthError::InvalidInput(
                    "Choose a valid pet name (1–12 characters).",
                ));
            }
            Ok(s.to_owned())
        };
        let words: Vec<_> = args.split_whitespace().collect();
        match words.as_slice() {
            ["board"] if state.pet.is_some() => state.boarded = true,
            ["collect"] if state.pet.is_some() => state.boarded = false,
            ["release", current] if state.pet.as_ref().is_some_and(|p| p.name == *current) => {
                state = ShelterState::default()
            }
            ["rename", new] => {
                let pet = state
                    .pet
                    .as_mut()
                    .ok_or(AuthError::InvalidInput("Adopt a pet first."))?;
                pet.name = name(new)?;
            }
            [action, species, rest @ ..] if state.pet.is_none() => {
                let i = PetKind::ALL
                    .iter()
                    .position(|kind| kind.label() == *species)
                    .ok_or(AuthError::InvalidInput("Choose puppy, kitten or bunny."))?;
                match (*action, rest) {
                    ("feed", []) => state.fed[i] = true,
                    ("pet", []) => state.petted[i] = true,
                    ("adopt", [new]) => {
                        if !(state.fed[i] && state.petted[i]) {
                            return Err(AuthError::InvalidInput("Feed and pet this animal first."));
                        }
                        state.pet = Some(Pet {
                            kind: PetKind::ALL[i],
                            name: name(new)?,
                        });
                    }
                    _ => return Err(AuthError::InvalidInput("Use /pet to visit the shelter.")),
                }
            }
            _ => return Err(AuthError::InvalidInput("Use /pet to check your adoption.")),
        }
        let json = serde_json::to_string(&state).map_err(|e| AuthError::Database(e.to_string()))?;
        tx.execute(
            "INSERT INTO character_pets(character_id,state) VALUES (?1,?2)
            ON CONFLICT(character_id) DO UPDATE SET state=excluded.state",
            params![id, json],
        )?;
        tx.commit()?;
        Ok(state)
    }
}

#[cfg(test)]
mod tests {
    use crate::auth::tests::create;
    use crate::test_util::temp_auth;
    #[test]
    fn pet_adoption_is_per_character_and_survives_boarding() {
        let (auth, _) = temp_auth("pet_adoption");
        let player = auth.login_google("pet-family").unwrap();
        let id = create(&auth, &player, "Keeper").unwrap().id;
        let other = create(&auth, &player, "Friend").unwrap().id;
        for who in [id, other] {
            let visit = |args| auth.pet_shelter(who, args);
            visit("feed puppy").unwrap();
            visit("pet kitten").unwrap();
            assert!(visit("adopt puppy 보리").is_err());
            visit("pet puppy").unwrap();
            assert!(visit("adopt puppy 123").is_err());
            visit("adopt puppy 보리").unwrap();
            assert!(visit("adopt bunny 새싹").is_err());
        }
        auth.pet_shelter(id, "board").unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap(), None);
        auth.pet_shelter(id, "rename 콩이").unwrap();
        auth.pet_shelter(id, "collect").unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap().unwrap().name, "콩이");
        assert!(auth.pet_shelter(id, "release 보리").is_err());
        assert_eq!(
            auth.pet_shelter(id, "release 콩이").unwrap(),
            Default::default()
        );
        assert_eq!(auth.load_active_pet(other).unwrap().unwrap().name, "보리");
    }
}
