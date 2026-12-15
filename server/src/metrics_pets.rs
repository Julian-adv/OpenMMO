use super::{auth_db, metrics_response, MetricsState};
use axum::{extract::State, response::Response};
use serde::{Deserialize, Serialize};

#[derive(Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PetCounts {
    pub total: u64,
    pub boarded: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PetMetrics {
    pub until: i64,
    pub accounts: u64,
    pub puppy: PetCounts,
    pub kitten: PetCounts,
    pub crow: PetCounts,
}

pub(super) async fn pets(State(state): State<MetricsState>) -> Response {
    metrics_response(auth_db(move || state.auth.pet_metrics()).await, "Pets")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{game_state::tests::make_test_game_state, test_util::temp_auth};
    use std::sync::Arc;

    #[tokio::test]
    async fn counts_current_pets_and_distinct_player_accounts() {
        let (auth, path) = temp_auth("pets_api");
        let game = Arc::new(make_test_game_state("pets_api"));
        let router = crate::metrics::metrics_routes(game, Arc::new(auth));
        let url = format!("{}/api/metrics/pets", crate::test_util::serve(router).await);
        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.headers()["cache-control"], "no-store");
        let empty: PetMetrics = response.json().await.unwrap();
        assert!(empty.until > 0);
        assert_eq!(empty.accounts, 0);
        for counts in [empty.puppy, empty.kitten, empty.crow] {
            assert_eq!(counts, PetCounts::default());
        }

        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (player_name) VALUES ('a'), ('b'), ('c'), ('npc_test');
             INSERT INTO characters (id, account_name, character_name) VALUES
                (1, 'a', 'Hero'), (2, 'a', 'Alt'), (3, 'b', 'Other'),
                (4, 'c', 'Visitor'), (5, 'npc_test', 'NPC');
             INSERT INTO character_pets (character_id, kind, name, boarded, puppy_fed) VALUES
                (1, 'puppy', 'Spot', 0, 100), (2, 'crow', 'Jet', 1, 0),
                (3, 'kitten', 'Milo', 1, 0), (4, NULL, NULL, 0, 100),
                (5, 'crow', 'Ash', 0, 0);",
        )
        .unwrap();
        let data: PetMetrics = reqwest::get(&url).await.unwrap().json().await.unwrap();
        assert_eq!(data.accounts, 2);
        assert_eq!(
            data.puppy,
            PetCounts {
                total: 1,
                boarded: 0
            }
        );
        assert_eq!(
            data.kitten,
            PetCounts {
                total: 1,
                boarded: 1
            }
        );
        assert_eq!(
            data.crow,
            PetCounts {
                total: 1,
                boarded: 1
            }
        );
    }
}
