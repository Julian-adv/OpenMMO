use super::*;
use crate::state::tests::{bag_item, monster, test_player, test_state};
use onlinerpg_shared::ability::{AbilityId, AbilityTimer};
use onlinerpg_shared::inventory::EquipSlot;
use onlinerpg_shared::{AttackRejectReason, CharacterClass, ServerMessage};
use tokio::sync::mpsc;

fn combat_state() -> (Arc<Mutex<SharedState>>, mpsc::Receiver<ClientMessage>) {
    let (mut state, rx) = test_state();
    state.in_game = true;
    let player = test_player(0.0, 0.0);
    state.self_player_id = Some(player.id);
    state.self_player = Some(player);
    state.attack_cooldown = Duration::from_millis(1533);
    for id in ["first", "second", "third"] {
        let mut target = monster(id);
        target.position.x = 1.0;
        state.nearby_monsters.insert(id.into(), target);
    }
    (Arc::new(Mutex::new(state)), rx)
}

fn started_attacks(rx: &mut mpsc::Receiver<ClientMessage>) -> Vec<(String, u32)> {
    let mut result = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let ClientMessage::StartPlayerAttack {
            monster_id,
            request_id,
            ..
        } = command
        {
            result.push((monster_id, request_id));
        }
    }
    result
}

fn stopped_attacks(rx: &mut mpsc::Receiver<ClientMessage>) -> Vec<u32> {
    let mut result = Vec::new();
    while let Ok(command) = rx.try_recv() {
        if let ClientMessage::StopPlayerAttack { request_id } = command {
            result.push(request_id);
        }
    }
    result
}

#[tokio::test(start_paused = true)]
async fn llm_opening_attack_starts_auto_attack_and_combat_tick_does_not_resend() {
    let (state, mut rx) = combat_state();
    let target = handle_response(
        &state,
        r#"{"actions":[{"type":"attack","monster_id":"first"}]}"#,
        &None,
        &None,
        false,
    )
    .await
    .unwrap();
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);

    tokio::time::advance(Duration::from_millis(62)).await;
    assert!(tick_combat(&state, &target.0, target.1).await);
    assert!(started_attacks(&mut rx).is_empty());
    assert_eq!(
        state.lock().await.player_attack_wait(),
        Duration::from_millis(1471)
    );

    tokio::time::advance(Duration::from_millis(2000)).await;
    assert!(tick_combat(&state, &target.0, target.1).await);
    assert!(started_attacks(&mut rx).is_empty());
}

#[tokio::test(start_paused = true)]
async fn repeated_llm_attacks_defer_to_the_latest_target_without_resetting_the_timer() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);
    tokio::time::advance(Duration::from_millis(62)).await;

    let target = handle_response(
        &state,
        r#"{"actions":[{"type":"attack","monster_id":"second"},{"type":"attack","monster_id":"second"},{"type":"attack","monster_id":"third"}]}"#,
        &None,
        &None,
        false,
    )
    .await
    .unwrap();
    assert_eq!(target.0, "third");
    assert_eq!(
        started_attacks(&mut rx).last().map(|(id, _)| id.as_str()),
        Some("third")
    );
    assert_eq!(
        state.lock().await.player_attack_wait(),
        Duration::from_millis(1471)
    );
    assert!(!state
        .lock()
        .await
        .drain_agent_events()
        .iter()
        .any(|event| event.starts_with("[NoResult]") || event.starts_with("[Aborted]")));

    assert!(tick_combat(&state, &target.0, target.1).await);
    assert!(started_attacks(&mut rx).is_empty());
}

#[tokio::test(start_paused = true)]
async fn failed_attack_dispatch_does_not_consume_the_cooldown() {
    let (state, rx) = combat_state();
    drop(rx);
    let mut state = state.lock().await;
    assert!(state
        .send_command(ClientMessage::PlayerAttack {
            monster_id: "first".into(),
        })
        .await
        .is_err());
    assert!(state.player_attack_wait().is_zero());
}

