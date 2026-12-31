use super::*;

#[tokio::test]
async fn nearby_meals_do_not_answer_our_actions() {
    let (mut s, _rx) = test_state();
    let mut me = test_player(0., 0.);
    me.name = "Miriel".into();
    s.self_player = Some(me);
    let meal = |name: &str| ServerMessage::SystemMessage {
        message: format!("{name} ate Bread."),
        localization: Some(
            onlinerpg_shared::messages::LocalizedMessage::new("server.playerAte")
                .with_param("name", name)
                .with_param("item", "bread"),
        ),
    };
    assert_eq!(s.push_event(meal("Jake")), EventUrgency::Noise);
    assert_eq!(s.system_message_replies, 0);
    s.push_event(meal("Miriel"));
    assert_eq!(s.system_message_replies, 1);
}

#[tokio::test(start_paused = true)]
async fn schedule_combat_survives_event_drains_and_expires_when_fighting_stops() {
    let (mut s, _rx) = test_state();
    let mut me = test_player(0.0, 0.0);
    me.is_official_npc = true;
    let id = me.id;
    s.self_player_id = Some(id);
    s.self_player = Some(me.clone());
    let attack = |player_id, monster_id: &str| ServerMessage::PlayerAttacked {
        player_id,
        monster_id: monster_id.into(),
        hit: false,
        roll: 1,
        damage: 0,
        critical: false,
        ammo_item_def_id: None,
        dagger_strike: None,
        charge: false,
        effective: false,
    };
    s.push_event(attack(PlayerId::from(id.get() + 1), "m_other"));
    assert!(!s.schedule_combat_active());
    s.push_event(attack(id, "m21"));
    s.drain_events();
    assert!(s.schedule_combat_active());
    tokio::time::advance(std::time::Duration::from_secs(9)).await;
    s.push_event(attack(id, "m22"));
    s.push_event(ServerMessage::MonsterDead {
        monster_id: "m21".into(),
        dropped_weapon_item_def_id: None,
    });
    assert!(s.schedule_combat_active());
    tokio::time::advance(std::time::Duration::from_secs(9)).await;
    assert!(s.schedule_combat_active());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    assert!(!s.schedule_combat_active());
    s.push_event(attack(id, "m23"));
    assert!(s.schedule_combat_active());
    s.push_event(ServerMessage::PlayerRespawned { player: me });
    assert!(!s.schedule_combat_active());
}
use onlinerpg_shared::messages::SkillVictim;

#[test]
fn mana_updates_are_tracked_at_zero_and_cleared_on_character_change() {
    let (mut state, _rx) = test_state();
    state.push_event(ServerMessage::ManaUpdate {
        mana: 0,
        max_mana: 15,
    });
    assert_eq!(state.self_mana, Some((0, 15)));
    assert!(state.format_world_state().contains("MP: 0/15"));
    state.push_event(ServerMessage::JoinSuccess {
        player: test_player(0.0, 0.0),
        is_admin: false,
    });
    assert_eq!(state.self_mana, None);
    state.push_event(ServerMessage::ManaUpdate {
        mana: 7,
        max_mana: 17,
    });
    assert_eq!(state.self_mana, Some((7, 17)));
}

/// A self-teleport must resync position, rotation AND floor, or the client
/// keeps walking from the stale spot and drags the character back.
#[test]
fn a_self_teleport_resyncs_position_and_floor() {
    let (mut s, _rx) = test_state();
    let me = test_player(-1464.5, 4690.5);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_floor_level = -5;

    s.push_event(ServerMessage::PlayerTeleported {
        player_id: PlayerId::from(1),
        position: p(-1456.0, 1.2, 4735.0),
        rotation: 2.5,
        floor_level: 0,
    });

    assert_eq!(
        s.self_floor_level, 0,
        "teleport must clear the stale dungeon floor"
    );
    let now = s.self_player.as_ref().unwrap();
    assert_eq!(now.position.x, -1456.0);
    assert_eq!(now.position.z, 4735.0);
    assert_eq!(now.rotation, 2.5);
    assert_eq!(now.floor_level, 0);
    assert_eq!(
        s.relocations, 1,
        "teleport must abandon any in-flight walk, without resuming its previous walk"
    );
}

/// A respawn relocates us the same way, just via its own message.
#[test]
fn a_self_respawn_resyncs_position_and_floor() {
    let (mut s, _rx) = test_state();
    let me = test_player(-1464.5, 4690.5);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.self_floor_level = -5;

    let mut revived = test_player(-1475.0, 4742.0);
    revived.floor_level = 0;
    s.push_event(ServerMessage::PlayerRespawned { player: revived });

    assert_eq!(s.self_floor_level, 0);
    let now = s.self_player.as_ref().unwrap();
    assert_eq!(now.position.x, -1475.0);
    assert_eq!(now.floor_level, 0);
    assert_eq!(s.relocations, 1);
}

