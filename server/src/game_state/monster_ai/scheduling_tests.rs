use super::*;
use crate::game_state::{
    tests::{make_flat_world_game_state, make_player},
    GameState,
};
use onlinerpg_shared::pathfinding::{RuntimeFloorGrid, RuntimePassability};

async fn enclosed_target(name: &str, count: usize) -> (GameState, PlayerId, Vec<String>) {
    let game = make_flat_world_game_state(name);
    let player = make_player("prey", 4.25, 1.45);
    let id = player.id;
    game.add_player(player).await;
    let mut cells = vec![0; 10 * 7];
    for x in 0..10 {
        cells[x] |= 1;
        cells[x + 60] |= 4;
    }
    for z in 0..7 {
        cells[z * 10] |= 8;
        cells[z * 10 + 9] |= 2;
    }
    game.passability_write().insert(
        "enclosure".into(),
        RuntimePassability {
            house_origin_x: 0.0,
            house_origin_z: 0.0,
            min_x: 0.0,
            max_x: 10.0,
            min_z: 0.0,
            max_z: 7.0,
            floors: vec![RuntimeFloorGrid {
                floor_level: 0,
                origin_x: 0,
                origin_z: 0,
                width: 10,
                depth: 7,
                y_base: 0.0,
                wall_height: 3.0,
                cells,
            }],
            stairwells: vec![],
            yields_to_trapped_mover: false,
            allows_projectiles: false,
            is_ground: false,
        },
    );
    let mut ids = vec![];
    for i in 0..count {
        let position = Position {
            x: 7.5 + i as f32,
            y: 0.0,
            z: -0.5,
        };
        let monster = game
            .spawn_monster(
                "hobgoblin".into(),
                position,
                0.0,
                0,
                crate::types::MonsterLifecycle::Ambient,
                None,
                false,
            )
            .await
            .unwrap();
        let mut brain = game.new_brain(&monster);
        brain.handle_hit_with_behavior_tree(&id, false, 0);
        game.monster_brains
            .lock()
            .await
            .entries
            .insert(monster.id.clone(), Entry::new(brain, Instant::now()));
        ids.push(monster.id);
    }
    ids.sort_unstable();
    (game, id, ids)
}

#[tokio::test]
async fn unchanged_holds_reuse_failures_and_geometry_changes_resume_immediately() {
    let (game, target, ids) = enclosed_target("ai_failure_reuse", 1).await;
    game.teleport_player(
        &target,
        Position {
            x: 4.25,
            y: 0.0,
            z: 4.45,
        },
        0.0,
        0,
    )
    .await;
    for _ in 0..30 {
        game.tick_monster_ai_by(200.0).await;
    }
    let (queries, hits, position) = {
        let brains = game.monster_brains.lock().await;
        assert_eq!(brains.entries[&ids[0]].brain.state(), AiState::Hold);
        (
            brains.stats.pathfinds,
            brains.stats.cache_hits,
            brains.entries[&ids[0]].brain.position,
        )
    };
    for _ in 0..25 {
        game.tick_monster_ai_by(200.0).await;
    }
    {
        let brains = game.monster_brains.lock().await;
        assert_eq!(brains.stats.pathfinds, queries);
        assert!(brains.stats.cache_hits > hits);
        assert_eq!(
            brains.entries[&ids[0]].brain.position.dist_xz_sq(&position),
            0.0
        );
    }
    game.passability_write().remove("enclosure");
    game.tick_monster_ai_by(200.0).await;
    let brains = game.monster_brains.lock().await;
    assert!(brains.stats.pathfinds > queries);
    assert!(brains.entries[&ids[0]].brain.position.dist_xz_sq(&position) > 0.0);
    assert_eq!(brains.entries[&ids[0]].brain.state(), AiState::Chase);
}

#[tokio::test]
async fn a_moving_target_resumes_a_cached_failed_chase() {
    let (game, target, ids) = enclosed_target("ai_failure_target_moved", 1).await;
    for _ in 0..30 {
        game.tick_monster_ai_by(200.0).await;
    }
    let position = game.monster_brains.lock().await.entries[&ids[0]]
        .brain
        .position;
    game.teleport_player(
        &target,
        Position {
            x: 7.5,
            y: 0.0,
            z: -4.0,
        },
        0.0,
        0,
    )
    .await;
    game.tick_monster_ai_by(200.0).await;
    let brains = game.monster_brains.lock().await;
    assert!(brains.entries[&ids[0]].brain.position.dist_xz_sq(&position) > 0.0);
    assert_eq!(brains.entries[&ids[0]].brain.state(), AiState::Chase);
}