#[tokio::test(start_paused = true)]
async fn llm_double_slash_is_used_once_then_combat_resumes_with_normal_attacks() {
    let (state, mut rx) = combat_state();
    state.lock().await.self_player.as_mut().unwrap().class = CharacterClass::Rogue;
    let target = handle_response(
        &state,
        r#"{"actions":[{"type":"attack","target":"first","skill":"double_slash"}]}"#,
        &None,
        &None,
        false,
    )
    .await
    .unwrap();
    assert_eq!(target.0, "first");
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::PlayerFace { .. })
    ));
    assert!(matches!(rx.try_recv(), Ok(ClientMessage::UseAbility {
            ability: AbilityId::DaggerDoubleSlash,
            monster_id: Some(monster_id),
            target_player_id: None,
        }) if monster_id == "first"));
    assert!(rx.try_recv().is_err());

    tokio::time::advance(Duration::from_millis(100)).await;
    let id = state.lock().await.self_player_id.unwrap();
    state
        .lock()
        .await
        .push_event(ServerMessage::DaggerDoubleSlashStarted {
            player_id: id,
            monster_id: "first".into(),
            cooldown_ms: 10_000,
        });
    assert!(tick_combat(&state, &target.0, target.1).await);
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::PlayerFace { .. })
    ));
    assert!(matches!(
        rx.try_recv(),
        Ok(ClientMessage::StartPlayerAttack {
            monster_id,
            dagger_skill: false,
            request_id: 1,
        }) if monster_id == "first"
    ));
    assert!(rx.try_recv().is_err());
    tokio::time::advance(Duration::from_millis(1533)).await;
    assert!(tick_combat(&state, &target.0, target.1).await);
    assert!(rx.try_recv().is_err());
    assert!(!state.lock().await.double_slash_wait().is_zero());
}

#[tokio::test(start_paused = true)]
async fn double_slash_respects_attack_recovery_and_its_own_server_cooldown() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);
    for cooldown_ms in [0, 8_000] {
        if cooldown_ms > 0 {
            tokio::time::advance(Duration::from_millis(1533)).await;
            state
                .lock()
                .await
                .push_event(ServerMessage::AbilityCooldowns {
                    cooldowns: vec![AbilityTimer {
                        ability: AbilityId::DaggerDoubleSlash,
                        remaining_ms: cooldown_ms,
                    }],
                });
        }
        handle_response(
            &state,
            r#"{"actions":[{"type":"attack","target":"first","skill":"double_slash"}]}"#,
            &None,
            &None,
            false,
        )
        .await;
        while let Ok(command) = rx.try_recv() {
            assert!(matches!(command, ClientMessage::PlayerFace { .. }));
        }
        assert!(state
            .lock()
            .await
            .drain_agent_events()
            .iter()
            .any(|event| event.starts_with("[DoubleSlashFailed]")));
    }
}