/// Someone else's teleport moves their tracked entry, not ours: mixing the
/// two would have us chase a neighbour's destination.
#[test]
fn a_neighbours_teleport_only_moves_their_entry() {
    let (mut s, _rx) = test_state();
    let me = test_player(-1464.5, 4690.5);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);

    let mut them = test_player(-1460.0, 4695.0);
    them.id = PlayerId::from(2);
    s.nearby_players.insert(them.id, them);

    s.push_event(ServerMessage::PlayerTeleported {
        player_id: PlayerId::from(2),
        position: p(-1456.0, 1.2, 4735.0),
        rotation: 0.0,
        floor_level: -3,
    });

    let them = &s.nearby_players[&PlayerId::from(2)];
    assert_eq!(them.position.x, -1456.0);
    assert_eq!(them.floor_level, -3);
    assert_eq!(s.self_player.as_ref().unwrap().position.x, -1464.5);
    assert_eq!(s.self_floor_level, 0);
    assert_eq!(
        s.relocations, 0,
        "a neighbour's teleport must not abandon our path"
    );
}

/// A catch past the carry limit lands at our feet; the prompt must not
/// claim it is in the bag, or the model tries to `use` a pouch it lacks.
#[test]
fn a_catch_that_slipped_to_the_ground_is_not_reported_as_bagged() {
    use onlinerpg_shared::fishing::FishingOutcome;
    let (mut s, _rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));
    let caught = || ServerMessage::FishingEnded {
        player_id: PlayerId::from(1),
        outcome: FishingOutcome::Caught {
            item_def_id: "sunken_coin_pouch".into(),
            size_cm: 12,
            trophy: false,
        },
    };

    s.push_event(caught());
    assert!(!s.catch_slipped);
    assert!(s
        .drain_events()
        .iter()
        .any(|m| matches!(m, ServerMessage::FishingEnded { .. })));

    s.set_self_fishing(true);
    s.push_event(ServerMessage::GroundItemSpawned {
        item: dropped_item(9, "sunken_coin_pouch", 0.0, 0.0, PlayerId::from(1)),
    });
    s.push_event(caught());
    assert!(s.catch_slipped);
    assert!(!s
        .drain_events()
        .iter()
        .any(|m| matches!(m, ServerMessage::FishingEnded { .. })));
    let notes = s.drain_agent_events();
    assert!(
        notes
            .iter()
            .any(|n| n.contains("sunken_coin_pouch") && n.contains("slipped to the ground")),
        "{notes:?}"
    );
}

/// The agent must not out-reflex a player at the same rod: the hook goes out
/// a human reaction later, not on the packet that carried the bite.
#[tokio::test(start_paused = true)]
async fn a_bite_is_hooked_after_a_human_delay() {
    use onlinerpg_shared::fishing::HOOK_REACTION_MS;
    let (mut s, mut rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));

    let t0 = tokio::time::Instant::now();
    s.push_event(ServerMessage::FishingBite {
        player_id: PlayerId::from(1),
    });
    assert!(rx.try_recv().is_err(), "the hook must not go out instantly");

    match rx.recv().await {
        Some(ClientMessage::FishingRespond { action }) => {
            assert_eq!(action, onlinerpg_shared::fishing::FishingAction::Hook)
        }
        other => panic!("expected a delayed hook, got {other:?}"),
    }
    let waited = t0.elapsed().as_millis() as u64;
    assert!(
        HOOK_REACTION_MS.contains(&waited),
        "hooked after {waited}ms, outside human range"
    );
}

/// A reaction still in the air when the session ends must never reach the
/// wire: the server reads a stray response during the next cast as the angler
/// yanking the rod, and the fish is gone.
#[tokio::test(start_paused = true)]
async fn the_session_ending_cancels_a_reaction_in_flight() {
    let (mut s, mut rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));

    s.push_event(ServerMessage::FishingBite {
        player_id: PlayerId::from(1),
    });
    s.push_event(ServerMessage::FishingEnded {
        player_id: PlayerId::from(1),
        outcome: onlinerpg_shared::fishing::FishingOutcome::Escaped(
            onlinerpg_shared::fishing::FishingEscape::LineSnapped,
        ),
    });

    tokio::time::sleep(std::time::Duration::from_millis(
        onlinerpg_shared::fishing::HOOK_REACTION_MS.end() + 1,
    ))
    .await;
    assert!(rx.try_recv().is_err(), "the stale hook must be cancelled");
}

/// One hand, one answer: a beat that lands mid-reaction is missed, and the
/// stance it would have taken is not recorded as if it had been sent.
#[tokio::test(start_paused = true)]
async fn a_beat_during_the_reaction_is_missed() {
    use onlinerpg_shared::fishing::{FishState, FishingAction};
    let (mut s, mut rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));
    let beat = |tension_pct| ServerMessage::FishingFight {
        player_id: PlayerId::from(1),
        bobber: p(0.0, 0.0, 0.0),
        fish_state: FishState::Resting,
        stance: FishingAction::Hold,
        tension_pct,
        stamina_pct: 50,
        trophy: false,
    };

    s.push_event(beat(20));
    assert_eq!(s.fishing_stance, Some(FishingAction::Reel));
    s.push_event(beat(90));
    assert_eq!(
        s.fishing_stance,
        Some(FishingAction::Reel),
        "the gauge went red mid-reaction; the next beat answers it, not this one"
    );

    match rx.recv().await {
        Some(ClientMessage::FishingRespond { action }) => assert_eq!(action, FishingAction::Reel),
        other => panic!("expected the first stance, got {other:?}"),
    }
    assert!(rx.try_recv().is_err(), "only one answer may be in flight");
}

