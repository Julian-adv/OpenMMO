use super::*;
use onlinerpg_shared::estate_storage::EstateChest;
use onlinerpg_shared::interest::{InterestChange, WorldEvent};

fn chest(x: f32, z: f32) -> EstateChest {
    EstateChest {
        id: 1,
        estate_id: 1,
        owner_id: 1,
        item_def_id: "storage_chest".into(),
        position: p(x, 0.0, z),
        rotation_deg: 0.0,
        floor_level: 0,
        overdue: false,
        revision: 0,
        text: None,
        family_id: None,
        emblem: None,
        item_id: None,
        shelter: None,
    }
}

fn state(id: u64) -> SharedState {
    let (mut state, _rx) = test_state();
    let mut player = test_player(5.5, 10.5);
    player.id = id.into();
    state.self_player_id = Some(player.id);
    state.self_player = Some(player);
    state
}

fn event(chest: &EstateChest, revision: u64, change: InterestChange) -> WorldEvent {
    let visible = matches!(change, InterestChange::Enter | InterestChange::Update);
    WorldEvent {
        subject: format!("chest:{}", chest.id),
        revision,
        change,
        messages: vec![ServerMessage::EstateChestVisibility {
            added: if visible { vec![chest.clone()] } else { vec![] },
            removed: if visible { vec![] } else { vec![chest.id] },
        }],
    }
}

fn world_update(state: &mut SharedState, epoch: &str, reset: bool, events: Vec<WorldEvent>) {
    state.push_event(ServerMessage::WorldUpdate {
        world_epoch: epoch.into(),
        generation: state.world_view.generation + u64::from(reset),
        sequence: if reset {
            1
        } else {
            state.world_view.sequence + 1
        },
        position: state.self_player.as_ref().unwrap().position,
        floor_level: 0,
        reset,
        ready: true,
        events,
    });
}

fn occupied(state: &SharedState, x: f32, z: f32, floor: u8) -> bool {
    !state.world_cache.read().unwrap().is_walkable(x, z, floor)
}

#[test]
fn estate_chest_visibility_routes_around_the_reported_storage_cluster() {
    let mut state = state(1);
    let origin = p(-1373.8975, 0.6809866, 4477.1035);
    let goal = p(-1382.1764, origin.y, 4473.573);
    state.self_player.as_mut().unwrap().position = origin;
    let chests: Vec<_> = [
        (-1374.5, 0.7125015, 4477.5),
        (-1374.5, 0.6499939, 4476.0),
        (-1373.0, 0.625, 4475.5),
        (-1373.0, 0.7000122, 4477.0),
    ]
    .into_iter()
    .enumerate()
    .map(|(id, (x, y, z))| EstateChest {
        id: id as i64,
        position: p(x, y, z),
        rotation_deg: 90.0,
        ..chest(x, z)
    })
    .collect();
    assert_eq!(state.find_path_to(goal.x, goal.z, 0).waypoints.len(), 1);
    assert_eq!(
        state.push_event(ServerMessage::EstateChestVisibility {
            added: chests.clone(),
            removed: vec![],
        }),
        EventUrgency::Noise
    );

    let route = state.find_path_to(goal.x, goal.z, 0);
    assert!(route.found);
    assert!(route.waypoints.len() > 1);
    assert!(
        !state
            .find_path_to(chests[0].position.x, chests[0].position.z, 0)
            .found
    );
    let world = state.world_cache.read().unwrap();
    assert!(pathfinding::is_movement_blocked(
        world.passability_cache(),
        origin.x,
        origin.z,
        goal.x,
        goal.z,
        0,
        None
    ));
    let (mut x, mut z) = (origin.x, origin.z);
    for waypoint in &route.waypoints {
        assert!(!pathfinding::is_movement_blocked(
            world.passability_cache(),
            x,
            z,
            waypoint.x,
            waypoint.z,
            waypoint.floor,
            None
        ));
        (x, z) = (waypoint.x, waypoint.z);
    }
    assert_eq!((x, z), (goal.x, goal.z));
    let revision = world.collision_revision;
    drop(world);

    state.push_event(ServerMessage::EstateChestVisibility {
        added: vec![],
        removed: chests.iter().map(|chest| chest.id).collect(),
    });
    assert!(state.world_cache.read().unwrap().collision_revision > revision);
    assert_eq!(state.find_path_to(goal.x, goal.z, 0).waypoints.len(), 1);
}

