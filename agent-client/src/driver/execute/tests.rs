use super::super::action::{AgentAction, PickupRef, Qty};
use super::super::outcome::reports_failure;
use super::super::walk::LostReason;
use super::combat::unreachable_note;
use super::estate::{estate_chest_command, mail_command, notice_board_command};
use super::items::resolve_ground_item;
use super::movement::stopped_short_note;
use super::*;
use crate::state::tests::{ground_item, test_player, test_state};
use crate::state::EVENT_DELIVERY_RADIUS;
use onlinerpg_shared::inventory::GroundItem;
use onlinerpg_shared::notice_board::NoticeBoardRef;

#[tokio::test]
async fn info_returns_a_local_answer_without_a_server_command() {
    let (mut s, mut rx) = test_state();
    s.self_player = Some(test_player(-1450.0, 4720.0));
    s.world_cache.write().unwrap().register_dungeons();
    s.game_hour = Some(9);
    s.game_minute = Some(5);
    assert!(s.game_info(None).contains("dungeons"));
    assert!(s.game_info(Some("world")).contains("Dulunar"));
    assert!(s.game_info(Some("people")).contains("Rica (리카)"));
    let rica = s.game_info(Some("  RiCA "));
    assert_eq!(rica, s.game_info(Some("리카")));
    assert!(rica.contains("General store merchant"));
    assert!(!rica.contains("Relationships"));
    assert!(s.game_info(Some("places")).contains("Moonthread Tailor"));
    assert!(s.game_info(Some("unknown")).contains("Unknown topic"));
    let state = Arc::new(Mutex::new(s));
    let call = r#"{"name":"info","arguments":{"topic":"Rica"}}"#;
    handle_response(&state, call, &None, &None, false).await;
    assert_eq!(
        state.lock().await.drain_agent_events(),
        [format!("[Info] {rica}")]
    );
    let request = r#"{"actions":[{"name":"info","arguments":{"topic":"dungeons"}},{"type":"info","topic":"time"}]}"#;
    handle_response(&state, request, &None, &None, false).await;
    let output = state.lock().await.drain_agent_events().join("\n");
    assert!(output.contains("Garden of Stone"), "{output}");
    assert!(output.contains("[Info] Game time: 09:05"), "{output}");
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn bookmark_actions_accept_numbers_and_list_bookmarks_on_miss() {
    use crate::state::tests::{p, teleport_state};
    use onlinerpg_shared::bookmark::{Bookmark, BLESSED_SCROLL};
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = teleport_state(BLESSED_SCROLL);
    s.push_event(ServerMessage::Bookmarks {
        bookmarks: vec![
            Bookmark {
                id: 10,
                name: "집".into(),
                x: 100.0,
                z: 200.0,
            },
            Bookmark {
                id: 20,
                name: "광산".into(),
                x: -50.5,
                z: 75.0,
            },
        ],
    });
    let state = Arc::new(Mutex::new(s));

    let runner_state = state.clone();
    let use_by_num = serde_json::json!({"actions": [
        {"type": "use", "target": BLESSED_SCROLL, "bookmark": 2}
    ]})
    .to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &use_by_num, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::PlayerMoveStop { .. })
    ));
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::TeleportToBookmark {
            instance_id: 100,
            bookmark_id: 20,
        })
    ));
    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerTeleported {
            player_id: 1.into(),
            position: p(-50.5, 0.0, 75.0),
            rotation: 0.0,
            floor_level: 0,
        });
    runner.await.unwrap();

    let delete_by_num =
        serde_json::json!({"actions": [{"type": "delete_bookmark", "bookmark": 1}]}).to_string();
    handle_response(&state, &delete_by_num, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::DeleteBookmark { id: 10 })
    ));

    let bad_use = serde_json::json!({"actions": [
        {"type": "use", "target": BLESSED_SCROLL, "bookmark": "없는곳"}
    ]})
    .to_string();
    handle_response(&state, &bad_use, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| {
            e.contains("[UseFailed]")
                && e.contains(r#"1. "집" (100.0, 200.0)"#)
                && e.contains(r#"2. "광산" (-50.5, 75.0)"#)
        }),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn mount_use_waits_for_mount_change_or_refusal_and_formats_feedback() {
    use crate::driver::format_event;
    use crate::state::tests::{synchronize_view, teleport_state};
    use onlinerpg_shared::mount::MountKind;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = teleport_state("horse_reins");
    synchronize_view(&mut s);
    let state = Arc::new(Mutex::new(s));

    let runner_state = state.clone();
    let response =
        serde_json::json!({"actions":[{"type":"use","target":"horse_reins"}]}).to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::UseItem { instance_id: 100 })
    ));
    assert!(!runner.is_finished());

    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerMountChanged {
            player_id: 99.into(),
            mount: Some(MountKind::Horse),
        });
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());

    let started = tokio::time::Instant::now();
    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerMountChanged {
            player_id: 1.into(),
            mount: Some(MountKind::Horse),
        });
    assert!(runner.await.unwrap().is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));

    let (events, view) = {
        let mut s = state.lock().await;
        let raw = s.drain_events();
        let lines: Vec<String> = raw.iter().filter_map(|e| format_event(&s, e)).collect();
        (lines, s.format_world_state())
    };
    assert_eq!(events, vec!["[Mount] You mounted your horse."]);
    assert!(view.contains("[mounted: horse]"), "{view}");

    let runner_state = state.clone();
    let response =
        serde_json::json!({"actions":[{"type":"use","target":"horse_reins"}]}).to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::UseItem { instance_id: 100 })
    ));
    assert!(!runner.is_finished());
    let started = tokio::time::Instant::now();
    state.lock().await.push_event(ServerMessage::SystemMessage {
        message: "You cannot mount while in combat.".into(),
        localization: None,
    });
    assert!(runner.await.unwrap().is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    let events: Vec<String> = {
        let mut s = state.lock().await;
        let raw = s.drain_events();
        raw.iter().filter_map(|e| format_event(&s, e)).collect()
    };
    assert_eq!(events, vec!["[System] You cannot mount while in combat."]);
}

#[tokio::test(start_paused = true)]
async fn dismount_uses_the_current_mount_once_even_when_repeated() {
    use crate::state::tests::{bag_item, synchronize_view, teleport_state};
    use onlinerpg_shared::{mount::MountKind, ClientMessage, ServerMessage};

    for (mount, expected) in [(MountKind::Horse, 100), (MountKind::Rowboat, 101)] {
        let (mut s, mut rx) = teleport_state("horse_reins");
        s.self_bag.push(bag_item(101, "rowboat", 1));
        s.self_player.as_mut().unwrap().mount = Some(mount);
        synchronize_view(&mut s);
        let state = Arc::new(Mutex::new(s));
        let request = r#"{"actions":[{"type":"dismount"},{"type":"dismount"}]}"#;
        let server = async {
            let command = tokio::time::timeout(std::time::Duration::from_secs(1), rx.recv())
                .await
                .expect("dismount did not send a command");
            let Some(ClientMessage::UseItem { instance_id }) = command else {
                panic!("expected use of the current mount item");
            };
            assert_eq!(instance_id, expected);
            state
                .lock()
                .await
                .push_event(ServerMessage::PlayerMountChanged {
                    player_id: 1.into(),
                    mount: None,
                });
        };
        tokio::join!(
            handle_response(&state, request, &None, &None, false),
            server
        );
        assert!(rx.try_recv().is_err());
        let mut s = state.lock().await;
        assert!(s
            .drain_agent_events()
            .iter()
            .any(|line| line.contains("already on foot")));
        let events = s.drain_events();
        let lines = events
            .iter()
            .filter_map(|msg| crate::driver::format_event(&s, msg));
        assert!(lines.eq(["[Mount] You dismounted."]));
    }
}

#[tokio::test(start_paused = true)]
async fn potion_use_waits_for_heal_or_cooldown_refusal() {
    use crate::driver::format_event;
    use crate::state::tests::{synchronize_view, teleport_state};
    use onlinerpg_shared::inventory::PlayerInventory;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = teleport_state("healing_potion");
    synchronize_view(&mut s);
    let state = Arc::new(Mutex::new(s));

    let runner_state = state.clone();
    let response =
        serde_json::json!({"actions":[{"type":"use","target":"healing_potion"}]}).to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::UseItem { instance_id: 100 })
    ));
    assert!(!runner.is_finished());

    let started = tokio::time::Instant::now();
    state.lock().await.push_event(ServerMessage::SystemMessage {
        message: "You can't drink another potion yet (ready in 0.8s)".into(),
        localization: None,
    });
    assert!(runner.await.unwrap().is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    {
        let mut s = state.lock().await;
        let events: Vec<String> = s
            .drain_events()
            .iter()
            .filter_map(|e| format_event(&s, e))
            .collect();
        assert_eq!(
            events,
            vec!["[System] You can't drink another potion yet (ready in 0.8s)"]
        );
    }

    let runner_state = state.clone();
    let response =
        serde_json::json!({"actions":[{"type":"use","target":"healing_potion"}]}).to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::UseItem { instance_id: 100 })
    ));
    state
        .lock()
        .await
        .push_event(ServerMessage::InventoryUpdated {
            inventory: PlayerInventory::default(),
        });
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());

    let started = tokio::time::Instant::now();
    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerHealthUpdate {
            player_id: 1.into(),
            health: 80,
            max_health: 100,
        });
    assert!(runner.await.unwrap().is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    assert_eq!(state.lock().await.self_player.as_ref().unwrap().health, 80);
}

#[tokio::test(start_paused = true)]
async fn sell_waits_for_server_reply_and_reports_payout() {
    use crate::state::tests::{synchronize_view, teleport_state};
    use onlinerpg_shared::inventory::PlayerInventory;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = teleport_state("breastplate");
    synchronize_view(&mut s);
    s.self_gold = Some(500);
    let mut rica = s.self_player.clone().unwrap();
    rica.id = 99.into();
    rica.name = "Rica".into();
    rica.is_official_npc = true;
    rica.position.x += 1.0;
    s.nearby_players.insert(rica.id, rica);
    s.drain_events();
    s.drain_agent_events();
    let state = Arc::new(Mutex::new(s));

    let runner_state = state.clone();
    let response = serde_json::json!({
        "actions": [{"type": "sell", "item": "breastplate", "merchant": "Rica"}]
    })
    .to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::SellItems {
            merchant_player_id,
            ..
        }) if merchant_player_id == 99.into()
    ));
    assert!(!runner.is_finished());

    {
        let mut s = state.lock().await;
        s.push_event(ServerMessage::InventoryUpdated {
            inventory: PlayerInventory::default(),
        });
        s.push_event(ServerMessage::GoldUpdate { gold: 10500 });
    }
    runner.await.unwrap();
    let notes = state.lock().await.drain_agent_events();
    assert_eq!(notes, ["[Sold] breastplate → Rica (+1g, gold: 1g 5s)"]);
}

fn boots_with_one_locked(
    unlocked: &[u64],
) -> (
    Arc<Mutex<SharedState>>,
    tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
) {
    use crate::state::tests::{bag_item, synchronize_view, teleport_state};

    let (mut s, rx) = teleport_state("old_boot");
    synchronize_view(&mut s);
    s.self_gold = Some(500);
    s.self_bag.clear();
    let mut locked = bag_item(100, "old_boot", 1);
    locked.locked = true;
    s.self_bag.push(locked);
    for &id in unlocked {
        s.self_bag.push(bag_item(id, "old_boot", 1));
    }
    let mut rica = s.self_player.clone().unwrap();
    rica.id = 99.into();
    rica.name = "Rica".into();
    rica.is_official_npc = true;
    rica.position.x += 1.0;
    s.nearby_players.insert(rica.id, rica);
    s.drain_events();
    s.drain_agent_events();
    (Arc::new(Mutex::new(s)), rx)
}

fn sent_items(
    rx: &mut tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
) -> Vec<onlinerpg_shared::ClientMessage> {
    use onlinerpg_shared::ClientMessage;

    let mut sent = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        if matches!(
            msg,
            ClientMessage::SellItems { .. } | ClientMessage::DropItems { .. }
        ) {
            sent.push(msg);
        }
    }
    sent
}