/// Another player's FishingEnded renders no prompt line, and the driver
/// submits a prompt whenever the buffer is non-empty, so a spectator ending
/// must neither wake the LLM nor buffer; our own stays urgent.
#[test]
fn fishing_ended_buffers_only_own_outcome() {
    let (mut s, _rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));
    let ended = |id: u64| ServerMessage::FishingEnded {
        player_id: PlayerId::from(id),
        outcome: onlinerpg_shared::fishing::FishingOutcome::Escaped(
            onlinerpg_shared::fishing::FishingEscape::LineSnapped,
        ),
    };
    let line = crate::driver::format_event(&s, &ended(1)).unwrap();
    assert!(line.contains("tension snapped the line"));
    assert_eq!(line.lines().count(), 1);
    assert_eq!(s.push_event(ended(2)), EventUrgency::Noise);
    assert!(s.events.is_empty(), "spectator ending must not buffer");
    assert_eq!(s.push_event(ended(1)), EventUrgency::Urgent);
    assert_eq!(s.events.len(), 1, "own ending must reach the prompt");
    assert!(!s.take_live_wake(), "our own catch is not a live exchange");
}

#[test]
fn a_monster_hitting_a_nearby_player_is_a_live_wake() {
    let mut s = chat_state();
    s.push_event(ServerMessage::MonsterAttackedPlayer {
        monster_id: "m1".into(),
        player_id: PlayerId::from(2),
        hit: true,
        roll: 15,
        damage: 3,
        current_health: 10,
        ranged: false,
    });
    assert!(s.take_live_wake());
    s.push_ambient_event("[Schedule] The bell rings.".into());
    assert!(!s.take_live_wake());
}

#[test]
fn party_positions_do_not_wake_the_llm() {
    let (mut s, _rx) = test_state();
    let positions = ServerMessage::PartyPositions {
        members: Vec::new(),
    };
    assert_eq!(s.classify_event(&positions), EventUrgency::Noise);
    s.push_event(positions);
    assert!(s.events.is_empty());
}

#[test]
fn dance_beats_neither_wake_nor_buffer() {
    let (mut s, _rx) = test_state();
    let beat = ServerMessage::PlayerDanceSync {
        player_id: PlayerId::from(2),
        elapsed_secs: 1.0,
    };
    assert_eq!(s.push_event(beat), EventUrgency::Noise);
    assert!(s.events.is_empty());
}

/// An invalid_target rejection is the server saying the monster does not
/// exist; the stale entry must leave the list instead of being offered
/// to the LLM again next turn.
#[test]
fn invalid_target_rejection_drops_the_ghost_monster() {
    let (mut s, _rx) = test_state();
    s.nearby_monsters
        .insert("m_ghost".into(), monster("m_ghost"));
    s.push_event(ServerMessage::PlayerAttackRejected {
        monster_id: "m_ghost".into(),
        reason: onlinerpg_shared::AttackRejectReason::InvalidTarget,
    });
    assert!(!s.nearby_monsters.contains_key("m_ghost"));
    // Out-of-range rejections say nothing about existence.
    s.nearby_monsters.insert("m_far".into(), monster("m_far"));
    s.push_event(ServerMessage::PlayerAttackRejected {
        monster_id: "m_far".into(),
        reason: onlinerpg_shared::AttackRejectReason::OutOfRange,
    });
    assert!(s.nearby_monsters.contains_key("m_far"));
}

#[test]
fn quiet_grazers_get_no_sighting_event_but_hunters_do() {
    let (mut s, _rx) = test_state();
    s.self_player = Some(test_player(0.0, 0.0));
    let mut wolf = monster("m_wolf");
    wolf.aggressive = true;
    wolf.position = p(10.0, 0.0, 0.0);
    let mut slime = monster("m_slime");
    slime.position = p(-10.0, 0.0, 0.0);
    s.nearby_monsters.insert("m_wolf".into(), wolf);
    s.nearby_monsters.insert("m_slime".into(), slime);

    s.check_sightings();

    let sighted: Vec<&str> = s
        .agent_events
        .iter()
        .filter(|e| e.starts_with("[Sighted]"))
        .map(|line| line.text.as_str())
        .collect();
    assert_eq!(sighted.len(), 1, "only the aggressive monster: {sighted:?}");
    assert!(sighted[0].contains("m_wolf"));
    assert!(
        sighted[0].contains("at (10, 0), 10m east"),
        "sighting must carry coordinates and bearing: {}",
        sighted[0]
    );
}

/// A fresh drop (monster loot, chest ejection) arrives as
/// GroundItemSpawned; it must fire its sighting right away, not wait for
/// the next move to trigger a re-check.
#[test]
fn a_fresh_drop_is_sighted_immediately() {
    let (mut s, _rx) = test_state();
    s.self_player = Some(test_player(0.0, 0.0));
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(77, "goblin_sword", 8.0, 0.0, 0),
    });
    assert!(
        s.agent_events
            .iter()
            .any(|e| e.starts_with("[Sighted]") && e.contains("goblin_sword")),
        "events: {:?}",
        s.agent_events
    );
}