#[test]
fn estate_furniture_updates_rotation_position_height_and_floor() {
    let mut state = state(1);
    let mut bed = EstateChest {
        item_def_id: "furniture_bed".into(),
        ..chest(10.5, 10.5)
    };
    world_update(
        &mut state,
        "epoch",
        true,
        vec![event(&bed, 1, InterestChange::Enter)],
    );
    assert!(state.world_view.synchronized);
    assert!(occupied(&state, 10.5, 8.5, 0));
    bed.rotation_deg = 90.0;
    world_update(
        &mut state,
        "epoch",
        false,
        vec![event(&bed, 2, InterestChange::Update)],
    );
    assert!(!occupied(&state, 10.5, 8.5, 0));
    assert!(occupied(&state, 10.5, 10.5, 0));

    bed.position = p(43.5, 3.0, 10.5);
    bed.floor_level = 1;
    world_update(
        &mut state,
        "epoch",
        false,
        vec![event(&bed, 3, InterestChange::Update)],
    );
    assert!(!occupied(&state, 10.5, 10.5, 0));
    assert!(!occupied(&state, 43.5, 10.5, 0));
    assert!(occupied(&state, 43.5, 10.5, 1));
    let world = state.world_cache.read().unwrap();
    for (y, blocked) in [(3.05, true), (6.0, false)] {
        assert_eq!(
            pathfinding::is_movement_blocked(
                world.passability_cache(),
                38.5,
                10.5,
                48.5,
                10.5,
                1,
                Some(y)
            ),
            blocked
        );
    }
}

#[test]
fn estate_chest_views_share_updates_and_reject_stale_resurrection() {
    let mut a = state(1);
    let mut b = state(2);
    b.world_cache = a.world_cache.clone();
    let old = chest(10.5, 10.5);
    let moved = chest(20.5, 10.5);
    world_update(
        &mut a,
        "epoch",
        true,
        vec![event(&old, 1, InterestChange::Enter)],
    );
    world_update(
        &mut b,
        "epoch",
        true,
        vec![event(&moved, 2, InterestChange::Enter)],
    );
    let revision = a.world_cache.read().unwrap().collision_revision;
    world_update(
        &mut a,
        "epoch",
        false,
        vec![event(&old, 1, InterestChange::Update)],
    );
    assert!(a.world_view.synchronized);
    assert!(!occupied(&a, 10.5, 10.5, 0));
    assert!(occupied(&a, 20.5, 10.5, 0));
    world_update(
        &mut a,
        "epoch",
        false,
        vec![event(&moved, 2, InterestChange::Update)],
    );
    assert_eq!(a.world_cache.read().unwrap().collision_revision, revision);
    world_update(
        &mut a,
        "epoch",
        false,
        vec![event(&moved, 2, InterestChange::Leave)],
    );
    assert!(occupied(&b, 20.5, 10.5, 0));
    assert_eq!(a.world_cache.read().unwrap().collision_revision, revision);

    world_update(
        &mut a,
        "epoch",
        true,
        vec![event(&old, 1, InterestChange::Delete)],
    );
    assert!(occupied(&b, 20.5, 10.5, 0));
    world_update(
        &mut a,
        "epoch",
        false,
        vec![event(&moved, 2, InterestChange::Enter)],
    );
    world_update(
        &mut b,
        "epoch",
        false,
        vec![event(&moved, 3, InterestChange::Delete)],
    );
    assert!(!occupied(&a, 20.5, 10.5, 0));
    world_update(
        &mut a,
        "epoch",
        false,
        vec![event(&moved, 3, InterestChange::Update)],
    );
    assert!(!occupied(&a, 20.5, 10.5, 0));
    assert!(!a.world_view.synchronized);
    assert!(a
        .pending_commands
        .iter()
        .any(|cmd| matches!(cmd, ClientMessage::ResyncWorld)));
}

#[test]
fn estate_chest_snapshot_reset_disconnect_and_epoch_change_clear_collision() {
    let mut a = state(1);
    let mut b = state(2);
    b.world_cache = a.world_cache.clone();
    let chest = chest(10.5, 10.5);
    for state in [&mut a, &mut b] {
        world_update(
            state,
            "old",
            true,
            vec![event(&chest, 4, InterestChange::Enter)],
        );
    }
    world_update(&mut a, "old", true, vec![]);
    assert!(occupied(&b, 10.5, 10.5, 0));
    drop(b);
    assert!(!occupied(&a, 10.5, 10.5, 0));

    world_update(
        &mut a,
        "old",
        false,
        vec![event(&chest, 3, InterestChange::Enter)],
    );
    assert!(!occupied(&a, 10.5, 10.5, 0));
    assert!(!a.world_view.synchronized);
    world_update(
        &mut a,
        "old",
        true,
        vec![event(&chest, 4, InterestChange::Enter)],
    );
    assert!(occupied(&a, 10.5, 10.5, 0));

    world_update(&mut a, "new", true, vec![]);
    assert!(!occupied(&a, 10.5, 10.5, 0));
    world_update(
        &mut a,
        "new",
        false,
        vec![event(&chest, 1, InterestChange::Enter)],
    );
    assert!(occupied(&a, 10.5, 10.5, 0));
    a.push_event(ServerMessage::JoinSuccess {
        player: test_player(0.0, 0.0),
        is_admin: false,
    });
    assert!(!occupied(&a, 10.5, 10.5, 0));
}

