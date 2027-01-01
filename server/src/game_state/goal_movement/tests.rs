use super::super::tests::{
    make_flat_world_game_state, make_game_state_with, make_monster, make_player,
    make_test_game_state,
};
use super::*;
use onlinerpg_shared::occupancy::OVERLAP_M;
use onlinerpg_shared::pathfinding::{RuntimeFloorGrid, RuntimePassability};

fn corridor(closed: bool) -> RuntimePassability {
    let mut cells = vec![15; 24];
    for x in 1..7 {
        cells[8 + x] = 1 | 4;
    }
    cells[9] |= 8;
    cells[14] |= 2;
    if closed {
        cells[11] |= 2;
        cells[12] |= 8;
    }
    RuntimePassability {
        house_origin_x: 0.0,
        house_origin_z: 0.0,
        min_x: 0.0,
        max_x: 8.0,
        min_z: 0.0,
        max_z: 3.0,
        floors: vec![RuntimeFloorGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: 8,
            depth: 3,
            y_base: 0.0,
            wall_height: 3.0,
            cells,
        }],
        stairwells: vec![],
        yields_to_trapped_mover: false,
        allows_projectiles: false,
        is_ground: true,
    }
}

async fn walker(
    name: &str,
    closed: bool,
) -> (
    GameState,
    PlayerId,
    tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
) {
    let game = make_test_game_state(name);
    game.passability_write()
        .insert("corridor".into(), corridor(closed));
    let player = make_player(name, 1.5, 1.5);
    let id = player.id;
    game.add_player(player).await;
    let rx = game.register_connection_channel(&id).await;
    (game, id, rx)
}

async fn next_path(rx: &mut tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>) -> ServerMessage {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let bytes = rx.recv().await.expect("open channel");
            let message = onlinerpg_shared::deserialize_server_msg(&bytes).expect("decode");
            if matches!(message, ServerMessage::PlayerMovePath { .. }) {
                return message;
            }
            if let ServerMessage::PlayerMoveProgress { status, .. } = message {
                assert_eq!(status, MoveStatus::Searching, "unexpected refusal");
            }
        }
    })
    .await
    .expect("path response without a movement tick")
}

async fn advance(game: &GameState, id: PlayerId, seconds: f32) {
    if let Some(plan) = game
        .goal_moves
        .lock(id)
        .await
        .as_mut()
        .and_then(|s| s.plan.as_mut())
    {
        plan.advanced_at -= Duration::from_secs_f32(seconds);
    }
    game.tick_goal_movement().await;
}

pub(super) async fn search_finished(game: &GameState, id: PlayerId) {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let mut rx = {
                let guard = game.goal_moves.lock(id).await;
                let Some(state) = guard.as_ref().filter(|s| s.running) else {
                    return;
                };
                state.running_tx.subscribe()
            };
            if rx.wait_for(|&running| !running).await.is_err() {
                return;
            }
        }
    })
    .await
    .expect("search finishes");
}

#[tokio::test]
async fn rica_can_use_her_inn_chair_and_return_home() {
    use onlinerpg_shared::furniture::FurniturePlacement;
    use onlinerpg_shared::housing::HouseData;

    let game = make_flat_world_game_state("rica_inn_chair");
    for json in [
        include_str!("../../../../data-src/house-templates/aldermark-inn.json"),
        include_str!("../../../../data-src/house-templates/rica-shop.json"),
    ] {
        let mut house: HouseData = serde_json::from_str(json).unwrap();
        house.origin.y = 5.0;
        let mut cache = game.passability_write();
        cache.insert(
            house.id.clone(),
            pathfinding::build_runtime_passability(&house),
        );
        pathfinding::apply_door_overlays(&mut cache, &house);
    }
    let placements = [
        FurniturePlacement {
            id: 29,
            type_id: "table".into(),
            x: -1450.1311,
            y: 5.0,
            z: 4750.187,
            rotation_deg: 0.0,
            floor_level: 0,
            open_doors: 0,
        },
        FurniturePlacement {
            id: 30,
            type_id: "table".into(),
            x: -1450.45,
            y: 5.0,
            z: 4753.4224,
            rotation_deg: 0.0,
            floor_level: 0,
            open_doors: 0,
        },
        FurniturePlacement {
            id: 40,
            type_id: "chair".into(),
            x: -1449.0,
            y: 5.0,
            z: 4753.35,
            rotation_deg: 270.0,
            floor_level: 0,
            open_doors: 0,
        },
        FurniturePlacement {
            id: 41,
            type_id: "chair".into(),
            x: -1450.4,
            y: 5.0,
            z: 4754.6,
            rotation_deg: 180.0,
            floor_level: 0,
            open_doors: 0,
        },
    ];
    game.sync_region_furniture(-2, 4, &placements);
    let mut player = make_player("Rica", -1448.7244, 4752.8813);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, -1449.0, 4753.35, false).await;
    assert!(matches!(
        next_path(&mut rx).await,
        ServerMessage::PlayerMovePath {
            termination: PathTermination::Unreachable,
            ..
        }
    ));
    advance(&game, id, 10.0).await;
    let mut status = None;
    while let Ok(bytes) = rx.try_recv() {
        if let ServerMessage::PlayerMoveProgress {
            status: terminal, ..
        } = onlinerpg_shared::deserialize_server_msg(&bytes).unwrap()
        {
            status = Some(terminal);
        }
    }
    assert_eq!(status, Some(MoveStatus::Partial));
    let beside = game.players.read().await[&id].position;
    assert!(!pathfinding::is_circle_blocked_on_floor(
        &game.passability_read(),
        beside.x,
        beside.z,
        0.3,
        0,
        Some(beside.y)
    ));
    game.set_player_interaction(&id, Some("chair".into()), Some(40))
        .await;
    assert_eq!(game.players.read().await[&id].object_id, Some(40));
    game.set_player_interaction(&id, None, None).await;
    let standing = game.players.read().await[&id].position;
    assert_eq!((standing.x, standing.z), (-1449.0, 4754.35));
    while rx.try_recv().is_ok() {}
    game.request_move_goal(id, 2, -1473.3, 4732.8, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 60.0).await;
    let home = game.players.read().await[&id].clone();
    assert!(
        shortest_world_delta_x(home.position.x, -1473.3).hypot(home.position.z - 4732.8) < 1.0,
        "{home:?}"
    );
    assert_eq!(home.floor_level, 0);
    while rx.try_recv().is_ok() {}

    {
        let mut players = game.players.write().await;
        let player = players.get_mut(&id).unwrap();
        player.position.x = -1448.9697;
        player.position.z = 4754.299;
    }
    game.request_move_goal(id, 3, -1473.3, 4732.8, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 60.0).await;
    let home = game.players.read().await[&id].position;
    assert!(
        shortest_world_delta_x(home.x, -1473.3).hypot(home.z - 4732.8) < 1.0,
        "{home:?}"
    );
}

#[tokio::test]
async fn ysolde_walk_speed_matches_her_animation_and_the_announced_path() {
    for official in [false, true] {
        let (game, id, mut rx) = walker(&format!("ysolde_walk_{official}"), false).await;
        {
            let mut players = game.players.write().await;
            let player = players.get_mut(&id).unwrap();
            player.name = "Ysolde".into();
            player.is_official_npc = official;
        }
        let expected_speed = if official { 1.1 } else { PLAYER_MOVE_SPEED };
        game.request_move_goal(id, 1, 6.5, 1.5, false).await;
        let reply = next_path(&mut rx).await;
        assert!(matches!(reply, ServerMessage::PlayerMovePath { speed, .. }
            if (speed - expected_speed).abs() < 0.001));
        advance(&game, id, 0.5).await;
        let distance = game.players.read().await[&id].position.x - 1.5;
        assert!((distance - expected_speed * 0.5).abs() < 0.1, "{distance}");
    }
}

#[tokio::test]
async fn goal_is_approved_before_tick_and_uses_only_time_since_approval() {
    for (sprinting, expected_speed) in [(false, 3.0), (true, 4.5)] {
        let (game, id, mut rx) = walker(&format!("goal_clock_{sprinting}"), false).await;
        game.request_move_goal(id, 1, 6.5, 1.5, sprinting).await;
        let reply = next_path(&mut rx).await;
        assert!(matches!(
            reply,
            ServerMessage::PlayerMovePath {
                request_id: 1,
                termination: PathTermination::Reached,
                speed,
                ..
            } if speed == expected_speed
        ));
        assert_eq!(game.players.read().await[&id].position.x, 1.5);
        game.tick_player_movement(60.0).await;
        assert!(game.players.read().await[&id].position.x < 1.6);
        advance(&game, id, 0.5).await;
        let distance = game.players.read().await[&id].position.x - 1.5;
        assert!(
            (distance - expected_speed * 0.5).abs() < 0.1,
            "sprinting={sprinting}, actual elapsed distance: {distance}"
        );
    }
}

#[tokio::test]
async fn progress_delivery_releases_world_locks_but_preserves_goal_ordering() {
    let (game, id, mut rx) = walker("goal_delivery_locks", false).await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    next_path(&mut rx).await;
    search_finished(&game, id).await;
    let channels = game.direct_channels.write().await;
    let tick = advance(&game, id, 0.5);
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    assert!(game.players.try_write().is_ok());
    assert!(game.dungeons.try_write().is_ok());
    assert!(game.goal_moves.entry(id).try_lock().is_err());
    drop(channels);
    tick.await;
}

#[tokio::test]
async fn a_door_closed_after_approval_stops_the_body_before_the_edge() {
    let (game, id, mut rx) = walker("goal_door", false).await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    next_path(&mut rx).await;
    game.passability_write()
        .insert("corridor".into(), corridor(true));
    advance(&game, id, 3.0).await;
    let stopped = game.players.read().await[&id].position;
    assert!(stopped.x > 3.69 && stopped.x <= 3.701, "{stopped:?}");
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_none());
    game.passability_write()
        .insert("corridor".into(), corridor(false));
    advance(&game, id, 30.0).await;
    assert_eq!(game.players.read().await[&id].position, stopped);
}

#[tokio::test]
async fn unreachable_goal_approves_a_partial_route_without_claiming_arrival() {
    let (game, id, mut rx) = walker("goal_partial", true).await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    let reply = next_path(&mut rx).await;
    let ServerMessage::PlayerMovePath {
        termination,
        waypoints,
        ..
    } = reply
    else {
        unreachable!()
    };
    assert_eq!(termination, PathTermination::Unreachable);
    assert!(waypoints.last().unwrap().position.x < 4.0);
    advance(&game, id, 10.0).await;
    let mut terminal = None;
    while let Ok(bytes) = rx.try_recv() {
        if let ServerMessage::PlayerMoveProgress { status, .. } =
            onlinerpg_shared::deserialize_server_msg(&bytes).unwrap()
        {
            terminal = Some(status);
        }
    }
    assert_eq!(terminal, Some(MoveStatus::Partial));
}

