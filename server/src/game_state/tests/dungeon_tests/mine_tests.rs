use super::*;
use onlinerpg_shared::dungeon::{floor_world_y, world_to_cell, LiftState};

/// Mine variants retain their Bastion counterparts' combat stats.
#[tokio::test]
async fn blackvein_mine_variants_match_their_bastion_counterparts() {
    let game_state = make_test_game_state("blackvein_mine_variants");
    assert_variants(
        &game_state,
        &[
            ("mine_remnant", None, "stone_golem"),
            ("mine_crystal", None, "cyclop"),
            ("mine_twisted", None, "skeleton"),
            ("mine_veinfused", None, "skeleton_warrior"),
            ("mine_predator", None, "skeleton_warrior"),
            ("mine_foreman", None, "shadow_master"),
        ],
    );
}

#[tokio::test]
async fn blackvein_mine_floors_spawn_one_kind_per_band() {
    let game_state = make_test_game_state("blackvein_mine_floors");
    for (depth, kind) in [
        (1, "mine_remnant"),
        (8, "mine_crystal"),
        (13, "mine_twisted"),
        (18, "mine_veinfused"),
        (24, "mine_predator"),
    ] {
        assert_floor_pool(&game_state, "blackvein_mine", depth, &[kind]).await;
    }
    let last = floor_monsters(&game_state, "blackvein_mine", 25).await;
    let kinds: Vec<_> = last.iter().map(|m| m.monster_type.as_str()).collect();
    assert_eq!(kinds, ["mine_foreman"]);
}

#[tokio::test]
async fn blackvein_mine_rolls_the_foremans_pickaxe() {
    let (boss, items, gold) = open_final_chest("blackvein_mine_rewards", "blackvein_mine").await;
    assert_eq!(boss.monster_type, "mine_foreman");
    assert_eq!(boss.level_override, Some(30));
    assert_eq!(boss.health, 600);
    assert!(boss.aggressive);
    let signatures = ["rune_blade", "earth_amulet", "shadowfang"];
    assert!(!items.iter().any(|id| signatures.contains(&id.as_str())));
    assert!((12_500..=37_500).contains(&gold));

    let game_state = make_test_game_state("blackvein_mine_table");
    let mine = chest_chances(&game_state, "blackvein_mine");
    assert_eq!(mine["ring_of_protection"], 0.2);
    assert_eq!(mine["foreman_pickaxe"], 0.2);
    for id in signatures {
        assert!(!mine.contains_key(id), "{id}");
    }
}

/// A player standing at an ore heap with an empty bag.
async fn miner_at_ore_heap(name: &str) -> (GameState, String, u8, u32, PlayerId) {
    let game_state = make_test_game_state(name);
    let entrance = game_state
        .dungeon_defs
        .get("blackvein_mine")
        .unwrap()
        .clone();
    game_state.ensure_dungeon_runtime(&entrance.id).await;
    let (depth, prop_id, at) = {
        let dungeons = game_state.dungeons.read().await;
        dungeons[&entrance.id]
            .layouts
            .iter()
            .find_map(|l| {
                let i = l
                    .props
                    .iter()
                    .position(|p| p.kind == onlinerpg_shared::dungeon::PropKind::MineOreHeap)?;
                let p = l.props[i];
                Some((
                    l.depth,
                    i as u32,
                    cell_center(&entrance.position(), l.depth, (p.x, p.z)),
                ))
            })
            .unwrap()
    };
    let mut player = make_player("Miner", at.x, at.z);
    player.position = at;
    player.floor_level = -(depth as i8);
    let id = player.id;
    game_state.add_player(player).await;
    give_bag(&game_state, &id, None).await;
    (game_state, entrance.id, depth, prop_id, id)
}

/// Start a cast and finish it at once.
async fn mine_now(
    game_state: &GameState,
    id: &PlayerId,
    entrance_id: &str,
    depth: u8,
    prop_id: u32,
) {
    game_state
        .start_mining(id, entrance_id, depth, prop_id)
        .await;
    game_state
        .mining_sessions
        .write()
        .await
        .get_mut(id)
        .expect("a pickaxe starts the cast")
        .until = std::time::Instant::now();
    game_state.tick_mining().await;
}

async fn heap_mined(game_state: &GameState, entrance_id: &str, depth: u8, prop_id: u32) -> bool {
    let dungeons = game_state.dungeons.read().await;
    dungeons[entrance_id]
        .broken_props
        .get(&depth)
        .is_some_and(|ids| ids.contains(&prop_id))
}

