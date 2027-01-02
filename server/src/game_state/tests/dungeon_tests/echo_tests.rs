use super::respawn_tests::enter_floor;
use super::*;
use crate::game_state::combat::StruckMonster;
use onlinerpg_shared::dungeon::PropKind;

const HALL: &str = "echo_hall";
const FLOORS: [(u8, &str, u8, u32); 3] = [
    (1, "echo_orc", 26, 1_772),
    (2, "echo_ogre", 33, 2_845),
    (3, "echo_golem", 40, 4_162),
];

async fn slay(game: &GameState, killer: &PlayerId, monster: &onlinerpg_shared::entity::Monster) {
    assert!(
        game.damage_monster(
            killer,
            "Delver",
            StruckMonster {
                monster_id: &monster.id,
                monster_type: &monster.monster_type,
                position: monster.position,
                floor_level: monster.floor_level,
                level_override: monster.level_override,
            },
            monster.health,
            std::time::Duration::ZERO,
            None,
        )
        .await
    );
}

/// A killer on `depth` with no XP and an empty bag.
async fn delver(game: &GameState, entrance_id: &str, depth: u8) -> PlayerId {
    let id = enter_floor(game, &format!("delver{depth}"), entrance_id, depth).await;
    game.register_player_character(&id, 0, attrs_with_cha(10), 0, None)
        .await;
    give_bag(game, &id, None).await;
    id
}

async fn xp_of(game: &GameState, id: &PlayerId) -> u64 {
    game.player_characters.read().await[id].0
}

#[tokio::test]
async fn the_hall_of_echoes_pays_its_xp_and_nothing_else() {
    for (depth, kind, level, xp) in FLOORS {
        let game = make_test_game_state(&format!("echo_hall_{depth}"));
        let killer = delver(&game, HALL, depth).await;
        let monsters: Vec<_> = {
            let index = game.dungeon_monsters.read().await;
            let monsters = game.monsters.read().await;
            index.keys().map(|id| monsters[id].clone()).collect()
        };
        assert_eq!(monsters.len(), 50, "floor {depth}");
        for (i, monster) in monsters.iter().enumerate() {
            assert_eq!(monster.monster_type, kind);
            assert_eq!(monster.level_override, Some(level));
            assert!(!monster.aggressive);
            slay(&game, &killer, monster).await;
            assert_eq!(
                xp_of(&game, &killer).await,
                u64::from(xp) * (i as u64 + 1),
                "floor {depth}"
            );
        }
        assert!(
            game.dungeon_monsters.read().await.is_empty(),
            "every slot is free to respawn"
        );
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(game.ground_items.read().await.is_empty());
        assert!(game.inventories.read().await[&killer].bag.is_empty());
        assert_eq!(game.player_gold.read().await.get(&killer).copied(), Some(0));
    }
}