#[tokio::test(start_paused = true)]
async fn sell_all_counts_a_locked_loan_only_once() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (state, mut rx) = boots_with_one_locked(&[101, 102]);
    let mut loan = bag_item(99, "old_boot", 1);
    loan.lent = true;
    loan.locked = true;
    state.lock().await.self_bag.insert(0, loan);
    let runner_state = state.clone();
    let response = serde_json::json!({
        "actions": [{"type": "sell", "item": "old_boot", "merchant": "Rica", "qty": "all"}]
    })
    .to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    let Some(ClientMessage::SellItems { items, .. }) = rx.recv().await else {
        panic!("expected SellItems");
    };
    let ids: Vec<u64> = items.iter().map(|l| l.instance_id).collect();
    assert_eq!(ids, [101, 102]);

    {
        let mut s = state.lock().await;
        let kept = s.self_bag[..2].to_vec();
        s.push_event(bag_update(kept));
        s.push_event(ServerMessage::GoldUpdate { gold: 10500 });
    }
    runner.await.unwrap();
    let notes = state.lock().await.drain_agent_events();
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("[Sold] old_boot x2 → Rica"),
        "{notes:?}"
    );
    assert!(notes[0].ends_with("; kept 1 locked, 1 lent"), "{notes:?}");
}

#[tokio::test(start_paused = true)]
async fn sell_with_only_locked_copies_fails_without_sending() {
    let (state, mut rx) = boots_with_one_locked(&[]);
    let response = serde_json::json!({
        "actions": [{"type": "sell", "item": "old_boot", "merchant": "Rica", "qty": "all"}]
    })
    .to_string();
    handle_response(&state, &response, &None, &None, false).await;

    assert!(sent_items(&mut rx).is_empty());
    let notes = state.lock().await.drain_agent_events();
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("[SellFailed] old_boot: all 1 locked, none sold")),
        "{notes:?}"
    );
}

fn bag_update(
    bag: Vec<onlinerpg_shared::inventory::ItemInstance>,
) -> onlinerpg_shared::ServerMessage {
    use onlinerpg_shared::inventory::PlayerInventory;

    onlinerpg_shared::ServerMessage::InventoryUpdated {
        inventory: PlayerInventory {
            bag,
            ..Default::default()
        },
    }
}

#[tokio::test(start_paused = true)]
async fn drop_all_skips_locked_and_lent_copies_and_reports_them() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::ClientMessage;

    let (state, mut rx) = boots_with_one_locked(&[101, 102]);
    let mut loan = bag_item(99, "old_boot", 1);
    loan.lent = true;
    state.lock().await.self_bag.insert(0, loan);
    let runner_state = state.clone();
    let response = serde_json::json!({
        "actions": [{"type": "drop", "target": "old_boot", "qty": "all"}]
    })
    .to_string();
    let runner = tokio::spawn(async move {
        handle_response(&runner_state, &response, &None, &None, false).await
    });
    let Some(ClientMessage::DropItems { items }) = rx.recv().await else {
        panic!("expected DropItems");
    };
    let ids: Vec<u64> = items.iter().map(|l| l.instance_id).collect();
    assert_eq!(ids, [101, 102]);

    let kept = state.lock().await.self_bag[..2].to_vec();
    state.lock().await.push_event(bag_update(kept));
    runner.await.unwrap();
    let notes = state.lock().await.drain_agent_events();
    assert!(
        notes.contains(&"[Dropped] old_boot x2; kept 1 locked, 1 lent".to_string()),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn lent_uniform_cannot_be_sold_listed_or_dropped() {
    use crate::state::tests::bag_item;

    let (state, mut rx) = boots_with_one_locked(&[]);
    let mut loan = bag_item(99, "maid_top", 1);
    loan.lent = true;
    state.lock().await.self_bag = vec![loan];
    for (action, expected) in [
        (
            r#"{"type":"sell","item":"maid_top","target":"Rica"}"#,
            "[SellFailed] maid_top: 1 lent, none sold",
        ),
        (
            r#"{"type":"drop","target":"maid_top","qty":"all"}"#,
            "[DropFailed] maid_top: 1 lent, none dropped",
        ),
        (
            r#"{"type":"sell_to_stall","stall_id":42,"order_id":82,"instance_id":99,"quantity":1}"#,
            "[StallFailed]",
        ),
        (
            r#"{"type":"list_stall_item","instance_id":99,"quantity":1,"unit_price":1}"#,
            "[StallFailed]",
        ),
    ] {
        let response = format!(r#"{{"actions":[{action}]}}"#);
        handle_response(&state, &response, &None, &None, false).await;
        let notes = state.lock().await.drain_agent_events();
        assert!(notes.iter().any(|n| n.starts_with(expected)), "{notes:?}");
        assert!(rx.try_recv().is_err(), "{action}");
    }
}

#[test]
fn numeric_quantity_cannot_spend_lent_or_locked_units() {
    use crate::state::tests::bag_item;
    let (mut s, _rx) = test_state();
    let mut lent = bag_item(1, "maid_top", 1);
    lent.lent = true;
    let mut locked = bag_item(2, "maid_top", 1);
    locked.locked = true;
    s.self_bag = vec![lent, locked, bag_item(3, "maid_top", 1)];
    for action in [BagAction::Sell, BagAction::Drop] {
        let (_, lines, _) =
            resolve_bag_lines(&s, "maid_top", None, &HashMap::new(), action).unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].instance_id, 3);
        let result = resolve_bag_lines(
            &s,
            "maid_top",
            Some(&Qty::Count(2)),
            &HashMap::new(),
            action,
        );
        assert_eq!(
            result.err().as_deref(),
            Some("maid_top: only 1 left, not 2 (1 locked, 1 lent)")
        );
    }
}

#[tokio::test(start_paused = true)]
async fn rejected_drop_ignores_unrelated_inventory_updates() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (state, mut rx) = boots_with_one_locked(&[101, 102]);
    let runner_state = state.clone();
    let runner = tokio::spawn(async move {
        let response = r#"{"actions":[{"type":"drop","target":"old_boot","qty":"all"}]}"#;
        handle_response(&runner_state, response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::DropItems { .. })
    ));
    {
        let mut s = state.lock().await;
        let mut bag = s.self_bag.clone();
        bag.push(bag_item(103, "apple", 1));
        s.push_event(bag_update(bag));
        s.push_event(ServerMessage::SystemMessage {
            message: "Clear your stall before you drop.".into(),
            localization: None,
        });
    }
    runner.await.unwrap();
    let notes = state.lock().await.drain_agent_events();
    assert!(
        !notes.iter().any(|n| n.starts_with("[Dropped]")),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn drop_waits_for_the_requested_stack_to_shrink() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::ClientMessage;

    let (state, mut rx) = boots_with_one_locked(&[]);
    let mut locked = bag_item(100, "apple", 1);
    locked.locked = true;
    let mut bag = vec![locked, bag_item(101, "apple", 5), bag_item(102, "apple", 3)];
    state.lock().await.self_bag = bag.clone();
    let runner_state = state.clone();
    let runner = tokio::spawn(async move {
        let response = r#"{"actions":[{"type":"drop","target":"apple","qty":2}]}"#;
        handle_response(&runner_state, response, &None, &None, false).await
    });
    assert!(matches!(
        rx.recv().await,
        Some(ClientMessage::DropItems { .. })
    ));
    bag[2].quantity = 1;
    state.lock().await.push_event(bag_update(bag.clone()));
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());
    bag[1].quantity = 3;
    state.lock().await.push_event(bag_update(bag));
    runner.await.unwrap();
    let notes = state.lock().await.drain_agent_events();
    assert!(
        notes.contains(&"[Dropped] apple x2; kept 1 locked".to_string()),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn qty_above_the_unlocked_count_names_the_locked_ones() {
    let (state, mut rx) = boots_with_one_locked(&[101, 102]);
    let response = serde_json::json!({
        "actions": [{"type": "drop", "target": "old_boot", "qty": 3}]
    })
    .to_string();
    handle_response(&state, &response, &None, &None, false).await;

    assert!(sent_items(&mut rx).is_empty());
    let notes = state.lock().await.drain_agent_events();
    assert!(
        notes.contains(&"[DropFailed] old_boot: only 2 left, not 3 (1 more locked).".to_string()),
        "{notes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn pickup_waits_for_server_result_and_reports_actual_outcome() {
    use crate::driver::format_event;
    use crate::state::tests::{bag_item, synchronize_view, teleport_state};
    use onlinerpg_shared::inventory::{PlayerInventory, COIN_PILE_ITEM_ID};
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    async fn start_pickup(
        state: &Arc<Mutex<SharedState>>,
        rx: &mut tokio::sync::mpsc::Receiver<ClientMessage>,
        id: u64,
    ) -> tokio::task::JoinHandle<Option<(String, Option<bool>)>> {
        let runner_state = state.clone();
        let response = serde_json::json!({"actions":[{"type":"pickup","target":id}]}).to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PickupStarted)
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PickupItem { instance_id }) if instance_id == id
        ));
        runner
    }

    fn drain_formatted(s: &mut SharedState) -> Vec<String> {
        s.drain_events()
            .iter()
            .filter_map(|e| format_event(s, e))
            .collect()
    }

    let (mut s, mut rx) = teleport_state("apple");
    synchronize_view(&mut s);
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(501, "scroll_of_enchant_armor", 0.5, 0.0, 0),
    });
    let mut ore = ground_item(502, "iron_ore", 0.5, 0.0, 0);
    ore.quantity = 5;
    s.push_event(ServerMessage::GroundItemSpawned { item: ore });
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(503, "iron_sword", 0.5, 0.0, 0),
    });
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(504, COIN_PILE_ITEM_ID, 0.5, 0.0, 0),
    });
    s.drain_events();
    s.drain_agent_events();
    let state = Arc::new(Mutex::new(s));

    // 1. Full normal pickup ignores unrelated item removals and waits for GroundItemRemoved.
    let runner = start_pickup(&state, &mut rx, 501).await;
    assert!(!runner.is_finished());

    {
        let mut s = state.lock().await;
        s.push_event(ServerMessage::GroundItemRemoved {
            instance_id: 999,
            picked_up_by: Some(1.into()),
            pet_name: None,
        });
        s.push_event(ServerMessage::InventoryUpdated {
            inventory: PlayerInventory {
                bag: vec![bag_item(501, "scroll_of_enchant_armor", 1)],
                ..Default::default()
            },
        });
    }
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());

    state
        .lock()
        .await
        .push_event(ServerMessage::GroundItemRemoved {
            instance_id: 501,
            picked_up_by: Some(1.into()),
            pet_name: None,
        });
    assert!(runner.await.unwrap().is_none());
    {
        let mut s = state.lock().await;
        assert!(s.ground_item(501).is_none());
        assert_eq!(
            s.drain_agent_events(),
            vec!["[Pickup] You picked up scroll_of_enchant_armor."]
        );
    }

    // 2. Re-requesting the same id reports it is already in the bag.
    let response = serde_json::json!({"actions":[{"type":"pickup","target":501}]}).to_string();
    handle_response(&state, &response, &None, &None, false).await;
    {
        let mut s = state.lock().await;
        assert_eq!(
            s.drain_agent_events(),
            vec!["[PickupFailed] Item [id 501] (scroll_of_enchant_armor) is already in your bag."]
        );
    }

    // 3. Partial pickup waits through InventoryUpdated + SystemMessage until GroundItemQuantityChanged.
    let runner = start_pickup(&state, &mut rx, 502).await;
    {
        let mut s = state.lock().await;
        s.push_event(ServerMessage::InventoryUpdated {
            inventory: PlayerInventory {
                bag: vec![
                    bag_item(501, "scroll_of_enchant_armor", 1),
                    bag_item(502, "iron_ore", 2),
                ],
                ..Default::default()
            },
        });
        s.push_event(ServerMessage::SystemMessage {
            message: "Too heavy to carry it all — took 2, left 3.".into(),
            localization: None,
        });
    }
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());

    state
        .lock()
        .await
        .push_event(ServerMessage::GroundItemQuantityChanged {
            instance_id: 502,
            quantity: 3,
            picked_up_by: Some(1.into()),
            pet_name: None,
        });
    assert!(runner.await.unwrap().is_none());
    {
        let mut s = state.lock().await;
        assert_eq!(s.ground_item(502).map(|i| i.quantity), Some(3));
        assert_eq!(
            drain_formatted(&mut s),
            vec!["[System] Too heavy to carry it all — took 2, left 3."]
        );
        assert_eq!(
            s.drain_agent_events(),
            vec!["[Pickup] You picked up iron_ore x2 (3 left on the ground)."]
        );
    }

    // 4. Server refusal wakes immediately without a false [Pickup] event.
    let runner = start_pickup(&state, &mut rx, 503).await;
    let started = tokio::time::Instant::now();
    state.lock().await.push_event(ServerMessage::SystemMessage {
        message: "Too heavy to carry".into(),
        localization: None,
    });
    assert!(runner.await.unwrap().is_none());
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    {
        let mut s = state.lock().await;
        assert_eq!(drain_formatted(&mut s), vec!["[System] Too heavy to carry"]);
        assert!(s.drain_agent_events().is_empty());
    }

    // 5. Coin pile waits through GoldUpdate + SystemMessage until GroundItemRemoved.
    let runner = start_pickup(&state, &mut rx, 504).await;
    {
        let mut s = state.lock().await;
        s.push_event(ServerMessage::GoldUpdate { gold: 12 });
        s.push_event(ServerMessage::SystemMessage {
            message: "You picked up 12 copper.".into(),
            localization: None,
        });
    }
    tokio::time::advance(std::time::Duration::from_millis(50)).await;
    tokio::task::yield_now().await;
    assert!(!runner.is_finished());

    state
        .lock()
        .await
        .push_event(ServerMessage::GroundItemRemoved {
            instance_id: 504,
            picked_up_by: Some(1.into()),
            pet_name: None,
        });
    assert!(runner.await.unwrap().is_none());
    {
        let mut s = state.lock().await;
        assert!(s.ground_item(504).is_none());
        assert_eq!(
            drain_formatted(&mut s),
            vec!["[System] You picked up 12 copper."]
        );
        assert!(s.drain_agent_events().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn teleport_scrolls_wait_for_ack_and_discard_the_previous_move() {
    use crate::state::tests::{p, synchronize_view, teleport_state};
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    for scroll in [
        "scroll_of_return",
        "scroll_of_estate_return",
        "scroll_of_teleportation",
    ] {
        let (mut s, mut rx) = teleport_state(scroll);
        synchronize_view(&mut s);
        let state = Arc::new(Mutex::new(s));
        let runner_state = state.clone();
        let response = serde_json::json!({"actions":[
            {"type":"use","item":scroll},
            {"type":"move","x":10.5,"z":0.5},
            {"type":"say","message":"ready"}
        ]})
        .to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerMoveStop { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { instance_id: 100 })
        ));
        assert!(!runner.is_finished());
        assert!(rx.try_recv().is_err());

        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerTeleported {
                player_id: 1.into(),
                position: p(500.5, 0.0, 500.5),
                rotation: 0.0,
                floor_level: 0,
            });
        assert!(runner.await.unwrap().is_none());
        assert!(
            matches!(rx.try_recv(), Ok(ClientMessage::ChatMessage { message }) if message == "ready")
        );
        assert!(
            rx.try_recv().is_err(),
            "old move must be discarded for {scroll}"
        );
        assert!(!state.lock().await.teleport_pending());
    }
}