#[tokio::test]
async fn a_bed_goal_stops_beside_the_bed_and_can_interact_without_relocation() {
    let game = make_flat_world_game_state("goal_bed_approach");
    let bed = onlinerpg_shared::furniture::FurniturePlacement {
        id: 7,
        type_id: "bed".into(),
        x: 6.5,
        y: 5.0,
        z: 1.5,
        rotation_deg: 90.0,
        floor_level: 0,
        open_doors: 0,
    };
    game.sync_region_furniture(0, 0, std::slice::from_ref(&bed));
    let mut player = make_player("bed_walker", 1.5, 1.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;

    game.request_move_goal(id, 1, bed.x, bed.z, false).await;
    let ServerMessage::PlayerMovePath {
        termination,
        waypoints,
        ..
    } = next_path(&mut rx).await
    else {
        unreachable!()
    };
    assert_eq!(termination, PathTermination::Unreachable);
    let destination = waypoints.last().unwrap().position;
    assert_ne!((destination.x, destination.z), (bed.x, bed.z));
    advance(&game, id, 10.0).await;
    assert_eq!(game.players.read().await[&id].position, destination);
    let mut completed = false;
    while let Ok(bytes) = rx.try_recv() {
        if let ServerMessage::PlayerMoveProgress {
            position,
            status: MoveStatus::Partial,
            ..
        } = onlinerpg_shared::deserialize_server_msg(&bytes).unwrap()
        {
            assert_eq!(position, destination);
            completed = true;
        }
    }
    assert!(completed);
    game.set_player_interaction(&id, Some("bed".into()), Some(bed.id))
        .await;
    let player = game.players.read().await[&id].clone();
    assert_eq!(player.object_id, Some(bed.id));
    assert_eq!((player.position.x, player.position.z), (bed.x, bed.z));
}

#[tokio::test]
async fn latest_goal_wins_and_stop_invalidates_an_inflight_search() {
    let (game, id, mut rx) = walker("goal_replace", false).await;
    let workers = game.path_search.reserve_workers().await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    while game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .pending
        .is_some()
    {
        tokio::task::yield_now().await;
    }
    for request in 2..=20 {
        game.request_move_goal(id, request, 5.5, 1.5, false).await;
    }
    assert_eq!(
        game.goal_moves
            .lock(id)
            .await
            .as_ref()
            .unwrap()
            .pending
            .as_ref()
            .unwrap()
            .request_id,
        20
    );
    drop(workers);
    assert!(matches!(
        next_path(&mut rx).await,
        ServerMessage::PlayerMovePath { request_id: 20, .. }
    ));
    search_finished(&game, id).await;
    let workers = game.path_search.reserve_workers().await;
    game.request_move_goal(id, 21, 6.5, 1.5, false).await;
    game.stop_move_goal(id, 22).await;
    drop(workers);
    search_finished(&game, id).await;
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_none());
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .pending
        .is_none());
    while let Ok(bytes) = rx.try_recv() {
        assert!(!matches!(
            onlinerpg_shared::deserialize_server_msg(&bytes).unwrap(),
            ServerMessage::PlayerMovePath { request_id: 21, .. }
        ));
    }
}

#[tokio::test]
async fn invalid_goal_preserves_a_valid_plan_and_direction_takes_over() {
    let (game, id, mut rx) = walker("goal_legacy", false).await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    next_path(&mut rx).await;
    game.request_move_goal(id, 2, 1000.0, 1.5, false).await;
    assert_eq!(
        game.goal_moves
            .lock(id)
            .await
            .as_ref()
            .unwrap()
            .plan
            .as_ref()
            .unwrap()
            .goal
            .request_id,
        1
    );
    game.request_move_direction(id, 3, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_none());
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_some());
}

#[test]
fn client_coordinates_and_floor_reports_are_not_in_the_protocol() {
    for message in [
        r#"{"PlayerMove":{"position":{"x":1,"y":99,"z":1},"rotation":0,"floor_level":1}}"#,
        r#"{"PlayerFloorChanged":{"floor_level":1}}"#,
        r#"{"PlayerMovementSample":{"position":{"x":1,"y":99,"z":1},"rotation":0,"floor_level":1}}"#,
    ] {
        assert!(serde_json::from_str::<onlinerpg_shared::ClientMessage>(message).is_err());
    }
}

async fn dungeon_game(
    name: &str,
    dungeon_id: &str,
) -> (GameState, Position, Vec<dungeon::FloorLayout>) {
    let game = make_test_game_state(name);
    game.ensure_dungeon_runtime(dungeon_id).await;
    let entrance = game.dungeon_defs.get(dungeon_id).unwrap().position();
    let layouts = game.dungeons.read().await[dungeon_id].layouts.clone();
    game.passability_write().insert(
        dungeon::dungeon_cache_key(dungeon_id),
        dungeon::dungeon_passability(&entrance, &layouts),
    );
    (game, entrance, layouts)
}

#[tokio::test]
async fn xz_stair_goals_infer_height_and_floor_in_both_directions() {
    let (game, entrance, layouts) = dungeon_game("goal_stairs", "skeleton_crypt").await;
    let shaft = layouts[0].down_shaft.as_ref().unwrap();
    let (ox, oz) = dungeon::dungeon_origin(entrance.x, entrance.z);
    let on_shaft = |run: f32| {
        let run = if shaft.reversed {
            dungeon::SHAFT_LEN as f32 - run
        } else {
            run
        };
        let (x, z) = if shaft.along_z {
            (ox + shaft.x as f32 + 1.5, oz + shaft.z as f32 + run)
        } else {
            (ox + shaft.x as f32 + run, oz + shaft.z as f32 + 1.5)
        };
        Position {
            x,
            y: dungeon::floor_height_at(&entrance, &layouts, 1, x, z).unwrap(),
            z,
        }
    };
    let top = on_shaft(0.5);
    let bottom = on_shaft(dungeon::SHAFT_LEN as f32 - 0.5);
    let mut player = make_player("stair_goal_walker", top.x, top.z);
    player.position = top;
    player.floor_level = -1;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, bottom.x, bottom.z, false)
        .await;
    next_path(&mut rx).await;
    advance(&game, id, 10.0).await;
    let down = game.players.read().await[&id].clone();
    assert_eq!(down.floor_level, -2, "{down:?}");
    assert!(
        (down.position.y - bottom.y).abs() < 0.01,
        "{down:?}, {bottom:?}"
    );
    while rx.try_recv().is_ok() {}
    game.request_move_goal(id, 2, top.x, top.z, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 10.0).await;
    let up = game.players.read().await[&id].clone();
    assert_eq!(up.floor_level, -1, "{up:?}");
    assert!((up.position.y - top.y).abs() < 0.01, "{up:?}, {top:?}");
}

#[tokio::test]
async fn off_center_stair_landing_ascends_every_crypt_floor() {
    for dungeon_id in ["old_crypt", "skeleton_crypt"] {
        let (game, entrance, layouts) =
            dungeon_game(&format!("off_center_stairs_{dungeon_id}"), dungeon_id).await;
        let player = make_player("climber", entrance.x, entrance.z);
        let id = player.id;
        game.add_player(player).await;
        let mut rx = game.register_connection_channel(&id).await;
        for (req_id, depth) in (1u32..).zip(2..=(layouts.len() as u8)) {
            let layout = &layouts[depth as usize - 1];
            let exit = dungeon::cell_center(&entrance, depth, layout.up_shaft.exit_cell());
            let entry = dungeon::cell_center(&entrance, depth - 1, layout.up_shaft.entry_cell());
            let (ox, oz) = if layout.up_shaft.along_z {
                (-0.4, 0.0)
            } else {
                (0.0, -0.4)
            };
            let start = Position {
                x: exit.x + ox,
                y: dungeon::floor_height_at(&entrance, &layouts, depth, exit.x + ox, exit.z + oz)
                    .unwrap(),
                z: exit.z + oz,
            };
            {
                let mut players = game.players.write().await;
                let p = players.get_mut(&id).unwrap();
                p.position = start;
                p.floor_level = -(depth as i8);
            }
            while rx.try_recv().is_ok() {}
            game.request_move_goal(id, req_id, entry.x, entry.z, false)
                .await;
            next_path(&mut rx).await;
            advance(&game, id, 10.0).await;
            let after = game.players.read().await[&id].clone();
            assert_eq!(
                after.floor_level,
                -((depth - 1) as i8),
                "{dungeon_id} floor {depth}->{} stuck at {:?}",
                depth - 1,
                after.position
            );
        }
    }
}

async fn search_in_flight(game: &GameState, id: PlayerId) -> tokio::sync::OwnedSemaphorePermit {
    let workers = game.path_search.reserve_workers().await;
    let snapshot = game.passability.snapshot();
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    while game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .pending
        .is_some()
    {
        tokio::task::yield_now().await;
    }
    while Arc::strong_count(&snapshot) < 3 {
        tokio::task::yield_now().await;
    }
    workers
}

#[tokio::test]
async fn map_edits_rerun_the_search_and_teleports_discard_it() {
    let (game, id, mut rx) = walker("goal_stale", false).await;
    let workers = search_in_flight(&game, id).await;
    game.passability_write()
        .insert("corridor".into(), corridor(true));
    drop(workers);
    search_finished(&game, id).await;
    let mut rerun = None;
    while let Ok(bytes) = rx.try_recv() {
        match onlinerpg_shared::deserialize_server_msg(&bytes).unwrap() {
            ServerMessage::PlayerMovePath { termination, .. } => rerun = Some(termination),
            ServerMessage::PlayerMoveProgress {
                status: MoveStatus::MapChanged,
                ..
            } => panic!("a stale search is rerun before the client hears of it"),
            _ => {}
        }
    }
    assert!(rerun.is_some_and(|termination| termination != PathTermination::Reached));
    game.request_move_goal(id, 2, 2.5, 1.5, false).await;
    game.teleport_player(
        &id,
        Position {
            x: 20.0,
            y: 0.0,
            z: 20.0,
        },
        0.0,
        0,
    )
    .await;
    search_finished(&game, id).await;
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_none());
    assert_eq!(game.players.read().await[&id].position.x, 20.0);
}

#[tokio::test]
async fn unrelated_distant_or_other_floor_passability_edit_keeps_search_result() {
    let (game, id, mut rx) = walker("goal_scoped", false).await;
    let workers = search_in_flight(&game, id).await;
    let mut distant = corridor(true);
    distant.min_x += 500.0;
    distant.max_x += 500.0;
    distant.min_z += 500.0;
    distant.max_z += 500.0;
    distant.house_origin_x += 500.0;
    distant.house_origin_z += 500.0;
    let mut other_floor = corridor(true);
    other_floor.floors[0].floor_level = dungeon::passability_floor_for_level(-5);
    {
        let mut cache = game.passability_write();
        cache.insert("distant_dungeon".into(), distant);
        cache.insert("underground_floor".into(), other_floor);
    }
    drop(workers);
    search_finished(&game, id).await;
    let mut got_path = false;
    while let Ok(bytes) = rx.try_recv() {
        match onlinerpg_shared::deserialize_server_msg(&bytes).unwrap() {
            ServerMessage::PlayerMovePath { request_id: 1, .. } => got_path = true,
            ServerMessage::PlayerMoveProgress {
                status: MoveStatus::MapChanged,
                ..
            } => panic!("unrelated passability edit must not discard search"),
            _ => {}
        }
    }
    assert!(got_path);
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_some());
}