/// A pickaxe in the bag mines an ore heap away, sometimes into ore; sunset
/// refills it.
#[tokio::test]
async fn pickaxe_mines_ore_heaps_until_sunset() {
    let (game_state, entrance_id, depth, prop_id, id) =
        miner_at_ore_heap("blackvein_mine_mining").await;

    game_state
        .start_mining(&id, &entrance_id, depth, prop_id)
        .await;
    assert!(game_state.mining_sessions.read().await.is_empty());

    assert!(game_state.give_item(&id, "miner_pickaxe").await);
    mine_now(&game_state, &id, &entrance_id, depth, prop_id).await;
    assert!(heap_mined(&game_state, &entrance_id, depth, prop_id).await);
    let ore: u32 = game_state.inventories.read().await[&id]
        .bag
        .iter()
        .filter(|i| i.item_def_id == "blackvein_ore")
        .map(|i| i.quantity)
        .sum();
    assert!(ore == 0 || ore == 2 + u32::from(depth) / 8, "{ore}");

    game_state.restore_mine_props().await;
    assert!(!heap_mined(&game_state, &entrance_id, depth, prop_id).await);
}

/// The Foreman's Pickaxe mines on its own, without a common pick.
#[tokio::test]
async fn foreman_pickaxe_mines_without_a_common_pick() {
    let (game_state, entrance_id, depth, prop_id, id) =
        miner_at_ore_heap("blackvein_mine_foreman_pick").await;
    assert!(game_state.give_item(&id, "foreman_pickaxe").await);
    mine_now(&game_state, &id, &entrance_id, depth, prop_id).await;
    assert!(heap_mined(&game_state, &entrance_id, depth, prop_id).await);
}

/// A pushed rail cart rolls until a body stops it. A player struck at push
/// time takes the hit when the cart arrives unless they stepped aside; a
/// monster takes it at once. Sunset rolls the cart back.
#[tokio::test(start_paused = true)]
async fn rail_carts_roll_into_bodies_until_sunset() {
    use onlinerpg_shared::dungeon::{cart_rail_run, PropKind};
    let game_state = make_test_game_state("blackvein_mine_carts");
    let entrance = game_state.dungeon_defs.get("blackvein_mine").unwrap();
    game_state.ensure_dungeon_runtime(&entrance.id).await;
    // As at boot, so carts and walls block what monsters see.
    game_state.passability_write().insert(
        onlinerpg_shared::dungeon::dungeon_cache_key(&entrance.id),
        onlinerpg_shared::dungeon::dungeon_passability(
            &entrance.position(),
            &onlinerpg_shared::dungeon::generate_dungeon_for(&entrance.id),
        ),
    );
    let (depth, prop_id, cart) = {
        let dungeons = game_state.dungeons.read().await;
        dungeons[&entrance.id]
            .layouts
            .iter()
            .find_map(|l| {
                l.props.iter().enumerate().find_map(|(i, p)| {
                    let run = cart_rail_run(l, p)?;
                    let along = if p.along_x() { p.x } else { p.z };
                    let clear = (along..along + 9).all(|a| {
                        let cell = run.cell(a);
                        !l.spawns.iter().any(|s| (s.x, s.z) == cell)
                    });
                    (p.kind == PropKind::MineRailCart && along + 9 <= run.end && clear)
                        .then_some((l.depth, i as u32, *p))
                })
            })
            .expect("a cart with room to roll")
    };
    let at = |offset: i32| {
        let s = cart.slid(offset);
        cell_center(&entrance.position(), depth, (s.x, s.z))
    };
    let floor = -(depth as i8);
    let place = |name: &str, offset: i32| {
        let mut p = make_player(name, 0.0, 0.0);
        p.position = at(offset);
        p.floor_level = floor;
        p
    };
    let pusher = place("Pusher", -1);
    let pusher_id = pusher.id;
    game_state.add_player(pusher).await;
    let blocker = place("Blocker", 5);
    let blocker_id = blocker.id;
    let full = blocker.health;
    game_state.add_player(blocker).await;
    let move_to = |id, offset| {
        let game_state = &game_state;
        async move {
            game_state
                .players
                .write()
                .await
                .get_mut(&id)
                .unwrap()
                .position = at(offset);
        }
    };
    let health = |id| {
        let game_state = &game_state;
        async move { game_state.players.read().await[&id].health }
    };
    let offset = || async {
        let dungeons = game_state.dungeons.read().await;
        dungeons[&entrance.id]
            .cart_offsets
            .get(&depth)
            .and_then(|m| m.get(&prop_id).copied())
            .unwrap_or(0)
    };
    let push = || game_state.push_dungeon_cart(&pusher_id, &entrance.id, depth, prop_id, None);
    let roll_time = std::time::Duration::from_secs(10);

    push().await;
    assert_eq!(offset().await, 3, "stops before the player");
    assert_eq!(
        health(blocker_id).await,
        full,
        "not hit before the cart arrives"
    );
    tokio::time::sleep(roll_time).await;
    assert!(health(blocker_id).await < full, "hit on arrival");

    game_state.restore_mine_props().await;
    assert_eq!(offset().await, 0);
    let after_first = health(blocker_id).await;
    push().await;
    move_to(blocker_id, 9).await;
    tokio::time::sleep(roll_time).await;
    assert_eq!(health(blocker_id).await, after_first, "stepped aside");

    game_state.restore_mine_props().await;
    move_to(blocker_id, 20).await;
    let monster = game_state
        .spawn_monster(
            "mine_crystal".to_string(),
            at(8),
            0.0,
            floor,
            crate::types::MonsterLifecycle::DungeonSlot,
            Some(10),
            true,
        )
        .await
        .expect("a monster on the rail");
    game_state.tick_monster_ai_by(200.0).await;
    push().await;
    assert_eq!(offset().await, 6, "stops against the monster");
    let hit = game_state
        .monsters
        .read()
        .await
        .get(&monster.id)
        .cloned()
        .unwrap();
    assert!(
        hit.health < hit.max_health,
        "{}/{}",
        hit.health,
        hit.max_health
    );
    // Struck from beyond its sensing range with the cart blocking its view,
    // it still turns on the pusher.
    let start = hit.position.dist_xz_sq(&at(-1));
    for _ in 0..10 {
        game_state.tick_monster_ai_by(200.0).await;
    }
    let now = game_state.monsters.read().await[&monster.id].position;
    assert!(now.dist_xz_sq(&at(-1)) < start, "it comes for the pusher");
}

