use super::{auth_db, metrics_response, unix_now, MetricsState};
use axum::{extract::State, response::Response};
use onlinerpg_shared::character::CharacterClass;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryContractSummary {
    pub id: i64,
    pub employer_name: Option<String>,
    pub employer_level: Option<u32>,
    pub mercenary_name: Option<String>,
    pub mercenary_class: Option<CharacterClass>,
    pub mercenary_level: Option<u32>,
    pub official: bool,
    pub escrow: i64,
    pub fee: i64,
    pub total_ticks: u32,
    pub escorted_ticks: u32,
    pub paid_total: i64,
    pub started_at: i64,
    pub ends_at: i64,
    pub ended_at: Option<i64>,
    pub end_reason: Option<String>,
}

pub type MercenaryHireMetrics = super::HireMetrics<MercenaryContractSummary>;

const RECENT_ENDED: usize = 20;

pub(super) async fn mercenaries(State(state): State<MetricsState>) -> Response {
    let until = unix_now();
    metrics_response(
        auth_db(move || state.auth.mercenary_hire_metrics(until, RECENT_ENDED)).await,
        "Mercenaries",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::MercenaryPay, game_state::tests::make_test_game_state, test_util::temp_auth,
    };
    use axum::http::StatusCode;
    use onlinerpg_shared::mercenary::MercenaryEndReason;
    use rusqlite::params;
    use std::sync::Arc;

    #[tokio::test]
    async fn mercenaries_report_empty_server_with_zero_counts() {
        let (auth, _dir) = temp_auth("mercenaries_api_empty");
        let auth = Arc::new(auth);
        let game = Arc::new(make_test_game_state("mercenaries_api_empty"));
        let router = crate::metrics::metrics_routes(game, auth);
        let url = format!(
            "{}/api/metrics/mercenaries",
            crate::test_util::serve(router).await
        );

        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let data: MercenaryHireMetrics = response.json().await.unwrap();
        assert_eq!(
            (
                data.active_contracts,
                data.active_employers,
                data.official_contracts,
                data.applicant_contracts,
                data.total_contracts,
                data.applicants,
            ),
            (0, 0, 0, 0, 0, 0)
        );
        assert!(data.active.is_empty());
        assert!(data.recent_ended.is_empty());
        assert!(data.until > 0);
    }

    #[tokio::test]
    async fn mercenaries_list_active_and_recent_ended_contracts() {
        let (auth, path) = temp_auth("mercenaries_api_populated");
        let auth = Arc::new(auth);
        let game = Arc::new(make_test_game_state("mercenaries_api_populated"));

        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (player_name) VALUES
                ('emp_a'), ('emp_b'), ('npc_alric'), ('merc_p1'), ('merc_p2');
             INSERT INTO characters (id, account_name, character_name, class, level) VALUES
                (1, 'emp_a', '모험가A', 'knight', 40),
                (2, 'emp_a', '부캐A', 'rogue', 20),
                (3, 'emp_b', '모험가B', 'valkyrie', 35),
                (4, 'npc_alric', 'Alric', 'priest', 30),
                (5, 'merc_p1', '용병1', 'valkyrie', 45),
                (6, 'merc_p2', '용병2', 'barbarian', 25);
             INSERT INTO mercenary_contracts
                (id, employer_account, employer_character_id, mercenary_character_id,
                 official, hourly_rate, escrow, fee, started_ms, ends_ms,
                 total_ticks, escorted_ticks, paid_total) VALUES
                (10, 'emp_a', 1, 4, 1, 85000, 85000, 0, 1800000000000, 1800003600000, 60, 12, 0),
                (11, 'emp_a', 2, 5, 0, 60000, 60000, 6000, 1800001000000, 1800004600000, 60, 3, 0),
                (12, 'emp_b', 3, 6, 0, 50000, 50000, 5000, 1799990000000, 1799993600000, 60, 30, 0);",
        )
        .unwrap();
        drop(conn);

        auth.mercenary_apply(5, 45, 60_000, "탱딜 가능").unwrap();
        auth.mercenary_apply(6, 25, 50_000, "근접 지원").unwrap();

        assert!(auth
            .end_mercenary_contract(
                12,
                30,
                MercenaryEndReason::EmployerEnded,
                MercenaryPay::Offline,
                MercenaryPay::Offline,
            )
            .unwrap()
            .is_some());

        let router = crate::metrics::metrics_routes(game, auth);
        let url = format!(
            "{}/api/metrics/mercenaries",
            crate::test_util::serve(router).await
        );
        let data: MercenaryHireMetrics = reqwest::get(&url).await.unwrap().json().await.unwrap();

        assert_eq!(data.active_contracts, 2);
        assert_eq!(data.active_employers, 1);
        assert_eq!(data.official_contracts, 1);
        assert_eq!(data.applicant_contracts, 1);
        assert_eq!(data.total_contracts, 3);
        assert_eq!(data.applicants, 2);

        assert_eq!(data.active.len(), 2);
        assert_eq!(data.active[0].id, 11);
        assert_eq!(data.active[0].employer_name.as_deref(), Some("부캐A"));
        assert_eq!(data.active[0].employer_level, Some(20));
        assert_eq!(data.active[0].mercenary_name.as_deref(), Some("용병1"));
        assert_eq!(
            data.active[0].mercenary_class,
            Some(CharacterClass::Valkyrie)
        );
        assert_eq!(data.active[0].mercenary_level, Some(45));
        assert!(!data.active[0].official);
        assert_eq!(data.active[0].escrow, 60_000);
        assert_eq!(data.active[0].fee, 6_000);
        assert_eq!(data.active[0].escorted_ticks, 3);
        assert_eq!(data.active[0].total_ticks, 60);
        assert_eq!(data.active[0].started_at, 1_800_001_000);
        assert_eq!(data.active[0].ends_at, 1_800_004_600);
        assert_eq!(data.active[0].ended_at, None);
        assert_eq!(data.active[0].end_reason, None);

        assert_eq!(data.active[1].id, 10);
        assert_eq!(data.active[1].mercenary_name.as_deref(), Some("Alric"));
        assert_eq!(data.active[1].mercenary_class, Some(CharacterClass::Priest));
        assert!(data.active[1].official);

        assert_eq!(data.recent_ended.len(), 1);
        let ended = &data.recent_ended[0];
        assert_eq!(ended.id, 12);
        assert_eq!(ended.employer_name.as_deref(), Some("모험가B"));
        assert_eq!(ended.mercenary_name.as_deref(), Some("용병2"));
        assert_eq!(ended.mercenary_class, Some(CharacterClass::Barbarian));
        assert_eq!(ended.escorted_ticks, 30);
        assert_eq!(ended.paid_total, 25_000);
        assert_eq!(ended.end_reason.as_deref(), Some("employer_ended"));
        assert!(ended.ended_at.is_some());

        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("DELETE FROM characters WHERE id IN (?1, ?2)", params![3, 6])
            .unwrap();
        drop(conn);
        let after_delete: MercenaryHireMetrics =
            reqwest::get(&url).await.unwrap().json().await.unwrap();
        assert_eq!(after_delete.recent_ended[0].employer_name, None);
        assert_eq!(after_delete.recent_ended[0].employer_level, None);
        assert_eq!(after_delete.recent_ended[0].mercenary_name, None);
        assert_eq!(after_delete.recent_ended[0].mercenary_class, None);
        assert_eq!(after_delete.recent_ended[0].mercenary_level, None);
    }
}