#[tokio::test]
async fn goal_crosses_the_world_seam_using_a_short_path() {
    let game = make_test_game_state("goal_seam");
    let mut player = make_player("goal_seam", onlinerpg_shared::WORLD_MAX_X - 1.5, 0.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let goal_x = onlinerpg_shared::WORLD_MIN_X + 2.5;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, goal_x, 0.5, false).await;
    let ServerMessage::PlayerMovePath {
        waypoints,
        termination,
        ..
    } = next_path(&mut rx).await
    else {
        unreachable!()
    };
    assert_eq!(termination, PathTermination::Reached);
    assert!(waypoints.len() <= 5);
    advance(&game, id, 2.0).await;
    assert!((game.players.read().await[&id].position.x - goal_x).abs() < 0.01);
}

#[test]
fn request_order_accepts_wraparound_but_rejects_duplicates_and_old_packets() {
    let mut state = GoalMovement::new(u32::MAX);
    assert!(state.accept(u32::MAX));
    assert!(state.accept(0));
    assert!(!state.accept(u32::MAX));
    assert!(!state.accept(0));
}

impl GameState {
    pub(in crate::game_state) async fn request_test_move(
        &self,
        id: &PlayerId,
        command: super::super::tests::TestMove,
        _npc: bool,
    ) {
        let player = self.players.read().await[id].clone();
        if player.floor_level == 0 && player.position.y == 0.0 {
            if let Some(y) = self.goal_ground_y(0, player.position).await {
                self.players.write().await.get_mut(id).unwrap().position.y = y;
            }
        }
        let request_id = {
            let mut states = self.goal_moves.lock(*id).await;
            if let Some(state) = states.as_mut() {
                state.next_search = Instant::now();
                state.last_id.wrapping_add(1)
            } else {
                1
            }
        };
        self.request_move_goal(
            *id,
            request_id,
            command.position.x,
            command.position.z,
            command.sprinting,
        )
        .await;
        search_finished(self, *id).await;
    }

    pub(in crate::game_state) async fn advance_test_movement(&self, seconds: f32) {
        let ids: Vec<_> = self.goal_moves.ids();
        for id in &ids {
            search_finished(self, *id).await;
        }
        for id in &ids {
            let mut slot = self.goal_moves.lock(*id).await;
            let Some(state) = slot.as_mut() else {
                continue;
            };
            if let Some(plan) = state.plan.as_mut() {
                plan.advanced_at = Instant::now() - Duration::from_secs_f32(seconds);
            }
        }
        self.tick_player_movement(seconds).await;
    }
}

impl GameState {
    pub(in crate::game_state) async fn has_test_movement(&self, id: &PlayerId) -> bool {
        self.goal_moves
            .lock(*id)
            .await
            .as_ref()
            .is_some_and(|s| s.plan.is_some() || s.direction.is_some())
    }
}

async fn advance_direction(game: &GameState, id: PlayerId, seconds: f32) {
    {
        let mut states = game.goal_moves.lock(id).await;
        let direction = states.as_mut().unwrap().direction.as_mut().unwrap();
        direction.advanced_at -= Duration::from_secs_f32(seconds);
        direction.expires_at = Instant::now() + Duration::from_millis(500);
    }
    game.advance_goal_players(&[id]).await;
}

struct PausedHeightTiles(Arc<tokio::sync::RwLock<()>>);

#[async_trait::async_trait]
impl onlinerpg_terrain::height::HeightTiles for PausedHeightTiles {
    async fn read_heightmap(&self, _tx: i32, _tz: i32) -> std::io::Result<Vec<u8>> {
        let _guard = self.0.read().await;
        Ok(onlinerpg_terrain::height::encode_height(5.0)
            .to_le_bytes()
            .repeat(onlinerpg_terrain::defaults::VERTS_PER_SIDE.pow(2)))
    }
}

async fn paused_direction_walker(
    name: &str,
) -> (
    GameState,
    PlayerId,
    tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
    tokio::sync::OwnedRwLockWriteGuard<()>,
) {
    let mut game = make_test_game_state(name);
    let mut player = make_player(name, 100.0, 10.0);
    player.position.y = 5.0;
    player.health = 5;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    next_path(&mut rx).await;
    let sampling = Arc::new(tokio::sync::RwLock::new(()));
    game.height_sampler = Arc::new(onlinerpg_terrain::height::HeightSampler::new(
        PausedHeightTiles(sampling.clone()),
    ));
    (game, id, rx, sampling.write_owned().await)
}

async fn paused_prediction_walker(
    name: &str,
) -> (
    GameState,
    PlayerId,
    tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
    tokio::sync::OwnedRwLockWriteGuard<()>,
) {
    let mut game = make_test_game_state(name);
    let sampling = Arc::new(tokio::sync::RwLock::new(()));
    game.height_sampler = Arc::new(onlinerpg_terrain::height::HeightSampler::new(
        PausedHeightTiles(sampling.clone()),
    ));
    let mut player = make_player(name, 31.5, 1000.5);
    player.position.y = game
        .height_sampler
        .sample_height(31.5, 1000.5)
        .await
        .unwrap();
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    while rx.try_recv().is_ok() {}
    (game, id, rx, sampling.write_owned().await)
}

#[tokio::test]
async fn prediction_releases_player_and_region_locks_and_cannot_follow_a_stop() {
    let (game, id, mut rx, sampling) = paused_prediction_walker("prediction_stop").await;
    tokio::time::pause();
    let request = tokio::task::unconstrained(game.request_move_direction(
        id,
        1,
        std::f32::consts::FRAC_PI_2,
        1,
        0,
        false,
    ));
    tokio::pin!(request);
    assert!(futures_util::poll!(request.as_mut()).is_pending());
    let position = game.players.read().await[&id].position;
    let keys = game.movement_region_keys(position, position, 2.0);
    let lock = game.movement_regions.lock(&keys, true);
    tokio::pin!(lock);
    assert!(futures_util::poll!(lock.as_mut()).is_ready());
    assert!(game.goal_moves.entry(id).try_lock().is_ok());
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    let stop = tokio::task::unconstrained(game.stop_move_goal(id, 2));
    tokio::pin!(stop);
    assert!(futures_util::poll!(stop.as_mut()).is_ready());
    assert!(matches!(
        onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
        ServerMessage::PlayerMoveProgress {
            request_id: 2,
            status: MoveStatus::Stopped,
            ..
        }
    ));
    drop(sampling);
    request.await;
    assert!(rx.try_recv().is_err());
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
}

#[tokio::test]
async fn tick_prediction_allows_a_stop_while_waiting_for_height() {
    let (game, id, mut rx, sampling) = paused_prediction_walker("tick_prediction_stop").await;
    tokio::time::pause();
    {
        let request = tokio::task::unconstrained(game.request_move_direction(
            id,
            1,
            std::f32::consts::FRAC_PI_2,
            1,
            0,
            false,
        ));
        tokio::pin!(request);
        assert!(futures_util::poll!(request.as_mut()).is_pending());
    }
    tokio::time::advance(Duration::from_millis(100)).await;
    let tick = tokio::task::unconstrained(game.tick_goal_movement());
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    let position = game.players.read().await[&id].position;
    let keys = game.movement_region_keys(position, position, 2.0);
    let lock = game.movement_regions.lock(&keys, true);
    tokio::pin!(lock);
    assert!(futures_util::poll!(lock.as_mut()).is_ready());
    assert!(game.goal_moves.entry(id).try_lock().is_ok());
    while let Ok(packet) = rx.try_recv() {
        assert!(!matches!(
            onlinerpg_shared::deserialize_server_msg(&packet).unwrap(),
            ServerMessage::PlayerMovePath { .. } | ServerMessage::PlayerMoveProgress { .. }
        ));
    }
    let stop = tokio::task::unconstrained(game.stop_move_goal(id, 2));
    tokio::pin!(stop);
    assert!(futures_util::poll!(stop.as_mut()).is_ready());
    assert!(matches!(
        onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
        ServerMessage::PlayerMoveProgress {
            request_id: 2,
            status: MoveStatus::Stopped,
            ..
        }
    ));
    drop(sampling);
    tick.await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn prediction_cannot_follow_a_new_direction() {
    let (game, id, mut rx, sampling) = paused_prediction_walker("prediction_replace").await;
    tokio::time::pause();
    let request = tokio::task::unconstrained(game.request_move_direction(
        id,
        1,
        std::f32::consts::FRAC_PI_2,
        1,
        0,
        false,
    ));
    tokio::pin!(request);
    assert!(futures_util::poll!(request.as_mut()).is_pending());
    let replacement =
        tokio::task::unconstrained(game.request_move_direction(id, 2, 0.0, 1, 0, false));
    tokio::pin!(replacement);
    assert!(futures_util::poll!(replacement.as_mut()).is_ready());
    assert!(matches!(
        next_path(&mut rx).await,
        ServerMessage::PlayerMovePath { request_id: 2, .. }
    ));
    drop(sampling);
    request.await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn prediction_cannot_delay_or_follow_a_click_goal() {
    let (game, id, mut rx, sampling) = paused_prediction_walker("prediction_click").await;
    let request = tokio::task::unconstrained(game.request_move_direction(
        id,
        1,
        std::f32::consts::FRAC_PI_2,
        1,
        0,
        false,
    ));
    tokio::pin!(request);
    assert!(futures_util::poll!(request.as_mut()).is_pending());
    let goal = tokio::task::unconstrained(game.request_move_goal(id, 2, 31.5, 1005.5, false));
    tokio::pin!(goal);
    assert!(futures_util::poll!(goal.as_mut()).is_ready());
    assert!(matches!(
        next_path(&mut rx).await,
        ServerMessage::PlayerMovePath { request_id: 2, .. }
    ));
    drop(sampling);
    request.await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn prediction_cannot_follow_newer_progress_for_the_same_request() {
    let (game, id, mut rx, sampling) = paused_prediction_walker("prediction_progress").await;
    tokio::time::pause();
    let request = tokio::task::unconstrained(game.request_move_direction(
        id,
        1,
        std::f32::consts::FRAC_PI_2,
        1,
        0,
        false,
    ));
    tokio::pin!(request);
    assert!(futures_util::poll!(request.as_mut()).is_pending());
    tokio::time::advance(Duration::from_millis(100)).await;
    let predictions = game.settle_goal_players(&[id]).await;
    let position = game.players.read().await[&id].position;
    assert!(position.x > 31.5);
    drop(sampling);
    game.send_direction_predictions(predictions).await;
    assert!(matches!(
        next_path(&mut rx).await,
        ServerMessage::PlayerMovePath { request_id: 1, position: current, .. } if current == position
    ));
    request.await;
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn prediction_discards_changed_world_or_player_state() {
    for change in [
        "passability",
        "height",
        "position",
        "mount",
        "death",
        "removed",
    ] {
        let (game, id, mut rx, sampling) =
            paused_prediction_walker(&format!("prediction_{change}")).await;
        tokio::time::pause();
        let request = tokio::task::unconstrained(game.request_move_direction(
            id,
            1,
            std::f32::consts::FRAC_PI_2,
            1,
            0,
            false,
        ));
        tokio::pin!(request);
        assert!(futures_util::poll!(request.as_mut()).is_pending());
        match change {
            "passability" => game.passability_write().clear(),
            "height" => {
                let raw = onlinerpg_terrain::height::encode_height(5.0)
                    .to_le_bytes()
                    .repeat(onlinerpg_terrain::defaults::VERTS_PER_SIDE.pow(2));
                game.height_sampler.update_tile(0, 16, &raw).await.unwrap();
            }
            "position" => game.players.write().await.get_mut(&id).unwrap().position.x -= 1.0,
            "mount" => {
                game.players.write().await.get_mut(&id).unwrap().mount =
                    Some(onlinerpg_shared::mount::MountKind::Horse)
            }
            "death" => game.players.write().await.get_mut(&id).unwrap().health = 0,
            "removed" => {
                game.players.write().await.remove(&id);
            }
            _ => unreachable!(),
        }
        drop(sampling);
        request.await;
        assert!(rx.try_recv().is_err(), "stale prediction after {change}");
        tokio::time::resume();
    }
}

#[tokio::test]
async fn direction_preserves_food_healing_during_simulation() {
    let (game, id, mut rx, sampling) = paused_direction_walker("direction_healing").await;
    game.start_food_regeneration(&id, 20).await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.1));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    game.tick_food_regeneration().await;
    assert_eq!(game.players.read().await[&id].health, 7);
    drop(sampling);
    tick.await;
    let player = game.players.read().await[&id].clone();
    assert_eq!(player.health, 7);
    assert!(player.position.x > 100.0);
    assert!((player.rotation - std::f32::consts::FRAC_PI_2).abs() < 0.01);
    let ServerMessage::PlayerMovePath { position, .. } = next_path(&mut rx).await else {
        unreachable!()
    };
    assert_eq!(position, player.position);
}

#[tokio::test]
async fn direction_preserves_damage_and_stops_if_killed_during_simulation() {
    for health in [3, 0] {
        let (game, id, mut rx, sampling) =
            paused_direction_walker(&format!("direction_damage_{health}")).await;
        let before = game.players.read().await[&id].clone();
        let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.1));
        tokio::pin!(tick);
        assert!(futures_util::poll!(tick.as_mut()).is_pending());
        {
            let mut players = game.players.write().await;
            let player = players.get_mut(&id).unwrap();
            player.health = health;
            player.last_combat_at = 123;
            player.gear.off_hand = Some("torch".into());
        }
        drop(sampling);
        tick.await;
        let player = game.players.read().await[&id].clone();
        assert_eq!(player.health, health);
        assert_eq!(player.last_combat_at, 123);
        assert_eq!(player.gear.off_hand.as_deref(), Some("torch"));
        if health == 0 {
            assert_eq!(player.position, before.position);
            assert_eq!(player.rotation, before.rotation);
            assert_eq!(player.floor_level, before.floor_level);
            assert!(game
                .goal_moves
                .lock(id)
                .await
                .as_ref()
                .unwrap()
                .direction
                .is_none());
            assert!(matches!(
                onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
                ServerMessage::PlayerMoveProgress {
                    request_id: 1,
                    status: MoveStatus::Stopped,
                    position,
                    ..
                } if position == before.position
            ));
        } else {
            assert!(player.position.x > before.position.x);
            assert!(game
                .goal_moves
                .lock(id)
                .await
                .as_ref()
                .unwrap()
                .direction
                .is_some());
        }
    }
}