#[tokio::test(start_paused = true)]
async fn double_slash_readiness_and_feedback_follow_server_events() {
    let (mut state, _rx) = test_state();
    let mut player = test_player(0.0, 0.0);
    player.class = CharacterClass::Rogue;
    state.self_player_id = Some(player.id);
    state.self_player = Some(player.clone());
    assert!(state.format_world_state().contains("equip a dagger"));
    state
        .self_equipped
        .insert(EquipSlot::MainHand, bag_item(1, "dagger", 1));
    state.push_event(ServerMessage::AbilityCooldowns {
        cooldowns: vec![
            AbilityTimer {
                ability: AbilityId::GuardianWard,
                remaining_ms: 45_000,
            },
            AbilityTimer {
                ability: AbilityId::DaggerDoubleSlash,
                remaining_ms: 7_000,
            },
        ],
    });
    assert!(state
        .format_world_state()
        .contains("Double Slash: ready in 7.0s"));
    state.push_event(ServerMessage::DaggerDoubleSlashStarted {
        player_id: 2.into(),
        monster_id: "first".into(),
        cooldown_ms: 10_000,
    });
    assert_eq!(state.double_slash_wait(), Duration::from_secs(7));
    let rejection = ServerMessage::DaggerDoubleSlashRejected {
        monster_id: "first".into(),
        reason: "cooldown".into(),
        cooldown_ms: 9_000,
    };
    let line = prompt::format_event(&state, &rejection).unwrap();
    assert!(line.contains("[DoubleSlashFailed]") && line.contains("cooldown"));
    state.push_event(rejection);
    assert_eq!(state.double_slash_wait(), Duration::from_secs(9));
    tokio::time::advance(Duration::from_secs(9)).await;
    assert!(state.format_world_state().contains("Double Slash: ready."));
    let skipped = ServerMessage::DaggerDoubleSlashSkipped {
        player_id: player.id,
        monster_id: "first".into(),
        strike: 2,
        reason: "out_of_range".into(),
    };
    let line = prompt::format_event(&state, &skipped).unwrap();
    assert!(line.contains("strike 2") && line.contains("out_of_range"));
    let started = ServerMessage::DaggerDoubleSlashStarted {
        player_id: player.id,
        monster_id: "first".into(),
        cooldown_ms: 10_000,
    };
    assert!(prompt::format_event(&state, &started)
        .unwrap()
        .contains("Strike results follow"));
    let hit = ServerMessage::PlayerAttacked {
        player_id: player.id,
        monster_id: "first".into(),
        hit: true,
        roll: 18,
        damage: 5,
        critical: false,
        ammo_item_def_id: None,
        dagger_strike: Some(1),
        charge: false,
        effective: false,
    };
    assert!(prompt::format_event(&state, &hit)
        .unwrap()
        .contains("Double Slash strike 1"));
}

#[tokio::test(start_paused = true)]
async fn failed_double_slash_dispatch_does_not_consume_attack_recovery() {
    let (state, rx) = combat_state();
    drop(rx);
    let mut state = state.lock().await;
    assert!(state
        .send_command(ClientMessage::UseAbility {
            ability: AbilityId::DaggerDoubleSlash,
            monster_id: Some("first".into()),
            target_player_id: None,
        })
        .await
        .is_err());
    assert!(state.player_attack_wait().is_zero());
    assert!(state.double_slash_wait().is_zero());
}

#[tokio::test(start_paused = true)]
async fn a_bow_without_arrows_refuses_the_attack_instead_of_sending_it() {
    let (state, mut rx) = combat_state();
    state
        .lock()
        .await
        .self_equipped
        .insert(EquipSlot::MainHand, bag_item(1, "bow", 1));
    let target = handle_response(
        &state,
        r#"{"actions":[{"type":"attack","monster_id":"first"}]}"#,
        &None,
        &None,
        false,
    )
    .await;
    assert!(target.is_none());
    assert!(!tick_combat(&state, "first", None).await);
    assert!(started_attacks(&mut rx).is_empty());
    let events = state.lock().await.drain_agent_events();
    assert!(
        events
            .iter()
            .any(|e| e.starts_with("[AttackRejected] first: out_of_ammo")),
        "{events:?}"
    );
    assert!(
        !events.iter().any(|e| e.starts_with("[NoResult]")),
        "{events:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn combat_ends_once_the_last_arrow_is_gone() {
    let (state, mut rx) = combat_state();
    {
        let mut s = state.lock().await;
        s.self_equipped
            .insert(EquipSlot::MainHand, bag_item(1, "bow", 1));
        s.self_bag = vec![bag_item(2, "iron_arrow", 1)];
    }
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);

    state
        .lock()
        .await
        .push_event(ServerMessage::InventoryUpdated {
            inventory: onlinerpg_shared::inventory::PlayerInventory {
                bag: Vec::new(),
                equipped: std::collections::HashMap::from([(
                    EquipSlot::MainHand,
                    bag_item(1, "bow", 1),
                )]),
                active_ammo: Some("iron_arrow".into()),
            },
        });
    assert!(!tick_combat(&state, "first", None).await);
    assert_eq!(stopped_attacks(&mut rx), [1]);
}