#[tokio::test(start_paused = true)]
async fn teleport_cancellation_and_timeout_release_the_action_wait() {
    use crate::state::tests::{p, teleport_state};
    use onlinerpg_shared::messages::TeleportPhase;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    for cancelled in [true, false] {
        let (s, mut rx) = teleport_state("scroll_of_return");
        let state = Arc::new(Mutex::new(s));
        let runner_state = state.clone();
        let response = serde_json::json!({"actions":[
            {"type":"use","item":"scroll_of_return"},
            {"type":"move","x":10.5,"z":0.5},
            {"type":"say","message":"ready"}
        ]})
        .to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerMoveStop { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { .. })
        ));
        if cancelled {
            state
                .lock()
                .await
                .push_event(ServerMessage::PlayerTeleportEffect {
                    player_id: 1.into(),
                    position: p(0.5, 0.0, 0.5),
                    floor_level: 0,
                    phase: TeleportPhase::Cancelled,
                });
        } else {
            tokio::time::advance(crate::state::TELEPORT_ACK_TIMEOUT).await;
        }
        runner.await.unwrap();
        assert!(
            matches!(rx.try_recv(), Ok(ClientMessage::ChatMessage { message }) if message == "ready")
        );
        assert!(rx.try_recv().is_err());
        let mut s = state.lock().await;
        assert!(!s.teleport_pending());
        assert!(s
            .drain_agent_events()
            .iter()
            .any(|event| event.contains("[TeleportFailed]")));
    }
}

#[tokio::test]
async fn a_deal_with_a_titled_name_reaches_the_correct_player() {
    let (mut s, mut rx) = test_state();
    s.self_player = Some(test_player(0.0, 0.0));
    s.self_player_id = Some(1.into());
    let mut event = test_player(3.0, 0.0);
    event.id = 2.into();
    event.name = "Event".to_string();
    event.title = Some("ogre_slayer_solo".to_string());
    s.nearby_players.insert(event.id, event);
    let state = Arc::new(Mutex::new(s));

    handle_response(
        &state,
        r#"{"actions":[{"type":"offer_deal","target":"Event \"Who Slew the Ogre Warlord Alone\"","item":"healing_potion","kind":"buy","modifier_pct":-5}],"favor":{"Event \"Who Slew the Ogre Warlord Alone\"":1}}"#,
        &None,
        &None,
        false,
    )
    .await;

    assert!(matches!(
        rx.try_recv(),
        Ok(onlinerpg_shared::ClientMessage::OfferDeal {
            target_player_id,
            item_def_id,
            modifier_pct: -5,
            ..
        }) if target_player_id == 2.into() && item_def_id == "healing_potion"
    ));
    let s = state.lock().await;
    assert_eq!(s.favor.get("Event"), Some(&1));
    assert_eq!(s.favor.len(), 1);
}

fn state_with(items: Vec<GroundItem>) -> SharedState {
    let (mut s, _rx) = test_state();
    s.self_player = Some(test_player(0.0, 0.0));
    for item in items {
        s.remember_ground_item(item);
    }
    s
}

/// Keep the returned `RunDir` alive — dropping it deletes the file.
fn temp_memory_file() -> (crate::driver::RunDir, String) {
    let dir = crate::driver::RunDir::create().unwrap();
    let path = dir.path().join("memory.txt").to_str().unwrap().to_string();
    (dir, path)
}

#[test]
fn append_memory_skips_lines_already_in_the_file() {
    let (_dir, path) = temp_memory_file();
    append_memory(&path, "jake1 speaks Korean.\nRica is a trader.");
    append_memory(&path, "jake1 speaks Korean.\njake1 sold me a torch.");
    let content = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        content.lines().collect::<Vec<_>>(),
        vec![
            "jake1 speaks Korean.",
            "Rica is a trader.",
            "jake1 sold me a torch."
        ]
    );
}

#[test]
fn append_memory_dedups_within_one_update_and_skips_all_duplicate_updates() {
    let (_dir, path) = temp_memory_file();
    append_memory(&path, "a\na\nb");
    let after_first = std::fs::read_to_string(&path).unwrap();
    append_memory(&path, "  a  \nb");
    let after_second = std::fs::read_to_string(&path).unwrap();
    assert_eq!(after_first, after_second);
    assert_eq!(after_second.lines().collect::<Vec<_>>(), vec!["a", "b"]);
}

#[test]
fn append_memory_caps_the_file_at_the_newest_lines() {
    let (_dir, path) = temp_memory_file();
    let bulk: Vec<String> = (0..MEMORY_LINES).map(|i| format!("note {i}")).collect();
    append_memory(&path, &bulk.join("\n"));
    append_memory(&path, "the newest note");
    let content = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = content.lines().collect();
    assert_eq!(lines.len(), MEMORY_LINES);
    assert_eq!(lines.first(), Some(&"note 1"));
    assert_eq!(lines.last(), Some(&"the newest note"));
}

#[test]
fn resolve_qty_lines_defaults_to_one_unit_from_the_first_copy() {
    let lines = resolve_qty_lines(&[(1, 3), (2, 2)], None).unwrap();
    assert_eq!(
        lines,
        vec![BagLineItem {
            instance_id: 1,
            qty: 1
        }]
    );
}

#[test]
fn resolve_qty_lines_spans_several_copies_when_one_is_not_enough() {
    let lines = resolve_qty_lines(&[(1, 1), (2, 1), (3, 5)], Some(&Qty::Count(3))).unwrap();
    assert_eq!(
        lines,
        vec![
            BagLineItem {
                instance_id: 1,
                qty: 1
            },
            BagLineItem {
                instance_id: 2,
                qty: 1
            },
            BagLineItem {
                instance_id: 3,
                qty: 1
            },
        ]
    );
}

#[test]
fn resolve_qty_lines_all_takes_every_copy_in_full() {
    let lines = resolve_qty_lines(&[(1, 3), (2, 2)], Some(&Qty::Named("all".to_string()))).unwrap();
    assert_eq!(
        lines,
        vec![
            BagLineItem {
                instance_id: 1,
                qty: 3
            },
            BagLineItem {
                instance_id: 2,
                qty: 2
            },
        ]
    );
}

#[test]
fn resolve_qty_lines_rejects_more_than_is_available() {
    let err = resolve_qty_lines(&[(1, 3), (2, 2)], Some(&Qty::Count(10))).unwrap_err();
    assert_eq!(err, "only 5 left, not 10");
}

#[test]
fn resolve_qty_lines_rejects_a_bad_qty_value() {
    let err = resolve_qty_lines(&[(1, 3)], Some(&Qty::Count(0))).unwrap_err();
    assert!(err.contains("positive number"), "{err}");

    let err = resolve_qty_lines(&[(1, 3)], Some(&Qty::Named("half".to_string()))).unwrap_err();
    assert!(err.contains("positive number"), "{err}");
}

#[test]
fn resolves_by_instance_id_however_the_llm_spells_it() {
    let s = state_with(vec![ground_item(9215, "goblin_sword", 2.0, 0.0, 0)]);

    for r in [PickupRef::Id(9215), PickupRef::Name("9215".to_string())] {
        assert_eq!(
            resolve_ground_item(&s, &r),
            Some((9215, "goblin_sword".to_string())),
            "for {r}"
        );
    }
}

#[test]
fn resolves_a_name_the_same_way_the_use_action_does() {
    let s = state_with(vec![
        ground_item(1, "iron_sword", 6.0, 0.0, 0),
        ground_item(2, "small_sword", 3.0, 0.0, 0),
        ground_item(3, "wooden_shield", 1.0, 0.0, 0),
    ]);

    for asked in ["Sword", "sword"] {
        assert_eq!(
            resolve_ground_item(&s, &PickupRef::Name(asked.to_string())),
            Some((2, "small_sword".to_string())),
            "for {asked}"
        );
    }
    // An exact display name wins over the nearer loose match.
    assert_eq!(
        resolve_ground_item(&s, &PickupRef::Name("Iron Sword".to_string())),
        Some((1, "iron_sword".to_string()))
    );
}

#[test]
fn a_walk_that_stops_short_names_the_reason_not_the_floor() {
    let note = stopped_short_note(
        (-1451.5, 4750.0),
        Some(onlinerpg_shared::Position {
            x: -1450.0,
            y: 1.0,
            z: 4751.0,
        }),
        &LostReason::NoPath,
    );
    assert!(note.contains("no route leads there"), "{note}");
    assert!(note.contains("(-1450.0, 4751.0)"), "{note}");
    assert!(!note.contains("this floor"), "{note}");
}

