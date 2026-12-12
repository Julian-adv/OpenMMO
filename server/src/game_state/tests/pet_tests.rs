use super::*;
use onlinerpg_shared::pet::{PetKind, PET_FETCH_RADIUS};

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

async fn bag_count(game: &GameState, id: &PlayerId, item_def_id: &str) -> u32 {
    game.inventories.read().await[id]
        .bag
        .iter()
        .filter(|item| item.item_def_id == item_def_id)
        .map(|item| item.quantity)
        .sum()
}

#[test]
fn pet_shop_sells_every_pet_as_a_reusable_toggle() {
    let defs = crate::item_defs::ItemDefs::load();
    for kind in PetKind::ALL {
        let def = defs.get(kind.item_id()).expect("pet item");
        assert_eq!(def.base_price, Some(300_000));
        assert!(matches!(
            def.use_effect(),
            Some(crate::item_defs::UseEffect::TogglePet(mapped)) if mapped == kind
        ));
    }
}

#[tokio::test]
async fn using_a_pet_toggles_it_without_consuming_and_broadcasts() {
    let game = make_test_game_state("pet_toggle");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    let mut rx = game.register_direct_channel(&id).await;
    game.use_item(&id, 1).await;
    assert_eq!(game.players.read().await[&id].pet, Some(PetKind::Puppy));
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::PlayerPetChanged {
            pet: Some(PetKind::Puppy),
            ..
        }
    )));
    game.use_item(&id, 1).await;
    assert_eq!(game.players.read().await[&id].pet, None);
    assert_eq!(bag_count(&game, &id, "pet_puppy").await, 1);
}

#[tokio::test]
async fn calling_another_pet_swaps_the_one_that_is_out() {
    let game = make_test_game_state("pet_swap");
    let id = owner(
        &game,
        "keeper",
        vec![bag_item(1, "pet_puppy", 1), bag_item(2, "pet_kitten", 1)],
    )
    .await;
    game.use_item(&id, 1).await;
    game.use_item(&id, 2).await;
    assert_eq!(game.players.read().await[&id].pet, Some(PetKind::Kitten));
}

#[tokio::test]
async fn pet_fetches_the_nearest_loot_one_item_a_tick() {
    let game = make_test_game_state("pet_fetch");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    game.use_item(&id, 1).await;
    game.spawn_ground_item(loot(41, "bread", 1, 3.5)).await;
    game.spawn_ground_item(loot(42, "apple", 2, 2.0)).await;
    game.spawn_ground_item(loot(43, "apple", 1, PET_FETCH_RADIUS + 1.0))
        .await;

    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "apple").await, 2);
    assert_eq!(bag_count(&game, &id, "bread").await, 0);
    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "bread").await, 1);
    game.tick_pets().await;
    assert!(game.ground_items.read().await.contains_key(&43));
}

#[tokio::test]
async fn no_pet_out_means_nothing_is_fetched() {
    let game = make_test_game_state("pet_not_out");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    game.spawn_ground_item(loot(41, "apple", 1, 1.0)).await;
    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "apple").await, 0);
}

#[tokio::test]
async fn pet_respects_the_loot_claim_until_it_ends() {
    let game = make_test_game_state("pet_claim");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    let rival = owner(&game, "rival", Vec::new()).await;
    game.use_item(&id, 1).await;
    let mut claimed = loot(41, "apple", 1, 1.0);
    claimed.claimed_by = Some(rival);
    game.spawn_ground_item(claimed).await;
    let mut rx = game.register_direct_channel(&id).await;

    game.tick_pets().await;
    assert!(game.ground_items.read().await.contains_key(&41));
    assert!(drain(&mut rx).is_empty());

    game.end_loot_claim(41).await;
    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
}

#[tokio::test]
async fn pet_fetches_loot_its_owner_claimed_past_a_rivals_nearer_claim() {
    let game = make_test_game_state("pet_own_claim");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    let rival = owner(&game, "rival", Vec::new()).await;
    game.use_item(&id, 1).await;
    let mut theirs = loot(41, "apple", 1, 1.0);
    theirs.claimed_by = Some(rival);
    game.spawn_ground_item(theirs).await;
    let mut mine = loot(42, "bread", 1, 3.0);
    mine.claimed_by = Some(id);
    game.spawn_ground_item(mine).await;

    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "bread").await, 1);
    assert!(game.ground_items.read().await.contains_key(&41));
}

