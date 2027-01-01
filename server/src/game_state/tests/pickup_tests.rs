use super::*;
use crate::game_state::inventory::is_coin_pile_payout;

/// An item lying at (0.5, 0, 0), within reach of a picker at the origin.
fn ground_item(instance_id: u64, item_def_id: &str, quantity: u32) -> GroundItem {
    GroundItem {
        instance_id,
        item_def_id: item_def_id.to_string(),
        position: Position {
            x: 0.5,
            y: 0.0,
            z: 0.0,
        },
        floor_level: 0,
        quantity,
        enchant: 0,
        dropped_by: None,
        claimed_by: None,
        cape_color: None,
        cape_texture: None,
    }
}

fn claimed_item(instance_id: u64, item_def_id: &str, quantity: u32, owner: &str) -> GroundItem {
    GroundItem {
        claimed_by: Some(pid(owner)),
        ..ground_item(instance_id, item_def_id, quantity)
    }
}

#[tokio::test]
async fn chest_loot_is_reserved_for_its_opener_then_becomes_public() {
    let game = make_test_game_state("reserved_chest_loot");
    for name in ["opener", "rival"] {
        game.add_player(make_player(name, 0.0, 0.0)).await;
        game.inventories
            .write()
            .await
            .insert(pid(name), Default::default());
    }
    for instance_id in [41, 42] {
        game.spawn_ground_item(claimed_item(instance_id, "test_item", 1, "opener"))
            .await;
    }

    game.pickup_item(&pid("rival"), 41).await;
    game.pickup_nearby_items(&pid("rival")).await;
    assert_eq!(game.ground_items.read().await.len(), 2);
    assert!(game.inventories.read().await[&pid("rival")].bag.is_empty());

    game.pickup_item(&pid("opener"), 41).await;
    assert!(!game.ground_items.read().await.contains_key(&41));
    game.end_loot_claim(42).await;
    game.pickup_nearby_items(&pid("rival")).await;
    assert!(game.ground_items.read().await.is_empty());
    assert_eq!(game.inventories.read().await[&pid("rival")].bag.len(), 1);
}

#[tokio::test]
async fn party_mates_share_the_loot_claim_once_the_leader_turns_it_on() {
    let game = make_test_game_state("party_shares_loot_claim");
    for name in ["owner", "mate", "rival"] {
        game.add_player(make_player(name, 0.0, 0.0)).await;
        game.inventories
            .write()
            .await
            .insert(pid(name), Default::default());
    }
    game.invite_to_party(&pid("owner"), "mate").await;
    game.respond_to_party_invite(&pid("mate"), &pid("owner"), true)
        .await;
    game.spawn_ground_item(claimed_item(40, "test_item", 1, "owner"))
        .await;
    game.pickup_item(&pid("mate"), 40).await;
    assert!(game.ground_items.read().await.contains_key(&40));
    game.end_loot_claim(40).await;
    game.pickup_item(&pid("mate"), 40).await;

    game.set_party_loot(&pid("mate"), None).await;
    game.spawn_ground_item(claimed_item(39, "test_item", 1, "owner"))
        .await;
    game.pickup_item(&pid("mate"), 39).await;
    assert!(game.ground_items.read().await.contains_key(&39));
    game.set_party_loot(&pid("owner"), Some(true)).await;
    game.set_party_loot(&pid("owner"), Some(true)).await;
    game.pickup_item(&pid("mate"), 39).await;

    for instance_id in [41, 42] {
        game.spawn_ground_item(claimed_item(instance_id, "test_item", 1, "owner"))
            .await;
    }
    game.spawn_ground_item(claimed_item(43, COIN_PILE_ITEM_ID, 1, "owner"))
        .await;

    game.pickup_nearby_items(&pid("rival")).await;
    assert_eq!(game.ground_items.read().await.len(), 3);

    game.pickup_item(&pid("mate"), 41).await;
    game.pickup_nearby_items(&pid("mate")).await;
    assert!(game.ground_items.read().await.is_empty());
    assert_eq!(game.inventories.read().await[&pid("mate")].bag.len(), 4);
    assert!(is_coin_pile_payout(
        game.get_player_gold(&pid("mate")).await
    ));
}

#[tokio::test]
async fn chest_coins_are_reserved_before_any_wallet_is_credited() {
    let game = make_test_game_state("reserved_chest_coins");
    for name in ["opener", "rival"] {
        game.add_player(make_player(name, 0.0, 0.0)).await;
    }
    game.spawn_ground_item(claimed_item(42, COIN_PILE_ITEM_ID, 1, "opener"))
        .await;
    game.pickup_item(&pid("rival"), 42).await;
    assert_eq!(game.get_player_gold(&pid("rival")).await, 0);
    assert!(game.ground_items.read().await.contains_key(&42));
    game.pickup_nearby_items(&pid("opener")).await;
    assert!(is_coin_pile_payout(
        game.get_player_gold(&pid("opener")).await
    ));
    assert!(game.ground_items.read().await.is_empty());
}