#[test]
fn an_unreachable_attack_tells_the_agent_why() {
    let far = unreachable_note("m19_21", &LostReason::TooFar(22.8));
    assert!(far.contains("m19_21"));
    assert!(far.contains("23m"));
    assert!(far.to_lowercase().contains("closer"));

    let walled = unreachable_note("m7_3", &LostReason::NoPath);
    assert!(walled.contains("m7_3"));
    assert!(walled.to_lowercase().contains("no route"));
    assert!(!walled.to_lowercase().contains("closer"));

    let gone = unreachable_note("m5_2", &LostReason::TargetGone);
    assert!(gone.contains("m5_2"));
    assert!(gone.to_lowercase().contains("gone"));
}

#[test]
fn resolves_active_items_and_refuses_missing_or_other_floor_items() {
    let s = state_with(vec![
        ground_item(1, "iron_sword", EVENT_DELIVERY_RADIUS + 5.0, 0.0, 0),
        ground_item(2, "healing_potion", 3.0, 0.0, -1),
    ]);

    assert!(resolve_ground_item(&s, &PickupRef::Id(1)).is_some());
    assert!(resolve_ground_item(&s, &PickupRef::Name("sword".into())).is_some());
    for r in [
        PickupRef::Id(2),
        PickupRef::Id(42),
        PickupRef::Name("potion".to_string()),
    ] {
        assert!(resolve_ground_item(&s, &r).is_none(), "for {r}");
    }
}

#[test]
fn failure_is_read_off_the_event_tag() {
    for failure in [
        "[MoveFailed] No route to (1.0, 2.0).",
        "[ChestFailed] You see no chest.",
        "[PropFailed] Prop 3 is already smashed.",
        "[ActionFailed] 'dance' is not an action type.",
        "[NoResult] Your use did nothing.",
        "[Unreachable] Monster m2_1 is gone.",
    ] {
        assert!(reports_failure(failure), "{failure}");
    }
    for fine in [
        "[Arrived] You reached (1.0, 2.0).",
        "[Chat] Karl: hello",
        "[Following] You are now following Karl.",
        "no tag at all",
    ] {
        assert!(!reports_failure(fine), "{fine}");
    }
}

async fn assert_torch_use_gets_no_result(noise: impl std::ops::AsyncFnOnce(&mut SharedState)) {
    let (s, _rx) = test_state();
    let state = Arc::new(Mutex::new(s));
    let mark = state.lock().await.action_progress();
    noise(&mut *state.lock().await).await;

    let outcome = settle_action(
        &state,
        &AgentAction::Use {
            item: "torch".to_string(),
            bookmark: None,
            member: None,
        },
        mark,
    )
    .await;

    assert_eq!(outcome, ActionOutcome::Failed);
    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e.starts_with("[NoResult]")),
        "{events:?}"
    );
}

#[tokio::test]
async fn an_action_that_left_no_trace_gets_a_no_result() {
    assert_torch_use_gets_no_result(async |_| {}).await;
}

#[tokio::test]
async fn self_reporting_actions_are_left_alone() {
    let (s, _rx) = test_state();
    let state = Arc::new(Mutex::new(s));
    let mark = state.lock().await.action_progress();

    for action in [
        AgentAction::Say {
            message: "hello".to_string(),
        },
        AgentAction::Wait,
    ] {
        assert_eq!(
            settle_action(&state, &action, mark).await,
            ActionOutcome::Ran
        );
    }
    assert!(state.lock().await.drain_agent_events().is_empty());
}

#[tokio::test]
async fn a_dispatched_command_counts_as_a_result() {
    let (s, _rx) = test_state();
    let state = Arc::new(Mutex::new(s));
    let mark = state.lock().await.action_progress();
    state
        .lock()
        .await
        .send_command(onlinerpg_shared::ClientMessage::PartyLeave)
        .await
        .unwrap();

    let outcome = settle_action(&state, &AgentAction::PartyLeave, mark).await;

    assert_eq!(outcome, ActionOutcome::Ran);
    assert!(state.lock().await.drain_agent_events().is_empty());
}

#[tokio::test]
async fn an_ambient_event_is_not_an_actions_result() {
    assert_torch_use_gets_no_result(async |s| {
        s.push_ambient_event("[TimeChange] It is now 21:00 (night).".to_string());
    })
    .await;
}

#[tokio::test]
async fn background_traffic_is_not_an_actions_result() {
    assert_torch_use_gets_no_result(async |s| {
        s.send_background_command(onlinerpg_shared::ClientMessage::Heartbeat)
            .await
            .unwrap();
    })
    .await;
}

#[tokio::test]
async fn friends_online_answers_an_empty_roster_without_asking() {
    let (s, mut rx) = test_state();
    let state = Arc::new(Mutex::new(s));
    handle_response(
        &state,
        r#"{"actions": [{"type": "friends_online"}]}"#,
        &None,
        &None,
        true,
    )
    .await;

    assert!(rx.try_recv().is_err(), "nothing goes to the server");
    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e.starts_with("[FriendsOnline]")),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn friends_online_asks_the_server_when_the_roster_has_someone() {
    let (mut s, mut rx) = test_state();
    s.friends = vec![onlinerpg_shared::messages::FriendEntry {
        character_id: 7,
        name: "jake1".to_string(),
        level: 3,
        class: onlinerpg_shared::character::CharacterClass::Knight,
        family: None,
    }];
    let state = Arc::new(Mutex::new(s));
    handle_response(
        &state,
        r#"{"actions": [{"type": "friends_online"}]}"#,
        &None,
        &None,
        true,
    )
    .await;

    assert!(matches!(
        rx.try_recv(),
        Ok(onlinerpg_shared::ClientMessage::RequestFriendsOnline)
    ));
}

#[tokio::test]
async fn inn_chat_order_requires_fresh_speech_at_this_seating() {
    use onlinerpg_shared::ServerMessage;
    let (mut s, mut rx) = test_state();
    let mut me = test_player(-1445., 4750.);
    me.name = "Miriel".into();
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut guest = test_player(-1446., 4750.);
    guest.id = 8.into();
    guest.name = "Jake".into();
    guest.object_type = Some(crate::state::SIT_OBJECT_TYPE.into());
    guest.object_id = Some(43);
    let guest_id = guest.id;
    let position = guest.position;
    s.nearby_players.insert(guest_id, guest);
    let order = || ServerMessage::ChatMessage {
        player_id: guest_id,
        message: "정식".into(),
    };
    s.push_event(order());
    s.finish_conversation();
    for seated in [false, true] {
        s.push_event(ServerMessage::PlayerInteractionChanged {
            player_id: guest_id,
            position,
            rotation: 0.,
            floor_level: 0,
            object_type: seated.then(|| crate::state::SIT_OBJECT_TYPE.to_owned()),
            object_id: seated.then_some(43),
        });
    }
    let state = Arc::new(Mutex::new(s));
    handle_response(
        &state,
        r#"{"actions":[{"type":"say","message":"정식 가져다드릴게요."},{"type":"serve","player":"Jake","dish":"현자의 정식"}]}"#,
        &None,
        &None,
        true,
    ).await;
    assert!(rx.try_recv().is_err());
    {
        let mut s = state.lock().await;
        assert!(s.pending_serve.is_empty());
        s.push_event(order());
        s.finish_conversation();
    }
    handle_response(
        &state,
        r#"{"actions":[{"type":"serve","player":"Jake","dish":"현자의 정식"}]}"#,
        &None,
        &None,
        true,
    )
    .await;
    let mut s = state.lock().await;
    assert!(!s.take_special_request("Jake"));
    let events = s.drain_agent_events();
    assert!(
        !events
            .iter()
            .any(|e| e.starts_with("[NoResult]") || e.starts_with("[Serve]")),
        "inn special serve must succeed silently without NoResult: {events:?}"
    );
    let req = &s.pending_serve[0];
    assert_eq!(req.guest_id, guest_id);
    assert_eq!(req.chair_object_id, 43);
    assert_eq!(req.dishes, ["sages_banquet"]);
    assert!(req.order_id.is_none());
}

#[tokio::test]
async fn a_seated_maid_serves_herself_without_a_trip() {
    let (mut s, mut rx) = test_state();
    let mut me = crate::state::tests::test_player(-1450.0, 4754.0);
    me.name = "Miriel".to_string();
    me.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
    me.object_id = Some(41);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));
    handle_response(
        &state,
        r#"{"actions": [{"type": "serve", "player": "Miriel", "dish": "chicken_rice"}]}"#,
        &None,
        &None,
        true,
    )
    .await;

    assert!(rx.try_recv().is_err(), "the driver loop sends the plate");
    let s = state.lock().await;
    let req = &s.pending_serve[0];
    assert_eq!(req.guest_id, s.self_player_id.unwrap());
    assert_eq!(req.chair_object_id, 41);
    assert_eq!(req.dishes, vec!["chicken_rice".to_string()]);
}

#[tokio::test(start_paused = true)]
async fn sit_keeps_the_seat_we_have_and_stand_leaves_it() {
    let (mut s, mut rx) = test_state();
    let mut me = crate::state::tests::test_player(-1450.0, 4754.0);
    me.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
    me.object_id = Some(41);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));
    let act = |json: &'static str| handle_response(&state, json, &None, &None, false);

    act(r#"{"actions": [{"type": "sit"}]}"#).await;
    assert!(rx.try_recv().is_err());
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("already sitting on chair 41")),
        "{events:?}"
    );

    act(r#"{"actions": [{"type": "stand"}]}"#).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(onlinerpg_shared::ClientMessage::StopInteraction)
    ));
    let events = state.lock().await.drain_agent_events();
    assert!(events.iter().any(|e| e.starts_with("[Stood]")));

    act(r#"{"actions": [{"type": "stand"}]}"#).await;
    assert!(rx.try_recv().is_err());
    let events = state.lock().await.drain_agent_events();
    assert!(events.iter().any(|e| e.starts_with("[StandFailed]")));
}

mod mail_command_tests {
    use super::*;
    use onlinerpg_shared::mail::MailboxRef;
    use onlinerpg_shared::ClientMessage;

    #[test]
    fn a_letter_is_checked_before_the_walk() {
        let send = |body: String| {
            mail_command(
                &AgentAction::SendLetter {
                    recipient: " jake5 ".into(),
                    body,
                    sprint: None,
                },
                MailboxRef::Estate { furniture_id: 3 },
            )
        };
        assert!(matches!(
            send(" Meet at dusk ".into()),
            Ok(ClientMessage::SendMail { ref recipient, ref body, mailbox: MailboxRef::Estate { furniture_id: 3 } })
                if recipient == "jake5" && body == "Meet at dusk"
        ));
        assert!(send("a".repeat(1001)).unwrap_err().contains("too long"));
        assert!(send("  ".into()).unwrap_err().contains("empty"));
        assert!(AgentAction::Wait.mail().is_none());
    }
}

mod notice_board_command_tests {
    use super::*;
    use onlinerpg_shared::ClientMessage;

    #[test]
    fn writes_are_checked_before_walking_and_trimmed_when_sent() {
        let write = |title: &str, body: &str| {
            notice_board_command(
                &AgentAction::WritePost {
                    board_id: Some(7),
                    family_board_id: None,
                    title: title.into(),
                    body: body.into(),
                    sprint: None,
                },
                NoticeBoardRef::Village { object_id: 7 },
            )
        };
        assert!(write("  ", "body").unwrap_err().contains("empty"));
        assert!(write("t", &"x".repeat(2001))
            .unwrap_err()
            .contains("too long"));
        assert!(matches!(
            write(" Party ", "inn"),
            Ok(ClientMessage::WriteNoticePost { board: NoticeBoardRef::Village { object_id: 7 }, ref title, .. }) if title == "Party"
        ));
        assert!(AgentAction::Wait.notice_board().is_none());
    }
}

mod family_chest_command_tests {
    use super::*;
    use crate::state::tests::{bag_item, test_player, test_state};
    use onlinerpg_shared::estate_storage::EstateChestState;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    fn opened(can_deposit: bool, can_withdraw: bool) -> SharedState {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        s.self_bag = vec![bag_item(5, "iron_ore", 4), bag_item(6, "iron_ore", 3)];
        s.push_event(ServerMessage::EstateChestState {
            state: Some(EstateChestState {
                chest_id: 31,
                item_def_id: "family_chest".into(),
                revision: 7,
                max_weight: 2000.0,
                can_deposit,
                can_withdraw,
                family: true,
                items: vec![
                    bag_item(991, "healing_potion", 12),
                    bag_item(992, "healing_potion", 2),
                ],
                item_ids: vec![],
            }),
            error: None,
        });
        s
    }