#[tokio::test(start_paused = true)]
async fn auto_attack_stops_immediately_when_monster_dies() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);

    state.lock().await.push_event(ServerMessage::MonsterDead {
        monster_id: "first".into(),
        dropped_weapon_item_def_id: None,
    });
    assert!(!tick_combat(&state, "first", None).await);
    assert_eq!(stopped_attacks(&mut rx), [1]);
}

async fn push_out_of_range_stop(
    state: &Arc<Mutex<SharedState>>,
    monster_id: &str,
    request_id: u32,
) {
    let mut s = state.lock().await;
    s.push_event(ServerMessage::PlayerAttackRejected {
        monster_id: monster_id.into(),
        reason: AttackRejectReason::OutOfRange,
    });
    s.push_event(ServerMessage::PlayerAttackStopped {
        monster_id: monster_id.into(),
        request_id,
    });
}

#[tokio::test(start_paused = true)]
async fn out_of_range_stop_retries_closer_and_gives_up_after_limit() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);

    for req_id in [1u32, 2] {
        push_out_of_range_stop(&state, "first", req_id).await;
        assert!(tick_combat(&state, "first", None).await);
        assert!(state.lock().await.retry_closer_for("first"));
        assert_eq!(started_attacks(&mut rx), [("first".into(), req_id + 1)]);
    }

    push_out_of_range_stop(&state, "first", 3).await;
    assert!(!tick_combat(&state, "first", None).await);
    assert!(started_attacks(&mut rx).is_empty());
}

#[tokio::test(start_paused = true)]
async fn landed_hit_resets_out_of_range_retries() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    started_attacks(&mut rx);

    push_out_of_range_stop(&state, "first", 1).await;
    assert!(tick_combat(&state, "first", None).await);
    assert!(state.lock().await.retry_closer_for("first"));

    let player_id = state.lock().await.self_player_id.unwrap();
    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerAttacked {
            player_id,
            monster_id: "first".into(),
            hit: true,
            roll: 15,
            damage: 4,
            critical: false,
            ammo_item_def_id: None,
            dagger_strike: None,
            charge: false,
            effective: false,
        });
    assert!(!state.lock().await.retry_closer_for("first"));
}

#[tokio::test(start_paused = true)]
async fn stale_stop_does_not_cancel_restarted_auto_attack_or_eat_its_rejection() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 1)]);

    push_out_of_range_stop(&state, "first", 1).await;
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 2)]);

    push_out_of_range_stop(&state, "first", 1).await;
    assert!(state.lock().await.is_auto_attacking("first"));

    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerAttackStopped {
            monster_id: "first".into(),
            request_id: 2,
        });
    assert!(tick_combat(&state, "first", None).await);
    assert_eq!(started_attacks(&mut rx), [("first".into(), 3)]);
}

#[tokio::test(start_paused = true)]
async fn server_stop_without_rejection_ends_combat() {
    let (state, mut rx) = combat_state();
    assert!(tick_combat(&state, "first", None).await);
    started_attacks(&mut rx);

    state
        .lock()
        .await
        .push_event(ServerMessage::PlayerAttackStopped {
            monster_id: "first".into(),
            request_id: 1,
        });
    assert!(!tick_combat(&state, "first", None).await);
    assert!(started_attacks(&mut rx).is_empty());
}

#[test]
fn default_attack_cooldown_matches_server_interval() {
    let (state, _rx) = test_state();
    assert_eq!(state.attack_cooldown, Duration::from_millis(1533));
    assert_eq!(combat::load_attack_cooldown(), Duration::from_millis(1533));
}