#[tokio::test]
async fn holds_keep_their_failures_through_edits_elsewhere() {
    let (game, _, ids) = enclosed_target("ai_failures_survive_far_edits", 4).await;
    for _ in 0..30 {
        game.tick_monster_ai_by(200.0).await;
    }
    let queries = game.monster_brains.lock().await.stats.pathfinds;
    let dungeon_floor = onlinerpg_shared::dungeon::DUNGEON_FLOOR_INDEX_BASE;
    for (key, entry) in [
        ("far", path_budget::furniture_piece(300, 1, 0)),
        ("crypt", path_budget::furniture_piece(4, 1, dungeon_floor)),
    ] {
        game.passability_write().insert(key.into(), entry);
        for _ in 0..5 {
            game.tick_monster_ai_by(200.0).await;
        }
    }
    let brains = game.monster_brains.lock().await;
    assert_eq!(brains.stats.pathfinds, queries);
    for id in &ids {
        assert_eq!(brains.entries[id].brain.state(), AiState::Hold);
    }
}

fn fence_line(game: &GameState, half_length: i32) {
    use onlinerpg_shared::fence::{self, Fence, FenceAxis, FenceEdge};

    let fences: Vec<_> = (-half_length..half_length)
        .map(|z| Fence {
            edge: FenceEdge {
                x: 0,
                z,
                axis: FenceAxis::Z,
            },
            y: 5.0,
            owner_id: 1,
        })
        .collect();
    fence::sync_passability(&mut game.passability_write(), "fences", &fences);
}

#[tokio::test]
async fn two_ground_monsters_share_the_same_fence_detour() {
    let game = make_flat_world_game_state("shared_fence_detour");
    let prey = make_player("prey", -1.5, 1.5);
    let target = prey.id;
    game.add_player(prey).await;
    fence_line(&game, 64);
    for z in [1.5, 4.5] {
        let monster = game
            .spawn_monster(
                "goblin".into(),
                Position { x: 1.5, y: 5., z },
                0.,
                0,
                crate::types::MonsterLifecycle::Ambient,
                None,
                false,
            )
            .await
            .unwrap();
        game.insert_brain(&monster.id, true).await;
        game.brain_hit(&monster.id, &target, false, 0).await;
    }
    game.tick_monster_ai_by(200.).await;
    let brains = game.monster_brains.lock().await;
    assert_eq!(brains.stats.ground_route_hits, 1);
    assert!(brains
        .entries
        .values()
        .all(|entry| !entry.brain.waiting_on_wall()));
}

#[tokio::test]
async fn wildlife_chases_around_a_fence_without_searching_each_attack_slot() {
    use onlinerpg_shared::pathfinding::{attack_line_blocked, DEFAULT_MAX_NODES};

    let at = |x, z| Position { x, y: 5.0, z };
    'species: for kind in ["wolf", "bear"] {
        let game = make_flat_world_game_state(kind);
        let prey = make_player("prey", -5.5, -0.5);
        let target = prey.id;
        game.add_player(prey).await;
        let mut before = at(6.5, 0.5);
        let monster = game
            .spawn_monster(
                kind.into(),
                before,
                0.0,
                0,
                crate::types::MonsterLifecycle::Wildlife { cell: (0, 0) },
                None,
                false,
            )
            .await
            .unwrap();
        game.insert_brain(&monster.id, true).await;
        game.brain_hit(&monster.id, &target, false, 0).await;

        fence_line(&game, 64);
        let mut searches = 0;
        for z in [None, Some(4.5), Some(-0.5), Some(4.5)] {
            if let Some(z) = z {
                game.teleport_player(&target, at(-5.5, z), 0.0, 0).await;
            }
            game.tick_monster_ai_by(200.0).await;
            let brains = game.monster_brains.lock().await;
            if z.is_none() {
                assert_eq!(brains.stats.pathfinds, 1, "{kind}");
                assert!((1..DEFAULT_MAX_NODES).contains(&brains.stats.expanded_nodes));
                assert!(!brains.entries[&monster.id].brain.waiting_on_wall());
            } else {
                assert!(brains.stats.pathfinds - searches <= 1, "{kind}");
            }
            searches = brains.stats.pathfinds;
            let brain = &brains.entries[&monster.id].brain;
            assert_ne!(brain.state(), AiState::Attack, "{kind}");
            before = brain.position;
            assert!(before.x > 0.0);
        }

        fence_line(&game, 3);
        for _ in 0..50 {
            game.tick_monster_ai_by(200.0).await;
            let brains = game.monster_brains.lock().await;
            let brain = &brains.entries[&monster.id].brain;
            let after = brain.position;
            assert!(!attack_line_blocked(
                &game.passability_read(),
                before.x,
                before.z,
                after.x,
                after.z,
                0
            ));
            if brain.state() == AiState::Attack {
                assert!(after.x < 0.0, "{kind}");
                continue 'species;
            }
            before = after;
        }
        panic!("{kind} did not attack after the fence was shortened");
    }
}