#[tokio::test]
async fn direction_does_not_restore_a_player_removed_during_simulation() {
    let (game, id, _, sampling) = paused_direction_walker("direction_removed").await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.1));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    game.players.write().await.remove(&id);
    drop(sampling);
    tick.await;
    assert!(!game.players.read().await.contains_key(&id));
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
}

#[tokio::test]
async fn direction_is_server_driven_accelerates_and_stops_without_a_client_position() {
    let (game, id, mut rx) = walker("direction_acceleration", false).await;
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    next_path(&mut rx).await;
    assert_eq!(game.players.read().await[&id].position.x, 1.5);
    advance_direction(&game, id, 0.1).await;
    let first = game.players.read().await[&id].position.x;
    assert!(first > 1.5 && first < 1.7, "{first}");
    game.request_move_direction(id, 2, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    advance_direction(&game, id, 0.1).await;
    let second = game.players.read().await[&id].position.x;
    assert!(second - first > first - 1.5);
    game.stop_move_goal(id, 3).await;
    let stopped = game.players.read().await[&id].position;
    game.tick_player_movement(60.0).await;
    assert_eq!(game.players.read().await[&id].position, stopped);
    game.request_move_direction(id, 2, 0.0, 1, 0, false).await;
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
}

#[tokio::test]
async fn direction_renewal_only_extends_the_lease_without_waiting_for_movement() {
    let (game, id, mut rx) = walker("direction_renewal", false).await;
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    next_path(&mut rx).await;
    tokio::time::pause();
    let before = game.players.read().await[&id].clone();
    let advanced_at = game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .as_ref()
        .unwrap()
        .advanced_at;
    let version = game.player_action_versions.read().await[&id];
    tokio::time::advance(Duration::from_secs(1)).await;
    let keys = game.movement_region_keys(before.position, before.position, 2.0);
    let gate = game.movement_regions.lock(&keys, true).await;
    let renewal = game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false);
    tokio::pin!(renewal);
    assert!(futures_util::poll!(renewal.as_mut()).is_ready());
    drop(gate);
    assert_eq!(game.players.read().await[&id].position, before.position);
    assert_eq!(game.player_action_versions.read().await[&id], version);
    assert!(rx.try_recv().is_err());
    {
        let goals = game.goal_moves.lock(id).await;
        let direction = goals.as_ref().unwrap().direction.as_ref().unwrap();
        assert_eq!(direction.advanced_at, advanced_at);
        assert_eq!(
            direction.expires_at - Instant::now(),
            Duration::from_secs(3)
        );
    }
    game.tick_goal_movement().await;
    assert!(game.players.read().await[&id].position.x > before.position.x);
    next_path(&mut rx).await;
}

#[tokio::test]
async fn direction_keeps_sending_paths_between_one_second_renewals_and_expires_after_three() {
    let (game, id, mut rx) = walker("direction_renewal_clock", false).await;
    game.request_move_direction(id, 1, 0.0, 0, 1, false).await;
    next_path(&mut rx).await;
    tokio::time::pause();
    for tick in 1..=20 {
        tokio::time::advance(Duration::from_millis(200)).await;
        if tick % 5 == 0 {
            game.request_move_direction(id, 1, 0.0, 0, 1, false).await;
            assert!(rx.try_recv().is_err());
        }
        game.tick_goal_movement().await;
        next_path(&mut rx).await;
        assert!(game.has_test_movement(&id).await);
    }
    for _ in 0..14 {
        tokio::time::advance(Duration::from_millis(200)).await;
        game.tick_goal_movement().await;
        next_path(&mut rx).await;
        assert!(game.has_test_movement(&id).await);
    }
    tokio::time::advance(Duration::from_millis(200)).await;
    game.tick_goal_movement().await;
    assert!(!game.has_test_movement(&id).await);
    assert!(matches!(
        onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
        ServerMessage::PlayerMoveProgress {
            request_id: 1,
            status: MoveStatus::Stopped,
            ..
        }
    ));
    game.request_move_direction(id, 1, 0.0, 0, 1, false).await;
    assert!(!game.has_test_movement(&id).await);
}

#[tokio::test]
async fn direction_renewal_cannot_revive_an_expired_input_before_the_next_tick() {
    let (game, id, mut rx) = walker("direction_expired_renewal", false).await;
    game.request_move_direction(id, 1, 0.0, 0, 1, false).await;
    next_path(&mut rx).await;
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(3)).await;
    game.request_move_direction(id, 1, 0.0, 0, 1, false).await;
    assert!(!game.has_test_movement(&id).await);
    assert!(matches!(
        onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
        ServerMessage::PlayerMoveProgress {
            request_id: 1,
            status: MoveStatus::Stopped,
            ..
        }
    ));
}

