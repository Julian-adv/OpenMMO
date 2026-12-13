use super::{valid_character_name, AuthError, AuthService};
use onlinerpg_shared::pet::{Pet, PetKind, ShelterState};
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

fn read(conn: &Connection, id: i64) -> Result<ShelterState, AuthError> {
    let state = conn
        .query_row(
            "SELECT kind, name, boarded, puppy_fed, kitten_fed, crow_fed,
                puppy_petted, kitten_petted, crow_petted
         FROM character_pets WHERE character_id=?1",
            [id],
            |r| {
                let pet = match r.get::<_, Option<String>>(0)? {
                    Some(label) => {
                        let kind = PetKind::ALL
                            .into_iter()
                            .find(|kind| kind.label() == label)
                            .ok_or(rusqlite::Error::InvalidQuery)?;
                        Some(Pet {
                            kind,
                            name: r.get(1)?,
                        })
                    }
                    None => None,
                };
                Ok(ShelterState {
                    pet,
                    boarded: r.get(2)?,
                    fed: [r.get(3)?, r.get(4)?, r.get(5)?],
                    petted: [r.get(6)?, r.get(7)?, r.get(8)?],
                })
            },
        )
        .optional()?;
    Ok(state.unwrap_or_default())
}

impl AuthService {
    pub(super) fn ensure_pets_schema(conn: &Connection) -> rusqlite::Result<()> {
        conn.execute(
            "CREATE TABLE IF NOT EXISTS character_pets (
            character_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
            kind TEXT CHECK(kind IN ('puppy','kitten','crow')),
            name TEXT,
            boarded INTEGER NOT NULL DEFAULT 0,
            puppy_fed INTEGER NOT NULL DEFAULT 0,
            kitten_fed INTEGER NOT NULL DEFAULT 0,
            crow_fed INTEGER NOT NULL DEFAULT 0,
            puppy_petted INTEGER NOT NULL DEFAULT 0,
            kitten_petted INTEGER NOT NULL DEFAULT 0,
            crow_petted INTEGER NOT NULL DEFAULT 0,
            CHECK ((kind IS NULL) = (name IS NULL)),
            CHECK (kind IS NOT NULL OR boarded = 0)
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
                    .ok_or(AuthError::InvalidInput("Choose puppy, kitten or crow."))?;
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
        let pet = state.pet.as_ref();
        tx.execute(
            "INSERT INTO character_pets(character_id,kind,name,boarded,
                puppy_fed,kitten_fed,crow_fed,puppy_petted,kitten_petted,crow_petted)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
             ON CONFLICT(character_id) DO UPDATE SET
                kind=excluded.kind, name=excluded.name, boarded=excluded.boarded,
                puppy_fed=excluded.puppy_fed, kitten_fed=excluded.kitten_fed, crow_fed=excluded.crow_fed,
                puppy_petted=excluded.puppy_petted, kitten_petted=excluded.kitten_petted, crow_petted=excluded.crow_petted",
            params![
                id,
                pet.map(|p| p.kind.label()),
                pet.map(|p| &p.name),
                state.boarded,
                state.fed[0], state.fed[1], state.fed[2],
                state.petted[0], state.petted[1], state.petted[2],
            ],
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
    fn crow_uses_the_third_slot_and_survives_boarding() {
        let (auth, _) = temp_auth("crow_adoption");
        let player = auth.login_google("crow-owner").unwrap();
        let id = create(&auth, &player, "Keeper").unwrap().id;
        assert!(auth.pet_shelter(id, "feed bunny").is_err());
        auth.pet_shelter(id, "feed crow").unwrap();
        auth.pet_shelter(id, "pet crow").unwrap();
        let state = auth.pet_shelter(id, "adopt crow 까망이").unwrap();
        assert_eq!(state.fed, [false, false, true]);
        assert_eq!(state.petted, state.fed);
        assert_eq!(state.pet.as_ref().unwrap().kind.label(), "crow");
        assert_eq!(auth.pet_shelter(id, "").unwrap(), state);
        auth.pet_shelter(id, "board").unwrap();
        assert!(auth.load_active_pet(id).unwrap().is_none());
        auth.pet_shelter(id, "collect").unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap(), state.pet);
    }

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
            assert!(visit("adopt crow 새싹").is_err());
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