/// The claim rides on the item, so clients can refuse before reaching for
/// it, and ends for everyone nearby after 30 seconds.
#[tokio::test(start_paused = true)]
async fn a_loot_claim_is_announced_and_ends_after_30_seconds() {
    let game = make_test_game_state("loot_claim_ends");
    game.add_player(make_player("rival", 0.0, 0.0)).await;
    let mut rival_rx = game.register_direct_channel(&pid("rival")).await;
    game.spawn_ground_item(claimed_item(42, "test_item", 1, "opener"))
        .await;
    assert!(drain(&mut rival_rx).iter().any(|msg| matches!(
        msg,
        ServerMessage::GroundItemSpawned { item } if item.claimed_by == Some(pid("opener"))
    )));
    assert!(game.ground_items.read().await[&42]
        .claim_against(&pid("rival"), &[])
        .is_some());

    tokio::time::sleep(std::time::Duration::from_millis(30_001)).await;

    assert!(game.ground_items.read().await[&42]
        .claim_against(&pid("rival"), &[])
        .is_none());
    assert!(drain(&mut rival_rx)
        .iter()
        .any(|msg| matches!(msg, ServerMessage::GroundItemClaimEnded { instance_id: 42 })));
}

#[tokio::test]
async fn nearby_pickup_obeys_radius_floor_and_reservations() {
    let game = make_test_game_state("nearby_pickup_boundaries");
    game.add_player(make_player("picker", 0.0, 0.0)).await;
    game.inventories
        .write()
        .await
        .insert(pid("picker"), Default::default());
    for (instance_id, x, floor, owner) in [
        (41, 1.0, 0, None),
        (42, 2.0, 0, Some(pid("picker"))),
        (43, 2.01, 0, None),
        (44, 1.0, -1, None),
        (45, 1.0, 0, Some(pid("rival"))),
    ] {
        let mut item = ground_item(instance_id, "test_item", 1);
        item.position.x = x;
        item.floor_level = floor;
        item.claimed_by = owner;
        game.spawn_ground_item(item).await;
    }
    game.pickup_nearby_items(&pid("picker")).await;
    let ground_items = game.ground_items.read().await;
    assert_eq!(ground_items.len(), 3);
    for instance_id in [43, 44, 45] {
        assert!(ground_items.contains_key(&instance_id));
    }
    assert_eq!(game.inventories.read().await[&pid("picker")].bag.len(), 2);
}

#[tokio::test]
async fn nearby_pickup_takes_nearest_items_and_leaves_excess_weight_reserved() {
    let game = make_test_game_state("nearby_pickup_weight");
    game.add_player(make_player("picker", 0.0, 0.0)).await;
    game.inventories.write().await.insert(
        pid("picker"),
        PlayerInventory {
            bag: vec![bag_item(11, "apple", 495)],
            ..Default::default()
        },
    );
    let mut near = ground_item(41, "apple", 3);
    near.position.x = 0.25;
    near.claimed_by = Some(pid("picker"));
    game.spawn_ground_item(near).await;
    game.spawn_ground_item(claimed_item(42, "apple", 12, "picker"))
        .await;
    game.pickup_nearby_items(&pid("picker")).await;
    let ground_items = game.ground_items.read().await;
    assert!(!ground_items.contains_key(&41));
    assert_eq!(ground_items[&42].item.quantity, 10);
    assert!(ground_items[&42]
        .claim_against(&pid("rival"), &[])
        .is_some());
    assert_eq!(
        game.inventories.read().await[&pid("picker")].bag[0].quantity,
        500
    );
}

#[tokio::test]
async fn dead_players_cannot_pick_up_nearby_items() {
    let game = make_test_game_state("nearby_pickup_dead");
    let mut player = make_player("picker", 0.0, 0.0);
    player.health = 0;
    game.add_player(player).await;
    game.spawn_ground_item(ground_item(42, COIN_PILE_ITEM_ID, 1))
        .await;
    game.pickup_nearby_items(&pid("picker")).await;
    assert!(game.ground_items.read().await.contains_key(&42));
    assert_eq!(game.get_player_gold(&pid("picker")).await, 0);
}

#[tokio::test]
async fn nearby_pickup_reaches_across_the_world_seam() {
    let game = make_test_game_state("nearby_pickup_seam");
    game.add_player(make_player(
        "picker",
        onlinerpg_shared::world::WORLD_MIN_X + 0.5,
        0.0,
    ))
    .await;
    let mut item = ground_item(42, COIN_PILE_ITEM_ID, 1);
    item.position.x = onlinerpg_shared::world::WORLD_MAX_X - 0.5;
    game.spawn_ground_item(item).await;
    game.pickup_nearby_items(&pid("picker")).await;
    assert!(game.ground_items.read().await.is_empty());
    assert!(is_coin_pile_payout(
        game.get_player_gold(&pid("picker")).await
    ));
}

