use super::inventory::PickupSource;
use super::*;
use onlinerpg_shared::pet::{PetKind, PET_FETCH_RADIUS};

fn puppy() -> onlinerpg_shared::pet::Pet {
    onlinerpg_shared::pet::Pet {
        kind: PetKind::Puppy,
        name: "보리".into(),
        satiety: 120,
        hungry_seconds: 0,
    }
}

async fn owner(game: &GameState, name: &str, bag: Vec<ItemInstance>) -> PlayerId {
    let player = make_player(name, 0.0, 0.0);
    let id = player.id;
    game.add_player(player).await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag,
            ..Default::default()
        },
    );
    id
}

fn loot(instance_id: u64, item_def_id: &str, quantity: u32, x: f32) -> GroundItem {
    GroundItem {
        instance_id,
        item_def_id: item_def_id.to_string(),
        position: Position { x, y: 0.0, z: 0.0 },
        floor_level: 0,
        quantity,
        enchant: 0,
        dropped_by: None,
        claimed_by: None,
        cape_color: None,
        cape_texture: None,
    }
}

async fn tick_after_delay(game: &GameState) {
    game.tick_pets_at(GameState::now_ms() + 1_000).await;
}

async fn bag_count(game: &GameState, id: &PlayerId, item_def_id: &str) -> u32 {
    game.inventories.read().await[id]
        .bag
        .iter()
        .filter(|item| item.item_def_id == item_def_id)
        .map(|item| item.quantity)
        .sum()
}

#[tokio::test]
async fn all_pets_wait_one_second_per_drop() {
    let game = make_test_game_state("pet_delay");
    let id = owner(&game, "keeper", vec![]).await;
    for (i, kind) in PetKind::ALL.into_iter().enumerate() {
        game.players.write().await.get_mut(&id).unwrap().pet = Some(onlinerpg_shared::pet::Pet {
            kind,
            name: "보리".into(),
            satiety: 120,
            hungry_seconds: 0,
        });
        let key = 41 + i as u64 * 2;
        game.spawn_ground_item(loot(key, "bread", 1, 3.0)).await;
        let start = game.ground_items.read().await[&key].spawned_at_ms;
        game.tick_pets_at(start + 999).await;
        assert!(game.ground_items.read().await.contains_key(&key));
        game.spawn_ground_item(loot(key + 1, "apple", 1, 1.0)).await;
        game.ground_items
            .write()
            .await
            .get_mut(&(key + 1))
            .unwrap()
            .spawned_at_ms = start + 500;
        game.tick_pets_at(start + 1_000).await;
        assert_eq!(bag_count(&game, &id, "bread").await, i as u32 + 1);
        assert!(game.ground_items.read().await.contains_key(&(key + 1)));
        game.tick_pets_at(start + 2_000).await;
        assert_eq!(bag_count(&game, &id, "apple").await, i as u32 + 1);
    }
}

#[tokio::test]
async fn only_pet_fetches_include_the_pet_name() {
    let game = make_test_game_state("pet_pickup_name");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut rx = game.register_direct_channel(&id).await;
    for key in 41..=43 {
        game.spawn_ground_item(loot(key, "scroll_of_enchant_armor", 1, 1.0))
            .await;
    }
    game.pickup_item(&id, 41).await;
    tick_after_delay(&game).await;
    game.pickup_nearby_items(&id).await;
    let pickups = drain(&mut rx)
        .into_iter()
        .filter_map(|msg| match msg {
            ServerMessage::GroundItemRemoved {
                instance_id,
                picked_up_by: Some(player),
                pet_name,
            } if player == id => Some((instance_id, pet_name)),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(pickups, [(41, None), (42, Some("보리".into())), (43, None)]);
}

#[tokio::test]
async fn pet_coin_payout_names_the_pet() {
    let game = make_test_game_state("pet_coin_name");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut rx = game.register_direct_channel(&id).await;
    game.spawn_ground_item(loot(41, COIN_PILE_ITEM_ID, 1, 1.0))
        .await;
    tick_after_delay(&game).await;
    let messages = drain(&mut rx);
    assert!(messages.iter().any(|msg| matches!(msg,
        ServerMessage::SystemMessage { localization: Some(l), .. }
            if l.code == "pet.goldPickedUp" && l.params["name"] == "보리"
    )));
    assert!(messages.iter().any(|msg| matches!(msg,
        ServerMessage::GroundItemRemoved { instance_id: 41, pet_name: Some(name), .. } if name == "보리"
    )));
}

#[tokio::test]
async fn pet_fetches_the_nearest_loot_one_item_a_tick() {
    let game = make_test_game_state("pet_fetch");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    game.spawn_ground_item(loot(41, "bread", 1, 3.5)).await;
    game.spawn_ground_item(loot(42, "apple", 2, 2.0)).await;
    game.spawn_ground_item(loot(43, "apple", 1, PET_FETCH_RADIUS + 1.0))
        .await;

    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 2);
    assert_eq!(bag_count(&game, &id, "bread").await, 0);
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "bread").await, 1);
    tick_after_delay(&game).await;
    assert!(game.ground_items.read().await.contains_key(&43));
}