#[tokio::test]
async fn direction_lease_and_collision_stop_without_automatic_restart() {
    let (game, id, _) = walker("direction_blocked", true).await;
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    advance_direction(&game, id, 2.0).await;
    assert!(game.players.read().await[&id].position.x < 3.71);
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
    game.passability_write()
        .insert("corridor".into(), corridor(false));
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
    game.request_move_direction(id, 2, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    {
        let mut states = game.goal_moves.lock(id).await;
        let direction = states.as_mut().unwrap().direction.as_mut().unwrap();
        direction.advanced_at = Instant::now() - Duration::from_secs(2);
        direction.expires_at = direction.advanced_at + Duration::from_millis(500);
    }
    let before = game.players.read().await[&id].position.x;
    game.advance_goal_players(&[id]).await;
    assert!(game.players.read().await[&id].position.x - before <= 1.51);
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
}

#[tokio::test]
async fn mounted_direction_turns_and_reverses_with_authoritative_facing() {
    use onlinerpg_shared::mount::MountKind;
    let game = make_test_game_state("mounted_direction");
    let mut player = make_player("mounted_direction", 100.0, 0.0);
    player.position.y = 5.0;
    player.mount = Some(MountKind::Horse);
    let id = player.id;
    game.add_player(player).await;
    game.request_move_direction(id, 1, 0.0, -1, 0, true).await;
    advance_direction(&game, id, 0.4).await;
    let reversed = game.players.read().await[&id].clone();
    assert!(
        reversed.position.z < 0.0 && reversed.position.z >= -0.61,
        "{:?}",
        reversed.position
    );
    assert!(reversed.rotation.abs() < 0.01);
    game.request_move_direction(id, 2, 0.0, 0, 1, false).await;
    let before = game.players.read().await[&id].position;
    advance_direction(&game, id, 0.2).await;
    let turned = game.players.read().await[&id].clone();
    assert_eq!(turned.position, before);
    assert!(turned.rotation < -0.4 && turned.rotation > -0.6);
}

#[tokio::test]
async fn a_door_cannot_close_on_a_body_and_settles_crossing_before_closing() {
    let game = make_test_game_state("goal_door_ordering");
    let dungeon_id = "skeleton_crypt";
    game.ensure_dungeon_runtime(dungeon_id).await;
    let door = dungeon::interior_doors(&game.dungeons.read().await[dungeon_id].layouts[0])
        .into_iter()
        .find(|door| !door.locked)
        .unwrap();
    let [ax, az, bx, bz] = game
        .dungeon_door_segment(dungeon_id, 1, door.door_id)
        .await
        .unwrap();
    let center = Position {
        x: (ax + bx) * 0.5,
        y: dungeon::floor_world_y(game.dungeon_defs.get(dungeon_id).unwrap().y, 1),
        z: (az + bz) * 0.5,
    };
    let mut player = make_player("door_body", center.x, center.z);
    player.position = center;
    player.floor_level = -1;
    let id = player.id;
    game.add_player(player).await;
    assert_eq!(
        game.toggle_dungeon_door(&id, dungeon_id, 1, door.door_id)
            .await,
        Some(true)
    );
    assert_eq!(
        game.toggle_dungeon_door(&id, dungeon_id, 1, door.door_id)
            .await,
        Some(true)
    );
    let (dx, dz) = if ax == bx { (1.0, 0.0) } else { (0.0, 1.0) };
    let before = Position {
        x: center.x - dx,
        z: center.z - dz,
        ..center
    };
    game.teleport_player(&id, before, 0.0, -1).await;
    let mut mover = make_player("door_crossing", before.x, before.z);
    mover.position = before;
    mover.floor_level = -1;
    let mover_id = mover.id;
    game.add_player(mover).await;
    let mut rx = game.register_connection_channel(&mover_id).await;
    game.request_move_goal(mover_id, 1, center.x + dx, center.z + dz, false)
        .await;
    next_path(&mut rx).await;
    game.goal_moves
        .lock(mover_id)
        .await
        .as_mut()
        .unwrap()
        .plan
        .as_mut()
        .unwrap()
        .advanced_at -= Duration::from_secs(1);
    assert_eq!(
        game.toggle_dungeon_door(&id, dungeon_id, 1, door.door_id)
            .await,
        Some(false)
    );
    let after = game.players.read().await[&mover_id].position;
    assert!(
        (after.x - center.x) * dx + (after.z - center.z) * dz > 0.31,
        "{after:?}"
    );
    assert!(game
        .goal_moves
        .lock(mover_id)
        .await
        .as_ref()
        .unwrap()
        .plan
        .is_none());
}

fn two_storey_house() -> RuntimePassability {
    let grid = |floor_level, y_base, cells| RuntimeFloorGrid {
        floor_level,
        origin_x: 0,
        origin_z: 0,
        width: 3,
        depth: 4,
        y_base,
        wall_height: 3.0,
        cells,
    };
    let mut ground = vec![0u8; 12];
    ground[2 + 2 * 3] = 4;
    ground[2 + 3 * 3] = 1;
    RuntimePassability {
        house_origin_x: 10.0,
        house_origin_z: 10.0,
        min_x: 10.0,
        max_x: 13.0,
        min_z: 10.0,
        max_z: 14.0,
        floors: vec![grid(0, 0.0, ground), grid(1, 3.1, vec![0u8; 12])],
        stairwells: vec![onlinerpg_shared::pathfinding::StairwellInfo {
            local_min_x: 0,
            local_min_z: 0,
            local_max_x: 1,
            local_max_z: 4,
            lower_floor: 0,
            upper_floor: 1,
            along_z: true,
            reversed: false,
        }],
        yields_to_trapped_mover: false,
        allows_projectiles: false,
        is_ground: true,
    }
}

#[tokio::test]
async fn house_stairs_change_floor_only_as_the_approved_route_advances() {
    let game = make_test_game_state("goal_house_stairs");
    game.passability_write()
        .insert("stairs".into(), two_storey_house());
    let player = make_player("climber", 10.5, 10.5);
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, 10.5, 13.5, false).await;
    next_path(&mut rx).await;
    assert_eq!(game.players.read().await[&id].floor_level, 0);
    advance(&game, id, 2.0).await;
    let top = game.players.read().await[&id].clone();
    assert_eq!(top.floor_level, 1, "{:?}", top.position);
    assert!((top.position.y - 3.1).abs() < 0.01);
    while rx.try_recv().is_ok() {}
    game.request_move_goal(id, 2, 10.5, 10.5, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 2.0).await;
    assert_eq!(game.players.read().await[&id].floor_level, 0);
}

/// [`two_storey_house`] walled in, the upper storey shut and the ground floor
/// open only through an east door at local (2, 1).
fn walled_two_storey_house() -> RuntimePassability {
    let mut house = two_storey_house();
    for floor in &mut house.floors {
        for z in 0..4 {
            for x in 0..3 {
                let cell = &mut floor.cells[x + z * 3];
                *cell |= u8::from(z == 0)
                    | u8::from(x == 2) << 1
                    | u8::from(z == 3) << 2
                    | u8::from(x == 0) << 3;
            }
        }
    }
    house.floors[0].cells[2 + 3] &= !2;
    house
}

/// Clicks `[x, y, z]` from the upper storey of [`walled_two_storey_house`]
/// and lets the walk finish.
async fn click_from_upstairs(name: &str, [x, y, z]: [f32; 3]) -> (Player, PathTermination) {
    let game = make_test_game_state(name);
    game.passability_write()
        .insert("house".into(), walled_two_storey_house());
    let mut player = make_player(name, 12.5, 12.5);
    player.position.y = 3.1;
    player.floor_level = 1;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    let goal = MoveGoal {
        request_id: 1,
        x,
        z,
        y: Some(y),
        ..MoveGoal::default()
    };
    game.request_move_goal_to(id, goal, None).await;
    let ServerMessage::PlayerMovePath { termination, .. } = next_path(&mut rx).await else {
        unreachable!()
    };
    advance(&game, id, 10.0).await;
    let player = game.players.read().await[&id].clone();
    let p = player.position;
    assert!((p.x - x).abs() < 0.01 && (p.z - z).abs() < 0.01, "{p:?}");
    (player, termination)
}

#[tokio::test]
async fn an_upstairs_click_outside_walks_down_the_stairs_and_out_the_door() {
    let (out, termination) = click_from_upstairs("goal_upstairs_out", [16.5, 0.0, 11.5]).await;
    assert_eq!(termination, PathTermination::Reached);
    assert_eq!(out.floor_level, 0);
}

#[tokio::test]
async fn an_upstairs_click_on_the_room_below_takes_the_stairs() {
    let (below, _) = click_from_upstairs("goal_upstairs_below", [12.5, 0.0, 12.5]).await;
    assert_eq!(below.floor_level, 0);
    assert!(below.position.y.abs() < 0.01, "{:?}", below.position);
}

#[tokio::test]
async fn an_upstairs_click_on_the_same_storey_stays_up() {
    let (up, _) = click_from_upstairs("goal_upstairs_same", [11.5, 3.1, 11.5]).await;
    assert_eq!(up.floor_level, 1);
}

#[tokio::test]
async fn terrain_edits_reheight_the_current_pose_and_remaining_route() {
    let game = make_test_game_state("goal_terrain_edit");
    let mut player = make_player("landscaper", 100.0, 10.0);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, 110.0, 10.0, false).await;
    next_path(&mut rx).await;
    let raw = onlinerpg_terrain::height::encode_height(7.0)
        .to_le_bytes()
        .repeat(onlinerpg_terrain::defaults::VERTS_PER_SIDE.pow(2));
    game.height_sampler.update_tile(2, 0, &raw).await.unwrap();
    advance(&game, id, 0.2).await;
    let ServerMessage::PlayerMovePath {
        position,
        waypoints,
        ..
    } = next_path(&mut rx).await
    else {
        unreachable!()
    };
    assert!((position.y - 7.0).abs() < 0.01, "{position:?}");
    assert!(waypoints.iter().all(|p| (p.position.y - 7.0).abs() < 0.01));
    let current = game.players.read().await[&id].position;
    assert!(
        (current.y - 7.0).abs() < 0.01 && current.x > 100.0,
        "{current:?}"
    );
}

#[tokio::test]
async fn mounted_goal_preserves_turn_time_and_honors_stop() {
    let game = make_test_game_state("goal_mounted_turn");
    let mut player = make_player("rider", 100.5, 10.5);
    player.position.y = 5.0;
    player.mount = Some(onlinerpg_shared::mount::MountKind::Horse);
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    game.request_move_goal(id, 1, 100.5, 1.5, false).await;
    let ServerMessage::PlayerMovePath { waypoints, .. } = next_path(&mut rx).await else {
        unreachable!()
    };
    assert!(waypoints
        .iter()
        .all(|point| point.rotation.is_some() && point.travel_seconds.is_some()));
    advance(&game, id, 0.1).await;
    let current = game.players.read().await[&id].clone();
    assert!(current.rotation.abs() < 0.5, "{}", current.rotation);
    assert!(
        current.position.dist_xz_sq(&Position {
            x: 100.5,
            y: 5.0,
            z: 10.5
        }) < 0.9
    );
    game.stop_move_goal(id, 2).await;
    let stopped = game.players.read().await[&id].position;
    advance(&game, id, 3.0).await;
    assert_eq!(game.players.read().await[&id].position, stopped);
}

async fn fenced_rider(
    name: &str,
    gaps: bool,
    x: f32,
    z: f32,
    rotation: f32,
) -> (
    GameState,
    PlayerId,
    tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
) {
    use onlinerpg_shared::fence::{Fence, FenceAxis, FenceEdge};
    let game = make_test_game_state(name);
    let mut fences: std::collections::HashMap<String, Vec<Fence>> = Default::default();
    for post in (90..110).filter(|post| !gaps || post % 2 == 0) {
        let edge = FenceEdge {
            x: post,
            z: 1,
            axis: FenceAxis::X,
        };
        fences.entry(edge.cache_key()).or_default().push(Fence {
            edge,
            y: 5.0,
            owner_id: 1,
        });
    }
    let mut cache = game.passability_write();
    for (key, group) in fences {
        onlinerpg_shared::fence::sync_passability(&mut cache, &key, &group);
    }
    drop(cache);
    let mut player = make_player(name, x, z);
    player.position.y = 5.0;
    player.rotation = rotation;
    player.mount = Some(onlinerpg_shared::mount::MountKind::Horse);
    let id = player.id;
    game.add_player(player).await;
    let rx = game.register_connection_channel(&id).await;
    (game, id, rx)
}

#[tokio::test]
async fn a_rider_facing_a_fence_turns_in_place_before_leaving() {
    let (game, id, mut rx) = fenced_rider("goal_mounted_fence", false, 100.0, 0.995, 0.0).await;
    game.request_move_goal(id, 1, 100.0, -3.0, false).await;
    let ServerMessage::PlayerMovePath {
        termination,
        waypoints,
        ..
    } = next_path(&mut rx).await
    else {
        unreachable!()
    };
    assert_eq!(termination, PathTermination::Reached);
    assert_eq!(waypoints[0].position.z, 0.995);
    assert!(waypoints[0].rotation.unwrap().abs() > 3.1);
    advance(&game, id, 10.0).await;
    let arrived = game.players.read().await[&id].position;
    assert!(
        arrived.z < -2.9 && (arrived.x - 100.0).abs() < 0.1,
        "{arrived:?}"
    );
}