#[tokio::test]
async fn coin_pickup_records_only_the_successful_payout() {
    let game = make_test_game_state("coin_pickup_metrics");
    game.add_player(make_player("picker", 0.0, 0.0)).await;
    game.add_player(make_player("rival", 0.0, 0.0)).await;
    game.spawn_ground_item(ground_item(42, COIN_PILE_ITEM_ID, 1))
        .await;
    assert!(game.pending_gold_sources.read().await.is_empty());
    let picker = pid("picker");
    let rival = pid("rival");
    tokio::join!(game.pickup_item(&picker, 42), game.pickup_item(&rival, 42));
    game.pickup_item(&picker, 42).await;
    let gold = game.get_player_gold(&picker).await + game.get_player_gold(&rival).await;
    assert!(is_coin_pile_payout(gold));
    assert_gold_production(&game, GoldSource::CoinPile, 1, gold).await;
}

#[tokio::test]
async fn pickup_broadcasts_the_pickup_animation() {
    let game_state = make_test_game_state("pickup_anim_broadcast");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    game_state
        .add_player(make_player("watcher", 2.0, 0.0))
        .await;
    {
        let mut inventories = game_state.inventories.write().await;
        inventories.insert(pid("picker"), Default::default());
    }
    game_state.ground_items.write().await.insert(
        42,
        ServerGroundItem {
            item: ground_item(42, "test_item", 1),
            spawned_at_ms: 0,
            despawn_at_ms: u64::MAX,
        },
    );
    let mut watcher_rx = game_state.register_direct_channel(&pid("watcher")).await;
    let mut picker_rx = game_state.register_direct_channel(&pid("picker")).await;

    // Driven by PickupStarted at the clip's first frame, not by the pickup
    // itself — which lands a third of a clip later, at the grab moment.
    game_state.broadcast_pickup_animation(&pid("picker")).await;

    let mut saw_animation = false;
    for msg in drain(&mut watcher_rx) {
        if let ServerMessage::PlayerInteractionChanged {
            player_id,
            object_type,
            ..
        } = msg
        {
            assert_eq!(player_id, pid("picker"));
            assert_eq!(object_type.as_deref(), Some("pickup"));
            saw_animation = true;
        }
    }
    assert!(
        saw_animation,
        "nearby players must see the pickup animation"
    );

    // The picker already plays it locally, so it is excluded from the fan-out.
    for msg in drain(&mut picker_rx) {
        assert!(
            !matches!(msg, ServerMessage::PlayerInteractionChanged { .. }),
            "the picker must not receive its own pickup broadcast"
        );
    }

    // The pickup itself no longer carries the animation.
    game_state.pickup_item(&pid("picker"), 42).await;
    let after_pickup = drain(&mut watcher_rx);
    for msg in &after_pickup {
        assert!(
            !matches!(msg, ServerMessage::PlayerInteractionChanged { .. }),
            "pickup_item must not broadcast the animation a second time"
        );
    }
    // Who took it, so a bard knows its tip walked off.
    assert!(
        after_pickup.iter().any(|msg| {
            matches!(msg, ServerMessage::GroundItemRemoved { instance_id, picked_up_by, pet_name: None }
                if *instance_id == 42 && picked_up_by.as_ref() == Some(&pid("picker")))
        }),
        "the removal must say who picked it up"
    );
}

/// The killing blow lands partway into the swing, so a monster's loot must not
/// exist before then — an item that exists is one any client can ask to pick
/// up, animation or no animation.
#[tokio::test(start_paused = true)]
async fn monster_loot_is_withheld_until_the_killing_blow_lands() {
    let game_state = make_test_game_state("monster_loot_impact_delay");
    game_state.add_player(make_player("killer", 0.0, 0.0)).await;
    {
        let mut inventories = game_state.inventories.write().await;
        inventories.insert(pid("killer"), Default::default());
    }
    let mut killer_rx = game_state.register_direct_channel(&pid("killer")).await;

    let drop_position = Position {
        x: 0.5,
        y: 0.0,
        z: 0.0,
    };
    game_state.spawn_kill_loot_after_impact(
        Some(ground_item(7, "test_item", 1)),
        Vec::new(),
        drop_position,
        0,
        None,
        pid("killer"),
        None,
        *super::combat::PLAYER_ATTACK_IMPACT_DELAY,
        true,
    );

    // Advance virtual time so the withheld task has been polled to its timer.
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;

    // Nothing exists yet, so nobody — patched client or not — can reach it.
    assert!(game_state.ground_items.read().await.is_empty());
    game_state.pickup_item(&pid("killer"), 7).await;
    assert!(
        game_state
            .inventories
            .read()
            .await
            .get(&pid("killer"))
            .is_some_and(|inv| inv.bag.is_empty()),
        "loot must not be pickable before the blade lands"
    );
    for msg in drain(&mut killer_rx) {
        assert!(
            !matches!(msg, ServerMessage::GroundItemSpawned { .. }),
            "the drop must not be announced before the blade lands"
        );
    }

    // Past the drop's deadline. Virtual time, so this costs nothing.
    tokio::time::sleep(*super::super::combat::PLAYER_ATTACK_IMPACT_DELAY).await;

    assert!(
        game_state.ground_items.read().await.contains_key(&7),
        "the drop must exist once the blade has landed"
    );
    assert!(
        drain(&mut killer_rx).iter().any(|msg| {
            matches!(msg, ServerMessage::GroundItemSpawned { item }
                if item.instance_id == 7 && item.dropped_by.is_none())
        }),
        "the drop must be announced once the blade has landed"
    );
}