#[tokio::test(start_paused = true)]
async fn pet_collects_weapon_and_scattered_loot_while_owner_stays_at_the_kill() {
    let game = make_test_game_state("pet_kill");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut weapon = loot(41, "iron_sword", 1, -2.0);
    weapon.claimed_by = Some(id);
    let origin = game.players.read().await[&id].position;
    game.spawn_kill_loot_after_impact(
        Some(weapon),
        vec!["bread".into(), "apple".into()],
        origin,
        0,
        None,
        id,
        None,
        std::time::Duration::ZERO,
        true,
    );
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    let count = game.ground_items.read().await.len();
    assert!(count >= 3);
    let now = GameState::now_ms();
    for tick in 1..=count {
        game.tick_pets_at(now + tick as u64 * 1_000).await;
        assert_eq!(game.ground_items.read().await.len(), count - tick);
    }
    for item in ["iron_sword", "bread", "apple"] {
        assert!(bag_count(&game, &id, item).await >= 1);
    }
}

#[tokio::test]
async fn no_pet_out_means_nothing_is_fetched() {
    let game = make_test_game_state("pet_not_out");
    let id = owner(&game, "keeper", vec![]).await;
    game.spawn_ground_item(loot(41, "apple", 1, 1.0)).await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 0);
}

#[tokio::test]
async fn pet_respects_the_loot_claim_until_it_ends() {
    let game = make_test_game_state("pet_claim");
    let id = owner(&game, "keeper", vec![]).await;
    let rival = owner(&game, "rival", Vec::new()).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut claimed = loot(41, "apple", 1, 1.0);
    claimed.claimed_by = Some(rival);
    game.spawn_ground_item(claimed).await;
    let mut rx = game.register_direct_channel(&id).await;

    tick_after_delay(&game).await;
    assert!(game.ground_items.read().await.contains_key(&41));
    assert!(drain(&mut rx).is_empty());

    game.end_loot_claim(41).await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
}

#[tokio::test]
async fn pet_fetches_loot_its_owner_claimed_past_a_rivals_nearer_claim() {
    let game = make_test_game_state("pet_own_claim");
    let id = owner(&game, "keeper", vec![]).await;
    let rival = owner(&game, "rival", Vec::new()).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut theirs = loot(41, "apple", 1, 1.0);
    theirs.claimed_by = Some(rival);
    game.spawn_ground_item(theirs).await;
    let mut mine = loot(42, "bread", 1, 3.0);
    mine.claimed_by = Some(id);
    game.spawn_ground_item(mine).await;

    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "bread").await, 1);
    assert!(game.ground_items.read().await.contains_key(&41));
}

#[tokio::test]
async fn pet_leaves_what_a_player_set_down() {
    let game = make_test_game_state("pet_dropped");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut dropped = loot(41, "apple", 1, 1.0);
    dropped.dropped_by = Some(id);
    game.spawn_ground_item(dropped).await;
    tick_after_delay(&game).await;
    assert!(game.ground_items.read().await.contains_key(&41));
}