    fn lines(lines: &[BagLineItem]) -> Vec<(u64, u32)> {
        lines.iter().map(|l| (l.instance_id, l.qty)).collect()
    }

    #[test]
    fn a_deposit_spans_bag_copies_and_carries_the_open_revision() {
        let s = opened(true, false);
        let deposit = AgentAction::FamilyChestDeposit {
            chest_id: None,
            item: "iron_ore".into(),
            qty: Some(Qty::Count(6)),
            sprint: None,
        };
        let cmd = estate_chest_command(&s, &deposit, 31, &HashMap::new()).unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 31,
            deposits,
            withdrawals,
            expected_revision: 7,
        } = cmd
        else {
            panic!("{cmd:?}");
        };
        assert_eq!(lines(&deposits), vec![(5, 4), (6, 2)]);
        assert!(withdrawals.is_empty());

        let withdraw = AgentAction::FamilyChestWithdraw {
            chest_id: None,
            item: PickupRef::Id(991),
            qty: None,
            sprint: None,
        };
        assert!(estate_chest_command(&s, &withdraw, 31, &HashMap::new())
            .unwrap_err()
            .contains("may not take"));
        assert!(estate_chest_command(&s, &deposit, 32, &HashMap::new())
            .unwrap_err()
            .starts_with("Open family chest 32 first"));
    }

    #[test]
    fn a_withdrawal_takes_chest_items_by_id_or_name() {
        let s = opened(false, true);
        let withdraw = |item: PickupRef, qty: Option<Qty>| {
            estate_chest_command(
                &s,
                &AgentAction::FamilyChestWithdraw {
                    chest_id: Some(31),
                    item,
                    qty,
                    sprint: None,
                },
                31,
                &HashMap::new(),
            )
        };
        let withdrawn = |r: Result<ClientMessage, String>| match r.unwrap() {
            ClientMessage::TransferEstateItems {
                deposits,
                withdrawals,
                ..
            } if deposits.is_empty() => lines(&withdrawals),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            withdrawn(withdraw(PickupRef::Id(992), None)),
            vec![(992, 1)]
        );
        assert_eq!(
            withdrawn(withdraw(
                PickupRef::Name("healing potion".into()),
                Some(Qty::Named("all".into()))
            )),
            vec![(991, 12), (992, 2)]
        );
        assert!(withdraw(PickupRef::Name("apple".into()), None)
            .unwrap_err()
            .contains("holds no 'apple'"));
        assert!(withdraw(PickupRef::Id(992), Some(Qty::Count(3)))
            .unwrap_err()
            .contains("only 2 left"));
        assert!(estate_chest_command(
            &s,
            &AgentAction::FamilyChestDeposit {
                chest_id: None,
                item: "iron_ore".into(),
                qty: None,
                sprint: None,
            },
            31,
            &HashMap::new()
        )
        .unwrap_err()
        .contains("may not store"));
    }

    #[test]
    fn opening_needs_no_open_panel() {
        let (s, _rx) = test_state();
        assert!(matches!(
            estate_chest_command(
                &s,
                &AgentAction::OpenFamilyChest {
                    chest_id: Some(31),
                    sprint: None
                },
                31,
                &HashMap::new()
            ),
            Ok(ClientMessage::OpenEstateChest { chest_id: 31 })
        ));
        assert!(matches!(
            estate_chest_command(
                &s,
                &AgentAction::OpenStorageChest {
                    chest_id: Some(12),
                    sprint: None
                },
                12,
                &HashMap::new()
            ),
            Ok(ClientMessage::OpenEstateChest { chest_id: 12 })
        ));
    }

    #[test]
    fn storage_chest_commands_deposit_and_withdraw_personal_storage() {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        s.self_bag = vec![bag_item(5, "iron_ore", 4)];
        s.push_event(ServerMessage::EstateChestState {
            state: Some(EstateChestState {
                chest_id: 12,
                item_def_id: "storage_chest".into(),
                revision: 3,
                max_weight: 500.0,
                can_deposit: true,
                can_withdraw: true,
                family: false,
                items: vec![bag_item(777, "bread", 5)],
                item_ids: vec![],
            }),
            error: None,
        });
        let deposit = estate_chest_command(
            &s,
            &AgentAction::StorageChestDeposit {
                chest_id: None,
                item: "iron_ore".into(),
                qty: Some(Qty::Count(2)),
                sprint: None,
            },
            12,
            &HashMap::new(),
        )
        .unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 12,
            deposits,
            withdrawals,
            expected_revision: 3,
        } = deposit
        else {
            panic!("{deposit:?}");
        };
        assert_eq!(lines(&deposits), vec![(5, 2)]);
        assert!(withdrawals.is_empty());

        let withdraw = estate_chest_command(
            &s,
            &AgentAction::StorageChestWithdraw {
                chest_id: None,
                item: PickupRef::Name("bread".into()),
                qty: Some(Qty::Count(3)),
                sprint: None,
            },
            12,
            &HashMap::new(),
        )
        .unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 12,
            deposits,
            withdrawals,
            expected_revision: 3,
        } = withdraw
        else {
            panic!("{withdraw:?}");
        };
        assert!(deposits.is_empty());
        assert_eq!(lines(&withdrawals), vec![(777, 3)]);
    }
}

#[tokio::test]
async fn respawn_nearby_uses_offered_estate_id_and_reports_when_none() {
    use onlinerpg_shared::respawn::{NearbyShelter, RespawnPlace};
    use onlinerpg_shared::ClientMessage;

    let (mut s, mut rx) = test_state();
    let mut me = test_player(-1066.0, 3959.0);
    me.health = 0;
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.respawn_options = Some(crate::state::RespawnOptions {
        nearby: Some(NearbyShelter {
            estate_id: 2,
            name: "jake5".into(),
            distance_m: 8.0,
        }),
        nearby_maid: true,
        ..Default::default()
    });
    let state = Arc::new(Mutex::new(s));
    let response = serde_json::json!({"actions":[{"type":"respawn","at":"nearby"}]}).to_string();
    handle_response(&state, &response, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::RequestRespawn {
            place: RespawnPlace::Nearby { estate_id: 2 }
        })
    ));

    state.lock().await.respawn_options = Some(crate::state::RespawnOptions::default());
    handle_response(&state, &response, &None, &None, false).await;
    assert!(rx.try_recv().is_err());
    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e.contains("[RespawnFailed]")),
        "expected failure event, got {events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn maid_hire_resolves_roster_name_and_shift() {
    use onlinerpg_shared::maid::MaidShift;
    use onlinerpg_shared::{ClientMessage, PlayerId};

    let (mut s, mut rx) = test_state();
    let mut manager = test_player(1.0, 1.0);
    manager.id = PlayerId::from(9);
    manager.name = "Hortensia".into();
    manager.is_official_npc = true;
    s.nearby_players.insert(manager.id, manager);
    s.maid_roster = vec![(42, "Fenna".into())];
    let state = Arc::new(Mutex::new(s));

    let response = serde_json::json!({
        "actions": [{"type": "maid_hire", "target": "fenna", "shift": "night", "days": 3}]
    })
    .to_string();
    handle_response(&state, &response, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::MaidOffer {
            npc_player_id,
            maid_character_id: 42,
            shift: MaidShift::Night,
            days: 3,
        }) if npc_player_id == PlayerId::from(9)
    ));
}

#[tokio::test(start_paused = true)]
async fn pay_inn_bill_targets_brigid() {
    use onlinerpg_shared::{ClientMessage, PlayerId};
    let (mut s, mut rx) = test_state();
    let me = test_player(0., 0.);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut chef = test_player(1., 0.);
    chef.id = PlayerId::from(9);
    chef.name = "Brigid".into();
    chef.is_official_npc = true;
    s.nearby_players.insert(chef.id, chef);
    let state = Arc::new(Mutex::new(s));
    let response = serde_json::json!({"actions":[{"type":"pay_inn_bill"}]}).to_string();
    handle_response(&state, &response, &None, &None, false).await;
    assert!(
        matches!(rx.try_recv(),Ok(ClientMessage::PayInnBill{npc_player_id}) if npc_player_id==PlayerId::from(9))
    );
}

#[tokio::test(start_paused = true)]
async fn eat_meal_picks_served_plate_and_sends_eat_meal() {
    use onlinerpg_shared::meal::Meal;
    use onlinerpg_shared::ClientMessage;

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me.clone());
    s.meals.insert(
        77,
        Meal {
            id: 77,
            item_def_id: onlinerpg_shared::maid::MAID_SOUP.into(),
            seat_object_id: 1770,
            seat_kind: onlinerpg_shared::respawn::AID_COT.into(),
            for_player: me.id,
            position: me.position,
            rotation: 0.0,
            floor_level: 0,
            eaten: false,
        },
    );
    let state = Arc::new(Mutex::new(s));
    let response = serde_json::json!({"actions": [{"type": "eat_meal"}]}).to_string();
    handle_response(&state, &response, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::EatMeal { meal_id: 77 })
    ));
}

#[tokio::test(start_paused = true)]
async fn buy_and_place_furniture_send_checkout_and_place_commands() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::furniture_shop::FurnitureOrderLine;
    use onlinerpg_shared::ClientMessage;

    let (mut s, mut rx) = test_state();
    let me = test_player(-1065.0, 3957.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_gold = Some(5000);
    s.self_bag
        .push(bag_item(88, onlinerpg_shared::meal::ESTATE_NIGHTSTAND, 1));
    let state = Arc::new(Mutex::new(s));

    let buy = serde_json::json!({
        "actions": [{"type": "buy_furniture", "item": "nightstand", "quantity": 1}]
    })
    .to_string();
    handle_response(&state, &buy, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::CheckoutFurniture {
            items,
            expected_gold: 5000,
            expected_total: 1200,
        }) if matches!(
            items.as_slice(),
            [FurnitureOrderLine {
                display_id: 179,
                quantity: 1
            }]
        )
    ));

    let place = serde_json::json!({
        "actions": [{"type": "place_furniture", "item": "furniture_nightstand", "x": -1065.4, "y": 1.1, "z": 3956.9, "rotation": 90}]
    })
    .to_string();
    handle_response(&state, &place, &None, &None, false).await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::PlaceEstateChest {
            instance_id: 88,
            rotation_deg,
            floor_level: 0,
            ..
        }) if (rotation_deg - 90.0).abs() < 1e-4
    ));
}