/// Kill loot, the weapon and the rolled drops alike, waits for its owner.
#[tokio::test(start_paused = true)]
async fn kill_loot_is_reserved_for_its_owner() {
    let game = make_test_game_state("reserved_kill_loot");
    for name in ["dealer", "finisher"] {
        game.add_player(make_player(name, 0.0, 0.0)).await;
        game.inventories
            .write()
            .await
            .insert(pid(name), Default::default());
    }
    game.spawn_kill_loot_after_impact(
        Some(claimed_item(7, "test_item", 1, "dealer")),
        vec!["test_item".to_string()],
        Position {
            x: 0.5,
            y: 0.0,
            z: 0.0,
        },
        0,
        None,
        pid("dealer"),
        None,
        std::time::Duration::ZERO,
        true,
    );
    tokio::time::sleep(std::time::Duration::from_millis(1)).await;

    {
        let ground = game.ground_items.read().await;
        // The world-drop roll may add more; those must be reserved too.
        assert!(ground.contains_key(&7));
        assert_eq!(
            ground
                .values()
                .filter(|entry| entry.item.item_def_id == "test_item")
                .count(),
            2
        );
        assert!(ground
            .values()
            .all(|entry| entry.item.claimed_by == Some(pid("dealer"))));
    }
    let mut finisher_rx = game.register_direct_channel(&pid("finisher")).await;
    game.pickup_item(&pid("finisher"), 7).await;
    assert!(
        drain(&mut finisher_rx).iter().any(|msg| matches!(
            msg,
            ServerMessage::SystemMessage { localization: Some(l), .. }
                if l.code == "server.lootReserved"
                    && l.params.get("name").map(String::as_str) == Some("dealer")
        )),
        "the refusal names whose loot it is"
    );
    game.pickup_nearby_items(&pid("finisher")).await;
    assert!(game.inventories.read().await[&pid("finisher")]
        .bag
        .is_empty());
    game.pickup_item(&pid("dealer"), 7).await;
    assert!(!game.ground_items.read().await.contains_key(&7));
}

#[test]
fn kill_loot_goes_to_the_top_damage_dealer_the_first_on_a_tie() {
    use super::combat::top_damage_dealer;
    assert_eq!(
        top_damage_dealer(&[(pid("a"), 1), (pid("b"), 4), (pid("c"), 2)]),
        Some(pid("b"))
    );
    assert_eq!(
        top_damage_dealer(&[(pid("a"), 3), (pid("b"), 3)]),
        Some(pid("a"))
    );
    assert_eq!(top_damage_dealer(&[]), None);
}

/// A hand-dropped item owes nobody an animation, so it lands at once — and
/// the spawn names who dropped it, which is how a busker knows a tip from
/// the rest of what lies about.
#[tokio::test]
async fn a_hand_dropped_item_spawns_immediately() {
    let game_state = make_test_game_state("hand_drop_is_immediate");
    game_state
        .add_player(make_player("dropper", 0.0, 0.0))
        .await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv = PlayerInventory::default();
        inv.bag.push(bag_item(11, "test_item", 1));
        inventories.insert(pid("dropper"), inv);
    }

    let mut dropper_rx = game_state.register_direct_channel(&pid("dropper")).await;
    game_state
        .drop_items(
            &pid("dropper"),
            vec![BagLineItem {
                instance_id: 11,
                qty: 1,
            }],
        )
        .await;

    let dropped_id = {
        let ground = game_state.ground_items.read().await;
        assert_eq!(ground.len(), 1);
        let item = &ground.values().next().unwrap().item;
        assert_eq!(item.item_def_id, "test_item");
        assert_eq!(item.quantity, 1);
        item.instance_id
    };
    assert!(
        drain(&mut dropper_rx).iter().any(|msg| {
            matches!(msg, ServerMessage::GroundItemSpawned { item }
                if item.instance_id == dropped_id && item.dropped_by.as_ref() == Some(&pid("dropper")))
        }),
        "the spawn must say who dropped it"
    );
}

#[tokio::test]
async fn pickup_animation_is_not_sent_beyond_the_delivery_radius() {
    let game_state = make_test_game_state("pickup_anim_radius");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    let far = super::EVENT_DELIVERY_RADIUS + 10.0;
    game_state
        .add_player(make_player("distant", far, 0.0))
        .await;
    let mut distant_rx = game_state.register_direct_channel(&pid("distant")).await;

    game_state.broadcast_pickup_animation(&pid("picker")).await;

    for msg in drain(&mut distant_rx) {
        assert!(
            !matches!(msg, ServerMessage::PlayerInteractionChanged { .. }),
            "the crouch must not reach players outside the delivery radius"
        );
    }
}

