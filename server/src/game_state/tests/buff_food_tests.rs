use super::*;
use onlinerpg_shared::hunger::SATIATION_MAX;
use tokio::time::{advance, Duration};

const HOUR_MS: u64 = 3_600_000;

async fn make_diner(game_state: &GameState, name: &str, satiation: u32) -> (PlayerId, DirectRx) {
    if !game_state.players.read().await.contains_key(&pid("Brigid")) {
        let house: onlinerpg_shared::housing::HouseData = serde_json::from_str(include_str!(
            "../../../../data-src/house-templates/aldermark-inn.json"
        ))
        .unwrap();
        game_state.passability_add_house(&house).await;
        let mut chef = make_player("Brigid", -1445.3, 4749.4);
        chef.is_official_npc = true;
        game_state.add_player(chef).await;
        let mut maid = make_player("Miriel", -1445.5, 4750.);
        maid.is_official_npc = true;
        game_state.add_player(maid).await;
        let placement = |id, kind: &str, x| onlinerpg_shared::furniture::FurniturePlacement {
            id,
            type_id: kind.into(),
            x,
            y: 0.,
            z: 4749.5,
            rotation_deg: if id == 43 { 270. } else { 90. },
            floor_level: 0,
            open_doors: 0,
        };
        let (rx, rz) = crate::game_state::passability::region_of(-1446., 4749.5);
        game_state.sync_region_furniture(
            rx,
            rz,
            &[
                placement(43, "chair", -1446.),
                placement(31, "table", -1447.2),
            ],
        );
    }
    let id = pid(name);
    game_state
        .add_player(make_player(name, -1446., 4749.5))
        .await;
    game_state
        .register_player_character(&id, 0, attrs_with_cha(10), 20_000, Some(satiation))
        .await;
    game_state
        .inventories
        .write()
        .await
        .insert(id, PlayerInventory::default());
    (id, game_state.register_direct_channel(&id).await)
}

async fn serve(game: &GameState, id: &PlayerId) -> u64 {
    assert!(
        game.set_player_interaction(id, Some("chair".into()), Some(43))
            .await
    );
    game.serve_meal(&pid("Miriel"), 43, "sages_banquet").await;
    game.meals
        .read()
        .await
        .values()
        .find(|e| e.meal.for_player == *id && !e.meal.eaten)
        .unwrap()
        .meal
        .id
}

async fn eat(game: &GameState, id: &PlayerId) {
    let plate = serve(game, id).await;
    game.eat_meal(id, plate).await;
}

