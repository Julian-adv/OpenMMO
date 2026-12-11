// ---- Buff dishes (doc/BUFF_FOOD.md) -----------------------------------------

use super::*;
use onlinerpg_shared::hunger::SATIATION_MAX;
use tokio::time::{advance, Duration};

const HOUR_MS: u64 = 3_600_000;

async fn make_diner(game_state: &GameState, name: &str, satiation: u32) -> (PlayerId, DirectRx) {
    let (id, rx) = add_hungry_player(game_state, name, satiation).await;
    game_state
        .inventories
        .write()
        .await
        .insert(id, PlayerInventory::default());
    (id, rx)
}

async fn eat(game_state: &GameState, id: &PlayerId, instance_id: u64, def_id: &str) {
    game_state
        .inventories
        .write()
        .await
        .get_mut(id)
        .unwrap()
        .bag
        .push(bag_item(instance_id, def_id, 1));
    game_state.use_item(id, instance_id).await;
}

fn last_debuffs(msgs: &[ServerMessage]) -> Option<Vec<(String, u64)>> {
    msgs.iter().rev().find_map(|m| match m {
        ServerMessage::DebuffUpdate { debuffs } => Some(
            debuffs
                .iter()
                .map(|d| (d.id.clone(), d.remaining_ms))
                .collect(),
        ),
        _ => None,
    })
}

#[test]
fn every_buff_dish_costs_five_gold_and_carries_an_hour_buff() {
    let defs = ItemDefs::load();
    let dishes = [
        ("hunters_roast", "meal_might"),
        ("ironpot_stew", "meal_guard"),
        ("swiftfoot_curry", "meal_swift"),
        ("firepepper_skewers", "meal_fervor"),
        ("moonberry_tart", "meal_depth"),
        ("honey_herb_porridge", "meal_flow"),
        ("sages_banquet", "meal_insight"),
    ];
    for (dish, buff) in dishes {
        let def = defs.get(dish).unwrap_or_else(|| panic!("{dish} missing"));
        assert_eq!(def.base_price, Some(50_000), "{dish}");
        assert_eq!(def.use_debuff.as_deref(), Some(buff), "{dish}");
        let buff = crate::debuff_defs::debuff_def(buff).unwrap();
        assert_eq!((buff.chance, buff.duration_secs), (100, 3600));
    }
    let chef = crate::merchant_defs::merchant_defs()
        .get_by_npc_name("Brigid")
        .expect("the cook sells them");
    for (dish, _) in dishes {
        assert!(chef.catalog.iter().any(|id| id == dish), "{dish}");
    }
}