#[tokio::test]
async fn picked_up_stackable_joins_the_existing_stack() {
    let game_state = make_test_game_state("pickup_stacks");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(11, "apple", 1));
        inventories.insert(pid("picker"), inv);
    }
    place_apple_pile(&game_state, 42, 1).await;

    game_state.pickup_item(&pid("picker"), 42).await;

    let inventories = game_state.inventories.read().await;
    let bag = &inventories[&pid("picker")].bag;
    assert_eq!(bag.len(), 1, "the picked-up apple must join the stack");
    assert_eq!(bag[0].quantity, 2);
}

/// Puts a pile of `quantity` apples at the picker's feet.
async fn place_apple_pile(game_state: &GameState, instance_id: u64, quantity: u32) {
    game_state.ground_items.write().await.insert(
        instance_id,
        ServerGroundItem {
            item: ground_item(instance_id, "apple", quantity),
            spawned_at_ms: 0,
            despawn_at_ms: u64::MAX,
        },
    );
    seed_subjects(game_state).await;
}

#[tokio::test]
async fn a_whole_pile_comes_along_in_one_pickup() {
    let game_state = make_test_game_state("pickup_whole_pile");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    game_state
        .inventories
        .write()
        .await
        .insert(pid("picker"), Default::default());
    place_apple_pile(&game_state, 42, 12).await;

    game_state.pickup_item(&pid("picker"), 42).await;

    let inventories = game_state.inventories.read().await;
    let bag = &inventories[&pid("picker")].bag;
    assert_eq!(bag.len(), 1);
    assert_eq!(bag[0].quantity, 12, "one click takes the whole pile");
    drop(inventories);
    assert!(
        game_state.ground_items.read().await.is_empty(),
        "an emptied pile is gone"
    );
}

/// A pile heavier than the remaining headroom must not be stranded: the picker
/// takes what fits and the rest stays put.
#[tokio::test]
async fn pickup_takes_only_what_fits_and_leaves_the_rest() {
    let game_state = make_test_game_state("pickup_partial_by_weight");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    // Default carry limit is 150; 495 apples at 0.3 each leave room for 5 more.
    game_state.inventories.write().await.insert(
        pid("picker"),
        PlayerInventory {
            bag: vec![bag_item(11, "apple", 495)],
            ..Default::default()
        },
    );
    let mut picker_rx = game_state.register_direct_channel(&pid("picker")).await;
    place_apple_pile(&game_state, 42, 12).await;

    game_state.pickup_item(&pid("picker"), 42).await;

    let inventories = game_state.inventories.read().await;
    assert_eq!(inventories[&pid("picker")].bag[0].quantity, 500);
    drop(inventories);

    let ground_items = game_state.ground_items.read().await;
    assert_eq!(
        ground_items[&42].item.quantity, 7,
        "the units that didn't fit stay on the ground"
    );
    drop(ground_items);

    assert!(
        drain(&mut picker_rx).iter().any(|msg| {
            matches!(msg, ServerMessage::GroundItemQuantityChanged { instance_id, quantity, .. }
                if *instance_id == 42 && *quantity == 7)
        }),
        "nearby clients must learn the pile shrank rather than vanished"
    );
}

#[tokio::test]
async fn a_pile_that_does_not_fit_at_all_stays_whole() {
    let game_state = make_test_game_state("pickup_no_headroom");
    game_state.add_player(make_player("picker", 0.0, 0.0)).await;
    game_state.inventories.write().await.insert(
        pid("picker"),
        PlayerInventory {
            bag: vec![bag_item(11, "apple", 500)],
            ..Default::default()
        },
    );
    place_apple_pile(&game_state, 42, 3).await;

    game_state.pickup_item(&pid("picker"), 42).await;

    assert_eq!(
        game_state.ground_items.read().await[&42].item.quantity,
        3,
        "nothing was taken"
    );
    assert_eq!(
        game_state.inventories.read().await[&pid("picker")].bag[0].quantity,
        500
    );
}