#[tokio::test(start_paused = true)]
async fn buy_furniture_resolves_display_names_and_distinct_chests() {
    use onlinerpg_shared::furniture_shop::FurnitureOrderLine;
    use onlinerpg_shared::ClientMessage;

    let (mut s, mut rx) = test_state();
    let me = test_player(-1452.0, 4777.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_gold = Some(100_000);
    let state = Arc::new(Mutex::new(s));

    for (asked, expected_display) in [
        ("Storage Chest", 94u32),
        ("Estate Chest", 94u32),
        ("Family Chest", 120u32),
        ("rustic  bed", 98u32),
        ("bed", 85u32),
    ] {
        let buy = serde_json::json!({
            "actions": [{"type": "buy_furniture", "item": asked, "quantity": 1}]
        })
        .to_string();
        handle_response(&state, &buy, &None, &None, false).await;
        assert!(
            matches!(
                rx.try_recv(),
                Ok(ClientMessage::CheckoutFurniture { items, .. })
                    if matches!(items.as_slice(), [FurnitureOrderLine { display_id, quantity: 1 }] if *display_id == expected_display)
            ),
            "failed to resolve '{asked}' to display {expected_display}"
        );
    }

    for invalid in ["flying_carpet", "   "] {
        let missing = serde_json::json!({
            "actions": [{"type": "buy_furniture", "item": invalid, "quantity": 1}]
        })
        .to_string();
        handle_response(&state, &missing, &None, &None, false).await;
        assert!(
            rx.try_recv().is_err(),
            "expected no checkout for '{invalid}'"
        );
        let events = state.lock().await.drain_agent_events();
        assert!(
            events
                .iter()
                .any(|e| e.contains("ORKEA does not sell") && e.contains("Grida")),
            "{events:?}"
        );
    }
}

#[tokio::test]
async fn place_and_remove_fence_support_lines_and_stop_on_server_error() {
    use onlinerpg_shared::fence::{FenceAxis, FenceEdge};
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(-1450.0, 4760.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut sent = Vec::new();
        while let Some(cmd) = rx.recv().await {
            if let ClientMessage::EditFence { edge, place } = cmd {
                sent.push((edge, place));
                let error = if !place && sent.len() == 5 {
                    Some("That fence has already been removed.".to_string())
                } else {
                    None
                };
                sim_state
                    .lock()
                    .await
                    .push_event(ServerMessage::FenceEditResult { error });
                if sent.len() == 5 {
                    break;
                }
            }
        }
        sent
    });

    let place_line = serde_json::json!({
        "actions": [{"type": "place_fence", "x": -1450, "z": 4760, "axis": "west", "count": 3}]
    })
    .to_string();
    handle_response(&state, &place_line, &None, &None, false).await;

    let remove_line = serde_json::json!({
        "actions": [{"type": "remove_fence", "x": -1450, "z": 4760, "axis": "z", "end_z": 4762}]
    })
    .to_string();
    handle_response(&state, &remove_line, &None, &None, false).await;

    let sent = sim.await.unwrap();
    assert_eq!(
        sent,
        vec![
            (
                FenceEdge {
                    x: -1450,
                    z: 4760,
                    axis: FenceAxis::X
                },
                true
            ),
            (
                FenceEdge {
                    x: -1451,
                    z: 4760,
                    axis: FenceAxis::X
                },
                true
            ),
            (
                FenceEdge {
                    x: -1452,
                    z: 4760,
                    axis: FenceAxis::X
                },
                true
            ),
            (
                FenceEdge {
                    x: -1450,
                    z: 4760,
                    axis: FenceAxis::Z
                },
                false
            ),
            (
                FenceEdge {
                    x: -1450,
                    z: 4761,
                    axis: FenceAxis::Z
                },
                false
            ),
        ]
    );
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[Fence] Placed 3 fences along X")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e.contains("[Fence] Removed 1/3 fences; stopped at (-1450, 4761, Z)")),
        "{events:?}"
    );
}

#[tokio::test]
async fn landscaping_info_paint_and_furniture_redirects_work() {
    use onlinerpg_shared::fence::FencePlot;
    use onlinerpg_shared::landscaping::LandscapingTool;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(-1450.0, 4760.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut strokes = Vec::new();
        while let Some(cmd) = rx.recv().await {
            match cmd {
                ClientMessage::StartLandscapingMode { tool } => {
                    assert_eq!(tool, LandscapingTool::Fence);
                    sim_state
                        .lock()
                        .await
                        .push_event(ServerMessage::LandscapingMode {
                            owner_id: 1,
                            owned_character_ids: vec![1],
                            plots: vec![FencePlot { x: -1472, z: 4736 }],
                            palette: vec![0, 5, 7],
                            has_toolbox: true,
                            tool,
                        });
                }
                ClientMessage::EditLandscape { stroke } => {
                    strokes.push(stroke);
                    sim_state
                        .lock()
                        .await
                        .push_event(ServerMessage::LandscapeEditResult { error: None });
                    if strokes.len() == 2 {
                        break;
                    }
                }
                _ => {}
            }
        }
        strokes
    });

    let actions = serde_json::json!({
        "actions": [
            {"type": "landscaping_info"},
            {"type": "paint_landscape", "palette": "stone_path", "x": -1450.5, "z": 4760.5, "end_x": -1445.5, "end_z": 4760.5, "radius": 2.0},
            {"type": "paint_landscape", "palette": 1, "x": -1450.5, "z": 4760.5},
            {"type": "place_furniture", "item": "wooden_fence", "x": -1450.0, "z": 4760.0},
            {"type": "place_furniture", "item": "landscaping_palette_sand", "x": -1450.0, "z": 4760.0}
        ]
    })
    .to_string();
    handle_response(&state, &actions, &None, &None, false).await;

    let strokes = sim.await.unwrap();
    assert_eq!(strokes.len(), 2);
    assert_eq!(strokes[0].palette, 7);
    assert_eq!(strokes[0].end, Some([-1445.5, 4760.5]));
    assert!((strokes[0].radius - 2.0).abs() < 1e-4);
    assert_eq!(strokes[1].palette, 1);
    assert_eq!(strokes[1].end, None);

    let agent_events = state.lock().await.drain_agent_events();
    assert!(
        agent_events.iter().any(|e| e.contains("place_fence")),
        "{agent_events:?}"
    );
    assert!(
        agent_events.iter().any(|e| e.contains("paint_landscape")),
        "{agent_events:?}"
    );
}

fn add_merchant(s: &mut SharedState, id: u64, name: &str, x: f32) {
    let mut merchant = test_player(x, 0.0);
    merchant.id = id.into();
    merchant.name = name.into();
    merchant.is_official_npc = true;
    s.nearby_players.insert(merchant.id, merchant);
}