#[test]
fn estate_chest_metadata_updates_do_not_invalidate_routes() {
    let mut state = state(1);
    let mut chest = chest(10.5, 10.5);
    world_update(
        &mut state,
        "epoch",
        true,
        vec![event(&chest, 1, InterestChange::Enter)],
    );
    let revision = state.world_cache.read().unwrap().collision_revision;
    chest.overdue = true;
    chest.revision += 1;
    chest.text = Some("storage".into());
    world_update(
        &mut state,
        "epoch",
        false,
        vec![event(&chest, 2, InterestChange::Update)],
    );
    assert_eq!(
        state.world_cache.read().unwrap().collision_revision,
        revision
    );
    assert!(occupied(&state, 10.5, 10.5, 0));
}

fn family_chest(id: i64, estate_id: i64, x: f32) -> EstateChest {
    EstateChest {
        id,
        estate_id,
        item_def_id: "family_chest".into(),
        family_id: Some(4),
        ..chest(x, 10.5)
    }
}

fn chest_contents(
    chest_id: i64,
    can_withdraw: bool,
) -> onlinerpg_shared::estate_storage::EstateChestState {
    onlinerpg_shared::estate_storage::EstateChestState {
        chest_id,
        item_def_id: "family_chest".into(),
        revision: 7,
        max_weight: 2000.0,
        can_deposit: true,
        can_withdraw,
        family: true,
        items: vec![
            bag_item(991, "iron_ore", 12),
            bag_item(992, "iron_sword", 1),
        ],
        item_ids: vec![],
    }
}

#[test]
fn family_chests_of_our_family_are_listed_and_an_open_one_shows_its_contents() {
    let mut state = state(1);
    state.push_event(ServerMessage::EstateChestVisibility {
        added: vec![
            family_chest(31, 11, 7.5),
            family_chest(32, 99, 8.5),
            EstateChest {
                id: 33,
                estate_id: 11,
                ..chest(6.5, 10.5)
            },
        ],
        removed: vec![],
    });
    assert!(!state.format_world_state().contains("Family chest"));

    state.push_event(ServerMessage::FamilyState {
        family: Some(super::social_tests::family_info(3)),
    });
    let world = state.format_world_state();
    assert!(
        world.contains("Family chest [chest_id 31] at (7.5, 10.5), 2.0m away — open_family_chest"),
        "{world}"
    );
    assert!(
        !world.contains("[chest_id 32]"),
        "another family's: {world}"
    );
    assert!(
        !world.contains("Family chest [chest_id 33]"),
        "a personal chest is not listed as a family chest: {world}"
    );
    assert!(
        world
            .contains("Storage chest [chest_id 33] at (6.5, 10.5), 1.0m away — open_storage_chest"),
        "{world}"
    );
    assert_eq!(
        state.family_chest_target(None, 64.0).map(|c| c.id),
        Some(31)
    );
    assert_eq!(
        state.family_chest_target(Some(32), 64.0).map(|c| c.id),
        Some(32),
        "a chest named by id is left to the server to judge"
    );
    assert_eq!(
        state.family_chest_target(Some(33), 64.0).map(|c| c.id),
        None
    );

    state.push_event(ServerMessage::EstateChestState {
        state: Some(chest_contents(31, false)),
        error: None,
    });
    assert_eq!(state.family_chest_updates, 1);
    assert!(state.drain_agent_events().iter().any(|e| e
        == "[FamilyChest] Family chest [chest_id 31] holds 2 stacks; you may store items but not take them."));
    let world = state.format_world_state();
    assert!(
        world.contains(
            "Open family chest [chest_id 31] — you may store items but not take them:\n  iron_ore x12 [id 991]\n  iron_sword [id 992]"
        ),
        "{world}"
    );

    state.push_event(ServerMessage::EstateChestState {
        state: None,
        error: Some("The chest changed. Its contents were refreshed.".into()),
    });
    assert!(state
        .drain_agent_events()
        .iter()
        .any(|e| e == "[FamilyChestFailed] The chest changed. Its contents were refreshed."));
    assert!(
        state.open_family_chest.is_some(),
        "a refusal keeps the panel"
    );
    assert_eq!(state.family_chest_updates, 1);
    assert_eq!(state.family_chest_replies, 2);

    state.self_player.as_mut().unwrap().position = p(30.0, 0.0, 10.5);
    assert!(!state.format_world_state().contains("Open family chest"));
}