#[tokio::test]
async fn worthless_junk_despawns_in_two_minutes_while_other_items_keep_thirty() {
    let game_state = make_test_game_state("despawn_worthless_junk");
    game_state
        .add_player(make_player("watcher", 0.0, 0.0))
        .await;
    let mut watcher_rx = game_state.register_direct_channel(&pid("watcher")).await;

    const ONE_MIN_MS: u64 = 60 * 1000;
    const THREE_MIN_MS: u64 = 3 * 60 * 1000;
    const THIRTY_ONE_MIN_MS: u64 = 31 * 60 * 1000;

    let entries = [
        (1, "old_boot", ONE_MIN_MS),
        (2, "old_boot", THREE_MIN_MS),
        (3, "clump_of_kelp", THREE_MIN_MS),
        (4, "message_in_a_bottle", THREE_MIN_MS),
        (5, "blackvein_ore", THREE_MIN_MS),
        (6, "worn_iron_sword", THREE_MIN_MS),
        (7, "apple", THREE_MIN_MS),
        (8, "apple", THIRTY_ONE_MIN_MS),
    ];

    for (id, def_id, _) in entries {
        game_state
            .spawn_ground_item(ground_item(id, def_id, 1))
            .await;
    }
    {
        let mut ground = game_state.ground_items.write().await;
        for (id, _, elapsed_ms) in entries {
            let entry = ground.get_mut(&id).unwrap();
            entry.despawn_at_ms = entry.despawn_at_ms.saturating_sub(elapsed_ms);
        }
    }
    let _ = drain(&mut watcher_rx);

    game_state.tick_ground_item_despawn().await;

    let ground = game_state.ground_items.read().await;
    assert!(ground.contains_key(&1), "fresh worthless junk stays");
    assert!(!ground.contains_key(&2), "3m old_boot despawns");
    assert!(!ground.contains_key(&3), "3m clump_of_kelp despawns");
    assert!(ground.contains_key(&4), "priced junk keeps 30m lifetime");
    assert!(
        ground.contains_key(&5),
        "priced ore junk keeps 30m lifetime"
    );
    assert!(
        ground.contains_key(&6),
        "non-junk without price keeps 30m lifetime"
    );
    assert!(ground.contains_key(&7), "normal item keeps 30m lifetime");
    assert!(!ground.contains_key(&8), "31m normal item despawns");
    drop(ground);

    let removed_ids: Vec<u64> = drain(&mut watcher_rx)
        .into_iter()
        .filter_map(|msg| match msg {
            ServerMessage::GroundItemRemoved {
                instance_id,
                picked_up_by: None,
                pet_name: None,
            } => Some(instance_id),
            _ => None,
        })
        .collect();
    assert!(removed_ids.contains(&2));
    assert!(removed_ids.contains(&3));
    assert!(removed_ids.contains(&8));
    assert_eq!(removed_ids.len(), 3);
}

async fn bundle_player(game: &GameState, name: &str, count: u64) -> Vec<BagLineItem> {
    game.add_player(make_player(name, 0.0, 0.0)).await;
    let first = game.reserve_instance_ids(count).await;
    let bag = (first..first + count)
        .map(|id| bag_item(id, "old_boot", 1))
        .collect();
    game.inventories.write().await.insert(
        pid(name),
        PlayerInventory {
            bag,
            ..Default::default()
        },
    );
    (first..first + count)
        .map(|instance_id| BagLineItem {
            instance_id,
            qty: 1,
        })
        .collect()
}

fn bundle_id(messages: &[ServerMessage]) -> u64 {
    messages
        .iter()
        .find_map(|m| match m {
            ServerMessage::GroundItemSpawned { item }
            | ServerMessage::GroundItemAppeared { item }
                if item.item_def_id == "ground_bundle" =>
            {
                assert!(item.dropped_by.is_none());
                Some(item.instance_id)
            }
            _ => None,
        })
        .expect("bundle marker")
}

#[tokio::test]
async fn bundle_combines_public_drops_and_only_viewers_get_contents() {
    let game = make_test_game_state("public_bundle");
    let a = pid("a");
    let b = pid("b");
    let left = bundle_player(&game, "a", 3).await;
    let right = bundle_player(&game, "b", 2).await;
    let mut rx = game.register_direct_channel(&a).await;
    let mut other = game.register_direct_channel(&b).await;
    game.drop_items(&a, left).await;
    assert_eq!(game.ground_items.read().await.len(), 3);
    game.drop_items(&b, right).await;
    let id = bundle_id(&drain(&mut rx));
    assert!(game.ground_items.read().await.is_empty());
    game.take_from_bundle(&a, id, 1, None).await;
    assert!(game.get_player_inventory(&a).await.unwrap().bag.is_empty());
    game.open_bundle(&a, id).await;
    let (version, slot) = drain(&mut rx)
        .into_iter()
        .find_map(|msg| match msg {
            ServerMessage::BundleContents { version, items, .. } if items.len() == 5 => {
                Some((version, items[0].instance_id))
            }
            _ => None,
        })
        .unwrap();
    game.take_from_bundle(
        &a,
        id,
        version,
        Some(vec![BagLineItem {
            instance_id: slot,
            qty: 1,
        }]),
    )
    .await;
    assert_eq!(
        game.get_player_inventory(&a).await.unwrap().bag[0].instance_id,
        slot
    );
    assert!(!drain(&mut other)
        .iter()
        .any(|msg| matches!(msg, ServerMessage::BundleContents { .. })));
    game.take_from_bundle(&a, id, version, None).await;
    assert_eq!(game.get_player_inventory(&a).await.unwrap().bag.len(), 1);
    game.open_bundle(&b, id).await;
    tokio::join!(
        game.take_from_bundle(&a, id, version + 1, None),
        game.take_from_bundle(&b, id, version + 1, None)
    );
    assert_eq!(
        game.get_player_inventory(&a).await.unwrap().bag.len()
            + game.get_player_inventory(&b).await.unwrap().bag.len(),
        5
    );
    assert_eq!(game.ground_items.read().await.all_items().count(), 0);
}