#[tokio::test]
async fn a_rider_beside_a_gapped_fence_rides_through_a_one_metre_gap() {
    let (game, id, mut rx) =
        fenced_rider("goal_mounted_gap", true, 101.2, 0.95, -45_f32.to_radians()).await;
    game.request_move_goal(id, 1, 98.5, 4.5, false).await;
    let ServerMessage::PlayerMovePath { termination, .. } = next_path(&mut rx).await else {
        unreachable!()
    };
    assert_eq!(termination, PathTermination::Reached);
    advance(&game, id, 10.0).await;
    let arrived = game.players.read().await[&id].position;
    assert!(
        (arrived.x - 98.5).abs() < 0.1 && (arrived.z - 4.5).abs() < 0.1,
        "{arrived:?}"
    );
}

#[tokio::test]
async fn a_house_click_can_stop_inside_the_entrance_without_truncating_interaction_goals() {
    use onlinerpg_shared::housing::{HouseData, RoomData};
    let game = make_test_game_state("goal_house_entry");
    let room: RoomData = serde_json::from_value(serde_json::json!({
        "localX":0,"localZ":0,"sizeX":8,"sizeZ":6,"floorLevel":0,
        "floorTexture":0,"roofTexture":0,"wallHeight":3,
        "wallNorth":[],"wallSouth":[],"wallEast":[],"wallWest":[]
    }))
    .unwrap();
    let house = HouseData {
        id: "r0_0_1".into(),
        owner_id: String::new(),
        source_scroll_id: None,
        style: 0,
        origin: Position {
            x: 10.0,
            y: 5.0,
            z: 10.0,
        },
        rooms: vec![room],
        passability: vec![onlinerpg_shared::housing::PassabilityGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: 8,
            depth: 6,
            cells: vec![0; 48],
        }],
    };
    game.housing_io.write_house(&house).await.unwrap();
    game.passability_add_house(&house).await;
    let mut player = make_player("visitor", 8.5, 12.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;
    let goal = MoveGoal {
        request_id: 1,
        x: 16.5,
        z: 12.5,
        stop_at_entrance: true,
        ..MoveGoal::default()
    };
    game.request_move_goal_to(id, goal, None).await;
    next_path(&mut rx).await;
    advance(&game, id, 5.0).await;
    let entered = game.players.read().await[&id].position;
    assert!((10.5..11.0).contains(&entered.x), "{entered:?}");
    while rx.try_recv().is_ok() {}
    game.request_move_goal(id, 2, 16.5, 12.5, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 5.0).await;
    assert!((game.players.read().await[&id].position.x - 16.5).abs() < 0.01);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "5000-player movement benchmark; run explicitly in release mode"]
async fn movement_load_5000() {
    let game = make_test_game_state("goal_load_5000");
    let mut ids = Vec::new();
    let mut channels = Vec::new();
    for index in 0..5000 {
        let mut player = make_player(
            &format!("load_{index}"),
            1000.5 + (index % 100) as f32 * 32.0,
            1000.5 + (index / 100) as f32 * 32.0,
        );
        player.position.y = 5.0;
        ids.push(player.id);
        game.player_spatial_cells
            .write()
            .await
            .insert(player.id, &player.position);
        channels.push(game.register_connection_channel(&player.id).await);
        game.goal_moves.register(player.id);
        game.players.write().await.insert(player.id, player);
    }
    let started = std::time::Instant::now();
    let mut tasks = tokio::task::JoinSet::new();
    for &id in &ids {
        let game = game.clone();
        tasks.spawn(async move {
            let p = game.players.read().await[&id].position;
            game.request_move_goal(id, 1, p.x + 12.0, p.z, false).await;
            search_finished(&game, id).await;
        });
        if tasks.len() >= 64 {
            tasks.join_next().await.unwrap().unwrap();
        }
    }
    while let Some(result) = tasks.join_next().await {
        result.unwrap();
    }
    let approval_ms = started.elapsed().as_secs_f64() * 1000.0;
    let mut approved = 0;
    for &id in &ids {
        approved += usize::from(
            game.goal_moves
                .lock(id)
                .await
                .as_ref()
                .is_some_and(|s| s.plan.is_some()),
        );
    }
    assert_eq!(approved, 5000);
    for channel in &mut channels {
        while channel.try_recv().is_ok() {}
    }
    let mut elapsed = Vec::new();
    let mut packets = 0usize;
    let mut bytes = 0usize;
    for _ in 0..10 {
        let now = Instant::now();
        for &id in &ids {
            let mut slot = game.goal_moves.lock(id).await;
            let Some(state) = slot.as_mut() else {
                continue;
            };
            if let Some(plan) = &mut state.plan {
                plan.advanced_at = now - Duration::from_millis(200);
            }
        }
        let tick = std::time::Instant::now();
        game.tick_goal_movement().await;
        elapsed.push(tick.elapsed().as_secs_f64() * 1000.0);
        for channel in &mut channels {
            while let Ok(packet) = channel.try_recv() {
                packets += 1;
                bytes += packet.len();
            }
        }
    }
    elapsed.sort_by(f64::total_cmp);
    eprintln!("movement_load_5000 approved={approved} approval_ms={approval_ms:.2} tick_p50_ms={:.2} tick_max_ms={:.2} packets={packets} bytes={bytes}",elapsed[5],elapsed[9]);
}

#[tokio::test]
async fn a_slow_player_does_not_block_another_player_in_the_same_region() {
    let (game, id, _, sampling) = paused_direction_walker("independent_players").await;
    let mut other = make_player("independent_neighbor", 101.0, 10.0);
    other.position.y = 5.0;
    let other_id = other.id;
    game.add_player(other).await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.2));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    assert!(game.goal_moves.entry(id).try_lock().is_err());
    tokio::time::timeout(Duration::from_millis(100), game.stop_move_goal(other_id, 1))
        .await
        .expect("another player's stop is independent of the slow player");
    let destination = Position {
        x: 103.0,
        y: 5.0,
        z: 10.0,
    };
    tokio::time::timeout(
        Duration::from_millis(100),
        game.teleport_player(&other_id, destination, 0.0, 0),
    )
    .await
    .expect("readers in the same region can relocate independently");
    assert_eq!(game.players.read().await[&other_id].position, destination);
    drop(sampling);
    tick.await;
}

#[tokio::test]
async fn teleport_waits_for_its_own_simulation_and_invalidates_its_forecast() {
    let (game, id, mut rx, sampling) = paused_direction_walker("serialized_teleport").await;
    game.reset_world_view(&id).await;
    while rx.try_recv().is_ok() {}
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.2));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    let destination = Position {
        x: 1000.0,
        y: 5.0,
        z: 1000.0,
    };
    let teleport = tokio::task::unconstrained(game.teleport_player(&id, destination, 1.0, 0));
    tokio::pin!(teleport);
    assert!(futures_util::poll!(teleport.as_mut()).is_pending());
    drop(sampling);
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(tick, teleport);
    })
    .await
    .expect("movement and teleport complete without deadlock");
    assert_eq!(game.players.read().await[&id].position, destination);
    assert!(game
        .goal_moves
        .lock(id)
        .await
        .as_ref()
        .unwrap()
        .direction
        .is_none());
    let ids = game
        .player_spatial_cells
        .read()
        .await
        .keys_near(&destination, 1.0)
        .copied()
        .collect::<Vec<_>>();
    assert!(ids.contains(&id));
    let mut teleported = false;
    while let Ok(bytes) = rx.try_recv() {
        let messages = match onlinerpg_shared::deserialize_server_msg(&bytes).unwrap() {
            ServerMessage::WorldUpdate { events, .. } => events
                .into_iter()
                .flat_map(|event| event.messages)
                .collect(),
            message => vec![message],
        };
        for message in messages {
            match message {
                ServerMessage::PlayerTeleported { .. } => teleported = true,
                ServerMessage::PlayerMovePath { .. } => {
                    assert!(!teleported, "old forecast followed teleport")
                }
                _ => {}
            }
        }
    }
    assert!(teleported);
}

#[tokio::test]
async fn regional_writer_waits_for_local_movement_only() {
    let (game, id, _, sampling) = paused_direction_walker("regional_writer").await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.2));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    let at = game.players.read().await[&id].position;
    let keys = game.movement_region_keys(at, at, 0.31);
    let local = game.movement_regions.lock(&keys, true);
    tokio::pin!(local);
    assert!(futures_util::poll!(local.as_mut()).is_pending());
    let far = Position {
        x: at.x + 512.0,
        ..at
    };
    let far_keys = game.movement_region_keys(far, far, 0.31);
    let other = tokio::time::timeout(
        Duration::from_millis(100),
        game.movement_regions.lock(&far_keys, true),
    )
    .await
    .expect("unrelated region is writable");
    drop(other);
    drop(sampling);
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(tick, async {
            drop(local.await);
        });
    })
    .await
    .expect("writer completes when local movement releases its region");
}

#[tokio::test]
async fn movement_rechecks_its_region_after_a_teleport_while_waiting_at_a_boundary() {
    let game = make_test_game_state("region_revalidation");
    let mut player = make_player("region_revalidation", 95.0, 1000.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    game.request_move_direction(id, 1, std::f32::consts::FRAC_PI_2, 1, 0, false)
        .await;
    let boundary = Position {
        x: 97.0,
        y: 5.0,
        z: 1000.5,
    };
    let keys = game.movement_region_keys(boundary, boundary, 0.31);
    let writer = game.movement_regions.lock(&keys, true).await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.5));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    assert!(game.goal_moves.entry(id).try_lock().is_ok());
    let destination = Position {
        x: 2000.0,
        ..boundary
    };
    tokio::time::timeout(
        Duration::from_secs(1),
        game.teleport_player(&id, destination, 0.0, 0),
    )
    .await
    .expect("region wait does not hold the player's lock");
    drop(writer);
    tick.await;
    assert_eq!(game.players.read().await[&id].position, destination);
}

#[tokio::test]
async fn regional_readers_share_cells_and_writers_respect_the_world_seam() {
    use onlinerpg_shared::{WORLD_MAX_X, WORLD_MIN_X};
    let game = make_test_game_state("region_seam");
    let from = Position {
        x: WORLD_MAX_X - 0.5,
        y: 5.0,
        z: 1000.0,
    };
    let to = Position {
        x: WORLD_MIN_X + 0.5,
        ..from
    };
    let keys = game.movement_region_keys(from, to, 0.31);
    let first = game.movement_regions.lock(&keys, false).await;
    let second = game.movement_regions.lock(&keys, false).await;
    for point in [from, to] {
        let keys = game.movement_region_keys(point, point, 0.31);
        let write = game.movement_regions.lock(&keys, true);
        tokio::pin!(write);
        assert!(futures_util::poll!(write.as_mut()).is_pending());
    }
    drop(first);
    drop(second);
    let write = game.movement_regions.lock(&keys, true).await;
    drop(write);
}