struct LiftScene {
    game_state: GameState,
    origin: Position,
    lift: onlinerpg_shared::dungeon::StairShaft,
}

impl LiftScene {
    async fn new(name: &str) -> Self {
        let game_state = make_test_game_state(name);
        let origin = game_state
            .dungeon_defs
            .get("blackvein_mine")
            .unwrap()
            .position();
        game_state.ensure_dungeon_runtime("blackvein_mine").await;
        let layouts = game_state.dungeons.read().await["blackvein_mine"]
            .layouts
            .clone();
        onlinerpg_shared::dungeon::register_passability(
            &mut game_state.passability_write(),
            "blackvein_mine",
            onlinerpg_shared::dungeon::dungeon_passability(&origin, &layouts),
        );
        let lift = layouts[0].down_shaft.unwrap();
        Self {
            game_state,
            origin,
            lift,
        }
    }

    fn aboard(&self, at: Position) -> bool {
        let (x, z) = world_to_cell(&self.origin, at.x, at.z);
        self.lift.contains(x, z)
    }

    async fn stand(&self, name: &str, depth: u8, cell: (i32, i32)) -> PlayerId {
        let at = cell_center(&self.origin, depth, cell);
        let mut player = make_player(name, at.x, at.z);
        player.position = at;
        player.floor_level = -(depth as i8);
        let id = player.id;
        self.game_state.add_player(player).await;
        id
    }

    async fn pull(&self, id: &PlayerId) {
        self.game_state
            .pull_dungeon_lift(id, "blackvein_mine", 1)
            .await;
    }

    async fn state(&self) -> LiftState {
        self.game_state.dungeons.read().await["blackvein_mine"].lift(1)
    }