#[tokio::test(start_paused = true)]
async fn bundle_coin_stays_reserved_then_pays_once_on_withdrawal() {
    let game = make_test_game_state("bundle_coin");
    let lines = bundle_player(&game, "picker", 4).await;
    let id = pid("picker");
    let mut rx = game.register_direct_channel(&id).await;
    game.spawn_ground_item(claimed_item(101, COIN_PILE_ITEM_ID, 1, "owner"))
        .await;
    game.drop_items(&id, lines).await;
    tokio::time::sleep(std::time::Duration::from_secs(29)).await;
    assert_eq!(game.ground_items.read().await.len(), 5);
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    let bundle = bundle_id(&drain(&mut rx));
    assert_eq!(game.get_player_gold(&id).await, 0);
    game.open_bundle(&id, bundle).await;
    game.take_from_bundle(&id, bundle, 1, None).await;
    let paid = game.get_player_gold(&id).await;
    assert!(is_coin_pile_payout(paid));
    assert_eq!(game.get_player_inventory(&id).await.unwrap().bag.len(), 4);
    game.take_from_bundle(&id, bundle, 1, None).await;
    assert_eq!(game.get_player_gold(&id).await, paid);
}

#[tokio::test]
async fn bundle_drop_limits_and_duplicate_lines_preserve_inventory() {
    let game = make_test_game_state("bundle_duplicates");
    let id = pid("picker");
    bundle_player(&game, "picker", 0).await;
    game.inventories
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .bag
        .push(bag_item(500, "healing_potion", 101));
    let line = BagLineItem {
        instance_id: 500,
        qty: 1,
    };
    game.drop_items(&id, vec![line.clone(); 101]).await;
    assert_eq!(
        game.get_player_inventory(&id).await.unwrap().bag[0].quantity,
        101
    );
    game.drop_items(&id, vec![line; 100]).await;
    let ground = game.ground_items.read().await;
    assert_eq!(ground.len(), 1);
    assert_eq!(ground.values().next().unwrap().item.quantity, 100);
}

#[tokio::test]
async fn bundle_invalid_selection_refreshes_without_taking_any_items() {
    let game = make_test_game_state("bundle_invalid_selection");
    let id = pid("picker");
    let lines = bundle_player(&game, "picker", 5).await;
    let mut rx = game.register_direct_channel(&id).await;
    game.drop_items(&id, lines.clone()).await;
    let bundle = bundle_id(&drain(&mut rx));
    game.open_bundle(&id, bundle).await;
    drain(&mut rx);

    let mut invalid = lines[..2].to_vec();
    invalid[1].qty = 2;
    game.take_from_bundle(&id, bundle, 1, Some(invalid)).await;
    assert!(game.get_player_inventory(&id).await.unwrap().bag.is_empty());
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::BundleContents { items, version: 1, removed: None, .. }
            if items.len() == 5
    )));
}

#[tokio::test]
async fn bundle_released_loot_appends_and_closes_out_of_range() {
    let game = make_test_game_state("bundle_released_loot");
    let id = pid("picker");
    let lines = bundle_player(&game, "picker", 1).await;
    let mut rx = game.register_direct_channel(&id).await;
    for i in 101..106 {
        game.spawn_ground_item(claimed_item(i, "healing_potion", 8, "owner"))
            .await;
        game.end_loot_claim(i).await;
    }
    let bundle = bundle_id(&drain(&mut rx));
    game.open_bundle(&id, bundle).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(m,ServerMessage::BundleContents{ items, version:1, removed:None, .. } if items.len()==5)));
    game.drop_items(&id, lines).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(m,ServerMessage::BundleContents{ items, version:2, removed:Some(r), .. } if items.len()==1 && r.is_empty())));
    game.take_from_bundle(
        &id,
        bundle,
        2,
        Some(vec![BagLineItem {
            instance_id: 101,
            qty: 3,
        }]),
    )
    .await;
    assert!(drain(&mut rx).iter().any(|m| matches!(m,ServerMessage::BundleContents{ items, version:3, .. } if items.len()==1 && items[0].quantity==5)));
    game.players.write().await.get_mut(&id).unwrap().position.x = 12.0;
    game.tick_bundles().await;
    assert!(drain(&mut rx)
        .iter()
        .any(|m| matches!(m,ServerMessage::BundleClosed{bundle_id} if *bundle_id==bundle)));
    game.take_from_bundle(&id, bundle, 3, None).await;
    assert_eq!(
        game.get_player_inventory(&id).await.unwrap().bag[0].quantity,
        3
    );
    assert_eq!(game.ground_items.read().await.all_items().count(), 6);
}

#[tokio::test]
async fn bundle_at_capacity_leaves_new_drop_loose() {
    let game = make_test_game_state("bundle_capacity");
    let id = pid("picker");
    let mut lines = bundle_player(&game, "picker", 101).await;
    let extra = lines.pop().unwrap();
    let mut rx = game.register_direct_channel(&id).await;
    game.drop_items(&id, lines).await;
    let bundle = bundle_id(&drain(&mut rx));
    game.drop_items(&id, vec![extra.clone()]).await;
    game.open_bundle(&id, bundle).await;
    assert!(drain(&mut rx)
        .iter()
        .any(|m| matches!(m,ServerMessage::BundleContents{ items, .. } if items.len()==100)));
    let ground = game.ground_items.read().await;
    assert!(ground.contains_key(&extra.instance_id));
    assert_eq!(ground.all_items().count(), 101);
}

