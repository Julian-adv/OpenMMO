use super::{auth_db, metrics_response, unix_now, MetricsState};
use axum::{extract::State, response::Response};
use onlinerpg_shared::maid::MaidShift;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(remote = "MaidShift", rename_all = "snake_case")]
enum MaidShiftWire {
    Day,
    Night,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaidContractSummary {
    pub id: i64,
    pub owner_name: Option<String>,
    pub estate_name: Option<String>,
    pub maid_name: Option<String>,
    pub official: bool,
    #[serde(with = "MaidShiftWire")]
    pub shift: MaidShift,
    pub days: u32,
    pub shifts_done: u32,
    pub shifts_absent: u32,
    pub guests_total: u32,
    pub served_total: u32,
    pub escrow: i64,
    pub fee: i64,
    pub paid_total: i64,
    pub created_at: i64,
    pub ended_at: Option<i64>,
    pub end_reason: Option<String>,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaidHireMetrics {
    pub until: i64,
    pub active_contracts: u64,
    pub active_employers: u64,
    pub official_contracts: u64,
    pub applicant_contracts: u64,
    pub total_contracts: u64,
    pub applicants: u64,
    pub active: Vec<MaidContractSummary>,
    pub recent_ended: Vec<MaidContractSummary>,
}

const RECENT_ENDED: usize = 20;

pub(super) async fn maids(State(state): State<MetricsState>) -> Response {
    let until = unix_now();
    metrics_response(
        auth_db(move || state.auth.maid_hire_metrics(until, RECENT_ENDED)).await,
        "Maids",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        auth::{MaidPay, MaidSettlement},
        game_state::tests::make_test_game_state,
        test_util::temp_auth,
    };
    use axum::http::StatusCode;
    use onlinerpg_shared::maid::{MaidEndReason, SHIFT_WAGE};
    use rusqlite::params;
    use std::sync::Arc;

    #[tokio::test]
    async fn maids_report_empty_server_with_zero_counts() {
        let (auth, _dir) = temp_auth("maids_api_empty");
        let auth = Arc::new(auth);
        let game = Arc::new(make_test_game_state("maids_api_empty"));
        let router = crate::metrics::metrics_routes(game, auth);
        let url = format!(
            "{}/api/metrics/maids",
            crate::test_util::serve(router).await
        );

        let response = reqwest::get(&url).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(response.headers()["cache-control"], "no-store");
        let data: MaidHireMetrics = response.json().await.unwrap();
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
    async fn maids_list_active_employers_and_recent_ended_contracts() {
        let (auth, path) = temp_auth("maids_api_populated");
        let auth = Arc::new(auth);
        let game = Arc::new(make_test_game_state("maids_api_populated"));

        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "INSERT INTO accounts (player_name) VALUES
                ('owner_a'), ('owner_b'), ('npc_tessaly'), ('maid_p1'), ('maid_p2');
             INSERT INTO characters (id, account_name, character_name) VALUES
                (1, 'owner_a', '영주A'),
                (2, 'owner_b', '영주B'),
                (3, 'npc_tessaly', 'Tessaly'),
                (4, 'maid_p1', '지원자1'),
                (5, 'maid_p2', '지원자2');
             INSERT INTO land_estates (id, owner_id, account_name, name, grade, treasury, created_at) VALUES
                (10, 1, 'owner_a', '별빛 장원', 1, 500000, 100),
                (20, 2, 'owner_b', '', 1, 500000, 100);",
        )
        .unwrap();
        drop(conn);

        auth.maid_apply(4, "성실히 일합니다").unwrap();
        auth.maid_apply(5, "야간 가능").unwrap();

        let c1 = auth
            .sign_maid_contract(1, 3, MaidShift::Day, 5, 10, true)
            .unwrap()
            .unwrap();
        let c2 = auth
            .sign_maid_contract(1, 4, MaidShift::Night, 3, 11, false)
            .unwrap()
            .unwrap();
        let c3 = auth
            .sign_maid_contract(2, 5, MaidShift::Day, 2, 10, false)
            .unwrap()
            .unwrap();

        assert!(auth
            .settle_maid_shift(
                &MaidSettlement {
                    contract_id: c3.id,
                    shift: 10,
                    clocked_in: true,
                    guests: 2,
                    served: 2,
                    wage: SHIFT_WAGE,
                },
                MaidPay::Offline,
            )
            .unwrap());
        assert!(auth
            .end_maid_contract(c3.id, MaidEndReason::OwnerEnded)
            .unwrap()
            .is_some());

        let router = crate::metrics::metrics_routes(game, auth);
        let url = format!(
            "{}/api/metrics/maids",
            crate::test_util::serve(router).await
        );
        let data: MaidHireMetrics = reqwest::get(&url).await.unwrap().json().await.unwrap();

        assert_eq!(data.active_contracts, 2);
        assert_eq!(data.active_employers, 1);
        assert_eq!(data.official_contracts, 1);
        assert_eq!(data.applicant_contracts, 1);
        assert_eq!(data.total_contracts, 3);
        assert_eq!(data.applicants, 2);

        assert_eq!(data.active.len(), 2);
        assert_eq!(data.active[0].id, c2.id);
        assert_eq!(data.active[0].owner_name.as_deref(), Some("영주A"));
        assert_eq!(data.active[0].estate_name.as_deref(), Some("별빛 장원"));
        assert_eq!(data.active[0].maid_name.as_deref(), Some("지원자1"));
        assert!(!data.active[0].official);
        assert_eq!(data.active[0].shift, MaidShift::Night);
        assert_eq!(data.active[0].days, 3);
        assert_eq!(data.active[0].ended_at, None);
        assert_eq!(data.active[0].end_reason, None);

        assert_eq!(data.active[1].id, c1.id);
        assert_eq!(data.active[1].maid_name.as_deref(), Some("Tessaly"));
        assert!(data.active[1].official);
        assert_eq!(data.active[1].shift, MaidShift::Day);

        assert_eq!(data.recent_ended.len(), 1);
        let ended = &data.recent_ended[0];
        assert_eq!(ended.id, c3.id);
        assert_eq!(ended.owner_name.as_deref(), Some("영주B"));
        assert_eq!(ended.estate_name, None);
        assert_eq!(ended.maid_name.as_deref(), Some("지원자2"));
        assert_eq!(ended.shifts_done, 1);
        assert_eq!(ended.guests_total, 2);
        assert_eq!(ended.served_total, 2);
        assert_eq!(ended.paid_total, SHIFT_WAGE);
        assert_eq!(ended.end_reason.as_deref(), Some("owner_ended"));
        assert!(ended.ended_at.is_some());

        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("DELETE FROM land_estates WHERE id = ?1", params![20])
            .unwrap();
        drop(conn);
        let after_foreclose: MaidHireMetrics =
            reqwest::get(&url).await.unwrap().json().await.unwrap();
        assert_eq!(
            after_foreclose.recent_ended[0].owner_name.as_deref(),
            Some("영주B")
        );
    }
}