#[test]
fn sighted_loot_distance_updates_to_current_player_position_on_drain() {
    let (mut s, _rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    s.push_event(ServerMessage::GroundItemSpawned {
        item: ground_item(77, "goblin_sword", 2.0, 2.0, 0),
    });
    assert!(
        s.agent_events
            .iter()
            .any(|e| e.contains("goblin_sword [id 77]") && e.contains("3m southeast")),
        "initial sighting: {:?}",
        s.agent_events
    );
    s.self_player.as_mut().unwrap().position = p(-15.0, 0.0, 2.0);
    let drained = s.drain_agent_events();
    assert!(
        drained
            .iter()
            .any(|e| e.contains("goblin_sword [id 77]") && e.contains("17m east")),
        "drained sighting must use current player position: {drained:?}"
    );
}

/// Monster damage arrives only via MonsterAttackedPlayer, MonsterSkillStruck
/// and PlayerDead; each must land in the local health mirrors, or a dead body
/// reads as alive to everything gated on it (auto-respawn, own-monster
/// targeting).
#[test]
fn monster_damage_and_death_update_local_health() {
    let (mut s, _rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut neighbour = test_player(5.0, 5.0);
    neighbour.id = PlayerId::from(2);
    s.nearby_players.insert(neighbour.id, neighbour);

    s.push_event(ServerMessage::MonsterAttackedPlayer {
        monster_id: "m1".to_string(),
        player_id: PlayerId::from(1),
        hit: true,
        roll: 18,
        damage: 7,
        current_health: 3,
        ranged: false,
    });
    assert_eq!(s.self_player.as_ref().unwrap().health, 3);

    s.push_event(ServerMessage::MonsterAttackedPlayer {
        monster_id: "m1".to_string(),
        player_id: PlayerId::from(2),
        hit: true,
        roll: 18,
        damage: 6,
        current_health: 4,
        ranged: false,
    });
    assert_eq!(s.nearby_players[&PlayerId::from(2)].health, 4);

    s.push_event(ServerMessage::MonsterSkillStruck {
        monster_id: "m1".to_string(),
        skill: onlinerpg_shared::monster_ai::MonsterSkillId::EarthRoar,
        burn: false,
        victims: vec![
            SkillVictim {
                player_id: PlayerId::from(1),
                damage: 165,
                current_health: 2,
            },
            SkillVictim {
                player_id: PlayerId::from(2),
                damage: 165,
                current_health: 1,
            },
        ],
    });
    assert_eq!(s.self_player.as_ref().unwrap().health, 2);
    assert_eq!(s.nearby_players[&PlayerId::from(2)].health, 1);

    s.push_event(ServerMessage::PlayerDead {
        player_id: PlayerId::from(1),
    });
    assert_eq!(s.self_player.as_ref().unwrap().health, 0);

    s.push_event(ServerMessage::PlayerDead {
        player_id: PlayerId::from(2),
    });
    assert_eq!(s.nearby_players[&PlayerId::from(2)].health, 0);
}

/// The server's sick-bed notice queues a visit; a respawn alone does not.
#[test]
fn a_sickbed_notice_records_the_bed_for_the_sickroom_visit() {
    let (mut s, _rx) = test_state();
    let me = test_player(-1450.0, 4753.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);

    let mut woken = test_player(-1445.6, 4754.0);
    woken.id = PlayerId::from(7);
    woken.name = "Hero".to_string();
    woken.floor_level = 1;
    woken.object_id = Some(53);
    s.push_event(ServerMessage::PlayerRespawned {
        player: woken.clone(),
    });
    assert!(s.drain_sickbed_guests().is_empty());
    assert!(!s.nearby_players.contains_key(&woken.id));

    s.push_event(ServerMessage::SickBedGuest {
        player_id: woken.id,
        name: "Hero".to_string(),
        bed_id: 53,
        estate_id: None,
    });
    assert_eq!(
        s.drain_sickbed_guests(),
        vec![BedGuest {
            player_id: woken.id,
            name: "Hero".into(),
            bed_id: 53
        }]
    );
    assert!(s.drain_sickbed_guests().is_empty(), "drain must consume");

    // A dispatched maid's estate cots queue apart from the inn's beds.
    s.push_event(ServerMessage::SickBedGuest {
        player_id: woken.id,
        name: "Hero".to_string(),
        bed_id: 9,
        estate_id: Some(4),
    });
    assert!(s.drain_sickbed_guests().is_empty());
    assert_eq!(
        s.estate_cot_guests.pop_front(),
        Some(BedGuest {
            player_id: woken.id,
            name: "Hero".into(),
            bed_id: 9
        })
    );
}

#[test]
fn an_npc_taking_a_seat_counts_as_a_guest() {
    let (mut s, _rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));
    let mut rica = test_player(-1450.0, 4750.0);
    rica.id = PlayerId::from(2);
    rica.is_official_npc = true;
    let position = rica.position;
    s.nearby_players.insert(rica.id, rica);

    s.push_event(ServerMessage::PlayerInteractionChanged {
        position,
        rotation: 0.0,
        floor_level: 0,
        player_id: PlayerId::from(2),
        object_type: Some(SIT_OBJECT_TYPE.to_string()),
        object_id: Some(39),
    });
    assert_eq!(s.drain_recent_seatings(), vec![PlayerId::from(2)]);

    // A re-broadcast of the same pose must not summon her again.
    s.push_event(ServerMessage::PlayerInteractionChanged {
        position,
        rotation: 0.0,
        floor_level: 0,
        player_id: PlayerId::from(2),
        object_type: Some(SIT_OBJECT_TYPE.to_string()),
        object_id: Some(39),
    });
    assert!(s.drain_recent_seatings().is_empty());
}

#[test]
fn getting_up_from_a_chair_is_queued_with_whether_the_look_changed_while_seated() {
    let (mut s, _rx) = test_state();
    s.self_player_id = Some(PlayerId::from(1));
    let mut customer = test_player(1.0, 0.0);
    customer.id = PlayerId::from(2);
    let position = customer.position;
    s.nearby_players.insert(customer.id, customer);
    let pose = |object_type: Option<&str>| ServerMessage::PlayerInteractionChanged {
        position,
        rotation: 0.0,
        floor_level: 0,
        player_id: PlayerId::from(2),
        object_type: object_type.map(str::to_string),
        object_id: object_type.map(|_| 156),
    };
    let restyle = ServerMessage::PlayerAppearanceChanged {
        player_id: PlayerId::from(2),
        appearance: Default::default(),
    };

    s.push_event(pose(Some(SIT_OBJECT_TYPE)));
    s.push_event(pose(None));
    // A new look while standing does not count towards the next sitting.
    s.push_event(restyle.clone());
    s.push_event(pose(Some(SIT_OBJECT_TYPE)));
    s.push_event(pose(None));
    s.push_event(pose(Some(SIT_OBJECT_TYPE)));
    s.push_event(restyle);
    s.push_event(pose(None));
    s.push_event(pose(None));
    assert_eq!(
        s.drain_recent_risings(),
        vec![
            (PlayerId::from(2), false),
            (PlayerId::from(2), false),
            (PlayerId::from(2), true)
        ]
    );
}

fn chat_state() -> SharedState {
    let (mut s, _rx) = test_state();
    let mut me = test_player(0.0, 0.0);
    me.name = "Miriel".into();
    s.self_player_id = Some(me.id);
    s.self_player = Some(me);
    let mut player = test_player(2.0, 0.0);
    player.id = PlayerId::from(2);
    player.name = "Guest".into();
    s.nearby_players.insert(player.id, player);
    s
}

fn chat(message: &str) -> ServerMessage {
    ServerMessage::ChatMessage {
        player_id: PlayerId::from(2),
        message: message.into(),
    }
}

#[tokio::test(start_paused = true)]
async fn only_stale_routine_events_retire_at_sixty_seconds() {
    let mut s = chat_state();
    s.push_event(chat("old conversation"));
    s.push_ambient_event("[PlayerNearby] old".into());
    s.push_agent_event("old result".into());
    s.push_event(chat("Miriel!"));
    s.push_urgent_event_quiet("trade".into());
    tokio::time::advance(std::time::Duration::from_secs(59)).await;
    s.push_event(chat("new conversation"));
    s.push_ambient_event("[PlayerNearby] new".into());
    s.expire_routine_events();
    assert_eq!(s.pending_chat().len(), 3);
    assert!(s.action_result_pending());
    tokio::time::advance(std::time::Duration::from_secs(1)).await;
    s.expire_routine_events();
    assert!(!s.action_result_pending());
    assert_eq!(s.pending_event_urgency(), Some(EventUrgency::Urgent));
    assert_eq!(s.drain_events().len(), 2);
    assert_eq!(s.drain_agent_events(), ["trade", "[PlayerNearby] new"]);
    assert!(s.chat_history()[0].contains("old conversation"));
    assert_eq!(s.pending_chat().len(), 2);
    assert!(s.pending_chat()[0].contains("Miriel!"));
    assert!(s.pending_chat()[1].contains("new conversation"));
    assert_eq!(s.pending_event_urgency(), None);
}

#[test]
fn ambient_chat_is_kept_and_wakes_a_routine_turn() {
    let mut s = chat_state();
    assert_eq!(
        s.push_event(chat("Where can I buy a bow?")),
        EventUrgency::Routine
    );
    assert_eq!(s.take_wake_urgency(), EventUrgency::Routine);
    assert_eq!(s.pending_event_urgency(), Some(EventUrgency::Routine));
    assert_eq!(s.drain_events().len(), 1);
    assert!(s.pending_chat()[0].contains("Guest: Where can I buy a bow?"));
    s.nearby_players.clear();
    s.finish_conversation();
    assert!(s.chat_history()[0].contains("Guest:"));
    assert!(s.pending_chat().is_empty());
}

#[test]
fn chat_does_not_carry_through_house_walls() {
    use onlinerpg_shared::housing::RoomType;

    let guest = PlayerId::from(2);
    let mut s = chat_state();
    {
        let mut world = s.world_cache.write().unwrap();
        for (id, x) in [("chapel", -2.0), ("inn", 20.0)] {
            world.add_house(house(
                id,
                p(x, 0.0, -2.0),
                vec![room(0, 0, RoomType::default())],
            ));
        }
    }
    assert_eq!(s.push_event(chat("Miriel!")), EventUrgency::Urgent);
    assert_eq!(s.pending_chat().len(), 1);
    s.drain_events();

    for x in [10.0, 21.0] {
        s.nearby_players.get_mut(&guest).unwrap().position.x = x;
        assert_eq!(s.push_event(chat("Miriel!")), EventUrgency::Noise, "{x}");
        assert_eq!(s.pending_chat().len(), 1);
        assert_eq!(s.pending_event_urgency(), None);
    }

    s.self_player.as_mut().unwrap().position.x = 10.0;
    s.nearby_players.get_mut(&guest).unwrap().position.x = 1.0;
    assert_eq!(s.push_event(chat("Miriel!")), EventUrgency::Noise);
    assert_eq!(s.pending_chat().len(), 1);

    s.nearby_players.get_mut(&guest).unwrap().position.x = 12.0;
    assert_eq!(s.push_event(chat("Miriel!")), EventUrgency::Urgent);
    s.push_event(ServerMessage::ChatMessage {
        player_id: s.self_player_id.unwrap(),
        message: "Welcome".into(),
    });
    assert_eq!(s.pending_chat().len(), 3);
}

#[test]
fn players_outside_the_house_go_unnoticed_until_they_step_in() {
    use onlinerpg_shared::housing::RoomType;

    let guest = PlayerId::from(2);
    let mut s = chat_state();
    s.world_cache.write().unwrap().add_house(house(
        "shop",
        p(-2.0, 0.0, -2.0),
        vec![room(0, 0, RoomType::default())],
    ));
    let mut outside = s.nearby_players.remove(&guest).unwrap();
    outside.position.x = 10.0;

    let appeared = ServerMessage::PlayerAppeared {
        player: outside.clone(),
    };
    assert_eq!(s.push_event(appeared), EventUrgency::Noise);
    assert!(s.drain_events().is_empty());
    assert!(s.drain_agent_events().is_empty());
    assert!(!s.format_world_state().contains("Guest"));
    assert!(!s.has_nearby_human_players());

    s.push_event(ServerMessage::PlayerMoved {
        player_id: guest,
        position: p(2.0, 0.0, 0.0),
        rotation: 0.0,
        floor_level: 0,
        sprinting: false,
    });
    let events = s.drain_agent_events();
    assert!(
        events.iter().any(|e| e.starts_with("[PlayerNearby] Guest")),
        "{events:?}"
    );
    assert!(s.format_world_state().contains("Player: Guest"));
    s.drain_events();

    s.nearby_players.get_mut(&guest).unwrap().position.x = 10.0;
    assert_eq!(
        s.push_event(ServerMessage::PlayerDisappeared { player_id: guest }),
        EventUrgency::Noise
    );
    assert!(s.drain_events().is_empty());
}

#[test]
fn small_talk_carries_ten_metres_and_a_named_line_carries_all_the_way() {
    let mut s = chat_state();
    let guest = PlayerId::from(2);
    s.nearby_players.get_mut(&guest).unwrap().position.x = SMALL_TALK_RADIUS;
    assert_eq!(s.push_event(chat("Nice day")), EventUrgency::Routine);
    s.drain_events();

    s.nearby_players.get_mut(&guest).unwrap().position.x = SMALL_TALK_RADIUS + 1.0;
    assert_eq!(s.push_event(chat("Nice day")), EventUrgency::Noise);
    assert_eq!(s.pending_chat().len(), 1);
    assert_eq!(s.pending_event_urgency(), None);

    s.nearby_players.get_mut(&guest).unwrap().position.x = EVENT_DELIVERY_RADIUS;
    assert_eq!(s.push_event(chat("Miriel, nice day")), EventUrgency::Urgent);
    assert_eq!(s.pending_chat().len(), 2);
}

#[test]
fn a_shout_is_remembered_but_wakes_only_the_one_it_names() {
    let shout = |from: &str, message: &str| ServerMessage::ShoutMessage {
        player_id: PlayerId::from(9),
        from: from.into(),
        from_family: None,
        message: message.into(),
    };
    let mut s = chat_state();
    assert_eq!(
        s.push_event(shout("Far", "anyone there")),
        EventUrgency::Noise
    );
    assert_eq!(s.pending_event_urgency(), None);
    assert!(s.pending_chat()[0].contains("[Shout] Far: anyone there"));
    assert_eq!(
        s.push_event(shout("Far", "Miriel, come")),
        EventUrgency::Urgent
    );
    assert_eq!(
        s.push_event(shout("Miriel", "Miriel here")),
        EventUrgency::Noise
    );
}

#[test]
fn addressed_chat_wakes_with_english_or_korean_names() {
    for text in ["MIRIEL, hello", "미리엘님 두 개 주세요", "@Miriel hello"] {
        let mut s = chat_state();
        assert_eq!(s.push_event(chat(text)), EventUrgency::Urgent, "{text}");
        assert_eq!(s.take_wake_urgency(), EventUrgency::Urgent);
        assert_eq!(s.pending_event_urgency(), Some(EventUrgency::Urgent));
    }
    for text in ["Mirielle said hello", "notMiriel", "other_Miriel"] {
        let mut s = chat_state();
        assert_eq!(s.push_event(chat(text)), EventUrgency::Routine, "{text}");
    }
}

#[test]
fn active_distant_chat_wakes_the_npc_but_self_chat_does_not() {
    let mut s = chat_state();
    s.nearby_players
        .get_mut(&PlayerId::from(2))
        .unwrap()
        .position
        .x = EVENT_DELIVERY_RADIUS + 1.0;
    assert_eq!(s.push_event(chat("Miriel!")), EventUrgency::Urgent);
    assert!(!s.pending_chat().is_empty());
    s.drain_events();
    assert_eq!(
        s.push_event(ServerMessage::ChatMessage {
            player_id: s.self_player_id.unwrap(),
            message: "I am Miriel".into(),
        }),
        EventUrgency::Noise
    );
    assert_eq!(s.pending_event_urgency(), None);
}

#[test]
fn npc_conversation_only_wakes_during_a_meeting() {
    let mut s = chat_state();
    s.nearby_players
        .get_mut(&PlayerId::from(2))
        .unwrap()
        .is_official_npc = true;
    assert_eq!(s.push_event(chat("Miriel, hello")), EventUrgency::Noise);
    s.enter_meeting(false);
    assert_eq!(
        s.push_event(chat("What about prices?")),
        EventUrgency::Urgent
    );
}

#[test]
fn whispers_stay_urgent_and_background_chat_wakes_as_routine() {
    use crate::llm_scheduler::{LlmPriority, RequestPriority};
    let mut s = chat_state();
    s.queued_llm_priority = Some(RequestPriority::new(LlmPriority::Routine));
    s.push_event(chat("hello everyone"));
    assert_eq!(s.take_wake_urgency(), EventUrgency::Routine);
    s.push_event(ServerMessage::WhisperMessage {
        from: "Guest".into(),
        to: "Miriel".into(),
        message: "Two please".into(),
        from_family: None,
        to_family: None,
    });
    assert_eq!(s.take_wake_urgency(), EventUrgency::Urgent);
    assert!(s
        .pending_chat()
        .iter()
        .any(|line| line.contains("Two please")));
}

#[test]
fn defeat_requests_respawn_options_formats_nearby_and_clears_on_respawn() {
    use onlinerpg_shared::respawn::NearbyShelter;
    let (mut s, _rx) = test_state();
    let me = test_player(-1066.0, 3959.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me.clone());

    s.push_event(ServerMessage::PlayerHealthUpdate {
        player_id: me.id,
        health: 0,
        max_health: me.max_health,
    });
    assert!(matches!(
        s.drain_pending_commands().as_slice(),
        [ClientMessage::RequestRespawnOptions]
    ));

    s.push_event(ServerMessage::RespawnOptions {
        estate: false,
        family_seat: false,
        nearby: Some(NearbyShelter {
            estate_id: 2,
            name: "jake5".into(),
            distance_m: 12.4,
        }),
        estate_maid: false,
        family_seat_maid: false,
        nearby_maid: true,
    });

    let summary = s.format_world_state();
    assert!(
        summary.contains("\"nearby\" (jake5's shelter, 12m, maid on shift)"),
        "expected nearby shelter in world state: {summary}"
    );

    let mut revived = test_player(-1066.0, 3959.0);
    revived.health = revived.max_health;
    s.push_event(ServerMessage::PlayerRespawned { player: revived });
    assert!(s.respawn_options.is_none());
}

#[test]
fn maid_roster_and_contracts_report_wages_fees_and_escrow() {
    use onlinerpg_shared::maid::{
        MaidContractView, MaidOfferView, MaidRecord, MaidRosterEntry, MaidShift,
    };

    let (mut s, _rx) = test_state();
    s.push_event(ServerMessage::MaidRoster {
        npc_player_id: PlayerId::from(5),
        entries: vec![
            MaidRosterEntry {
                character_id: 10,
                name: "Bina".into(),
                level: 4,
                female: true,
                intro: "Swift service".into(),
                record: MaidRecord {
                    shifts: 12,
                    absent: 0,
                    guests: 20,
                    served: 19,
                    ended_by_owner: 0,
                },
                official: true,
                hired: None,
            },
            MaidRosterEntry {
                character_id: 11,
                name: "Nora".into(),
                level: 6,
                female: true,
                intro: "Here to help".into(),
                record: MaidRecord {
                    shifts: 3,
                    absent: 0,
                    guests: 5,
                    served: 5,
                    ended_by_owner: 0,
                },
                official: false,
                hired: Some(MaidShift::Night),
            },
        ],
        intro: Some("Available".into()),
        offers: vec![MaidOfferView {
            offer_id: 42,
            estate_name: "Oak House".into(),
            owner_name: "jake5".into(),
            shift: MaidShift::Day,
            days: 3,
        }],
        contracts: vec![MaidContractView {
            contract_id: 99,
            estate_name: "Oak House".into(),
            owner_name: "jake5".into(),
            maid_name: "Bina".into(),
            official: true,
            as_owner: true,
            shift: MaidShift::Day,
            days: 5,
            shifts_done: 2,
            escrow: 3_000,
            paid: 2_000,
        }],
        owns_estate: true,
    });

    assert_eq!(s.maid_replies, 1);
    assert_eq!(s.maid_contract, Some(99));
    let events = s.drain_agent_events();
    assert_eq!(events.len(), 1);
    let line = &events[0];
    assert!(
        line.contains("Bina [office] Lv.4 (10s/shift, max 10d;"),
        "{line}"
    );
    assert!(
        line.contains("Nora Lv.6 (2g/shift (+10% fee = 2g 20s/shift), max 30d;"),
        "{line}"
    );
    assert!(
        line.contains("Office maids earn 10s/shift (max 10 days, no fee). Player applicants earn 2g/shift (max 30 days, +10% office fee = 2g 20s/shift)."),
        "{line}"
    );
    assert!(
        line.contains("Offer #42: Oak House (jake5), Day shift, 3 days (pay 6g)"),
        "{line}"
    );
    assert!(
        line.contains("Contract #99 (maid Bina) at Oak House: Day shift, 2/5 shifts worked, paid 20s, 30s left in escrow."),
        "{line}"
    );

    s.push_event(ServerMessage::MaidRoster {
        npc_player_id: PlayerId::from(5),
        entries: vec![],
        intro: None,
        offers: vec![],
        contracts: vec![],
        owns_estate: false,
    });
    assert_eq!(s.maid_replies, 2);
    assert_eq!(s.maid_contract, None);
    s.drain_agent_events();

    s.push_event(ServerMessage::MaidContracts { contracts: vec![] });
    assert_eq!(s.maid_replies, 3);
    assert_eq!(s.maid_contract, None);
    let events = s.drain_agent_events();
    assert_eq!(events, vec!["[Maid] No active maid contracts."]);
}

#[test]
fn land_account_state_formats_treasury_tax_overdue_and_error() {
    use onlinerpg_shared::GameDateTime;

    let (mut s, _rx) = test_state();
    let due = GameDateTime {
        year: 3,
        month: 4,
        day: 12,
        hour: 9,
        minute: 30,
    };
    let msg = |treasury,
               plots,
               monthly_tax,
               next_tax,
               due_in_seconds,
               missed,
               recovery_cost,
               free_months,
               error: Option<&str>| ServerMessage::LandAccountState {
        merchant_player_id: PlayerId::from(19),
        treasury,
        plots,
        monthly_tax,
        next_tax,
        next_due: due.clone(),
        due_in_seconds,
        missed,
        recovery_cost,
        free_months,
        error: error.map(str::to_string),
    };

    s.push_event(msg(0, 0, 0, 0, 0, 0, 0, 0, None));
    assert_eq!(s.land_account_replies, 1);
    assert_eq!(
        s.drain_agent_events(),
        vec!["[LandAccount] Treasury: 0c. No estate claimed (0 plots); no tax is due."]
    );

    s.push_event(msg(50_000, 0, 0, 0, 0, 0, 0, 0, None));
    assert_eq!(
        s.drain_agent_events(),
        vec!["[LandAccount] Treasury: 5g (50000c). No estate claimed (0 plots); no tax is due."]
    );

    s.push_event(msg(15_000, 2, 20_000, 20_000, 90_000, 0, 0, 1, None));
    let events = s.drain_agent_events();
    assert_eq!(events.len(), 1);
    let line = &events[0];
    assert!(line.contains("Treasury: 1g 50s (15000c)."), "{line}");
    assert!(
        line.contains(
            "2 plots, monthly tax 2g, next tax 2g (due Y3 M4 D12 09:30, ~1d 1h real time)."
        ),
        "{line}"
    );
    assert!(line.contains("Next 1 tax payment waived."), "{line}");
    assert!(
        line.contains(
            "Status: Current (insufficient funds for next payment; deposit at least 50s (5000c))."
        ),
        "{line}"
    );

    s.push_event(msg(10_000, 1, 10_000, 10_000, 7_200, 2, 25_000, 0, None));
    let events = s.drain_agent_events();
    let line = &events[0];
    assert!(line.contains("1 plot,"), "{line}");
    assert!(
        line.contains("Status: Abandoned (2 missed payments). Restore cost: 2g 50s (25000c); additional deposit needed: 1g 50s (15000c)."),
        "{line}"
    );

    s.push_event(msg(0, 1, 10_000, 10_000, 0, 6, 0, 0, None));
    let events = s.drain_agent_events();
    assert!(
        events[0].contains("Status: Foreclosed (6 missed payments; estate is being reclaimed)."),
        "{events:?}"
    );

    s.push_event(msg(0, 0, 0, 0, 0, 0, 0, 0, Some("Not enough gold.")));
    assert_eq!(s.land_account_replies, 6);
    assert_eq!(
        s.drain_agent_events(),
        vec!["[LandAccountFailed] Not enough gold."]
    );
}

#[test]
fn appearance_change_result_and_odette_world_hint() {
    use onlinerpg_shared::character::{CharacterAppearance, FaceStyle, HairStyle};
    use onlinerpg_shared::salon::SalonError;

    let (mut s, _rx) = test_state();
    let me = test_player(0.0, 0.0);
    s.self_player_id = Some(me.id);
    s.self_player = Some(me.clone());
    let mut odette = test_player(1.0, 0.0);
    odette.id = PlayerId::from(21);
    odette.name = "Odette".into();
    odette.is_official_npc = true;
    s.nearby_players.insert(odette.id, odette);

    let world = s.format_world_state();
    assert!(
        world.contains("Salon: face (1g), hair (50s), hair/eye color (20s)"),
        "{world}"
    );

    let next = CharacterAppearance {
        face: FaceStyle::Rugged,
        hair: HairStyle::WavyBone,
        ..CharacterAppearance::default()
    };
    s.push_event(ServerMessage::PlayerAppearanceChanged {
        player_id: me.id,
        appearance: next,
    });
    s.push_event(ServerMessage::AppearanceChangeResult {
        price: 15_000,
        error: None,
    });
    assert_eq!(s.appearance_replies, 1);
    let events = s.drain_agent_events();
    assert_eq!(events.len(), 1);
    assert!(
        events[0].contains("[Salon] Restyled for 1g 50s (face=rugged, hair=wavy_bone,"),
        "{events:?}"
    );

    s.push_event(ServerMessage::AppearanceChangeResult {
        price: 0,
        error: Some(SalonError::Asleep),
    });
    assert_eq!(s.appearance_replies, 2);
    assert_eq!(
        s.drain_agent_events(),
        vec!["[SalonFailed] The hairdresser is asleep. Come back during the day."]
    );
}