#[tokio::test(start_paused = true)]
async fn bundle_expires_together_thirty_minutes_after_last_addition() {
    use tokio::time::{advance, Duration};
    let game = make_test_game_state("bundle_expiry");
    let id = pid("picker");
    let mut lines = bundle_player(&game, "picker", 6).await;
    let extra = lines.pop().unwrap();
    let mut rx = game.register_direct_channel(&id).await;
    game.drop_items(&id, lines).await;
    let bundle = bundle_id(&drain(&mut rx));
    advance(Duration::from_secs(29 * 60)).await;
    game.tick_bundles().await;
    assert_eq!(game.ground_items.read().await.all_items().count(), 5);
    game.drop_items(&id, vec![extra.clone()]).await;
    advance(Duration::from_secs(29 * 60)).await;
    game.tick_bundles().await;
    game.open_bundle(&id, bundle).await;
    assert!(drain(&mut rx).iter().any(
        |m| matches!(m, ServerMessage::BundleContents {items, version:2, ..} if items.len()==6)
    ));
    game.take_from_bundle(&id, bundle, 2, Some(vec![extra]))
        .await;
    advance(Duration::from_secs(59)).await;
    game.tick_bundles().await;
    assert_eq!(game.ground_items.read().await.all_items().count(), 5);
    advance(Duration::from_secs(1)).await;
    game.tick_bundles().await;
    assert!(drain(&mut rx).iter().any(
        |m| matches!(m,ServerMessage::GroundItemRemoved{instance_id,..} if *instance_id==bundle)
    ));
    assert_eq!(game.ground_items.read().await.all_items().count(), 0);
    assert_eq!(game.get_player_inventory(&id).await.unwrap().bag.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn bundle_released_loot_resets_timer_but_opening_does_not() {
    use tokio::time::{advance, Duration};
    let game = make_test_game_state("bundle_expiry_loot");
    let id = pid("picker");
    let lines = bundle_player(&game, "picker", 5).await;
    let mut rx = game.register_direct_channel(&id).await;
    game.drop_items(&id, lines).await;
    let bundle = bundle_id(&drain(&mut rx));
    advance(Duration::from_secs(1200)).await;
    game.spawn_ground_item(claimed_item(101, "healing_potion", 3, "owner"))
        .await;
    game.end_loot_claim(101).await;
    advance(Duration::from_secs(1799)).await;
    game.open_bundle(&id, bundle).await;
    assert!(drain(&mut rx).iter().any(
        |m| matches!(m, ServerMessage::BundleContents {items, version:2, ..} if items.len()==6)
    ));
    advance(Duration::from_secs(1)).await;
    game.take_from_bundle(&id, bundle, 2, None).await;
    assert!(game.get_player_inventory(&id).await.unwrap().bag.is_empty());
    assert_eq!(game.ground_items.read().await.all_items().count(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "synthetic 5000-player drop load"]
async fn bundle_drops_5000_players() {
    for (spacing, expected) in [(10.0, 25000), (0.0, 3200)] {
        let game = make_test_game_state("bundle_load");
        let mut jobs = Vec::new();
        for i in 0..5000 {
            let name = format!("bundle{i}");
            let id = pid(&name);
            let first = game.reserve_instance_ids(5).await;
            let player = make_player(
                &name,
                (i % 100) as f32 * spacing,
                (i / 100) as f32 * spacing,
            );
            game.players.write().await.insert(id, player);
            let bag = (first..first + 5)
                .map(|n| bag_item(n, "old_boot", 1))
                .collect();
            game.inventories.write().await.insert(
                id,
                PlayerInventory {
                    bag,
                    ..Default::default()
                },
            );
            let lines = (first..first + 5)
                .map(|instance_id| BagLineItem {
                    instance_id,
                    qty: 1,
                })
                .collect();
            jobs.push((id, lines));
        }
        let mut tasks = tokio::task::JoinSet::new();
        for (id, lines) in jobs {
            let g = game.clone();
            tasks.spawn(async move {
                g.drop_items(&id, lines).await;
            });
        }
        while let Some(result) = tasks.join_next().await {
            result.unwrap();
        }
        let ground = game.ground_items.read().await;
        assert!(ground.is_empty());
        assert_eq!(ground.all_items().count(), expected);
        drop(ground);
        let kept = game
            .inventories
            .read()
            .await
            .values()
            .map(|inv| inv.bag.len())
            .sum::<usize>();
        assert_eq!(kept + expected, 25000);
        game.tick_bundles_at(tokio::time::Instant::now() + std::time::Duration::from_secs(1801))
            .await;
        assert_eq!(game.ground_items.read().await.all_items().count(), 0);
    }
}