#[tokio::test]
async fn pet_leaves_what_a_player_set_down() {
    let game = make_test_game_state("pet_dropped");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    game.use_item(&id, 1).await;
    let mut dropped = loot(41, "apple", 1, 1.0);
    dropped.dropped_by = Some(id);
    game.spawn_ground_item(dropped).await;
    game.tick_pets().await;
    assert!(game.ground_items.read().await.contains_key(&41));
}

#[tokio::test]
async fn pet_skips_loot_too_heavy_for_its_owner_without_a_message() {
    let game = make_test_game_state("pet_weight");
    let id = owner(
        &game,
        "keeper",
        vec![bag_item(1, "pet_puppy", 1), bag_item(2, "apple", 495)],
    )
    .await;
    game.use_item(&id, 1).await;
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

    game.tick_pets().await;
    assert_eq!(game.ground_items.read().await[&41].item.quantity, 3);
    drain(&mut rx);
    game.tick_pets().await;
    assert_eq!(game.ground_items.read().await[&41].item.quantity, 3);
    assert!(drain(&mut rx).is_empty());
}

#[tokio::test]
async fn pet_does_not_fetch_across_floors_or_for_a_defeated_or_petrified_owner() {
    let game = make_test_game_state("pet_floor_dead");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    game.use_item(&id, 1).await;
    let mut below = loot(41, "apple", 1, 1.0);
    below.floor_level = -1;
    game.spawn_ground_item(below).await;
    game.spawn_ground_item(loot(42, "apple", 1, 1.0)).await;
    game.players.write().await.get_mut(&id).unwrap().health = 0;
    game.tick_pets().await;
    assert_eq!(game.ground_items.read().await.len(), 2);
    assert_eq!(game.players.read().await[&id].pet, Some(PetKind::Puppy));

    {
        let mut players = game.players.write().await;
        let player = players.get_mut(&id).unwrap();
        player.health = 10;
        player.petrified = true;
    }
    game.tick_pets().await;
    assert_eq!(game.ground_items.read().await.len(), 2);

    game.players.write().await.get_mut(&id).unwrap().petrified = false;
    game.tick_pets().await;
    game.tick_pets().await;
    let ground_items = game.ground_items.read().await;
    assert!(ground_items.contains_key(&41));
    assert!(!ground_items.contains_key(&42));
}

#[tokio::test]
async fn pet_goes_away_when_its_item_leaves_the_bag() {
    let game = make_test_game_state("pet_item_lost");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    game.use_item(&id, 1).await;
    game.inventories
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .bag
        .clear();
    let mut rx = game.register_direct_channel(&id).await;
    game.tick_pets().await;
    assert_eq!(game.players.read().await[&id].pet, None);
    assert!(drain(&mut rx)
        .iter()
        .any(|m| matches!(m, ServerMessage::PlayerPetChanged { pet: None, .. })));
}

#[tokio::test]
async fn pet_fetches_loot_a_sharing_party_mate_claimed() {
    let game = make_test_game_state("pet_party_share");
    let id = owner(&game, "keeper", vec![bag_item(1, "pet_puppy", 1)]).await;
    let mate = owner(&game, "mate", Vec::new()).await;
    game.invite_to_party(&id, "mate").await;
    game.respond_to_party_invite(&mate, &id, true).await;
    game.use_item(&id, 1).await;
    let mut claimed = loot(41, "apple", 1, 1.0);
    claimed.claimed_by = Some(mate);
    game.spawn_ground_item(claimed).await;

    game.tick_pets().await;
    assert!(game.ground_items.read().await.contains_key(&41));
    game.set_party_loot(&id, Some(true)).await;
    game.tick_pets().await;
    assert_eq!(bag_count(&game, &id, "apple").await, 1);
}