#[tokio::test]
async fn dungeon_entrances_and_all_floors_share_the_dungeon_lock() {
    let game = make_test_game_state("region_dungeon");
    let entrance = game.dungeon_defs.all().next().unwrap();
    let from = entrance.position();
    let (ox, oz) = dungeon::dungeon_origin(from.x, from.z);
    let below = Position {
        x: ox + 2.0,
        z: oz + 2.0,
        y: from.y - 100.0,
    };
    let entrance_keys = game.movement_region_keys(from, from, 0.31);
    let below_keys = game.movement_region_keys(below, below, 0.31);
    let reader = game.movement_regions.lock(&entrance_keys, false).await;
    let writer = game.movement_regions.lock(&below_keys, true);
    tokio::pin!(writer);
    assert!(futures_util::poll!(writer.as_mut()).is_pending());
    let remote = Position {
        x: from.x + 1024.0,
        ..from
    };
    let remote_keys = game.movement_region_keys(remote, remote, 0.31);
    let remote_writer = game.movement_regions.lock(&remote_keys, true).await;
    drop(remote_writer);
    drop(reader);
    drop(writer.await);
}

#[tokio::test]
async fn disconnect_waits_for_movement_and_stale_work_cannot_restore_its_lock() {
    let (game, id, _, sampling) = paused_direction_walker("serialized_disconnect").await;
    let tick = tokio::task::unconstrained(advance_direction(&game, id, 0.2));
    tokio::pin!(tick);
    assert!(futures_util::poll!(tick.as_mut()).is_pending());
    let disconnect = tokio::task::unconstrained(game.remove_player(&id));
    tokio::pin!(disconnect);
    assert!(futures_util::poll!(disconnect.as_mut()).is_pending());
    drop(sampling);
    tokio::time::timeout(Duration::from_secs(5), async {
        tokio::join!(tick, disconnect);
    })
    .await
    .expect("disconnect serializes with its in-flight movement");
    assert!(!game.players.read().await.contains_key(&id));
    assert!(!game.goal_moves.ids().contains(&id));
    game.advance_goal_players(&[id]).await;
    assert!(!game.goal_moves.ids().contains(&id));
}

#[tokio::test]
async fn a_dead_click_mover_receives_stopped_without_changing_position() {
    let (game, id, mut rx) = walker("dead_click_progress", false).await;
    game.request_move_goal(id, 1, 6.5, 1.5, false).await;
    next_path(&mut rx).await;
    search_finished(&game, id).await;
    game.players.write().await.get_mut(&id).unwrap().health = 0;
    let before = game.players.read().await[&id].position;
    advance(&game, id, 1.0).await;
    assert_eq!(game.players.read().await[&id].position, before);
    assert!(matches!(
        onlinerpg_shared::deserialize_server_msg(&rx.try_recv().unwrap()).unwrap(),
        ServerMessage::PlayerMoveProgress {
            status: MoveStatus::Stopped,
            ..
        }
    ));
}

#[tokio::test]
async fn a_rider_already_facing_the_goal_is_routed_in_metre_steps() {
    use onlinerpg_shared::mount::MountKind;
    let game = make_test_game_state("goal_mounted_straight");
    let mut player = make_player("rider", 100.5, 10.5);
    player.position.y = 5.0;
    let route = [PathWaypoint {
        x: 100.5,
        z: 60.5,
        floor: 0,
    }];
    let (points, termination) = game.mount_route(&player, &route, MountKind::Horse).await;
    assert_eq!(termination, None);
    assert_eq!(points.len(), 50);
    let seconds: f32 = points.iter().filter_map(|p| p.travel_seconds).sum();
    let speed = PLAYER_MOVE_SPEED * MountKind::Horse.speed_mult();
    assert!((seconds - 50.0 / speed).abs() < 1e-3, "{seconds}");
}

/// Timing of mounted route building on the real terrain along the north road.
/// Run: cargo test -p onlinerpg-server --release mounted_route_build_timing -- --ignored --nocapture
#[tokio::test]
#[ignore]
async fn mounted_route_build_timing() {
    use onlinerpg_shared::mount::MountKind;
    let terrain = || {
        onlinerpg_terrain::io::TerrainIO::new(
            concat!(env!("CARGO_MANIFEST_DIR"), "/../data/terrain").into(),
        )
    };
    let game = make_game_state_with("mount_route_timing", terrain(), terrain());
    let file: crate::npc_schedule::ScheduleFile = serde_json::from_str(include_str!(
        "../../../../agent-client/data/npcs/garrick/schedule.json"
    ))
    .unwrap();
    let road = &file
        .schedule
        .iter()
        .find(|e| e.waypoints.len() > 10)
        .unwrap()
        .waypoints;
    let mut player = make_player("rider", road[0][0], road[0][2]);
    player.position.y = game.surface_ground_y(0, &player.position, 1.0, None).await;
    for metres in [100.0_f32, 400.0, 1100.0] {
        let mut route = Vec::new();
        let mut length = 0.0;
        for pair in road.windows(2) {
            if length >= metres {
                break;
            }
            length += (pair[1][0] - pair[0][0]).hypot(pair[1][2] - pair[0][2]);
            route.push(PathWaypoint {
                x: pair[1][0],
                z: pair[1][2],
                floor: 0,
            });
        }
        let started = std::time::Instant::now();
        let (points, termination) = game.mount_route(&player, &route, MountKind::Horse).await;
        let cold = started.elapsed();
        let runs = 20;
        let started = std::time::Instant::now();
        for _ in 0..runs {
            game.mount_route(&player, &route, MountKind::Horse).await;
        }
        let warm = started.elapsed() / runs;
        let seconds: f32 = points.iter().filter_map(|p| p.travel_seconds).sum();
        eprintln!(
            "route {length:>6.0} m: {:>5} points, ride {seconds:>6.1} s, end {termination:?}, build cold {cold:>9.2?} warm {warm:>9.2?}",
            points.len()
        );
    }
}

async fn stand(game: &GameState, name: &str, x: f32, z: f32, y: f32) -> PlayerId {
    let mut player = make_player(name, x, z);
    player.position.y = y;
    let id = player.id;
    game.add_player(player).await;
    id
}

fn xz_gap(a: Position, b: Position) -> f32 {
    a.dist_xz_sq(&b).sqrt()
}

const SPOT: Position = Position {
    x: 6.5,
    y: 5.0,
    z: 1.5,
};

/// A walker on flat ground that has just reached `SPOT`.
async fn walk_onto_spot(
    game: &GameState,
    name: &str,
) -> (PlayerId, tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>) {
    let walker = stand(game, &format!("{name}_walker"), 1.5, 1.5, SPOT.y).await;
    let mut rx = game.register_connection_channel(&walker).await;
    game.request_move_goal(walker, 1, SPOT.x, SPOT.z, false)
        .await;
    next_path(&mut rx).await;
    advance(game, walker, 10.0).await;
    let arrived = game.players.read().await[&walker].position;
    assert_eq!((arrived.x, arrived.z), (SPOT.x, SPOT.z));
    (walker, rx)
}

async fn arrive_on_stander(
    name: &str,
    invisible: bool,
) -> (
    GameState,
    PlayerId,
    PlayerId,
    tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
) {
    let game = make_flat_world_game_state(name);
    let standing = stand(&game, &format!("{name}_stander"), SPOT.x, SPOT.z, SPOT.y).await;
    game.players
        .write()
        .await
        .get_mut(&standing)
        .unwrap()
        .invisible = invisible;
    let (walker, rx) = walk_onto_spot(&game, name).await;
    (game, walker, standing, rx)
}

async fn last_status(
    rx: &mut tokio::sync::mpsc::UnboundedReceiver<bytes::Bytes>,
) -> (usize, Option<MoveStatus>) {
    let (mut paths, mut status) = (0, None);
    while let Ok(bytes) = rx.try_recv() {
        match onlinerpg_shared::deserialize_server_msg(&bytes).unwrap() {
            ServerMessage::PlayerMovePath { .. } => paths += 1,
            ServerMessage::PlayerMoveProgress { status: s, .. } => status = Some(s),
            _ => {}
        }
    }
    (paths, status)
}

#[tokio::test]
async fn arriving_on_a_standing_player_walks_one_cell_aside() {
    let (game, walker, _, mut rx) = arrive_on_stander("sidestep_open", false).await;
    assert_eq!(last_status(&mut rx).await, (1, None));
    advance(&game, walker, 1.0).await;
    let end = game.players.read().await[&walker].position;
    assert_eq!(
        (end.x, end.z),
        (6.5, 0.5),
        "sideways into the next cell's centre"
    );
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Arrived)));
}

#[tokio::test]
async fn a_walled_side_step_takes_the_open_direction() {
    let (game, walker, mut rx) = walker("sidestep_corridor", false).await;
    stand(&game, "sidestep_corridor_stander", 5.5, 1.5, 0.0).await;
    game.request_move_goal(walker, 1, 5.5, 1.5, false).await;
    next_path(&mut rx).await;
    advance(&game, walker, 10.0).await;
    advance(&game, walker, 1.0).await;
    let end = game.players.read().await[&walker].position;
    assert!(
        (end.x - 6.5).abs() < 0.01 && (end.z - 1.5).abs() < 0.01,
        "{end:?}"
    );
}

#[tokio::test]
async fn with_every_spot_taken_the_walker_stays_put() {
    let (game, walker, mut rx) = walker("sidestep_crowded", false).await;
    for (i, x) in [3.9, 4.7, 5.5, 6.3].into_iter().enumerate() {
        stand(&game, &format!("sidestep_crowded_{i}"), x, 1.5, 0.0).await;
    }
    game.request_move_goal(walker, 1, 5.5, 1.5, false).await;
    next_path(&mut rx).await;
    advance(&game, walker, 10.0).await;
    let end = game.players.read().await[&walker].position;
    assert_eq!((end.x, end.z), (5.5, 1.5));
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Arrived)));
    assert!(!game.has_test_movement(&walker).await);
}

#[tokio::test]
async fn an_invisible_player_is_not_stepped_around() {
    let (game, walker, _, mut rx) = arrive_on_stander("sidestep_cloak", true).await;
    assert!(!game.has_test_movement(&walker).await);
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Arrived)));
}

#[tokio::test]
async fn walkers_converging_on_one_spot_all_end_apart() {
    let game = make_flat_world_game_state("sidestep_crowd");
    let mut ids = vec![stand(&game, "sidestep_crowd_stander", 6.5, 6.5, 5.0).await];
    for (i, (x, z)) in [(1.5, 6.5), (11.5, 6.5), (6.5, 1.5), (6.5, 11.5)]
        .into_iter()
        .enumerate()
    {
        let id = stand(&game, &format!("sidestep_crowd_{i}"), x, z, 5.0).await;
        game.request_move_goal(id, 1, 6.5, 6.5, false).await;
        search_finished(&game, id).await;
        ids.push(id);
    }
    for _ in 0..8 {
        game.advance_test_movement(1.0).await;
    }
    let players = game.players.read().await;
    for (i, a) in ids.iter().enumerate() {
        for b in &ids[i + 1..] {
            let gap = xz_gap(players[a].position, players[b].position);
            assert!(
                gap >= OVERLAP_M,
                "{} and {} overlap at {gap}",
                players[a].name,
                players[b].name
            );
        }
    }
}