/// Four hundred orcs, which drop weapons, food and world loot elsewhere.
#[tokio::test]
async fn a_lootless_dungeon_silences_every_drop_table() {
    let mut dropped = Vec::new();
    for entrance_id in [HALL, "orc_warrens"] {
        let game = make_test_game_state(&format!("lootless_{entrance_id}"));
        let killer = delver(&game, entrance_id, 1).await;
        let at = game.players.read().await[&killer].position;
        for _ in 0..400 {
            let orc = game
                .spawn_monster(
                    "orc".into(),
                    at,
                    0.0,
                    -1,
                    crate::types::MonsterLifecycle::DungeonSlot,
                    None,
                    true,
                )
                .await
                .unwrap();
            slay(&game, &killer, &orc).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        let ground = game.ground_items.read().await.len();
        dropped.push(ground);
    }
    assert_eq!(dropped[0], 0);
    assert!(dropped[1] > 0, "the orcs drop loot in an ordinary dungeon");
}

#[tokio::test]
async fn the_hall_has_no_chest_to_open_and_no_prop_that_pays() {
    let auth = make_test_auth("echo_hall_chest");
    let account = auth.login_npc("npc_echo_hall_chest").unwrap();
    create_test_character(&auth, &account, "Delver");
    let game = make_test_game_state("echo_hall_chest");
    let id = delver(&game, HALL, 3).await;
    game.open_dungeon_chest(&id, HALL, &auth).await;
    for depth in 1..=3 {
        for prop in 0..40 {
            game.break_dungeon_prop(&id, HALL, depth, prop).await;
            game.open_dungeon_prop(&id, HALL, depth, prop).await;
        }
    }
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert!(game.ground_items.read().await.is_empty());
    assert!(game.inventories.read().await[&id].bag.is_empty());
    assert_eq!(game.player_gold.read().await.get(&id).copied(), Some(0));
    assert!(chest_chances(&game, HALL).is_empty());

    for night in 0..60 {
        for floor in onlinerpg_shared::dungeon::generate_dungeon_variant(HALL, night) {
            assert!(floor.chest.is_none());
            assert!(floor.spawns.iter().all(|s| !s.is_boss));
            assert!(floor.props.iter().all(|p| p.kind == PropKind::CaveCrystal));
        }
    }
}

#[tokio::test]
async fn the_halls_to_hit_follows_its_own_curve() {
    let game = make_test_game_state("echo_hall_to_hit");
    let at = game.dungeon_defs.get(HALL).unwrap().position();
    assert_eq!(
        [-1, -2, -3].map(|floor| game.place_attack_bonus(&at, floor)),
        [36, 37, 37]
    );
}

#[tokio::test]
async fn a_slain_echo_is_back_after_the_halls_own_respawn_time() {
    let game = make_test_game_state("echo_hall_respawn");
    let killer = delver(&game, HALL, 1).await;
    let id = game
        .dungeon_monsters
        .read()
        .await
        .keys()
        .next()
        .unwrap()
        .clone();
    let orc = game.monsters.read().await[&id].clone();
    let before = GameState::now_ms();
    slay(&game, &killer, &orc).await;
    let due = {
        let dungeons = game.dungeons.read().await;
        let slots = &dungeons[HALL].floors[&1].slots;
        let mut empty = slots.iter().filter(|s| s.alive_monster_id.is_none());
        let due = empty.next().unwrap().respawn_at_ms;
        assert!(empty.next().is_none());
        due
    };
    assert!(
        (15_000..20_000).contains(&(due - before)),
        "{}",
        due - before
    );
    game.tick_dungeons(true).await;
    assert_eq!(game.dungeon_monsters.read().await.len(), 49, "not due yet");
    for slot in &mut game
        .dungeons
        .write()
        .await
        .get_mut(HALL)
        .unwrap()
        .floors
        .get_mut(&1)
        .unwrap()
        .slots
    {
        slot.respawn_at_ms = 0;
    }
    game.tick_dungeons(true).await;
    assert_eq!(game.dungeon_monsters.read().await.len(), 50);
}

#[tokio::test]
async fn a_crystal_carries_its_user_both_ways_from_within_reach() {
    let game = make_test_game_state("echo_hall_crystal");
    let id = delver(&game, HALL, 1).await;
    let origin = game.dungeon_defs.get(HALL).unwrap().position();
    let crystal = game.dungeons.read().await[HALL].layouts[0]
        .down_shaft
        .unwrap();
    let floor_of = |game: &GameState| {
        let game = game.clone();
        async move { game.players.read().await[&id].floor_level }
    };

    game.use_dungeon_crystal(&id, HALL, 1).await;
    assert_eq!(floor_of(&game).await, -1, "out of reach");

    let landing = |depth| cell_center(&origin, depth, crystal.crystal_landing_cell());
    game.teleport_player(&id, landing(1), 0.0, -1).await;
    game.use_dungeon_crystal(&id, HALL, 2).await;
    assert_eq!(floor_of(&game).await, -1, "the other crystal is not here");
    game.use_dungeon_crystal(&id, HALL, 1).await;
    assert_eq!(floor_of(&game).await, -2);
    assert_eq!(game.players.read().await[&id].position, landing(2));
    game.use_dungeon_crystal(&id, HALL, 1).await;
    assert_eq!(floor_of(&game).await, -2, "one hop at a time");
    game.crystal_cooldowns.lock().unwrap().clear();
    game.use_dungeon_crystal(&id, HALL, 1).await;
    assert_eq!(floor_of(&game).await, -1);
    assert_eq!(game.players.read().await[&id].position, landing(1));

    game.crystal_cooldowns.lock().unwrap().clear();
    game.players.write().await.get_mut(&id).unwrap().health = 0;
    game.use_dungeon_crystal(&id, HALL, 1).await;
    assert_eq!(floor_of(&game).await, -1, "the dead stay put");
}

#[tokio::test]
async fn the_ten_thousandth_kill_earns_a_title_that_lends_strength() {
    let game = make_test_game_state("echo_hall_title");
    let killer = enter_floor(&game, "delver", HALL, 1).await;
    game.register_player_character(&killer, 0, attrs_with_cha(10), 0, None)
        .await;
    give_bag(&game, &killer, None).await;
    let base = game.effective_stats(&killer).await.str;
    let carry = game.max_carry_weight(&killer).await;
    game.set_dungeon_kills(&killer, 0, vec![(HALL.into(), 9_998)])
        .await;
    let monsters: Vec<_> = game
        .monsters
        .read()
        .await
        .values()
        .cloned()
        .take(2)
        .collect();

    slay(&game, &killer, &monsters[0]).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(game.dungeon_kills.read().await[&killer][HALL], 9_999);
    assert!(game.player_titles.read().await.get(&killer).is_none());

    slay(&game, &killer, &monsters[1]).await;
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    assert_eq!(
        game.players.read().await[&killer].title.as_deref(),
        Some("echo_hall_10000")
    );
    assert_eq!(game.effective_stats(&killer).await.str, base + 1);
    assert_eq!(game.max_carry_weight(&killer).await, carry + 15.0);

    game.set_active_title(&killer, None, None).await;
    assert_eq!(game.effective_stats(&killer).await.str, base);
    game.set_active_title(&killer, Some("echo_hall_10000".into()), None)
        .await;
    game.set_active_title(&killer, Some("echo_hall_10000".into()), None)
        .await;
    assert_eq!(game.effective_stats(&killer).await.str, base + 1);
}

#[tokio::test]
async fn hall_kills_survive_a_save_and_never_fall() {
    let auth = make_test_auth("echo_hall_kills");
    let account = auth.login_npc("npc_echo_hall_kills").unwrap();
    let character = create_test_character(&auth, &account, "Delver");
    let game = make_test_game_state("echo_hall_kills");
    let key = (character.id, HALL.to_string());
    for (queued, saved) in [(41, 41), (7, 41), (42, 42)] {
        game.pending_dungeon_kills
            .write()
            .await
            .insert(key.clone(), queued);
        game.pending_dungeon_kills
            .write()
            .await
            .insert((999_999, HALL.to_string()), 5);
        game.flush_dungeon_kills(&auth, Some(character.id)).await;
        assert_eq!(game.pending_dungeon_kills.read().await.len(), 1);
        game.flush_dungeon_kills(&auth, None).await;
        assert!(game.pending_dungeon_kills.read().await.is_empty());
        assert_eq!(
            auth.load_dungeon_kills(character.id).unwrap(),
            [(HALL.to_string(), saved)]
        );
    }
    assert!(auth.load_dungeon_kills(999_999).unwrap().is_empty());

    // A count whose save failed outranks the database at the next entry.
    let id = PlayerId::of_character(character.id);
    game.pending_dungeon_kills.write().await.insert(key, 50);
    let loaded = auth.load_dungeon_kills(character.id).unwrap();
    game.set_dungeon_kills(&id, character.id, loaded).await;
    assert_eq!(game.dungeon_kills.read().await[&id][HALL], 50);
}