    async fn wait_for(&self, state: LiftState) {
        for _ in 0..200 {
            if self.state().await == state {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        panic!("lift never reached {state:?}");
    }

    async fn pose(&self, id: &PlayerId) -> (i8, f32) {
        let p = self.game_state.players.read().await[id].clone();
        (p.floor_level, p.position.y)
    }
}

#[tokio::test(start_paused = true)]
async fn departing_lift_replans_chases_before_and_after_the_brain_steps_aboard() {
    use onlinerpg_shared::dungeon::LIFT_SIZE;

    for (step_ms, aboard) in [(50.0, false), (200.0, true)] {
        let scene = LiftScene::new("mine_lift_chase").await;
        let game = &scene.game_state;
        let (x, z) = scene.lift.lift_boarding_cell();
        let rider = scene.stand("Rider", 1, (x, z)).await;
        let approach = if scene.lift.along_z {
            (x, z - LIFT_SIZE)
        } else {
            (x + LIFT_SIZE, z)
        };
        let start = cell_center(&scene.origin, 1, approach);
        let monster = game
            .spawn_monster(
                "mine_twisted".into(),
                start,
                0.0,
                -1,
                crate::types::MonsterLifecycle::DungeonSlot,
                None,
                true,
            )
            .await
            .unwrap();
        game.insert_brain(&monster.id, true).await;
        game.brain_hit(&monster.id, &rider, false, 0).await;
        scene.pull(&rider).await;
        game.tick_monster_ai_by(step_ms).await;
        let pos = game.chase_poses.read().unwrap()[&monster.id].position;
        assert_ne!(pos, start);
        assert_eq!(scene.aboard(pos), aboard);
        assert_eq!(game.monsters.read().await[&monster.id].position, start);
        let searches = game.brain_pathfind_count().await;

        scene.wait_for(LiftState::DescendingUpper).await;
        assert!(!game.chase_poses.read().unwrap().contains_key(&monster.id));
        assert_eq!(game.brain_position_now(&monster.id).await, Some(start));
        game.tick_monster_ai_by(200.0).await;
        assert!(game.brain_pathfind_count().await > searches);
        assert!(!scene.aboard(game.brain_position_now(&monster.id).await.unwrap()));
    }
}

/// The car takes everyone on it, leaves bystanders, and puts monsters off.
#[tokio::test]
async fn a_lift_carries_its_riders_down_and_back() {
    let scene = LiftScene::new("mine_lift_ride").await;
    let (x, z) = scene.lift.lift_boarding_cell();
    let puller = scene.stand("Puller", 1, (x, z)).await;
    let friend = scene.stand("Friend", 1, (x + 2, z - 2)).await;
    let bystander = scene
        .stand("Bystander", 1, scene.lift.lift_landing_cell())
        .await;
    let monster = scene
        .game_state
        .spawn_monster(
            "mine_remnant".to_string(),
            cell_center(&scene.origin, 1, (x + 1, z - 1)),
            0.0,
            -1,
            crate::types::MonsterLifecycle::DungeonSlot,
            None,
            false,
        )
        .await
        .unwrap();

    scene.pull(&puller).await;
    assert_eq!(scene.state().await, LiftState::BoardingUpper);
    scene.pull(&friend).await;
    scene.wait_for(LiftState::DescendingUpper).await;
    let at = scene.game_state.monsters.read().await[monster.id.as_str()].position;
    assert!(!scene.aboard(at), "monster stayed on the car");
    assert_eq!(scene.pose(&puller).await.0, -1);

    scene.wait_for(LiftState::Lower).await;
    let below = floor_world_y(scene.origin.y, 2);
    assert_eq!(scene.pose(&puller).await, (-2, below));
    assert_eq!(scene.pose(&friend).await, (-2, below));
    assert_eq!(scene.pose(&bystander).await.0, -1);

    // Called back from above, it brings its riders along.
    scene.pull(&bystander).await;
    scene.wait_for(LiftState::Upper).await;
    assert_eq!(
        scene.pose(&puller).await,
        (-1, floor_world_y(scene.origin.y, 1))
    );
}

#[tokio::test]
async fn a_lift_lever_needs_someone_beside_it_on_its_floors() {
    let scene = LiftScene::new("mine_lift_reach").await;
    let (x, z) = scene.lift.lift_landing_cell();
    let far = scene.stand("Far", 1, (x + 5, z + 5)).await;
    let deep = scene.stand("Deep", 3, (x, z)).await;
    scene.pull(&far).await;
    scene.pull(&deep).await;
    assert_eq!(scene.state().await, LiftState::Upper);
}

/// A saved spot on a car that has since left is put beside the lift.
#[tokio::test]
async fn a_relog_on_an_absent_lift_lands_beside_it() {
    let scene = LiftScene::new("mine_lift_relog").await;
    let at = cell_center(&scene.origin, 2, scene.lift.lift_boarding_cell());
    let mut player = make_player("Relog", at.x, at.z);
    player.position = at;
    player.floor_level = -2;
    let epoch = scene.game_state.dungeon_save_epoch().await;
    assert!(
        scene
            .game_state
            .rehydrate_dungeon_player(&mut player, Some(epoch))
            .await
    );
    assert_eq!(player.floor_level, -2);
    assert_eq!(
        player.position,
        cell_center(&scene.origin, 2, scene.lift.lift_landing_cell())
    );
}