#[tokio::test(start_paused = true)]
async fn buy_and_buyback_wait_for_server_reply_and_report_cost() {
    use onlinerpg_shared::inventory::PlayerInventory;
    use onlinerpg_shared::messages::BuybackEntry;
    use onlinerpg_shared::{ClientMessage, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_gold = Some(1000);
    add_merchant(&mut s, 9, "Wick", 1.0);
    s.merchant_buyback.insert(
        PlayerId::from(9),
        vec![BuybackEntry {
            entry_id: 77,
            item_def_id: "iron_sword".into(),
            quantity: 1,
            enchant: 0,
            cape_color: None,
            cape_texture: None,
            price: 120,
        }],
    );
    let state = Arc::new(Mutex::new(s));

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut handled = 0;
        while let Some(cmd) = rx.recv().await {
            match cmd {
                ClientMessage::BuyItem { .. } => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    let mut st = sim_state.lock().await;
                    st.push_event(ServerMessage::InventoryUpdated {
                        inventory: PlayerInventory::default(),
                    });
                    st.push_event(ServerMessage::GoldUpdate { gold: 940 });
                    handled += 1;
                }
                ClientMessage::BuybackItem { .. } => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                    let mut st = sim_state.lock().await;
                    st.push_event(ServerMessage::InventoryUpdated {
                        inventory: PlayerInventory::default(),
                    });
                    st.push_event(ServerMessage::GoldUpdate { gold: 820 });
                    handled += 1;
                    break;
                }
                _ => {}
            }
        }
        handled
    });

    let actions = serde_json::json!({
        "actions": [
            {"type": "buy", "item": "bread", "merchant": "Wick"},
            {"type": "buyback", "item": "iron_sword", "merchant": "Wick"}
        ]
    })
    .to_string();
    handle_response(&state, &actions, &None, &None, false).await;
    assert_eq!(sim.await.unwrap(), 2);

    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[Bought] bread ← Wick (-60c, gold: 9s 40c)")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e.contains("[Buyback] iron_sword ← Wick (-1s 20c, gold: 8s 20c)")),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn furniture_maid_fishing_and_friends_wait_for_server_reply() {
    use crate::state::tests::bag_item;
    use onlinerpg_shared::{ClientMessage, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(-1452.0, 4777.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_gold = Some(10_000);
    s.self_bag
        .push(bag_item(88, onlinerpg_shared::meal::ESTATE_NIGHTSTAND, 1));
    let mut manager = test_player(-1451.0, 4777.0);
    manager.id = PlayerId::from(9);
    manager.name = "Hortensia".into();
    manager.is_official_npc = true;
    s.nearby_players.insert(manager.id, manager);
    s.friends = vec![onlinerpg_shared::messages::FriendEntry {
        character_id: 7,
        name: "jake1".into(),
        level: 3,
        class: onlinerpg_shared::character::CharacterClass::Knight,
        family: None,
    }];
    let state = Arc::new(Mutex::new(s));

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut count = 0;
        while let Some(cmd) = rx.recv().await {
            tokio::time::sleep(std::time::Duration::from_millis(40)).await;
            let mut st = sim_state.lock().await;
            match cmd {
                ClientMessage::CheckoutFurniture { .. } => {
                    st.push_event(ServerMessage::FurniturePurchaseResult { error: None });
                    count += 1;
                }
                ClientMessage::PlaceEstateChest { .. } => {
                    st.push_event(ServerMessage::EstateChestEditResult {
                        error: Some("Not on your estate.".into()),
                    });
                    count += 1;
                }
                ClientMessage::MaidDeskVisit { npc_player_id } => {
                    st.push_event(ServerMessage::MaidRoster {
                        npc_player_id,
                        entries: vec![],
                        intro: None,
                        offers: vec![],
                        contracts: vec![],
                        owns_estate: false,
                    });
                    count += 1;
                }
                ClientMessage::FishingCast { position } => {
                    assert_eq!((position.x, position.z), (-1450.0, 4777.0));
                    st.push_event(ServerMessage::FishingError {
                        message: "No water there.".into(),
                    });
                    count += 1;
                }
                ClientMessage::RequestFriendsOnline => {
                    st.push_event(ServerMessage::FriendsOnline { friends: vec![] });
                    count += 1;
                    break;
                }
                _ => {}
            }
        }
        count
    });

    let actions = serde_json::json!({
        "actions": [
            {"type": "buy_furniture", "item": "nightstand", "quantity": 1},
            {"type": "place_furniture", "item": "furniture_nightstand", "x": -1452.0, "y": 1.0, "z": 4777.0, "rotation": 0},
            {"type": "maid_office"},
            {"type": "fish", "x": -1450.0, "z": 4777.0},
            {"type": "friends_online"}
        ]
    })
    .to_string();
    handle_response(&state, &actions, &None, &None, false).await;
    assert_eq!(sim.await.unwrap(), 5);

    let (server_events, agent_events) = {
        let mut st = state.lock().await;
        (st.drain_events(), st.drain_agent_events())
    };
    assert!(
        server_events
            .iter()
            .any(|e| matches!(e, ServerMessage::FurniturePurchaseResult { error: None })),
        "FurniturePurchaseResult missing: {server_events:?}"
    );
    assert!(
        server_events
            .iter()
            .any(|e| matches!(e, ServerMessage::EstateChestEditResult { error: Some(_) })),
        "EstateChestEditResult missing: {server_events:?}"
    );
    assert!(
        server_events
            .iter()
            .any(|e| matches!(e, ServerMessage::FishingError { .. })),
        "FishingError missing: {server_events:?}"
    );
    assert!(
        agent_events.iter().any(|e| e.starts_with("[Maid] Roster:")),
        "{agent_events:?}"
    );
    assert!(
        agent_events
            .iter()
            .any(|e| e.starts_with("[FriendsOnline]")),
        "{agent_events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn land_account_actions_validate_amount_require_registrar_and_wait_for_reply() {
    use onlinerpg_shared::{ClientMessage, GameDateTime, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));

    let bad_amount = serde_json::json!({
        "actions": [{"type": "land_deposit", "amount": 0}]
    })
    .to_string();
    handle_response(&state, &bad_amount, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[LandAccountFailed] Amount must be positive copper")),
        "{events:?}"
    );

    let absent = serde_json::json!({
        "actions": [{"type": "land_account"}]
    })
    .to_string();
    handle_response(&state, &absent, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[LandAccountFailed] Aldwin (Land Registrar) is not nearby")),
        "{events:?}"
    );

    {
        let mut st = state.lock().await;
        let mut aldwin = test_player(1.5, 0.0);
        aldwin.id = PlayerId::from(19);
        aldwin.name = "Aldwin".into();
        aldwin.is_official_npc = true;
        st.nearby_players.insert(aldwin.id, aldwin);
    }

    let due = GameDateTime {
        year: 2,
        month: 6,
        day: 1,
        hour: 0,
        minute: 0,
    };
    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut seen = Vec::new();
        let mut treasury = 10_000i64;
        while let Some(cmd) = rx.recv().await {
            tokio::time::sleep(std::time::Duration::from_millis(30)).await;
            let mut st = sim_state.lock().await;
            match cmd {
                ClientMessage::LandAccount { merchant_player_id } => {
                    seen.push(("account", merchant_player_id, 0));
                }
                ClientMessage::LandDeposit {
                    merchant_player_id,
                    amount,
                } => {
                    treasury += amount;
                    seen.push(("deposit", merchant_player_id, amount));
                }
                ClientMessage::LandWithdraw {
                    merchant_player_id,
                    amount,
                } => {
                    treasury -= amount;
                    seen.push(("withdraw", merchant_player_id, amount));
                }
                _ => continue,
            }
            st.push_event(ServerMessage::LandAccountState {
                merchant_player_id: PlayerId::from(19),
                treasury,
                plots: 1,
                monthly_tax: 10_000,
                next_tax: 10_000,
                next_due: due.clone(),
                due_in_seconds: 36_000,
                missed: 0,
                recovery_cost: 0,
                free_months: 0,
                error: None,
            });
            if seen.len() == 3 {
                break;
            }
        }
        seen
    });

    let actions = serde_json::json!({
        "actions": [
            {"type": "land_account"},
            {"type": "land_deposit", "amount": 20000},
            {"type": "land_withdraw", "amount": 5000}
        ]
    })
    .to_string();
    handle_response(&state, &actions, &None, &None, false).await;
    assert_eq!(
        sim.await.unwrap(),
        vec![
            ("account", PlayerId::from(19), 0),
            ("deposit", PlayerId::from(19), 20_000),
            ("withdraw", PlayerId::from(19), 5_000),
        ]
    );

    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e.contains("Treasury: 1g (10000c).")),
        "{events:?}"
    );
    assert!(
        events.iter().any(|e| e.contains("Treasury: 3g (30000c).")),
        "{events:?}"
    );
    assert!(
        events
            .iter()
            .any(|e| e.contains("Treasury: 2g 50s (25000c).")),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn salon_lists_styles_with_descriptions_and_applies_appearance_change() {
    use onlinerpg_shared::character::{FaceStyle, HairStyle};
    use onlinerpg_shared::{ClientMessage, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    let my_id = me.id;
    s.self_player_id = Some(my_id);
    s.self_player = Some(me);
    let state = Arc::new(Mutex::new(s));

    let absent = serde_json::json!({"actions": [{"type": "salon"}]}).to_string();
    handle_response(&state, &absent, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[SalonFailed] Odette (Hairdresser) is not nearby")),
        "{events:?}"
    );

    {
        let mut st = state.lock().await;
        let mut odette = test_player(2.0, 0.0);
        odette.id = PlayerId::from(21);
        odette.name = "Odette".into();
        odette.is_official_npc = true;
        st.nearby_players.insert(odette.id, odette);
    }

    let menu = serde_json::json!({"actions": [{"type": "salon"}]}).to_string();
    handle_response(&state, &menu, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[Salon] Silver Comb Salon")
                && e.contains("rugged — broad square jaw")
                && e.contains("wavy_bone — long center-parted waves")),
        "{events:?}"
    );

    let invalid = serde_json::json!({
        "actions": [{"type": "change_appearance", "hair": "twintail"}]
    })
    .to_string();
    handle_response(&state, &invalid, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[SalonFailed] Unknown hairstyle 'twintail'")),
        "{events:?}"
    );

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        while let Some(cmd) = rx.recv().await {
            if let ClientMessage::ChangeAppearance {
                npc_player_id,
                appearance,
            } = cmd
            {
                tokio::time::sleep(std::time::Duration::from_millis(30)).await;
                let mut st = sim_state.lock().await;
                st.push_event(ServerMessage::PlayerAppearanceChanged {
                    player_id: my_id,
                    appearance,
                });
                st.push_event(ServerMessage::AppearanceChangeResult {
                    price: 17_000,
                    error: None,
                });
                return (npc_player_id, appearance);
            }
        }
        panic!("ChangeAppearance not sent");
    });

    let restyle = serde_json::json!({
        "actions": [{
            "type": "change_appearance",
            "face": "rugged",
            "hair": "wavy_bone",
            "hair_color": "blond"
        }]
    })
    .to_string();
    handle_response(&state, &restyle, &None, &None, false).await;
    let (npc_id, appearance) = sim.await.unwrap();
    assert_eq!(npc_id, PlayerId::from(21));
    assert_eq!(appearance.face, FaceStyle::Rugged);
    assert_eq!(appearance.hair, HairStyle::WavyBone);
    assert_eq!(String::from(appearance.hair_color), "#d9b878");

    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e.contains(
            "[Salon] Restyled for 1g 70s (face=rugged, hair=wavy_bone, hair_color=blond (#d9b878)"
        )),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn inspect_checks_stethoscope_targets_players_and_monsters_and_formats_result() {
    use crate::driver::prompt::format_event;
    use crate::state::tests::bag_item;
    use onlinerpg_shared::ability::{
        AbilityId, AbilityRejectReason, InspectedEquipment, InspectionResult, InspectionTarget,
    };
    use onlinerpg_shared::inventory::EquipSlot;
    use onlinerpg_shared::{ClientMessage, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    let my_name = me.name.clone();
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut alice = test_player(1.2, 0.0);
    alice.id = PlayerId::from(31);
    alice.name = "Alice".into();
    s.nearby_players.insert(alice.id, alice);
    let mut goblin = crate::state::tests::monster("m7");
    goblin.position.x = 1.5;
    goblin.monster_type = "goblin".into();
    s.nearby_monsters.insert(goblin.id.clone(), goblin);
    assert!(
        !s.format_world_state()
            .contains("Auscultation (stethoscope)"),
        "stethoscope hint must stay hidden when unequipped"
    );

    let state = Arc::new(Mutex::new(s));
    let no_gear =
        serde_json::json!({"actions": [{"type": "inspect", "target": "Alice"}]}).to_string();
    handle_response(&state, &no_gear, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[InspectFailed] Equip a stethoscope")),
        "{events:?}"
    );

    {
        let mut st = state.lock().await;
        st.self_equipped
            .insert(EquipSlot::Neck, bag_item(9, "stethoscope", 1));
        assert!(
            st.format_world_state()
                .contains("Auscultation (stethoscope): ready."),
            "stethoscope hint should show when equipped"
        );
    }

    let self_target = serde_json::json!({
        "actions": [{"type": "inspect", "target": my_name}]
    })
    .to_string();
    handle_response(&state, &self_target, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.contains("[InspectFailed] You cannot inspect yourself")),
        "{events:?}"
    );

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let mut seen = Vec::new();
        while let Some(cmd) = rx.recv().await {
            if let ClientMessage::UseAbility {
                ability: AbilityId::Auscultation,
                monster_id,
                target_player_id,
            } = cmd
            {
                tokio::time::sleep(std::time::Duration::from_millis(25)).await;
                let mut st = sim_state.lock().await;
                if let Some(pid) = target_player_id {
                    seen.push(("player", pid.to_string()));
                    st.push_event(ServerMessage::InspectionResult {
                        inspection: InspectionResult {
                            target: InspectionTarget::Player { player_id: pid },
                            name: "Alice".into(),
                            level: 12,
                            health: 95,
                            max_health: 120,
                            guard: 18,
                            equipment: vec![
                                InspectedEquipment {
                                    slot: EquipSlot::Chest,
                                    item_def_id: "iron_cuirass".into(),
                                    enchant: 2,
                                },
                                InspectedEquipment {
                                    slot: EquipSlot::MainHand,
                                    item_def_id: "iron_sword".into(),
                                    enchant: 0,
                                },
                            ],
                        },
                    });
                } else if let Some(mid) = monster_id {
                    seen.push(("monster", mid.clone()));
                    st.push_event(ServerMessage::InspectionResult {
                        inspection: InspectionResult {
                            target: InspectionTarget::Monster { monster_id: mid },
                            name: "Goblin".into(),
                            level: 3,
                            health: 20,
                            max_health: 20,
                            guard: 10,
                            equipment: vec![],
                        },
                    });
                }
                if seen.len() == 2 {
                    break;
                }
            }
        }
        seen
    });

    let inspect_both = serde_json::json!({
        "actions": [
            {"type": "inspect", "target": "Alice"},
            {"type": "use_ability", "ability": "auscultation", "target": "m7"}
        ]
    })
    .to_string();
    handle_response(&state, &inspect_both, &None, &None, false).await;
    assert_eq!(
        sim.await.unwrap(),
        vec![("player", "31".into()), ("monster", "m7".into())]
    );

    let mut st = state.lock().await;
    let formatted: Vec<String> = st
        .drain_events()
        .iter()
        .filter_map(|m| format_event(&st, m))
        .collect();
    assert!(
        formatted.iter().any(|l| {
            l == "[Inspect] Alice Lv.12, HP 95/120, Guard 18 — equipped: chest: iron_cuirass +2, main_hand: iron_sword"
        }),
        "{formatted:?}"
    );
    assert!(
        formatted
            .iter()
            .any(|l| l == "[Inspect] Goblin [m7] Lv.3, HP 20/20, Guard 10 — equipped: none"),
        "{formatted:?}"
    );

    let rejected = format_event(
        &st,
        &ServerMessage::AbilityRejected {
            ability: AbilityId::Auscultation,
            reason: AbilityRejectReason::OutOfRange,
        },
    )
    .unwrap();
    assert_eq!(rejected, "[InspectFailed] target is out of range.");

    st.self_player.as_mut().unwrap().mount = Some(onlinerpg_shared::mount::MountKind::Horse);
    drop(st);
    let mounted =
        serde_json::json!({"actions": [{"type": "inspect", "target": "Alice"}]}).to_string();
    handle_response(&state, &mounted, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e == "[InspectFailed] Dismount first."),
        "{events:?}"
    );

    {
        let mut st = state.lock().await;
        st.self_player.as_mut().unwrap().mount = None;
        st.nearby_monsters.get_mut("m7").unwrap().state = onlinerpg_shared::MonsterState::Dead;
        st.nearby_players
            .get_mut(&PlayerId::from(31))
            .unwrap()
            .health = 0;
    }
    let dead_monster =
        serde_json::json!({"actions": [{"type": "inspect", "target": "m7"}]}).to_string();
    handle_response(&state, &dead_monster, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e == "[InspectFailed] Monster m7 is dead."),
        "{events:?}"
    );
    let dead_player =
        serde_json::json!({"actions": [{"type": "inspect", "target": "Alice"}]}).to_string();
    handle_response(&state, &dead_player, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events.iter().any(|e| e == "[InspectFailed] Alice is dead."),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn fish_without_coordinates_reports_the_confirmed_cast_without_walking() {
    use onlinerpg_shared::{inventory::EquipSlot, ClientMessage, ServerMessage};
    use onlinerpg_terrain::{defaults::HEIGHTMAP_SIZE, height::encode_height};

    let (mut s, mut rx) = test_state();
    let player = test_player(0.0, 0.0);
    let player_id = player.id;
    s.self_player_id = Some(player_id);
    s.self_player = Some(player);
    s.self_equipped.insert(
        EquipSlot::MainHand,
        crate::state::tests::bag_item(1, "fishing_rod", 1),
    );
    let bed = encode_height(-1.0).to_le_bytes().repeat(HEIGHTMAP_SIZE / 2);
    s.height_sampler.update_tile(0, 0, &bed).await.unwrap();
    let state = Arc::new(Mutex::new(s));
    let cast = async {
        let Some(ClientMessage::FishingCast { position }) = rx.recv().await else {
            panic!("expected fishing cast")
        };
        assert_eq!(position.x.hypot(position.z), 4.0);
        state.lock().await.push_event(ServerMessage::FishingCasted {
            player_id,
            origin: onlinerpg_shared::Position {
                x: 0.,
                y: 0.,
                z: 0.,
            },
            position,
            rotation: 0.0,
        });
        format!("[Fishing] Cast at ({:.1}, {:.1}).", position.x, position.z)
    };
    let request = r#"{"actions":[{"type":"fish"}]}"#;
    let (_, expected) = tokio::join!(handle_response(&state, request, &None, &None, false), cast);
    assert_eq!(state.lock().await.drain_agent_events(), [expected]);
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn failed_buy_does_not_cancel_the_remaining_86_purchases() {
    use onlinerpg_shared::{
        inventory::PlayerInventory, messages::MoveStatus, ClientMessage, ServerMessage,
    };
    use serde_json::json;
    let (mut s, mut rx) = test_state();
    let me = test_player(0., 0.);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    add_merchant(&mut s, 8, "Rica", 65.0);
    add_merchant(&mut s, 9, "Wick", 12.0);
    let state = Arc::new(Mutex::new(s));
    let mut actions = vec![json!({"type":"buy", "item":"bread", "merchant":"Wick"}); 87];
    actions[0]["merchant"] = json!("Rica");
    actions.insert(1, json!({"type":"info", "topic":"time"}));
    let request = json!({"actions":actions}).to_string();
    let server = async {
        let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
            panic!("expected an approach to Wick")
        };
        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerMoveProgress {
                request_id,
                position: crate::state::tests::p(6., 0., 0.),
                rotation: 0.,
                floor_level: 0,
                server_time_ms: 0,
                next_waypoint: 0,
                speed: 5.,
                status: MoveStatus::Partial,
            });
        for n in 1..=86 {
            let Some(ClientMessage::BuyItem {
                merchant_player_id,
                item_def_id,
            }) = rx.recv().await
            else {
                panic!("expected purchase {n}")
            };
            assert_eq!(merchant_player_id.get(), 9);
            assert_eq!(item_def_id, "bread");
            let mut s = state.lock().await;
            s.push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory::default(),
            });
            s.push_event(ServerMessage::GoldUpdate {
                gold: 10000 - n * 60,
            });
        }
    };
    let run = async {
        tokio::join!(
            handle_response(&state, &request, &None, &None, false),
            server
        );
    };
    tokio::time::timeout(std::time::Duration::from_secs(10), run)
        .await
        .unwrap();
    let events = state.lock().await.drain_agent_events();
    assert!(
        events[0].starts_with("[BuyFailed] You could not reach Rica"),
        "{events:?}"
    );
    assert_eq!(
        events.iter().filter(|e| e.starts_with("[Bought]")).count(),
        86
    );
    assert!(!events.iter().any(|e| e.starts_with("[Aborted]")));
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn failed_move_still_blocks_buying_at_the_wrong_location() {
    let (mut s, mut rx) = test_state();
    s.self_player = Some(test_player(0., 0.));
    add_merchant(&mut s, 9, "Wick", 1.0);
    let state = Arc::new(Mutex::new(s));
    let request =
        r#"{"actions":[{"type":"move","target":"missing place"},{"type":"buy","item":"bread"}]}"#;
    handle_response(&state, request, &None, &None, false).await;
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.starts_with("[Aborted]") && e.contains("buy")),
        "{events:?}"
    );
    assert!(rx.try_recv().is_err());
}

