use super::{unix_now, valid_character_name, AuthError, AuthService, NPC_ACCOUNT_PREFIX};
use crate::metrics::{PetCounts, PetMetrics};
use onlinerpg_shared::pet::{Pet, PetKind, ShelterState, PET_CAPACITY};
use rand::Rng;
use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};

fn read(conn: &Connection, id: i64) -> Result<ShelterState, AuthError> {
    let state = conn
        .query_row(
            "SELECT kind, name, boarded, puppy_fed, kitten_fed, crow_fed, satiety, hungry_seconds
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
                            satiety: r.get(6)?,
                            hungry_seconds: r.get(7)?,
                        })
                    }
                    None => None,
                };
                Ok(ShelterState {
                    pet,
                    boarded: r.get(2)?,
                    fed_kind: None,
                    affinity: [r.get(3)?, r.get(4)?, r.get(5)?],
                })
            },
        )
        .optional()?;
    Ok(state.unwrap_or_default())
}

impl AuthService {
    pub(crate) fn pet_metrics(&self) -> Result<PetMetrics, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn.query_row(
            "SELECT COUNT(DISTINCT c.account_name),
                    COUNT(*) FILTER (WHERE p.kind = 'puppy'),
                    COUNT(*) FILTER (WHERE p.kind = 'puppy' AND p.boarded),
                    COUNT(*) FILTER (WHERE p.kind = 'kitten'),
                    COUNT(*) FILTER (WHERE p.kind = 'kitten' AND p.boarded),
                    COUNT(*) FILTER (WHERE p.kind = 'crow'),
                    COUNT(*) FILTER (WHERE p.kind = 'crow' AND p.boarded)
             FROM character_pets p JOIN characters c ON c.id = p.character_id
             WHERE p.kind IS NOT NULL AND c.account_name NOT GLOB ?1",
            [format!("{NPC_ACCOUNT_PREFIX}*")],
            |row| {
                Ok(PetMetrics {
                    until: unix_now(),
                    accounts: row.get(0)?,
                    puppy: PetCounts {
                        total: row.get(1)?,
                        boarded: row.get(2)?,
                    },
                    kitten: PetCounts {
                        total: row.get(3)?,
                        boarded: row.get(4)?,
                    },
                    crow: PetCounts {
                        total: row.get(5)?,
                        boarded: row.get(6)?,
                    },
                })
            },
        )?)
    }

    pub(super) fn ensure_pets_schema(conn: &Connection) -> rusqlite::Result<()> {
        let tx = conn.unchecked_transaction()?;
        let legacy = Self::table_columns(&tx, "character_pets")?.contains("state");
        if legacy {
            tx.execute(
                "ALTER TABLE character_pets RENAME TO character_pets_legacy",
                [],
            )?;
        }
        tx.execute(
            "CREATE TABLE IF NOT EXISTS character_pets (
            character_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
            kind TEXT CHECK(kind IN ('puppy','kitten','crow')),
            name TEXT,
            boarded INTEGER NOT NULL DEFAULT 0,
            puppy_fed INTEGER NOT NULL DEFAULT 0,
            kitten_fed INTEGER NOT NULL DEFAULT 0,
            crow_fed INTEGER NOT NULL DEFAULT 0,
            satiety INTEGER NOT NULL DEFAULT 120,
            hungry_seconds INTEGER NOT NULL DEFAULT 0,
            CHECK ((kind IS NULL) = (name IS NULL)),
            CHECK (kind IS NOT NULL OR boarded = 0)
        )",
            [],
        )?;
        if legacy {
            tx.execute_batch(
                "INSERT INTO character_pets
                    (character_id, kind, name, boarded, puppy_fed, kitten_fed, crow_fed)
                SELECT character_id,
                    replace(json_extract(state,'$.pet.kind'),'bunny','crow'),
                    json_extract(state,'$.pet.name'),
                    json_extract(state,'$.boarded'),
                    100 * json_extract(state,'$.fed[0]'),
                    100 * json_extract(state,'$.fed[1]'),
                    100 * json_extract(state,'$.fed[2]')
                FROM character_pets_legacy;
                DROP TABLE character_pets_legacy;",
            )?;
        } else if !Self::table_columns(&tx, "character_pets")?.contains("satiety") {
            tx.execute_batch(
                "ALTER TABLE character_pets ADD COLUMN satiety INTEGER NOT NULL DEFAULT 120;
                ALTER TABLE character_pets ADD COLUMN hungry_seconds INTEGER NOT NULL DEFAULT 0;
                UPDATE character_pets SET puppy_fed=100 WHERE puppy_fed=1;
                UPDATE character_pets SET kitten_fed=100 WHERE kitten_fed=1;
                UPDATE character_pets SET crow_fed=100 WHERE crow_fed=1;",
            )?;
        }
        tx.commit()
    }

    pub fn load_active_pet(&self, id: i64) -> Result<Option<Pet>, AuthError> {
        let conn = self.open_connection()?;
        let state = read(&conn, id)?;
        Ok(state.pet.filter(|_| !state.boarded))
    }

    pub fn remove_runaway_pet(&self, id: i64, pet: &Pet) -> Result<bool, AuthError> {
        let conn = self.open_connection()?;
        Ok(conn.execute("DELETE FROM character_pets WHERE character_id=?1 AND kind=?2 AND name=?3 AND boarded=0",params![id,pet.kind.label(),pet.name])?==1)
    }

    pub fn feed_shelter_animal(
        &self,
        id: i64,
        kind: PetKind,
    ) -> Result<Option<ShelterState>, AuthError> {
        let mut conn = self.open_connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = read(&tx, id)?;
        let affinity = &mut state.affinity[kind as usize];
        if state.pet.is_some() || *affinity >= 100 {
            return Ok(None);
        }
        let mut rng = rand::thread_rng();
        // The lower of two rolls averages 19.84 points.
        let gain = rng.gen_range(10..=40).min(rng.gen_range(10..=40));
        *affinity = (*affinity + gain).min(100);
        state.fed_kind = Some(kind);
        save(&tx, id, &state)?;
        tx.commit()?;
        Ok(Some(state))
    }

    pub fn pet_shelter(
        &self,
        id: i64,
        args: &str,
        active: Option<Pet>,
    ) -> Result<ShelterState, AuthError> {
        let mut conn = self.open_connection()?;
        if args.is_empty() {
            let mut state = read(&conn, id)?;
            if active.is_some() && !state.boarded {
                state.pet = active;
            }
            return Ok(state);
        }
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut state = read(&tx, id)?;
        if active.is_some() && !state.boarded {
            state.pet = active;
        }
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
            ["adopt", species, new] if state.pet.is_none() => {
                let i = PetKind::ALL
                    .iter()
                    .position(|kind| kind.label() == *species)
                    .ok_or(AuthError::InvalidInput("Choose puppy, kitten or crow."))?;

                if state.affinity[i] < 100 {
                    return Err(AuthError::InvalidInput(
                        "Reach 100% affinity with this animal first.",
                    ));
                }
                state.pet = Some(Pet {
                    kind: PetKind::ALL[i],
                    name: name(new)?,
                    satiety: PET_CAPACITY,
                    hungry_seconds: 0,
                });
            }
            _ => return Err(AuthError::InvalidInput("Use /pet to check your adoption.")),
        }
        save(&tx, id, &state)?;
        tx.commit()?;
        Ok(state)
    }
}