#[tokio::test]
async fn a_partial_route_still_reports_partial_after_stepping_aside() {
    let (game, walker, mut rx) = walker("sidestep_partial", true).await;
    game.request_move_goal(walker, 1, 6.5, 1.5, false).await;
    let ServerMessage::PlayerMovePath { waypoints, .. } = next_path(&mut rx).await else {
        unreachable!()
    };
    let end = waypoints.last().unwrap().position;
    stand(&game, "sidestep_partial_stander", end.x, end.z, end.y).await;
    advance(&game, walker, 10.0).await;
    assert_eq!(last_status(&mut rx).await, (1, None));
    advance(&game, walker, 1.0).await;
    let at = game.players.read().await[&walker].position;
    assert!(xz_gap(at, end) >= OVERLAP_M, "{at:?} still on {end:?}");
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Partial)));
}

#[tokio::test]
async fn arriving_on_a_monster_steps_aside_but_a_corpse_is_ignored() {
    use crate::types::MonsterState;
    for (state, steps) in [(MonsterState::Idle, true), (MonsterState::Dead, false)] {
        let name = format!("sidestep_monster_{state:?}");
        let game = make_flat_world_game_state(&name);
        let mut monster = make_monster(&name, SPOT, 0);
        monster.state = state;
        game.monsters.write().await.insert(name.clone(), monster);
        let (walker, _rx) = walk_onto_spot(&game, &name).await;
        advance(&game, walker, 1.0).await;
        let gap = xz_gap(game.players.read().await[&walker].position, SPOT);
        assert_eq!(gap > 0.7, steps, "{state:?}: gap {gap}");
    }
}

#[tokio::test]
async fn standing_on_an_inn_chair_escapes_and_reaches_goal() {
    use onlinerpg_shared::furniture::FurniturePlacement;
    use onlinerpg_shared::housing::HouseData;

    let game = make_flat_world_game_state("karl_inn_chair_escape");
    let mut inn: HouseData = serde_json::from_str(include_str!(
        "../../../../data-src/house-templates/aldermark-inn.json"
    ))
    .unwrap();
    inn.origin.y = 5.0;
    game.passability_add_house(&inn).await;
    game.sync_region_furniture(
        -2,
        4,
        &[
            FurniturePlacement {
                id: 30,
                type_id: "table".into(),
                x: -1450.45,
                y: 5.0,
                z: 4753.4224,
                rotation_deg: 0.0,
                floor_level: 0,
                open_doors: 0,
            },
            FurniturePlacement {
                id: 128,
                type_id: "chair".into(),
                x: -1451.7,
                y: 5.0,
                z: 4753.42,
                rotation_deg: 90.0,
                floor_level: 0,
                open_doors: 0,
            },
        ],
    );
    let mut karl = make_player("Karl", -1451.7, 4753.42);
    karl.position.y = 5.0;
    let id = karl.id;
    game.add_player(karl).await;
    let mut rx = game.register_connection_channel(&id).await;

    game.request_move_goal(id, 1, -1449.5, 4751.5, false).await;
    next_path(&mut rx).await;
    advance(&game, id, 15.0).await;
    let after = game.players.read().await[&id].position;
    assert!(
        shortest_world_delta_x(after.x, -1449.5).hypot(after.z - 4751.5) < 0.6,
        "Karl failed to escape chair cell: {after:?}"
    );
}

#[tokio::test]
async fn standing_on_furniture_escapes_on_direction_move() {
    use onlinerpg_shared::furniture::FurniturePlacement;

    let game = make_flat_world_game_state("direction_chair_escape");
    game.sync_region_furniture(
        0,
        0,
        &[FurniturePlacement {
            id: 7,
            type_id: "chair".into(),
            x: 5.5,
            y: 5.0,
            z: 5.5,
            rotation_deg: 0.0,
            floor_level: 0,
            open_doors: 0,
        }],
    );
    let mut player = make_player("Walker", 5.5, 5.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let _rx = game.register_connection_channel(&id).await;

    game.request_move_direction(id, 1, 0.0, 1, 0, false).await;
    let nudged = game.players.read().await[&id].position;
    assert!(
        !pathfinding::is_cell_sealed(&game.passability_read(), nudged.x, nudged.z, 0, Some(5.0)),
        "direction move did not escape furniture cell: {nudged:?}"
    );
}

#[test]
fn swept_blocked_allows_exiting_center_of_sealed_furniture_cell_but_not_walls() {
    use onlinerpg_shared::pathfinding::{
        build_furniture_passability, FurniturePiece, RuntimeFloorGrid, RuntimePassability,
    };

    let furniture = build_furniture_passability(&[FurniturePiece {
        cells: vec![(0, 0)],
        floor_level: 0,
        y_base: 5.0,
        wall_height: 1.0,
    }])
    .unwrap();
    let wall = RuntimePassability {
        house_origin_x: 0.0,
        house_origin_z: 0.0,
        min_x: 0.0,
        max_x: 1.0,
        min_z: 0.0,
        max_z: 1.0,
        floors: vec![RuntimeFloorGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: 1,
            depth: 1,
            y_base: 5.0,
            wall_height: 3.0,
            cells: vec![4], // south wall on z = 1.0
        }],
        stairwells: Vec::new(),
        yields_to_trapped_mover: false,
        allows_projectiles: false,
        is_ground: true,
    };
    let cache = PassabilityCache::from([("furniture".into(), furniture), ("wall".into(), wall)]);
    let center = Position {
        x: 0.5,
        y: 5.0,
        z: 0.5,
    };
    // Exiting north across the furniture edge is allowed even within 0.3m of z = 0.0.
    assert!(!swept_blocked(&cache, center, 0.0, -0.35, 0));
    assert!(!swept_blocked(&cache, center, 0.0, -0.6, 0));
    // Stepping south toward or across the non-yielding wall remains blocked.
    assert!(swept_blocked(&cache, center, 0.0, 0.35, 0));
    assert!(swept_blocked(&cache, center, 0.0, 0.6, 0));
}

#[tokio::test]
async fn chase_move_goal_stops_at_stop_range_in_front_of_monster() {
    let game = make_flat_world_game_state("chase_stop_range");
    let monster_pos = Position {
        x: 5.5,
        y: 5.0,
        z: 1.5,
    };
    let monster = make_monster("m1", monster_pos, 0);
    game.monsters.write().await.insert("m1".into(), monster);
    let mut player = make_player("Chaser", 1.5, 1.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;

    let goal = MoveGoal {
        request_id: 1,
        x: 10.5,
        z: 1.5,
        sprinting: true,
        chase_monster_id: Some("m1".into()),
        stop_range: Some(1.75),
        ..MoveGoal::default()
    };
    game.request_move_goal_to(id, goal, None).await;
    next_path(&mut rx).await;
    advance(&game, id, 5.0).await;

    let after = game.players.read().await[&id].position;
    assert!(
        after.x < monster_pos.x,
        "chaser passed the monster: {after:?}"
    );
    let gap = xz_gap(after, monster_pos);
    assert!(
        (gap - 1.75).abs() < 0.05,
        "expected stop near 1.75m from monster, got {gap:.3}m at {after:?}"
    );
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Arrived)));
}

#[tokio::test]
async fn chase_move_goal_uses_live_chase_pose_when_monster_registry_is_stale() {
    let game = make_flat_world_game_state("chase_live_pose");
    let stale_pos = Position {
        x: 9.0,
        y: 5.0,
        z: 1.5,
    };
    let live_pos = Position {
        x: 5.5,
        y: 5.0,
        z: 1.5,
    };
    let monster = make_monster("m1", stale_pos, 0);
    game.monsters.write().await.insert("m1".into(), monster);
    game.chase_poses.write().unwrap().insert(
        "m1".into(),
        crate::game_state::LiveMonsterPose {
            position: live_pos,
            rotation: -std::f32::consts::FRAC_PI_2,
            vx: -4.5,
            vz: 0.0,
            updated_at: std::time::Instant::now(),
        },
    );
    let mut player = make_player("Chaser", 1.5, 1.5);
    player.position.y = 5.0;
    let id = player.id;
    game.add_player(player).await;
    let mut rx = game.register_connection_channel(&id).await;

    let goal = MoveGoal {
        request_id: 1,
        x: 10.5,
        z: 1.5,
        sprinting: true,
        chase_monster_id: Some("m1".into()),
        stop_range: Some(1.75),
        ..MoveGoal::default()
    };
    game.request_move_goal_to(id, goal, None).await;
    next_path(&mut rx).await;
    advance(&game, id, 5.0).await;

    let after = game.players.read().await[&id].position;
    let gap_to_live = live_pos.x - after.x;
    assert!(
        gap_to_live >= 1.75,
        "player ran too close to live chasing monster: after={after:?} live={live_pos:?} gap={gap_to_live:.3}"
    );
    assert_eq!(last_status(&mut rx).await, (0, Some(MoveStatus::Arrived)));
}

#[tokio::test]
async fn chase_does_not_stop_at_a_patrolling_monsters_last_broadcast() {
    let game = make_flat_world_game_state("chase_patrol");
    let mut player = make_player("Chaser", 0.0, 0.0);
    game.add_player(player.clone()).await;
    let spawn = Position {
        x: 6.0,
        y: 5.0,
        z: 0.0,
    };
    let mut monster = make_monster("m1", spawn, 0);
    monster.monster_type = "gnoll".into();
    game.monsters.write().await.insert("m1".into(), monster);
    let goal = MoveGoal {
        chase_monster_id: Some("m1".into()),
        stop_range: Some(1.75),
        ..MoveGoal::default()
    };

    for _ in 0..100 {
        game.tick_monster_ai_by(200.0).await;
        let broadcast = game.monsters.read().await["m1"].position;
        let live = game.brain_position_now("m1").await.unwrap();
        let gap = xz_gap(live, broadcast);
        if gap < 0.6 {
            continue;
        }
        player.position = Position {
            x: broadcast.x - (live.x - broadcast.x) * 1.6 / gap,
            z: broadcast.z - (live.z - broadcast.z) * 1.6 / gap,
            ..broadcast
        };
        let stop = game.chase_stop_target(&player, &goal).await.unwrap();
        assert!(
            xz_gap(player.position, stop.target) > stop.range,
            "premature arrival: player={:?} broadcast={broadcast:?} live={live:?} stop={:?}",
            player.position,
            stop.target
        );
        return;
    }
    panic!("the monster never moved between broadcasts");
}