#[tokio::test(start_paused = true)]
async fn only_the_guest_can_eat_and_payment_unlocks_service() {
    let game = make_test_game_state("inn_bill");
    let (id, mut rx) = make_diner(&game, "guest", 100).await;
    let maid = pid("Miriel");
    let chef = pid("Brigid");
    game.serve_meal(&maid, 43, "sages_banquet").await;
    assert!(game.meals.read().await.is_empty());
    let plate = serve(&game, &id).await;
    assert_eq!(game.get_player_save_data(&id).await.unwrap().inn_bill, 0);
    assert_eq!(game.boost_kill_xp(&[(id, 100)]).await, vec![(id, 100)]);
    let (other, _rx) = make_diner(&game, "other", 100).await;
    game.set_player_interaction(&id, None, None).await;
    game.set_player_interaction(&other, Some("chair".into()), Some(43))
        .await;
    game.eat_meal(&other, plate).await;
    assert!(!game.meals.read().await[&plate].meal.eaten);
    game.set_player_interaction(&other, None, None).await;
    game.set_player_interaction(&id, Some("chair".into()), Some(43))
        .await;
    game.eat_meal(&id, plate).await;
    game.eat_meal(&id, plate).await;
    assert_eq!(game.hunger.read().await[&id].satiation, 400);
    assert_eq!(game.get_player_save_data(&id).await.unwrap().inn_bill, 5000);
    game.clear_meal(&maid, plate).await;
    for dish in ["bread", "inn_soup", "beer", "sages_banquet"] {
        game.serve_meal(&maid, 43, dish).await;
    }
    assert!(game.meals.read().await.is_empty());
    drain(&mut rx);
    game.players.write().await.get_mut(&id).unwrap().position.z = 4747.;
    game.tick_inn_bills().await;
    game.pay_inn_bill(&id, &chef).await;
    game.players.write().await.get_mut(&id).unwrap().position.z = 4749.5;
    game.tick_inn_bills().await;
    game.tick_inn_bills().await;
    let reminders = drain(&mut rx).into_iter().filter(|m| {
        matches!(m, ServerMessage::SystemMessage { localization: Some(l), .. } if l.code=="server.innDue")
    }).count();
    assert_eq!(reminders, 1);
    game.pay_inn_bill(&id, &maid).await;
    assert_eq!(game.get_player_gold(&id).await, 20000);
    game.player_gold.write().await.insert(id, 4999);
    game.pay_inn_bill(&id, &chef).await;
    assert_eq!(game.get_player_gold(&id).await, 4999);
    assert_eq!(game.get_player_save_data(&id).await.unwrap().inn_bill, 5000);
    game.player_gold.write().await.insert(id, 12000);
    game.view_inn_bill(&id, &maid).await;
    assert!(!drain(&mut rx)
        .iter()
        .any(|m| matches!(m, ServerMessage::InnBill { .. })));
    game.view_inn_bill(&id, &chef).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(m, ServerMessage::InnBill { npc_player_id, amount: 5000, .. } if *npc_player_id == chef)));
    assert_eq!(game.get_player_gold(&id).await, 12000);
    assert_eq!(game.get_player_save_data(&id).await.unwrap().inn_bill, 5000);
    tokio::join!(game.pay_inn_bill(&id, &chef), game.pay_inn_bill(&id, &chef));
    assert_eq!(game.get_player_gold(&id).await, 7000);
    assert_eq!(game.get_player_save_data(&id).await.unwrap().inn_bill, 0);
    game.serve_meal(&maid, 43, "bread").await;
    assert_eq!(game.meals.read().await.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn brigid_quotes_the_bill_once_near_either_checkout_point() {
    for (name, x, z) in [("door", -1453., 4752.), ("chef", -1445., 4749.5)] {
        let game = make_test_game_state(name);
        let (id, mut rx) = make_diner(&game, "diner", 100).await;
        eat(&game, &id).await;
        drain(&mut rx);
        game.tick_inn_bills().await;
        game.set_player_interaction(&id, None, None).await;
        let walk = |x, z| {
            let game = &game;
            async move {
                let mut players = game.players.write().await;
                let p = players.get_mut(&id).unwrap();
                p.position.x = x;
                p.position.z = z;
                drop(players);
                game.tick_inn_bills().await;
            }
        };
        walk(-1449., 4752.).await;
        let quotes = |rx: &mut DirectRx| {
            drain(rx)
                .into_iter()
                .filter_map(|m| match m {
                    ServerMessage::SystemMessage {
                        localization: Some(l),
                        ..
                    } if l.code == "server.innBill" => Some(l.params["amount"].clone()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert!(quotes(&mut rx).is_empty());
        walk(x, z).await;
        assert_eq!(quotes(&mut rx), ["50s"]);
        walk(-1445., 4749.5).await;
        walk(-1453., 4752.).await;
        assert!(quotes(&mut rx).is_empty());
        assert_eq!(game.get_player_gold(&id).await, 20000);
        walk(-1455., 4752.).await;
        walk(-1453., 4752.).await;
        game.tick_inn_bills().await;
        assert!(quotes(&mut rx).is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn restored_bill_blocks_free_food_without_a_buff() {
    let game = make_test_game_state("inn_return");
    let (id, mut rx) = make_diner(&game, "returnee", 200).await;
    game.restore_inn_bill(&id, 5000, None).await;
    game.tick_inn_bills().await;
    assert!(drain(&mut rx).iter().any(|m| matches!(m,ServerMessage::SystemMessage{localization:Some(l),..} if l.code=="server.innDue")));
    assert!(
        game.set_player_interaction(&id, Some("chair".into()), Some(43))
            .await
    );
    game.serve_meal(&pid("Miriel"), 43, "bread").await;
    assert!(game.meals.read().await.is_empty());
    game.pay_inn_bill(&id, &pid("Brigid")).await;
    assert_eq!(game.get_player_gold(&id).await, 15000);
}

#[tokio::test(start_paused = true)]
async fn banquet_cannot_be_bought_or_eaten_from_a_bag() {
    let game = make_test_game_state("inn_only");
    let (id, _rx) = make_diner(&game, "visitor", 500).await;
    game.buy_item(&id, &pid("Brigid"), "sages_banquet").await;
    assert_eq!(game.get_player_gold(&id).await, 20000);
    assert!(game.inventories.read().await[&id].bag.is_empty());
    game.inventories
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .bag
        .push(bag_item(1, "sages_banquet", 1));
    game.use_item(&id, 1).await;
    assert_eq!(game.hunger.read().await[&id].satiation, 500);
    assert_eq!(game.boost_kill_xp(&[(id, 100)]).await, vec![(id, 100)]);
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
fn banquet_is_only_on_the_table_menu() {
    let defs = ItemDefs::load();
    let dish = defs.get("sages_banquet").unwrap();
    assert_eq!(dish.base_price, Some(5_000));
    assert_eq!(dish.use_debuff.as_deref(), Some("meal_insight"));
    assert!(crate::merchant_defs::merchant_defs()
        .get_by_npc_name("Brigid")
        .is_none());
    let servable = |id: &str| {
        let def = defs.get(id).unwrap_or_else(|| panic!("{id} missing"));
        onlinerpg_shared::meal::is_servable(
            id,
            def.category.as_deref(),
            def.world_model.as_deref(),
            def.nutrition,
            def.use_debuff.as_deref(),
        )
    };
    assert!(servable("inn_soup"));
    assert!(servable("sages_banquet"));
}

#[tokio::test(start_paused = true)]
async fn a_buff_dish_is_eaten_even_when_full_and_lasts_an_hour() {
    let game_state = make_test_game_state("buff_full");
    let (id, mut rx) = make_diner(&game_state, "full", SATIATION_MAX).await;
    drain(&mut rx);

    eat(&game_state, &id).await;

    assert_eq!(game_state.get_player_gold(&id).await, 20_000);
    game_state
        .players
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .position
        .z = 4740.;
    assert!(game_state.inventories.read().await[&id].bag.is_empty());
    let msgs = drain(&mut rx);
    assert_eq!(
        last_debuffs(&msgs),
        Some(vec![("meal_insight".to_string(), HOUR_MS)])
    );
    assert_eq!(
        game_state.boost_kill_xp(&[(id, 100)]).await,
        vec![(id, 105)]
    );
    game_state.remove_dirty(&id).await;

    advance(Duration::from_secs(3599)).await;
    game_state.tick_debuffs().await;
    assert!(last_debuffs(&drain(&mut rx)).is_none(), "still running");
    advance(Duration::from_secs(2)).await;
    game_state.tick_debuffs().await;
    assert_eq!(last_debuffs(&drain(&mut rx)), Some(vec![]));
    assert!(game_state.dirty_players.read().await.contains(&id));
    assert_eq!(
        game_state.boost_kill_xp(&[(id, 100)]).await,
        vec![(id, 100)]
    );
}

#[tokio::test(start_paused = true)]
async fn eating_again_resets_the_hour() {
    let game_state = make_test_game_state("buff_refresh");
    let (id, mut rx) = make_diner(&game_state, "gourmet", 100).await;
    eat(&game_state, &id).await;
    game_state.pay_inn_bill(&id, &pid("Brigid")).await;
    advance(Duration::from_secs(600)).await;
    eat(&game_state, &id).await;
    assert_eq!(
        last_debuffs(&drain(&mut rx)),
        Some(vec![("meal_insight".to_string(), HOUR_MS)])
    );
}

#[tokio::test(start_paused = true)]
async fn the_xp_dish_boosts_only_its_eaters_kill_xp() {
    let game_state = make_test_game_state("buff_xp");
    let (scholar, _rx) = make_diner(&game_state, "scholar", 500).await;
    let (plain, _rx2) = make_diner(&game_state, "plain", 500).await;
    eat(&game_state, &scholar).await;

    assert_eq!(
        game_state
            .boost_kill_xp(&[(scholar, 100), (plain, 100)])
            .await,
        vec![(scholar, 105), (plain, 100)]
    );
}

#[tokio::test(start_paused = true)]
async fn a_meal_buff_survives_death_while_other_debuffs_go() {
    let game_state = make_test_game_state("buff_death");
    let (id, mut rx) = make_diner(&game_state, "fallen", 500).await;
    eat(&game_state, &id).await;
    game_state.inflict_debuff(&id, "bleed", Some(true)).await;
    drain(&mut rx);

    game_state.clear_debuffs(&id).await;

    assert_eq!(
        last_debuffs(&drain(&mut rx)),
        Some(vec![("meal_insight".to_string(), HOUR_MS)])
    );
}

#[tokio::test(start_paused = true)]
async fn a_meal_buff_is_saved_with_its_time_left_and_restored_at_login() {
    let game_state = make_test_game_state("buff_save");
    let (id, _rx) = make_diner(&game_state, "saver", 500).await;
    eat(&game_state, &id).await;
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
    assert!(!game_state.inflict_debuff(&id, "meal_insight", None).await);
}

#[tokio::test]
async fn nearby_diners_see_each_meal_once() {
    let game = make_test_game_state("meal_messages");
    let (guest, mut guest_rx) = make_diner(&game, "guest", 100).await;
    let (_, mut near_rx) = make_diner(&game, "near", 100).await;
    game.add_player(make_player("far", 0., 0.)).await;
    let mut far_rx = game.register_direct_channel(&pid("far")).await;
    assert!(
        game.set_player_interaction(&guest, Some("chair".into()), Some(43))
            .await
    );
    let announcements = |rx: &mut DirectRx| {
        drain(rx)
            .into_iter()
            .filter_map(|msg| match msg {
                ServerMessage::SystemMessage {
                    localization: Some(l),
                    ..
                } if matches!(l.code.as_str(), "server.playerAte" | "server.playerDrank") => {
                    Some(l)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    for (dish, code) in [
        ("bread", "server.playerAte"),
        ("beer", "server.playerDrank"),
        ("sages_banquet", "server.playerAte"),
    ] {
        game.serve_meal(&pid("Miriel"), 43, dish).await;
        let plate = game
            .meals
            .read()
            .await
            .values()
            .find(|e| e.meal.item_def_id == dish)
            .unwrap()
            .meal
            .id;
        assert!(announcements(&mut near_rx).is_empty());
        game.eat_meal(&guest, plate).await;
        game.eat_meal(&guest, plate).await;
        for rx in [&mut guest_rx, &mut near_rx] {
            let lines = announcements(rx);
            assert_eq!(lines.len(), 1);
            assert_eq!(lines[0].code, code);
            assert_eq!(lines[0].params["item"], dish);
            assert_eq!(lines[0].params["name"], "guest");
        }
        assert!(announcements(&mut far_rx).is_empty());
    }
}

#[tokio::test]
async fn inn_menu_order_goes_to_one_maid_and_is_charged_only_on_eating() {
    let game = make_test_game_state("inn_menu");
    let (guest, mut guest_rx) = make_diner(&game, "guest", 100).await;
    let maid = pid("Miriel");
    let mut rx = game.register_direct_channel(&maid).await;
    game.order_inn_meal(&guest, &maid, "sages_banquet").await;
    assert!(drain(&mut guest_rx).iter().any(|msg| matches!(msg, ServerMessage::SystemMessage { localization: Some(l), .. } if l.code == "server.innSeat")));
    assert!(
        game.set_player_interaction(&guest, Some("chair".into()), Some(43))
            .await
    );
    game.order_inn_meal(&guest, &maid, "sages_banquet").await;
    game.order_inn_meal(&guest, &maid, "sages_banquet").await;
    let orders: Vec<_> = drain(&mut rx)
        .into_iter()
        .filter_map(|msg| match msg {
            ServerMessage::InnMealOrdered {
                guest_id,
                seat_object_id: 43,
                order_id,
                ..
            } if guest_id == guest => Some(order_id),
            _ => None,
        })
        .collect();
    assert_eq!(orders.len(), 1);
    let id = orders[0];
    game.deliver_inn_meal(&pid("Brigid"), guest, id).await;
    assert!(game.meals.read().await.is_empty());
    game.deliver_inn_meal(&maid, guest, id).await;
    let plate = game
        .meals
        .read()
        .await
        .values()
        .next()
        .unwrap()
        .meal
        .clone();
    assert_eq!(plate.item_def_id, "sages_banquet");
    assert_eq!(plate.for_player, guest);
    assert_eq!(game.hunger.read().await[&guest].inn_bill, 0);
    game.deliver_inn_meal(&maid, guest, id).await;
    game.serve_meal(&maid, 43, "sages_banquet").await;
    game.eat_meal(&guest, plate.id).await;
    assert_eq!(game.hunger.read().await[&guest].inn_bill, 5000);
    assert!(!drain(&mut guest_rx).iter().any(|msg| matches!(msg,
        ServerMessage::SystemMessage { localization: Some(l), .. } if l.code.starts_with("server.inn")
    )));
    game.order_inn_meal(&guest, &maid, "sages_banquet").await;
    assert!(!drain(&mut rx)
        .iter()
        .any(|msg| matches!(msg, ServerMessage::InnMealOrdered { .. })));
}

#[tokio::test]
async fn inn_menu_order_cannot_pass_to_another_guest() {
    let game = make_test_game_state("inn_menu_guest");
    let (guest, _rx) = make_diner(&game, "guest", 100).await;
    let (other, _rx) = make_diner(&game, "other", 100).await;
    let maid = pid("Miriel");
    let mut rx = game.register_direct_channel(&maid).await;
    game.set_player_interaction(&guest, Some("chair".into()), Some(43))
        .await;
    game.order_inn_meal(&guest, &maid, "sages_banquet").await;
    let order_id = drain(&mut rx)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::InnMealOrdered { order_id, .. } => Some(order_id),
            _ => None,
        })
        .unwrap();
    game.set_player_interaction(&guest, None, None).await;
    game.set_player_interaction(&other, Some("chair".into()), Some(43))
        .await;
    game.deliver_inn_meal(&maid, guest, order_id).await;
    assert!(game.meals.read().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn roast_order_replaces_insight_only_when_eaten_and_bills_the_roast() {
    let game = make_test_game_state("inn_roast");
    let (guest, mut guest_rx) = make_diner(&game, "hunter", 100).await;
    let maid = pid("Miriel");
    let chef = pid("Brigid");
    eat(&game, &guest).await;
    game.pay_inn_bill(&guest, &chef).await;
    let mut rx = game.register_direct_channel(&maid).await;
    game.order_inn_meal(&guest, &maid, "bread").await;
    game.order_inn_meal(&guest, &maid, "hunters_roast").await;
    let order = drain(&mut rx)
        .into_iter()
        .find_map(|msg| match msg {
            ServerMessage::InnMealOrdered {
                order_id,
                item_def_id,
                ..
            } if item_def_id == "hunters_roast" => Some(order_id),
            _ => None,
        })
        .unwrap();
    game.deliver_inn_meal(&maid, guest, order).await;
    let plate = game
        .meals
        .read()
        .await
        .values()
        .find(|e| e.meal.item_def_id == "hunters_roast")
        .unwrap()
        .meal
        .id;
    assert_eq!(
        game.boost_kill_xp(&[(guest, 100)]).await,
        vec![(guest, 105)]
    );
    assert_eq!(game.hunger_combat_mods(&guest).await, (0, 0));
    assert_eq!(game.hunger.read().await[&guest].inn_bill, 0);
    game.eat_meal(&guest, plate).await;
    assert_eq!(game.hunger_combat_mods(&guest).await, (0, 1));
    assert_eq!(
        game.boost_kill_xp(&[(guest, 100)]).await,
        vec![(guest, 100)]
    );
    assert_eq!(
        last_debuffs(&drain(&mut guest_rx)),
        Some(vec![("meal_hunt".to_owned(), HOUR_MS)])
    );
    game.view_inn_bill(&guest, &chef).await;
    assert!(drain(&mut guest_rx).iter().any(|msg| matches!(msg, ServerMessage::InnBill {item_def_id,amount:5000,..} if item_def_id=="hunters_roast")));
    game.pay_inn_bill(&guest, &chef).await;
    assert_eq!(game.get_player_gold(&guest).await, 10_000);
    advance(Duration::from_secs(3601)).await;
    assert_eq!(game.hunger_combat_mods(&guest).await, (0, 0));
}

#[tokio::test(start_paused = true)]
async fn specials_share_one_slot_and_update_live_stats() {
    let game = make_test_game_state("specials");
    let (id, mut rx) = make_diner(&game, "diner", 100).await;
    let player = game.players.read().await[&id].clone();
    game.register_mana(&player, 10, Some(0)).await;
    let guard = game.effective_guard(&id).await;
    let maid = pid("Miriel");
    game.set_player_interaction(&id, Some("chair".into()), Some(43))
        .await;
    game.player_gold.write().await.insert(id, 25000);
    for (dish, buff) in [
        ("ironpot_stew", "meal_guard"),
        ("swiftfoot_curry", "meal_swift"),
        ("firepepper_skewers", "meal_fervor"),
        ("moonberry_tart", "meal_depth"),
        ("honey_herb_porridge", "meal_flow"),
    ] {
        game.serve_meal(&maid, 43, dish).await;
        let plate = game
            .meals
            .read()
            .await
            .values()
            .find(|e| e.meal.item_def_id == dish)
            .unwrap()
            .meal
            .id;
        game.eat_meal(&id, plate).await;
        assert_eq!(
            last_debuffs(&drain(&mut rx)),
            Some(vec![(buff.to_string(), HOUR_MS)])
        );
        assert_eq!(
            game.effective_guard(&id).await,
            guard + i32::from(buff == "meal_guard")
        );
        let movement = game.hunger_movement_profiles_for(&[id]).await;
        assert_eq!(
            movement.get(&id).map(|v| v.0),
            (buff == "meal_swift").then_some(1.1)
        );
        assert_eq!(
            game.hunger_attack_mult(&id).await,
            if buff == "meal_fervor" { 1.1 } else { 1.0 }
        );
        assert_eq!(
            game.mana.read().await[&id].max_mana,
            if buff == "meal_depth" { 18 } else { 15 }
        );
        assert_eq!(game.mana.read().await[&id].mana, 0);
        game.pay_inn_bill(&id, &pid("Brigid")).await;
        game.clear_meal(&maid, plate).await;
    }
    assert_eq!(game.get_player_gold(&id).await, 0);
    for expected in [1, 3, 4, 6] {
        advance(Duration::from_secs(16)).await;
        game.tick_mana_regeneration().await;
        assert_eq!(game.mana.read().await[&id].mana, expected);
    }
    advance(Duration::from_secs(3600)).await;
    game.tick_debuffs().await;
    game.tick_mana_regeneration().await;
    assert_eq!(game.mana.read().await[&id].mana, 7);
}