#[tokio::test(start_paused = true)]
async fn instant_target_gone_attack_does_not_abort_next_attack() {
    use onlinerpg_shared::ClientMessage;
    let (mut s, mut rx) = test_state();
    let me = test_player(0., 0.);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut live = crate::state::tests::monster("m_live");
    live.position.x = 1.0;
    s.nearby_monsters.insert(live.id.clone(), live);
    let state = Arc::new(Mutex::new(s));
    let request = r#"{"actions":[{"type":"attack","monster_id":"m_gone"},{"type":"attack","monster_id":"m_live"}]}"#;

    let target = handle_response(&state, request, &None, &None, false).await;
    assert_eq!(target.as_ref().map(|(id, _)| id.as_str()), Some("m_live"));

    let mut sent = Vec::new();
    while let Ok(msg) = rx.try_recv() {
        sent.push(msg);
    }
    assert!(
        sent.iter().any(|m| {
            matches!(m, ClientMessage::StartPlayerAttack { monster_id, .. } if monster_id == "m_live")
        }),
        "expected StartPlayerAttack for m_live, got {sent:?}"
    );
    let events = state.lock().await.drain_agent_events();
    assert!(events.iter().any(|e| e.starts_with("[Unreachable]")));
    assert!(!events.iter().any(|e| e.starts_with("[Aborted]")));
}

#[tokio::test(start_paused = true)]
async fn hired_official_mercenary_skips_llm_attack_without_cancelling_follow() {
    use onlinerpg_shared::{
        mercenary::{MercenaryPosting, MercenaryStance},
        ClientMessage, PlayerId,
    };
    let (mut s, mut rx) = test_state();
    let mut me = test_player(0., 0.);
    me.is_official_npc = true;
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.mercenary_posting = Some(MercenaryPosting {
        contract_id: 1,
        employer_id: PlayerId::from(42),
        employer_name: "한잔할래".into(),
        stance: MercenaryStance::Guard,
    });
    let follow_handle = tokio::spawn(std::future::pending::<()>());
    s.follow_task = Some(("한잔할래".into(), follow_handle));
    let state = Arc::new(Mutex::new(s));
    let request = r#"{"actions":[{"type":"attack","monster_id":"m_gone"},{"type":"fish"},{"type":"party_say","message":"뒤를 맡겨."}]}"#;

    let target = handle_response(&state, request, &None, &None, true).await;
    assert!(target.is_none());

    let msg = rx.try_recv().expect("expected party_say to still send");
    assert!(
        matches!(msg, ClientMessage::PartyChat { ref message } if message == "뒤를 맡겨."),
        "expected party chat message, got {msg:?}"
    );
    assert!(rx.try_recv().is_err());

    let mut s = state.lock().await;
    assert!(
        s.follow_task
            .as_ref()
            .is_some_and(|(_, handle)| !handle.is_finished()),
        "follow task must stay active when mercenary LLM attack is skipped"
    );
    if let Some((_, handle)) = s.follow_task.take() {
        handle.abort();
    }
    let events = s.drain_agent_events();
    assert!(events.iter().any(|e| e.starts_with("[ActionSkipped]")));
    assert!(!events.iter().any(|e| e.starts_with("[Unreachable]")));
    assert!(!events.iter().any(|e| e.starts_with("[Aborted]")));
}

#[tokio::test(start_paused = true)]
async fn bundle_actions_use_the_open_version_and_wait_for_receipt() {
    use crate::state::tests::{synchronize_view, teleport_state};
    use onlinerpg_shared::inventory::BundleSlot;
    use onlinerpg_shared::{ClientMessage, ServerMessage};
    let (mut s, mut rx) = teleport_state("apple");
    synchronize_view(&mut s);
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(501, "ground_bundle", 0.5, 0.0, 0),
    });
    let state = Arc::new(Mutex::new(s));
    let run = |response: &'static str| {
        let runner = state.clone();
        tokio::spawn(async move { handle_response(&runner, response, &None, &None, false).await })
    };
    let open = run(r#"{"actions":[{"type":"open_bundle","bundle_id":501}]}"#);
    let timeout = std::time::Duration::from_secs(10);
    assert!(matches!(
        tokio::time::timeout(timeout, rx.recv()).await,
        Ok(Some(ClientMessage::OpenBundle { bundle_id: 501 }))
    ));
    state
        .lock()
        .await
        .push_event(ServerMessage::BundleContents {
            bundle_id: 501,
            version: 2,
            removed: None,
            items: vec![BundleSlot {
                instance_id: 601,
                item_def_id: "apple".into(),
                quantity: 5,
                enchant: 0,
                cape_color: None,
                cape_texture: None,
            }],
        });
    open.await.unwrap();
    run(r#"{"actions":[{"type":"take_from_bundle","bundle_id":501,"version":1,"all":true}]}"#)
        .await
        .unwrap();
    assert!(rx.try_recv().is_err());
    let take = run(
        r#"{"actions":[{"type":"take_from_bundle","bundle_id":501,"version":2,"items":[{"instance_id":601,"qty":2}]}]}"#,
    );
    let Ok(Some(ClientMessage::TakeFromBundle {
        bundle_id: 501,
        version: 2,
        items: Some(items),
    })) = tokio::time::timeout(timeout, rx.recv()).await
    else {
        panic!("missing bundle take")
    };
    assert_eq!(items[0].qty, 2);
    assert!(!take.is_finished());
    state.lock().await.push_event(ServerMessage::BundleTaken {
        bundle_id: 501,
        items,
        partial: false,
    });
    take.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn pawnshop_opens_then_browses_and_refuses_locked_items() {
    use onlinerpg_shared::pawnshop::{PawnAction, PawnListing, PawnTerms};
    use onlinerpg_shared::{ClientMessage, PlayerId, ServerMessage};

    let (mut s, mut rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut locked = crate::state::tests::bag_item(11, "dagger", 1);
    locked.locked = true;
    s.self_bag = vec![locked, crate::state::tests::bag_item(12, "dagger", 1)];
    let state = Arc::new(Mutex::new(s));
    let run = |action: serde_json::Value| {
        let state = Arc::clone(&state);
        async move {
            let turn = serde_json::json!({ "actions": [action] }).to_string();
            handle_response(&state, &turn, &None, &None, false).await;
            let events = state.lock().await.drain_agent_events();
            events.join("\n")
        }
    };

    let events = run(serde_json::json!({"type": "pawnshop"})).await;
    assert!(
        events.contains("[PawnshopFailed] Edda (Pawnbroker) is not nearby"),
        "{events}"
    );
    let mut edda = test_player(2.0, 0.0);
    edda.id = PlayerId::from(21);
    edda.name = "Edda".into();
    edda.is_official_npc = true;
    state.lock().await.nearby_players.insert(edda.id, edda);

    let events =
        run(serde_json::json!({"type": "list_pawn_item", "instance_id": 11, "quantity": 1, "price": 10}))
            .await;
    assert!(
        events.contains("Locked or lent items cannot be sold"),
        "{events}"
    );
    let events = run(serde_json::json!({"type": "pawnshop", "item": "no such thing"})).await;
    assert!(events.contains("No item is called"), "{events}");

    let sim_state = Arc::clone(&state);
    let sim = tokio::spawn(async move {
        let lot = |own| PawnListing {
            id: 7,
            item_def_id: "dagger".into(),
            quantity: 1,
            enchant: 2,
            cape_color: None,
            cape_texture: None,
            price: 15_000,
            tax: 675,
            seller_name: "Mira".into(),
            secs_left: 90_000,
            own,
        };
        while let Some(cmd) = rx.recv().await {
            let answer = match cmd {
                ClientMessage::OpenPawnshop { npc_player_id } => ServerMessage::PawnshopState {
                    npc_player_id,
                    terms: PawnTerms {
                        max_listings: 15,
                        listing_days: 7,
                        tax_percent: 5,
                        listing_fee_bps: 50,
                        max_price: 1_000_000,
                    },
                    listings: vec![],
                    sales: vec![],
                    proceeds: 900,
                },
                ClientMessage::BrowsePawnshop {
                    item_def_ids, page, ..
                } => {
                    assert_eq!((item_def_ids, page), (vec!["dagger".to_string()], 0));
                    ServerMessage::PawnshopPage {
                        listings: vec![lot(false)],
                        page,
                        total: 1,
                    }
                }
                ClientMessage::ListPawnItem {
                    instance_id, price, ..
                } => {
                    assert_eq!((instance_id, price), (12, 15_000));
                    ServerMessage::PawnshopDone {
                        action: PawnAction::Listed,
                        listing: lot(true),
                    }
                }
                _ => continue,
            };
            sim_state.lock().await.push_event(answer);
        }
    });
    let events = run(serde_json::json!({"type": "pawnshop", "item": "dagger"})).await;
    for part in [
        "goods 0/15; lots stay for sale 7 real days. 5% total tax includes a nonrefundable 0.5% fee",
        "Your bag [instance_id 12] dagger +0 x1",
        "[listing_id 7] dagger +2 x1, 1g 50s (15000c) for the lot, 1d left, from Mira",
    ] {
        assert!(events.contains(part), "{part}: {events}");
    }
    assert!(!events.contains("instance_id 11"), "{events}");
    let events =
        run(serde_json::json!({"type": "list_pawn_item", "instance_id": 12, "quantity": 1, "price": 15000}))
            .await;
    assert!(
        events.contains("[Pawnshop] Listed [listing_id 7]"),
        "{events}"
    );
    sim.abort();
}
