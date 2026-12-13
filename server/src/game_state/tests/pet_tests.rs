use super::*;
use onlinerpg_shared::pet::{PetKind, PET_FETCH_RADIUS};

fn puppy() -> onlinerpg_shared::pet::Pet {
    onlinerpg_shared::pet::Pet {
        kind: PetKind::Puppy,
        name: "보리".into(),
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
async fn pet_skips_loot_too_heavy_for_its_owner_without_a_message() {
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
    drain(&mut rx);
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
    let record = add_db_player(&game, &auth, &account, "Keeper", 0.0, 0.0, 0).await;
    let id = pid("Keeper");
    let mut rx = game.register_direct_channel(&id).await;
    let mut pippa = make_player("Pippa", 8.0, 0.0);
    pippa.is_official_npc = true;
    game.add_player(pippa).await;
    game.send_chat_message(&id, "/pet feed puppy".into(), &auth)
        .await;
    assert!(!auth.pet_shelter(record.id, "").unwrap().fed[0]);
    game.players
        .write()
        .await
        .get_mut(&pid("Pippa"))
        .unwrap()
        .position
        .x = 1.0;
    for action in ["feed puppy", "pet puppy", "adopt puppy 보리"] {
        game.send_chat_message(&id, format!("/pet {action}"), &auth)
            .await;
    }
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