#[test]
fn buff_dishes_stay_off_the_table_service_menu() {
    let defs = ItemDefs::load();
    let servable = |id: &str| {
        let def = defs.get(id).unwrap_or_else(|| panic!("{id} missing"));
        onlinerpg_shared::meal::is_servable(
            def.category.as_deref(),
            def.world_model.as_deref(),
            def.nutrition,
            def.use_debuff.as_deref(),
        )
    };
    assert!(servable("inn_soup"));
    for dish in [
        "hunters_roast",
        "ironpot_stew",
        "swiftfoot_curry",
        "firepepper_skewers",
        "moonberry_tart",
        "honey_herb_porridge",
        "sages_banquet",
    ] {
        assert!(!servable(dish), "{dish}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_buff_dish_is_eaten_even_when_full_and_lasts_an_hour() {
    let game_state = make_test_game_state("buff_full");
    let (id, mut rx) = make_diner(&game_state, "full", SATIATION_MAX).await;
    drain(&mut rx);

    eat(&game_state, &id, 1, "swiftfoot_curry").await;

    assert!(game_state.inventories.read().await[&id].bag.is_empty());
    let msgs = drain(&mut rx);
    assert_eq!(
        last_debuffs(&msgs),
        Some(vec![("meal_swift".to_string(), HOUR_MS)])
    );
    assert!(msgs.iter().any(|m| matches!(
        m,
        ServerMessage::HungerUpdate { move_mult, .. } if (*move_mult - 1.1).abs() < 1e-6
    )));

    advance(Duration::from_secs(3599)).await;
    game_state.tick_debuffs().await;
    assert!(last_debuffs(&drain(&mut rx)).is_none(), "still running");
    advance(Duration::from_secs(2)).await;
    game_state.tick_debuffs().await;
    assert_eq!(last_debuffs(&drain(&mut rx)), Some(vec![]));
}

#[tokio::test(start_paused = true)]
async fn a_second_dish_replaces_the_first_and_the_same_dish_refreshes() {
    let game_state = make_test_game_state("buff_replace");
    let (id, mut rx) = make_diner(&game_state, "gourmet", 100).await;

    eat(&game_state, &id, 1, "hunters_roast").await;
    assert_eq!(game_state.hunger_damage_bonus(&id).await, 2);
    advance(Duration::from_secs(600)).await;
    eat(&game_state, &id, 2, "ironpot_stew").await;
    assert_eq!(game_state.hunger_damage_bonus(&id).await, 0);
    assert_eq!(game_state.hunger_guard_bonus(&id).await, 2);
    assert_eq!(
        last_debuffs(&drain(&mut rx)),
        Some(vec![("meal_guard".to_string(), HOUR_MS)])
    );

    advance(Duration::from_secs(600)).await;
    eat(&game_state, &id, 3, "ironpot_stew").await;
    assert_eq!(
        last_debuffs(&drain(&mut rx)),
        Some(vec![("meal_guard".to_string(), HOUR_MS)])
    );
}

#[tokio::test(start_paused = true)]
async fn the_guard_dish_shows_in_effective_guard_until_it_runs_out() {
    let game_state = make_test_game_state("buff_guard");
    let (id, _rx) = make_diner(&game_state, "tank", 100).await;
    let base = game_state.effective_guard(&id).await;

    eat(&game_state, &id, 1, "ironpot_stew").await;
    assert_eq!(game_state.effective_guard(&id).await, base + 2);

    advance(Duration::from_secs(3601)).await;
    game_state.tick_debuffs().await;
    assert_eq!(game_state.effective_guard(&id).await, base);
}

#[tokio::test(start_paused = true)]
async fn the_attack_speed_dish_shortens_the_authoritative_swing_interval() {
    let game_state = make_test_game_state("buff_fervor");
    let (id, _rx) = make_diner(&game_state, "swinger", 500).await;
    assert_eq!(game_state.hunger_attack_mult(&id).await, 1.0);
    eat(&game_state, &id, 1, "firepepper_skewers").await;
    assert!((game_state.hunger_attack_mult(&id).await - 1.1).abs() < 1e-6);
}

#[tokio::test(start_paused = true)]
async fn the_mana_dishes_raise_the_cap_and_the_regen() {
    let game_state = make_test_game_state("buff_mana");
    let player = make_player("mage", 100.0, 50.0);
    let id = player.id;
    game_state.register_mana(&player, 10, Some(0)).await;
    game_state.add_player(player).await;
    game_state
        .register_player_character(&id, 0, attrs_with_cha(10), 0, Some(500))
        .await;
    game_state
        .inventories
        .write()
        .await
        .insert(id, PlayerInventory::default());
    assert_eq!(game_state.mana.read().await[&id].max_mana, 15);

    eat(&game_state, &id, 1, "moonberry_tart").await;
    assert_eq!(game_state.mana.read().await[&id].max_mana, 18);

    eat(&game_state, &id, 2, "honey_herb_porridge").await;
    assert_eq!(game_state.mana.read().await[&id].max_mana, 15);
    advance(Duration::from_millis(
        onlinerpg_shared::mana::MANA_REGEN_INTERVAL_MS,
    ))
    .await;
    game_state.tick_regeneration().await;
    assert_eq!(
        game_state.mana.read().await[&id].mana,
        2,
        "1 x1.5 rounds up"
    );
}

#[tokio::test(start_paused = true)]
async fn the_xp_dish_boosts_only_its_eaters_kill_xp() {
    let game_state = make_test_game_state("buff_xp");
    let (scholar, _rx) = make_diner(&game_state, "scholar", 500).await;
    let (plain, _rx2) = make_diner(&game_state, "plain", 500).await;
    eat(&game_state, &scholar, 1, "sages_banquet").await;

    assert_eq!(
        game_state
            .boost_kill_xp(&[(scholar, 100), (plain, 100)])
            .await,
        vec![(scholar, 110), (plain, 100)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_meal_buff_survives_death_while_other_debuffs_go() {
    let game_state = make_test_game_state("buff_death");
    let (id, mut rx) = make_diner(&game_state, "fallen", 500).await;
    eat(&game_state, &id, 1, "hunters_roast").await;
    game_state.inflict_debuff(&id, "bleed", Some(true)).await;
    drain(&mut rx);

    game_state.clear_debuffs(&id).await;

    assert_eq!(
        last_debuffs(&drain(&mut rx)),
        Some(vec![("meal_might".to_string(), HOUR_MS)])
    );
    assert_eq!(game_state.hunger_damage_bonus(&id).await, 2);
}

#[tokio::test(start_paused = true)]
async fn a_meal_buff_is_saved_with_its_time_left_and_restored_at_login() {
    let game_state = make_test_game_state("buff_save");
    let (id, _rx) = make_diner(&game_state, "saver", 500).await;
    eat(&game_state, &id, 1, "sages_banquet").await;
    advance(Duration::from_secs(1200)).await;

    let save = game_state.get_player_save_data(&id).await.unwrap();
    assert_eq!(save.lasting_buff, Some(("meal_insight".to_string(), 2400)));

    let (back, mut rx) = make_diner(&game_state, "returning", 500).await;
    game_state
        .restore_lasting_buff(&back, "meal_insight", 2400)
        .await;
    game_state.restore_lasting_buff(&back, "wet", 100).await;
    game_state.inflict_debuff(&back, "bleed", Some(true)).await;
    let debuffs = last_debuffs(&drain(&mut rx)).unwrap();
    assert!(debuffs.contains(&("meal_insight".to_string(), 2_400_000)));
    assert!(!debuffs.iter().any(|(id, _)| id == "wet"));
}

#[tokio::test(start_paused = true)]
async fn official_npcs_get_no_meal_buff() {
    let game_state = make_test_game_state("buff_npc");
    let id = pid("npc");
    game_state.add_player(make_player("npc", 100.0, 50.0)).await;
    game_state
        .register_player_character(&id, 0, attrs_with_cha(10), 0, None)
        .await;
    assert!(!game_state.inflict_debuff(&id, "meal_might", None).await);
    assert_eq!(game_state.hunger_damage_bonus(&id).await, 0);
}