#[tokio::test]
async fn pet_warns_once_for_overweight_claimed_loot_and_retries() {
    let game = make_test_game_state("pet_heavy_claim");
    let id = owner(&game, "keeper", vec![bag_item(2, "apple", 495)]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut sword = loot(41, "iron_sword", 1, 0.5);
    sword.claimed_by = Some(id);
    game.spawn_ground_item(sword).await;
    game.spawn_ground_item(loot(42, "bread", 1, 1.0)).await;
    let mut rx = game.register_direct_channel(&id).await;
    let start = GameState::now_ms();
    game.tick_pets_at(start + 1_000).await;
    assert_eq!(bag_count(&game, &id, "bread").await, 1);
    for tick in 2..=5 {
        game.tick_pets_at(start + tick * 1_000).await;
    }
    assert!(game.ground_items.read().await.contains_key(&41));
    assert_eq!(
        game.players.read().await[&id].pet.as_ref().unwrap().satiety,
        119
    );
    let warnings = drain(&mut rx).into_iter().filter(|msg| {
        matches!(msg, ServerMessage::SystemMessage { localization: Some(l), .. }
            if l.code == "pet.tooHeavy")
    });
    assert_eq!(warnings.count(), 1);

    game.inventories
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .bag
        .retain(|item| item.instance_id != 2);
    game.tick_pets_at(start + 6_000).await;
    assert_eq!(bag_count(&game, &id, "iron_sword").await, 1);
    assert_eq!(
        game.players.read().await[&id].pet.as_ref().unwrap().satiety,
        118
    );
}

#[tokio::test]
async fn pet_fetches_the_scroll_once_wet_armor_dries() {
    let game = make_test_game_state("pet_wet_armor");
    let bag = vec![bag_item(2, "breastplate", 1), bag_item(3, "bread", 125)];
    let id = owner(&game, "keeper", bag).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    game.register_hunger(&id, onlinerpg_shared::hunger::SATIATION_START)
        .await;
    assert!(game.inflict_debuff(&id, WET_DEBUFF_ID, Some(true)).await);
    let mut rx = game.register_direct_channel(&id).await;
    let mut scroll = loot(41, "scroll_of_enchant_weapon", 1, 1.0);
    scroll.claimed_by = Some(id);
    game.spawn_ground_item(scroll).await;
    let start = GameState::now_ms();
    game.tick_pets_at(start + 1_000).await;
    assert!(game.ground_items.read().await.contains_key(&41));
    assert!(drain(&mut rx).iter().any(|msg| {
        matches!(msg, ServerMessage::SystemMessage { localization: Some(l), .. }
            if l.code == "pet.tooHeavyWet")
    }));
    game.clear_debuffs(&id).await;
    game.tick_pets_at(start + 2_000).await;
    assert_eq!(bag_count(&game, &id, "scroll_of_enchant_weapon").await, 1);
}

#[tokio::test]
async fn pet_skips_overweight_unclaimed_loot_without_a_message() {
    let game = make_test_game_state("pet_weight");
    let id = owner(&game, "keeper", vec![bag_item(2, "apple", 495)]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let max = game.max_carry_weight(&id).await;
    let held = {
        let inventories = game.inventories.read().await;
        game.calc_total_weight(&inventories[&id], 1.0)
    };
    let apple = game.item_defs.weight_with("apple", 1.0);
    let fits = ((max - held) / apple + 1e-3).floor() as u32;
    game.spawn_ground_item(loot(41, "apple", fits + 3, 1.0))
        .await;
    let mut rx = game.register_direct_channel(&id).await;

    tick_after_delay(&game).await;
    assert_eq!(game.ground_items.read().await[&41].item.quantity, 3);
    let messages = drain(&mut rx);
    assert!(messages.iter().any(|msg| matches!(msg,
        ServerMessage::GroundItemQuantityChanged { pet_name: Some(name), quantity: 3, .. } if name == "보리"
    )));
    assert!(messages.iter().any(|msg| matches!(msg,
        ServerMessage::SystemMessage { localization: Some(l), .. }
            if l.code == "pet.partialPickup" && l.params["name"] == "보리"
                && l.params["taken"] == fits.to_string() && l.params["remaining"] == "3"
    )));
    tick_after_delay(&game).await;
    assert_eq!(game.ground_items.read().await[&41].item.quantity, 3);
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn pet_does_not_fetch_across_floors_or_for_a_defeated_or_petrified_owner() {
    let game = make_test_game_state("pet_floor_dead");
    let id = owner(&game, "keeper", vec![]).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut below = loot(41, "apple", 1, 1.0);
    below.floor_level = -1;
    game.spawn_ground_item(below).await;
    game.spawn_ground_item(loot(42, "apple", 1, 1.0)).await;
    game.players.write().await.get_mut(&id).unwrap().health = 0;
    tick_after_delay(&game).await;
    assert_eq!(game.ground_items.read().await.len(), 2);
    assert_eq!(game.players.read().await[&id].pet, Some(puppy()));

    {
        let mut players = game.players.write().await;
        let player = players.get_mut(&id).unwrap();
        player.health = 10;
        player.petrified = true;
    }
    tick_after_delay(&game).await;
    assert_eq!(game.ground_items.read().await.len(), 2);

    game.players.write().await.get_mut(&id).unwrap().petrified = false;
    tick_after_delay(&game).await;
    tick_after_delay(&game).await;
    let ground_items = game.ground_items.read().await;
    assert!(ground_items.contains_key(&41));
    assert!(!ground_items.contains_key(&42));
}

#[tokio::test]
async fn pet_fetches_loot_a_sharing_party_mate_claimed() {
    let game = make_test_game_state("pet_party_share");
    let id = owner(&game, "keeper", vec![]).await;
    let mate = owner(&game, "mate", Vec::new()).await;
    game.invite_to_party(&id, "mate").await;
    game.respond_to_party_invite(&mate, &id, true).await;
    game.players.write().await.get_mut(&id).unwrap().pet = Some(puppy());
    let mut claimed = loot(41, "apple", 1, 1.0);
    claimed.claimed_by = Some(mate);
    game.spawn_ground_item(claimed).await;

    tick_after_delay(&game).await;
    assert!(game.ground_items.read().await.contains_key(&41));
    game.set_party_loot(&id, Some(true)).await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
}

#[tokio::test]
async fn pet_shelter_requires_a_nearby_keeper_and_boarding_stops_fetching() {
    let game = make_test_game_state("pet_shelter");
    let (auth, _) = crate::test_util::temp_auth("pet_shelter");
    let account = auth.login_google("animal-lover").unwrap();
    let record = add_db_player(&game, &auth, &account, "Keeper", 0.0, 0.0, 5000).await;
    let id = pid("Keeper");
    let mut rx = game.register_direct_channel(&id).await;
    let mut pippa = make_player("Pippa", 8.0, 0.0);
    pippa.is_official_npc = true;
    game.add_player(pippa).await;
    game.send_chat_message(&id, "/pet feed puppy".into(), &auth)
        .await;
    assert_eq!(
        auth.pet_shelter(record.id, "", None).unwrap().affinity[0],
        0
    );
    game.players
        .write()
        .await
        .get_mut(&pid("Pippa"))
        .unwrap()
        .position
        .x = 1.0;
    game.buy_item(&id, &pid("Pippa"), "puppy_treat").await;
    assert_eq!(bag_count(&game, &id, "puppy_treat").await, 1);
    assert_eq!(game.get_player_gold(&id).await, 0);
    let instance_id = game.inventories.read().await[&id].bag[0].instance_id;
    let origin = game.players.read().await[&id].position;
    game.players.write().await.get_mut(&id).unwrap().position = Position {
        x: -1485.0,
        y: 1.0,
        z: 4812.0,
    };
    game.drop_items(
        &id,
        vec![BagLineItem {
            instance_id,
            qty: 1,
        }],
    )
    .await;
    let now = GameState::now_ms();
    game.finish_shelter_meals(&auth, now + 1000).await;
    assert!(auth
        .pet_shelter(record.id, "adopt puppy 보리", None)
        .is_err());
    assert_eq!(game.ground_items.read().await.len(), 1);
    game.finish_shelter_meals(&auth, now + 5000).await;
    assert!(game.ground_items.read().await.is_empty());
    let score = || auth.pet_shelter(record.id, "", None).unwrap().affinity[0];
    assert!((10..=40).contains(&score()));
    assert!(drain(&mut rx).iter().any(|msg| matches!(msg,
        ServerMessage::PetShelter{state} if state.fed_kind==Some(PetKind::Puppy) && state.affinity[0]==score()
    )));
    assert!(auth
        .pet_shelter(record.id, "adopt puppy 보리", None)
        .is_err());
    give(&game, &id, bag_item(100, "puppy_treat", 10)).await;
    game.drop_items(
        &id,
        vec![BagLineItem {
            instance_id: 100,
            qty: 10,
        }],
    )
    .await;
    let mut remaining = 10;
    while score() < 100 {
        let before = score();
        game.finish_shelter_meals(&auth, u64::MAX).await;
        assert!(score() > before);
        remaining -= 1;
    }
    game.finish_shelter_meals(&auth, u64::MAX).await;
    assert_eq!(
        game.ground_items
            .read()
            .await
            .values()
            .next()
            .unwrap()
            .item
            .quantity,
        remaining
    );
    let offers = drain(&mut rx).into_iter().filter(|msg| matches!(msg,
        ServerMessage::PetShelter { state } if state.fed_kind == Some(PetKind::Puppy) && state.affinity[0] == 100
    )).count();
    assert_eq!(offers, 1);
    game.players.write().await.get_mut(&id).unwrap().position = origin;
    drain(&mut rx);
    game.send_chat_message(&id, "입양할게요!".into(), &auth)
        .await;
    assert!(drain(&mut rx)
        .iter()
        .any(|msg| matches!(msg,ServerMessage::PetShelter{state} if state.affinity[0]==100)));
    game.send_chat_message(&id, "/pet adopt puppy 보리".into(), &auth)
        .await;
    assert_eq!(game.players.read().await[&id].pet, Some(puppy()));
    assert!(drain(&mut rx)
        .iter()
        .any(|msg| matches!(msg,ServerMessage::PetShelter{state} if state.pet == Some(puppy()))));
    game.send_chat_message(&id, "/pet board".into(), &auth)
        .await;
    game.spawn_ground_item(loot(88, "apple", 1, 1.0)).await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 0);
    game.send_chat_message(&id, "/pet collect".into(), &auth)
        .await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
    let status = || async { game.players.read().await[&id].pet.clone().unwrap() };
    assert_eq!(status().await.satiety, 119);
    game.spawn_ground_item(loot(201, "apple", 2, 1.0)).await;
    game.pickup_item(&id, 201).await;
    assert_eq!(status().await.satiety, 119);
    game.players
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .pet
        .as_mut()
        .unwrap()
        .satiety = 1;
    game.spawn_ground_item(loot(202, "coin_pile", 1, 1.0)).await;
    tick_after_delay(&game).await;
    assert_eq!(status().await.satiety, 0);
    game.spawn_ground_item(loot(203, "apple", 1, 1.0)).await;
    tick_after_delay(&game).await;
    assert!(game.ground_items.read().await.contains_key(&203));
    game.debug_set_game_seconds(0);
    game.tick_pets(&auth).await;
    game.debug_set_game_seconds(86400);
    game.tick_pets(&auth).await;
    assert_eq!(status().await.hungry_seconds, 86400);
    game.send_chat_message(&id, "/pet board".into(), &auth)
        .await;
    game.debug_set_game_seconds(400000);
    game.tick_pets(&auth).await;
    game.send_chat_message(&id, "/pet collect".into(), &auth)
        .await;
    assert_eq!(status().await.hungry_seconds, 86400);
    give(&game, &id, bag_item(301, "puppy_treat", 3)).await;
    game.drop_items(
        &id,
        vec![BagLineItem {
            instance_id: 301,
            qty: 3,
        }],
    )
    .await;
    game.finish_shelter_meals(&auth, u64::MAX).await;
    assert_eq!(
        (status().await.satiety, status().await.hungry_seconds),
        (60, 0)
    );
    game.finish_shelter_meals(&auth, u64::MAX).await;
    assert_eq!(status().await.satiety, 120);
    assert!(game.shelter_meals.lock().await.is_empty());
    assert!(game
        .ground_items
        .read()
        .await
        .values()
        .any(|g| g.item.position.dist_xz_sq(&origin) < 4.0
            && g.item.item_def_id == "puppy_treat"
            && g.item.quantity == 1));
    tick_after_delay(&game).await;
    assert!(!game.ground_items.read().await.contains_key(&203));
    assert_eq!(status().await.satiety, 119);
    game.debug_set_game_seconds(700000);
    game.tick_pets(&auth).await;
    assert_eq!(status().await.satiety, 119);
    game.flush_dirty_saves(&auth).await;
    assert_eq!(
        auth.load_active_pet(record.id).unwrap().unwrap().satiety,
        119
    );
    game.players
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .pet
        .as_mut()
        .unwrap()
        .satiety = 0;
    game.debug_set_game_seconds(872790);
    game.tick_pets(&auth).await;
    assert!(game.players.read().await[&id].pet.is_some());
    game.debug_set_game_seconds(872800);
    game.tick_pets(&auth).await;
    assert!(game.players.read().await[&id].pet.is_none());
    assert_eq!(
        auth.pet_shelter(record.id, "", None).unwrap(),
        Default::default()
    );
}

#[tokio::test]
async fn pet_fetches_across_the_world_seam() {
    let game = make_test_game_state("pet_seam");
    let id = owner(&game, "keeper", vec![]).await;
    {
        let mut players = game.players.write().await;
        let player = players.get_mut(&id).unwrap();
        player.position.x = onlinerpg_shared::WORLD_MIN_X + 1.0;
        player.pet = Some(puppy());
    }
    game.spawn_ground_item(loot(
        99,
        "apple",
        1,
        onlinerpg_shared::WORLD_MIN_X + onlinerpg_shared::WORLD_WIDTH_X - 1.0,
    ))
    .await;
    tick_after_delay(&game).await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
}

#[tokio::test]
async fn shelter_eats_one_treat_at_a_time_until_reclaimed() {
    let game = make_test_game_state("pet_treat");
    let (auth, _) = crate::test_util::temp_auth("pet_treat");
    let account = auth.login_google("cat-lover").unwrap();
    let record = add_db_player(&game, &auth, &account, "Keeper", -1485.0, 4812.0, 0).await;
    let id = pid("Keeper");
    give(&game, &id, bag_item(101, "crow_treat", 1)).await;
    give(&game, &id, bag_item(102, "kitten_treat", 3)).await;
    game.drop_items(
        &id,
        vec![
            BagLineItem {
                instance_id: 101,
                qty: 1,
            },
            BagLineItem {
                instance_id: 102,
                qty: 3,
            },
        ],
    )
    .await;
    let crow = game
        .ground_items
        .read()
        .await
        .values()
        .find(|g| g.item.item_def_id == "crow_treat")
        .unwrap()
        .item
        .instance_id;
    game.collect_ground_item(&id, crow, PickupSource::Player(4.0), &[])
        .await;
    let now = GameState::now_ms() + 6000;
    game.finish_shelter_meals(&auth, now).await;
    game.finish_shelter_meals(&auth, now + 1999).await;
    let [puppy, kitten, crow] = auth.pet_shelter(record.id, "", None).unwrap().affinity;
    assert_eq!((puppy, crow), (0, 0));
    assert!((10..=40).contains(&kitten));
    assert_eq!(bag_count(&game, &id, "crow_treat").await, 1);
    let treat = {
        let ground = game.ground_items.read().await;
        assert_eq!(ground.len(), 1);
        assert_eq!(ground.values().next().unwrap().item.quantity, 2);
        ground.values().next().unwrap().item.instance_id
    };
    game.finish_shelter_meals(&auth, now + 2000).await;
    let score = || auth.pet_shelter(record.id, "", None).unwrap().affinity[1];
    let second = score();
    assert!((10..=40).contains(&(second - kitten)));
    assert_eq!(game.ground_items.read().await[&treat].item.quantity, 1);
    game.collect_ground_item(&id, treat, PickupSource::Player(4.0), &[])
        .await;
    game.finish_shelter_meals(&auth, now + 4000).await;
    assert_eq!(score(), second);
    assert_eq!(bag_count(&game, &id, "kitten_treat").await, 1);
}