#[test]
fn a_metadata_only_update_keeps_family_furniture_fresh() {
    let mut state = state(1);
    let mut chest = family_chest(31, 99, 7.5);
    state.push_event(ServerMessage::EstateChestVisibility {
        added: vec![chest.clone()],
        removed: vec![],
    });
    state.push_event(ServerMessage::FamilyState {
        family: Some(super::social_tests::family_info(2)),
    });
    assert!(state.family_chests_near(30.0).is_empty());
    chest.estate_id = 11;
    chest.revision += 1;
    state.push_event(ServerMessage::EstateChestVisibility {
        added: vec![chest],
        removed: vec![],
    });
    assert_eq!(state.family_chests_near(30.0).len(), 1);
}

#[test]
fn personal_storage_chests_are_listed_and_open_contents_are_shown() {
    let mut state = state(1);
    let mut own = chest(7.5, 10.5);
    own.id = 41;
    own.owner_id = 1;
    let mut stranger = chest(8.5, 10.5);
    stranger.id = 42;
    stranger.owner_id = 999;
    let mut overdue = chest(6.5, 10.5);
    overdue.id = 43;
    overdue.owner_id = 888;
    overdue.overdue = true;
    state.push_event(ServerMessage::EstateChestVisibility {
        added: vec![own, stranger, overdue, family_chest(44, 11, 6.5)],
        removed: vec![],
    });
    let world = state.format_world_state();
    assert!(
        world
            .contains("Storage chest [chest_id 41] at (7.5, 10.5), 2.0m away — open_storage_chest"),
        "{world}"
    );
    assert!(
        world.contains("Storage chest [chest_id 43] (overdue)"),
        "overdue chests are marked: {world}"
    );
    assert!(
        !world.contains("chest_id 42"),
        "stranger's active chest stays hidden: {world}"
    );
    assert_eq!(
        state.storage_chest_target(None, 64.0).map(|c| c.id),
        Some(41),
        "owned chest wins over a closer foreign overdue chest"
    );
    assert_eq!(
        state.storage_chest_target(Some(42), 64.0).map(|c| c.id),
        Some(42),
        "explicit storage chest_id reaches server authority"
    );
    assert_eq!(
        state.storage_chest_target(Some(44), 64.0).map(|c| c.id),
        None,
        "family chest is not targeted by storage_chest actions"
    );

    state.push_event(ServerMessage::EstateChestState {
        state: Some(onlinerpg_shared::estate_storage::EstateChestState {
            chest_id: 41,
            item_def_id: "storage_chest".into(),
            revision: 2,
            max_weight: 500.0,
            can_deposit: true,
            can_withdraw: true,
            family: false,
            items: vec![bag_item(801, "scroll_of_enchant_armor", 2)],
            item_ids: vec![],
        }),
        error: None,
    });
    assert!(state.drain_agent_events().iter().any(|e| e
        == "[StorageChest] Storage chest [chest_id 41] holds 1 stacks; you may store and take items."));
    let open = state.format_world_state();
    assert!(
        open.contains("Open storage chest [chest_id 41] — you may store and take items:"),
        "{open}"
    );
    assert!(
        open.contains("scroll_of_enchant_armor x2 [id 801]"),
        "{open}"
    );

    state.last_estate_chest_kind = Some(crate::state::EstateChestKind::Storage);
    state.push_event(ServerMessage::EstateChestState {
        state: None,
        error: Some("The chest is full.".into()),
    });
    assert!(state
        .drain_agent_events()
        .iter()
        .any(|e| e == "[StorageChestFailed] The chest is full."));

    state.self_floor_level = 1;
    assert!(
        !state.format_world_state().contains("Open storage chest"),
        "open chest panel hides on another storey"
    );
    state.self_floor_level = -1;
    assert!(state.storage_chests_near(30.0).is_empty());
    assert!(state.storage_chest_target(None, 64.0).is_none());
}