fn save(conn: &Connection, id: i64, state: &ShelterState) -> Result<(), AuthError> {
    let pet = state.pet.as_ref();
    conn.execute(
            "INSERT INTO character_pets(character_id,kind,name,boarded,
             puppy_fed,kitten_fed,crow_fed,satiety,hungry_seconds) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(character_id) DO UPDATE SET
                kind=excluded.kind, name=excluded.name, boarded=excluded.boarded, satiety=excluded.satiety,hungry_seconds=excluded.hungry_seconds,
                puppy_fed=excluded.puppy_fed, kitten_fed=excluded.kitten_fed, crow_fed=excluded.crow_fed",
            params![
                id,
                pet.map(|p| p.kind.label()),
                pet.map(|p| &p.name),
                state.boarded,
                state.affinity[0], state.affinity[1], state.affinity[2],
                pet.map_or(0, |p| p.satiety), pet.map_or(0, |p| p.hungry_seconds),
            ],
        )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::PetKind;
    use crate::auth::tests::create;
    use crate::test_util::temp_auth;
    #[test]
    fn json_state_table_migrates_to_columns() {
        let (auth, path) = temp_auth("pet_legacy_schema");
        let player = auth.login_google("legacy-owner").unwrap();
        let ids =
            ["Bori", "Kkamang", "Visitor"].map(|name| create(&auth, &player, name).unwrap().id);
        drop(auth);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE character_pets;
            CREATE TABLE character_pets (
                character_id INTEGER PRIMARY KEY REFERENCES characters(id) ON DELETE CASCADE,
                state TEXT NOT NULL
            );",
        )
        .unwrap();
        let rows = [
            r#"{"pet":{"kind":"puppy","name":"보리"},"boarded":true,"fed":[true,false,false],"petted":[true,false,false]}"#,
            r#"{"pet":{"kind":"bunny","name":"새싹"},"boarded":false,"fed":[false,false,true],"petted":[false,false,true]}"#,
            r#"{"pet":null,"boarded":false,"fed":[false,true,false],"petted":[false,false,false]}"#,
        ];
        for (id, state) in ids.iter().zip(rows) {
            conn.execute(
                "INSERT INTO character_pets(character_id,state) VALUES (?1,?2)",
                rusqlite::params![id, state],
            )
            .unwrap();
        }
        drop(conn);

        let auth = crate::auth::AuthService::new(path).unwrap();
        let puppy = auth.pet_shelter(ids[0], "", None).unwrap();
        assert!(puppy.boarded);
        assert_eq!(puppy.affinity, [100, 0, 0]);
        let pet = puppy.pet.unwrap();
        assert_eq!((pet.kind, pet.name.as_str()), (PetKind::Puppy, "보리"));
        assert_eq!((pet.satiety, pet.hungry_seconds), (120, 0));
        let crow = auth.load_active_pet(ids[1]).unwrap().unwrap();
        assert_eq!((crow.kind, crow.name.as_str()), (PetKind::Crow, "새싹"));
        let visitor = auth.pet_shelter(ids[2], "", None).unwrap();
        assert_eq!((visitor.pet, visitor.affinity), (None, [0, 100, 0]));
    }

    #[test]
    fn crow_uses_the_third_slot_and_survives_boarding() {
        let (auth, _) = temp_auth("crow_adoption");
        let player = auth.login_google("crow-owner").unwrap();
        let id = create(&auth, &player, "Keeper").unwrap().id;
        assert!(auth.pet_shelter(id, "feed bunny", None).is_err());
        assert!(auth.pet_shelter(id, "feed crow", None).is_err());
        let mut previous = 0;
        while previous < 100 {
            let state = auth
                .feed_shelter_animal(id, PetKind::Crow)
                .unwrap()
                .unwrap();
            let score = state.affinity[2];
            assert!((previous + 10).min(100) <= score && score <= previous + 40);
            assert_eq!(state.fed_kind, Some(PetKind::Crow));
            previous = score;
        }
        assert!(auth
            .feed_shelter_animal(id, PetKind::Crow)
            .unwrap()
            .is_none());
        let state = auth.pet_shelter(id, "adopt crow 까망이", None).unwrap();
        assert_eq!(state.affinity, [0, 0, 100]);
        assert_eq!(state.pet.as_ref().unwrap().kind.label(), "crow");
        assert_eq!(auth.pet_shelter(id, "", None).unwrap(), state);
        auth.pet_shelter(id, "board", None).unwrap();
        assert!(auth.load_active_pet(id).unwrap().is_none());
        auth.pet_shelter(id, "collect", None).unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap(), state.pet);
    }

    #[test]
    fn pet_adoption_is_per_character_and_survives_boarding() {
        let (auth, _) = temp_auth("pet_adoption");
        let player = auth.login_google("pet-family").unwrap();
        let id = create(&auth, &player, "Keeper").unwrap().id;
        let other = create(&auth, &player, "Friend").unwrap().id;
        for who in [id, other] {
            let visit = |args| auth.pet_shelter(who, args, None);
            assert!(visit("pet puppy").is_err());
            assert!(visit("adopt puppy 보리").is_err());
            while visit("").unwrap().affinity[0] < 100 {
                auth.feed_shelter_animal(who, PetKind::Puppy)
                    .unwrap()
                    .unwrap();
            }
            assert!(visit("adopt puppy 123").is_err());
            visit("adopt puppy 보리").unwrap();
            assert!(visit("adopt crow 새싹").is_err());
        }
        auth.pet_shelter(id, "board", None).unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap(), None);
        auth.pet_shelter(id, "rename 콩이", None).unwrap();
        auth.pet_shelter(id, "collect", None).unwrap();
        assert_eq!(auth.load_active_pet(id).unwrap().unwrap().name, "콩이");
        assert!(auth.pet_shelter(id, "release 보리", None).is_err());
        assert_eq!(
            auth.pet_shelter(id, "release 콩이", None).unwrap(),
            Default::default()
        );
        assert_eq!(auth.load_active_pet(other).unwrap().unwrap().name, "보리");
    }
}
