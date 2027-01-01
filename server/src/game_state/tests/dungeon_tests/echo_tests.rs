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
        assert!(monsters.len() >= 3, "floor {depth}");
        for (i, monster) in monsters.iter().enumerate() {
            assert_eq!(monster.monster_type, kind);
            assert_eq!(monster.level_override, Some(level));
            assert!(monster.aggressive);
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
            assert!(floor.props.iter().all(|p| p.kind == PropKind::TorchWall));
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
