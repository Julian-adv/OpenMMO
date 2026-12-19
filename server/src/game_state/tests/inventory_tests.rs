use super::*;
use crate::game_state::inventory::{stack_into_bag, BagInsert};

fn insert(
    bag: &mut Vec<ItemInstance>,
    stackable: bool,
    def: &str,
    enchant: i32,
    id: u64,
    qty: u32,
) -> u64 {
    stack_into_bag(
        bag,
        BagInsert {
            locked: false,
            lent: false,
            stackable,
            item_def_id: def,
            enchant,
            first_instance_id: id,
            quantity: qty,
            cape_color: None,
            cape_texture: None,
            kept_id: None,
        },
    )
    .ids_used
}

#[test]
fn stack_into_bag_merges_only_same_def_and_enchant() {
    let mut bag = Vec::new();
    insert(&mut bag, true, "apple", 0, 1, 1);
    insert(&mut bag, true, "apple", 0, 2, 1);
    insert(&mut bag, true, "apple", 1, 3, 1);
    insert(&mut bag, false, "torch", 0, 4, 1);
    insert(&mut bag, false, "torch", 0, 5, 1);

    assert_eq!(bag.len(), 4, "merge only the same-def same-enchant pair");
    assert_eq!(bag[0].item_def_id, "apple");
    assert_eq!(bag[0].quantity, 2);
    assert_eq!(bag[1].enchant, 1);
    assert_eq!(bag[1].quantity, 1);
}

#[test]
fn locked_stacks_do_not_merge_with_unlocked_items() {
    let mut bag = vec![ItemInstance {
        locked: true,
        ..bag_item(1, "apple", 3)
    }];
    insert(&mut bag, true, "apple", 0, 2, 2);
    assert_eq!(bag.len(), 2);
    assert_eq!(bag[0].quantity, 3);
    assert!(bag[0].locked);
    let mut locked = BagInsert::one(true, "apple", 0, 3);
    locked.locked = true;
    stack_into_bag(&mut bag, locked);
    assert_eq!(bag.len(), 2);
    assert_eq!(bag[0].quantity, 4);
    assert_eq!(bag[1].quantity, 2);
}

#[tokio::test]
async fn ground_item_audit_links_single_and_batch_drops_to_merged_pickups() {
    use tracing::instrument::WithSubscriber;
    let game = make_test_game_state("item_audit");
    let id = pid("keeper");
    game.add_player(make_player("keeper", 0.0, 0.0)).await;
    game.register_player_character(&id, 0, attrs_with_cha(12), 0, None)
        .await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: vec![bag_item(11, "apple", 3)],
            ..Default::default()
        },
    );
    game.reserve_instance_ids(100).await;
    let (subscriber, buffer) = crate::test_util::capture_logs();
    async {
        game.drop_items(
            &id,
            vec![BagLineItem {
                instance_id: 11,
                qty: 1,
            }],
        )
        .await;
        let first = *game.ground_items.read().await.keys().next().unwrap();
        game.pickup_item(&id, first).await;
        game.drop_items(
            &id,
            vec![onlinerpg_shared::messages::BagLineItem {
                instance_id: 11,
                qty: 2,
            }],
        )
        .await;
        let second = *game.ground_items.read().await.keys().next().unwrap();
        game.pickup_item(&id, second).await;
    }
    .with_subscriber(subscriber)
    .await;
    let bytes = buffer.lock().unwrap().clone();
    let logs = std::str::from_utf8(&bytes).unwrap();
    let events: Vec<_> = logs
        .lines()
        .filter(|line| line.contains("item_audit"))
        .collect();
    assert_eq!(events.len(), 4, "{logs}");
    assert_eq!(
        events
            .iter()
            .filter(|line| line.contains("action=\"drop\""))
            .count(),
        2
    );
    assert_eq!(
        events
            .iter()
            .filter(|line| line.contains("action=\"pickup\""))
            .count(),
        2
    );
    let character = format!("character_id=Some({})", id.character_id());
    assert!(events
        .iter()
        .all(|line| line.contains(&character) && line.contains("bag_instance_id=Some(11)")));
    assert!(events
        .iter()
        .all(|line| line.contains("item_def_id=\"apple\"")
            && line.contains("enchant=0")
            && line.contains("floor=0")));
    assert!(events[2].contains("quantity=2"));
    assert!(events[3].contains("quantity=2"));
    assert_eq!(
        game.get_player_inventory(&id).await.unwrap().bag[0].quantity,
        3
    );
}

#[tokio::test]
async fn item_lock_blocks_equipped_and_batch_drops_until_unlocked() {
    let game = make_test_game_state("locked_drops");
    let id = pid("keeper");
    game.add_player(make_player("keeper", 0.0, 0.0)).await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: vec![
                ItemInstance {
                    enchant: 5,
                    ..bag_item(1, "steel_longsword", 1)
                },
                bag_item(2, "apple", 3),
            ],
            ..Default::default()
        },
    );
    game.set_item_locked(&id, 1, true).await;
    game.equip_item(&id, 1).await;
    game.drop_items(
        &id,
        vec![BagLineItem {
            instance_id: 1,
            qty: 1,
        }],
    )
    .await;
    assert!(game.get_player_inventory(&id).await.unwrap().equipped[&EquipSlot::MainHand].locked);
    game.drop_items(
        &id,
        vec![
            onlinerpg_shared::messages::BagLineItem {
                instance_id: 2,
                qty: 2,
            },
            onlinerpg_shared::messages::BagLineItem {
                instance_id: 1,
                qty: 1,
            },
        ],
    )
    .await;
    let inv = game.get_player_inventory(&id).await.unwrap();
    assert_eq!(inv.bag.len(), 1);
    assert!(inv.equipped[&EquipSlot::MainHand].locked);
    assert_eq!(
        inv.bag
            .iter()
            .find(|i| i.instance_id == 2)
            .unwrap()
            .quantity,
        3
    );
    assert!(game.ground_items.read().await.is_empty());
    game.set_item_locked(&id, 1, false).await;
    game.drop_items(
        &id,
        vec![BagLineItem {
            instance_id: 1,
            qty: 1,
        }],
    )
    .await;
    let ground = game.ground_items.read().await;
    assert_eq!(ground.len(), 1);
    assert_eq!(ground.values().next().unwrap().item.enchant, 5);
}

#[tokio::test]
async fn dropping_bag_items_and_equipment_updates_gear_and_torch_together() {
    let game = make_test_game_state("mixed_equipment_drop");
    let id = pid("dropper");
    game.add_player(make_player("dropper", 0.0, 0.0)).await;
    game.add_player(make_player("observer", 1.0, 0.0)).await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: vec![
                bag_item(20, "healing_potion", 5),
                ItemInstance {
                    enchant: 4,
                    ..bag_item(21, "iron_sword", 1)
                },
                bag_item(22, "torch", 1),
            ],
            ..Default::default()
        },
    );
    game.equip_item(&id, 21).await;
    game.equip_item(&id, 22).await;
    assert_eq!(
        game.get_all_players().await[&id].gear.off_hand.as_deref(),
        Some("torch")
    );
    let mut observer = game.register_direct_channel(&pid("observer")).await;

    game.drop_items(
        &id,
        vec![
            BagLineItem {
                instance_id: 20,
                qty: 3,
            },
            BagLineItem {
                instance_id: 21,
                qty: 1,
            },
            BagLineItem {
                instance_id: 22,
                qty: 1,
            },
        ],
    )
    .await;

    let inventory = game.get_player_inventory(&id).await.unwrap();
    assert!(inventory.equipped.is_empty());
    assert_eq!(inventory.bag.len(), 1);
    assert_eq!(inventory.bag[0].quantity, 2);
    let players = game.get_all_players().await;
    assert!(players[&id].gear.main_hand.is_none());
    assert!(players[&id].gear.off_hand.is_none());
    let messages = drain(&mut observer);
    assert!(messages.iter().any(|message| matches!(message,
        ServerMessage::PlayerGearChanged { player_id, gear } if *player_id == id
            && gear.main_hand.is_none() && gear.off_hand.is_none()
    )));
    let ground = game.ground_items.read().await;
    assert_eq!(ground.len(), 3);
    assert!(ground
        .values()
        .any(|entry| entry.item.item_def_id == "iron_sword"
            && entry.item.enchant == 4
            && entry.item.quantity == 1));
    assert!(ground
        .values()
        .any(|entry| entry.item.item_def_id == "healing_potion" && entry.item.quantity == 3));
}

#[tokio::test]
async fn healing_potions_share_a_cooldown() {
    let game = make_test_game_state("potion_cooldown");
    let id = pid("drinker");
    game.add_player(make_player("drinker", 0.0, 0.0)).await;
    let mut rx = game.register_direct_channel(&id).await;
    {
        let mut players = game.players.write().await;
        let player = players.get_mut(&id).unwrap();
        player.max_health = 500;
        player.health = 1;
    }
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: vec![
                bag_item(20, "healing_potion", 1),
                bag_item(21, "greater_healing_potion", 1),
            ],
            ..Default::default()
        },
    );

    let next_system_msg = |rx: &mut DirectRx| {
        drain(rx).into_iter().find_map(|msg| match msg {
            ServerMessage::SystemMessage {
                message,
                localization,
            } => Some((message, localization)),
            _ => None,
        })
    };

    game.use_item(&id, 20).await;
    let drank = next_system_msg(&mut rx).expect("potion drink system message");
    let drank_loc = drank.1.expect("localized drankPotion");
    assert_eq!(drank_loc.code, "server.drankPotion");
    assert_eq!(
        drank_loc.params.get("item").map(String::as_str),
        Some("healing_potion")
    );
    let health: u32 = drank_loc
        .params
        .get("health")
        .expect("health param")
        .parse()
        .expect("numeric health");
    let max_health: u32 = drank_loc
        .params
        .get("max_health")
        .expect("max_health param")
        .parse()
        .expect("numeric max_health");
    assert!(health > 1 && max_health == 500);
    assert_eq!(
        drank.0,
        format!("You drank Healing Potion (HP {health}/{max_health}).")
    );
    game.use_item(&id, 21).await;
    let refusal = next_system_msg(&mut rx).expect("cooldown refusal message");
    let loc = refusal.1.expect("localized drinkCooldown");
    assert_eq!(loc.code, "server.drinkCooldown");
    let seconds = loc.params.get("seconds").expect("seconds param");
    assert!(
        seconds.parse::<f32>().is_ok_and(|s| s > 0.0),
        "expected positive seconds param, got {seconds}"
    );
    assert_eq!(
        refusal.0,
        format!("You can't drink another potion yet (ready in {seconds}s)")
    );
    let bag = game.get_player_inventory(&id).await.unwrap().bag;
    assert_eq!(bag.len(), 1);
    assert_eq!(bag[0].item_def_id, "greater_healing_potion");

    game.players.write().await.get_mut(&id).unwrap().drank_at = 0;
    game.use_item(&id, 21).await;
    assert!(game.get_player_inventory(&id).await.unwrap().bag.is_empty());
}

#[tokio::test]
async fn invalid_equipment_drops_leave_the_whole_batch_untouched() {
    for invalid in [vec![(21, 2)], vec![(21, 1), (21, 1)], vec![(99, 1)]] {
        let game = make_test_game_state("invalid_equipment_drop");
        let id = pid("dropper");
        game.add_player(make_player("dropper", 0.0, 0.0)).await;
        game.inventories.write().await.insert(
            id,
            PlayerInventory {
                bag: vec![bag_item(20, "apple", 3)],
                equipped: [(EquipSlot::MainHand, bag_item(21, "iron_sword", 1))].into(),
                ..Default::default()
            },
        );
        let mut lines = vec![BagLineItem {
            instance_id: 20,
            qty: 2,
        }];
        lines.extend(
            invalid
                .into_iter()
                .map(|(instance_id, qty)| BagLineItem { instance_id, qty }),
        );
        let next_id = game.reserve_instance_ids(0).await;

        game.drop_items(&id, lines).await;

        let inventory = game.get_player_inventory(&id).await.unwrap();
        assert_eq!(inventory.bag[0].quantity, 3);
        assert_eq!(inventory.equipped[&EquipSlot::MainHand].instance_id, 21);
        assert!(game.ground_items.read().await.is_empty());
        assert_eq!(game.reserve_instance_ids(0).await, next_id);
    }
}

#[tokio::test]
async fn item_locks_survive_save_and_reload_in_bag_and_equipment() {
    let game = make_test_game_state("item_lock_persistence");
    let auth = make_test_auth("item_lock_persistence");
    let account = auth.login_npc("npc_item_lock").unwrap();
    let record = create_test_character(&auth, &account, "Lockkeeper");
    let id = pid("Lockkeeper");
    game.add_player(make_player("Lockkeeper", 0.0, 0.0)).await;
    game.register_player_character(&id, 0, attrs_with_cha(12), 0, None)
        .await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: vec![
                bag_item(1, "steel_longsword", 1),
                bag_item(2, "apple", 3),
                bag_item(3, "apple", 2),
            ],
            ..Default::default()
        },
    );
    game.set_item_locked(&id, 1, true).await;
    game.set_item_locked(&id, 2, true).await;
    game.equip_item(&id, 1).await;
    game.flush_dirty_saves(&auth).await;
    game.take_player_inventory(&id).await.unwrap();
    game.load_player_inventory(&id, record.id, &auth).await;
    let inv = game.get_player_inventory(&id).await.unwrap();
    assert!(inv.equipped[&EquipSlot::MainHand].locked);
    assert_eq!(inv.bag.len(), 2);
    assert_eq!(inv.bag.iter().find(|i| i.locked).unwrap().quantity, 3);
    assert_eq!(inv.bag.iter().find(|i| !i.locked).unwrap().quantity, 2);
    assert!(auth
        .load_inventory(record.id)
        .unwrap()
        .iter()
        .any(|row| row.locked));
}

/// A non-stackable line never collapses into one multi-unit slot, and the
/// returned count is what batch callers advance their reserved range by.
#[test]
fn stack_into_bag_unfolds_non_stackable_quantities_into_one_slot_each() {
    let mut bag = Vec::new();
    assert_eq!(insert(&mut bag, false, "torch", 0, 100, 3), 3);
    assert_eq!(bag.len(), 3);
    assert!(bag.iter().all(|i| i.quantity == 1));
    assert_eq!(
        bag.iter().map(|i| i.instance_id).collect::<Vec<_>>(),
        vec![100, 101, 102]
    );

    assert_eq!(
        insert(&mut bag, true, "apple", 0, 200, 4),
        1,
        "a new stack takes one id"
    );
    assert_eq!(
        insert(&mut bag, true, "apple", 0, 201, 4),
        0,
        "a merge takes none"
    );
    assert_eq!(
        insert(&mut bag, true, "apple", 0, 202, 0),
        0,
        "an empty line is a no-op"
    );
    let apples: Vec<_> = bag.iter().filter(|i| i.item_def_id == "apple").collect();
    assert_eq!(apples.len(), 1);
    assert_eq!(apples[0].quantity, 8);
}

/// Repeated grants merge stackable items.
#[tokio::test]
async fn give_item_stacks_repeated_grants() {
    let game_state = make_test_game_state("give_item_stacks");
    game_state.add_player(make_player("eater", 0.0, 0.0)).await;
    {
        let mut inventories = game_state.inventories.write().await;
        inventories.insert(pid("eater"), Default::default());
    }

    assert!(game_state.give_item(&pid("eater"), "grilled_minnow").await);
    assert!(game_state.give_item(&pid("eater"), "grilled_minnow").await);
    assert!(game_state.give_item(&pid("eater"), "fishing_rod").await);
    assert!(game_state.give_item(&pid("eater"), "fishing_rod").await);

    let inventories = game_state.inventories.read().await;
    let bag = &inventories[&pid("eater")].bag;
    let fish: Vec<_> = bag
        .iter()
        .filter(|i| i.item_def_id == "grilled_minnow")
        .collect();
    assert_eq!(fish.len(), 1);
    assert_eq!(fish[0].quantity, 2);
    let rods: Vec<_> = bag
        .iter()
        .filter(|i| i.item_def_id == "fishing_rod")
        .collect();
    assert_eq!(rods.len(), 2, "non-stackables keep their own slots");
}

#[tokio::test]
async fn give_items_refuses_stack_overflow_without_a_partial_grant() {
    let game_state = make_test_game_state("give_stack_overflow");
    let player_id = pid("archer");
    game_state.add_player(make_player("archer", 0.0, 0.0)).await;
    let mut inventory: onlinerpg_shared::inventory::PlayerInventory = Default::default();
    inventory
        .bag
        .push(bag_item(10, "iron_arrow", u32::MAX - 50));
    game_state
        .inventories
        .write()
        .await
        .insert(player_id, inventory);

    assert!(game_state
        .give_items(&player_id, "iron_arrow", 100)
        .await
        .is_err());
    assert_eq!(
        game_state.inventories.read().await[&player_id].bag[0].quantity,
        u32::MAX - 50
    );
    assert!(!game_state
        .dirty_inventories
        .read()
        .await
        .contains(&player_id));
    assert!(game_state
        .give_items(&player_id, "iron_arrow", 50)
        .await
        .is_ok());
    assert_eq!(
        game_state.inventories.read().await[&player_id].bag[0].quantity,
        u32::MAX
    );
    assert!(!game_state.give_item(&player_id, "iron_arrow").await);
}

/// Dropping from a stack must shed exactly one unit — before the stacking fix
/// a whole entry was removed and every unit above the first was destroyed.
#[tokio::test]
async fn dropping_from_a_stack_sheds_one_unit() {
    let game_state = make_test_game_state("drop_stack_unit");
    game_state
        .add_player(make_player("dropper", 0.0, 0.0))
        .await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(11, "apple", 3));
        inventories.insert(pid("dropper"), inv);
    }

    game_state
        .drop_items(
            &pid("dropper"),
            vec![BagLineItem {
                instance_id: 11,
                qty: 1,
            }],
        )
        .await;

    {
        let inventories = game_state.inventories.read().await;
        let bag = &inventories[&pid("dropper")].bag;
        assert_eq!(bag.len(), 1, "the stack must survive the drop");
        assert_eq!(bag[0].quantity, 2);
        assert_eq!(bag[0].instance_id, 11, "the stack keeps its id");
    }
    {
        let ground_items = game_state.ground_items.read().await;
        assert_eq!(ground_items.len(), 1, "exactly one unit hits the ground");
        let dropped = ground_items.values().next().unwrap();
        assert_eq!(dropped.item.item_def_id, "apple");
        assert_ne!(
            dropped.item.instance_id, 11,
            "the shed unit needs its own id"
        );
    }

    // Draining the stack unit by unit ends with an empty bag, nothing lost.
    game_state
        .drop_items(
            &pid("dropper"),
            vec![BagLineItem {
                instance_id: 11,
                qty: 1,
            }],
        )
        .await;
    game_state
        .drop_items(
            &pid("dropper"),
            vec![BagLineItem {
                instance_id: 11,
                qty: 1,
            }],
        )
        .await;
    assert!(game_state.inventories.read().await[&pid("dropper")]
        .bag
        .is_empty());
    assert_eq!(game_state.ground_items.read().await.len(), 3);
}

// --- Two-handed weapons (doc/COMBAT.md 원거리 전투) ---

/// A wielder with a bow, shield and a direct-message channel.
async fn setup_two_hand_wielder(game_state: &GameState) -> DirectRx {
    game_state
        .add_player(make_player("wielder", 0.0, 0.0))
        .await;
    let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
    inv.bag.push(bag_item(1, "bow", 1));
    inv.bag.push(bag_item(2, "wooden_shield", 1));
    game_state
        .inventories
        .write()
        .await
        .insert(pid("wielder"), inv);
    game_state.register_direct_channel(&pid("wielder")).await
}

#[tokio::test]
async fn great_sword_clears_and_blocks_shields_until_replaced() {
    let game_state = make_test_game_state("great_sword_off_hand");
    let _rx = setup_two_hand_wielder(&game_state).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let inv = inventories.get_mut(&pid("wielder")).unwrap();
        inv.bag[0].item_def_id = "great_sword".into();
        inv.bag.push(bag_item(3, "iron_sword", 1));
    }
    game_state.equip_item(&pid("wielder"), 2).await;
    game_state.equip_item(&pid("wielder"), 1).await;
    game_state.equip_item(&pid("wielder"), 2).await;
    {
        let inventories = game_state.inventories.read().await;
        let inv = &inventories[&pid("wielder")];
        assert_eq!(
            inv.equipped[&EquipSlot::MainHand].item_def_id,
            "great_sword"
        );
        assert!(!inv.equipped.contains_key(&EquipSlot::OffHand));
        assert!(inv.bag.iter().any(|item| item.instance_id == 2));
    }
    game_state.equip_item(&pid("wielder"), 3).await;
    game_state.equip_item(&pid("wielder"), 2).await;
    let inventories = game_state.inventories.read().await;
    let inv = &inventories[&pid("wielder")];
    assert_eq!(
        inv.equipped[&EquipSlot::OffHand].item_def_id,
        "wooden_shield"
    );
    assert!(inv.bag.iter().any(|item| item.item_def_id == "great_sword"));
}

#[tokio::test]
async fn equipping_a_torch_puts_away_two_handers_and_syncs_the_light() {
    for weapon in ["great_sword", "bow", "iron_sword"] {
        for torch in ["torch", "worn_torch"] {
            let game_state = make_test_game_state(&format!("torch_swap_{weapon}_{torch}"));
            let wielder = pid("wielder");
            let observer = pid("observer");
            game_state
                .add_player(make_player("wielder", 0.0, 0.0))
                .await;
            game_state
                .add_player(make_player("observer", 1.0, 0.0))
                .await;
            let enchanted = ItemInstance {
                enchant: 6,
                locked: true,
                ..bag_item(1, weapon, 1)
            };
            game_state.inventories.write().await.insert(
                wielder,
                PlayerInventory {
                    bag: vec![enchanted, bag_item(2, torch, 1)],
                    ..Default::default()
                },
            );
            game_state.equip_item(&wielder, 1).await;
            let mut owner_rx = game_state.register_direct_channel(&wielder).await;
            let mut observer_rx = game_state.register_direct_channel(&observer).await;

            game_state.equip_item(&wielder, 2).await;

            let two_handed = weapon != "iron_sword";
            {
                let inventories = game_state.inventories.read().await;
                let inv = &inventories[&wielder];
                assert_eq!(inv.equipped[&EquipSlot::OffHand].instance_id, 2);
                assert_eq!(
                    inv.equipped_def_id(EquipSlot::OffHand).as_deref(),
                    Some(torch)
                );
                assert_eq!(inv.bag.len() + inv.equipped.len(), 2);
                let retained = if two_handed {
                    assert!(!inv.equipped.contains_key(&EquipSlot::MainHand));
                    inv.bag.iter().find(|item| item.instance_id == 1).unwrap()
                } else {
                    &inv.equipped[&EquipSlot::MainHand]
                };
                assert_eq!(retained.item_def_id, weapon);
                assert_eq!(retained.enchant, 6);
                assert!(retained.locked);
            }
            let players = game_state.get_all_players().await;
            assert_eq!(players[&wielder].gear.off_hand.as_deref(), Some(torch));
            assert_eq!(
                players[&wielder].gear.main_hand.as_deref(),
                (!two_handed).then_some(weapon)
            );
            assert!(drain(&mut owner_rx).iter().any(|message| matches!(
                message, ServerMessage::InventoryUpdated { inventory }
                    if inventory.is_torch_lit()
                        && inventory.equipped.contains_key(&EquipSlot::MainHand) != two_handed
            )));
            let messages = drain(&mut observer_rx);
            assert!(messages.iter().any(|message| matches!(message,
                ServerMessage::PlayerGearChanged { player_id, gear }
                    if *player_id == wielder && gear.off_hand.as_deref() == Some(torch)
                        && gear.main_hand.is_none() == two_handed
            )));
            if two_handed {
                game_state.equip_item(&wielder, 1).await;
                let players = game_state.get_all_players().await;
                assert!(players[&wielder].gear.off_hand.is_none());
                assert_eq!(players[&wielder].gear.main_hand.as_deref(), Some(weapon));
                let inventories = game_state.inventories.read().await;
                let inv = &inventories[&wielder];
                assert!(!inv.equipped.contains_key(&EquipSlot::OffHand));
                assert_eq!(
                    inv.bag.iter().filter(|item| item.instance_id == 2).count(),
                    1
                );
            }
        }
    }
}

#[tokio::test]
async fn equipping_a_two_hander_empties_the_off_hand() {
    let game_state = make_test_game_state("two_hand_clears_off_hand");
    let _rx = setup_two_hand_wielder(&game_state).await;

    game_state.equip_item(&pid("wielder"), 2).await;
    game_state.equip_item(&pid("wielder"), 1).await;

    let inventories = game_state.inventories.read().await;
    let inv = &inventories[&pid("wielder")];
    assert_eq!(
        inv.equipped_def_id(EquipSlot::MainHand).as_deref(),
        Some("bow")
    );
    assert!(
        !inv.equipped.contains_key(&EquipSlot::OffHand),
        "the bow must claim the shield's hand"
    );
    assert!(
        inv.bag.iter().any(|i| i.item_def_id == "wooden_shield"),
        "the displaced shield goes back to the bag, not nowhere"
    );
}

#[tokio::test]
async fn a_shield_equip_is_refused_under_a_two_hander() {
    let game_state = make_test_game_state("two_hand_blocks_off_hand");
    let _rx = setup_two_hand_wielder(&game_state).await;

    game_state.equip_item(&pid("wielder"), 1).await;
    game_state.equip_item(&pid("wielder"), 2).await;

    let inventories = game_state.inventories.read().await;
    let inv = &inventories[&pid("wielder")];
    assert!(
        !inv.equipped.contains_key(&EquipSlot::OffHand),
        "a shield cannot join a two-hander"
    );
    assert!(inv.bag.iter().any(|i| i.item_def_id == "wooden_shield"));
}

#[tokio::test]
async fn helm_of_brilliance_raises_reported_int() {
    let game = make_test_game_state("helm_int");
    let id = pid("scholar");
    game.add_player(make_player("scholar", 0.0, 0.0)).await;
    game.register_player_character(&id, 0, attrs_with_cha(10), 0, None)
        .await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            equipped: [(EquipSlot::Head, bag_item(1, "helm_of_brilliance", 1))].into(),
            ..Default::default()
        },
    );
    assert_eq!(game.effective_stats(&id).await.int, 11);
}

#[tokio::test]
async fn rift_ring_bonus_applies_once_across_both_ring_slots() {
    let game = make_test_game_state("rift_ring_critical");
    let id = pid("ring_wearer");
    game.add_player(make_player("ring_wearer", 0.0, 0.0)).await;
    let mut rx = game.register_direct_channel(&id).await;
    let inv = PlayerInventory {
        bag: vec![bag_item(1, "rift_ring", 1), bag_item(2, "rift_ring", 1)],
        ..Default::default()
    };
    game.inventories.write().await.insert(id, inv);
    assert_eq!(game.effective_stats(&id).await.critical_chance_percent, 5);
    game.equip_item(&id, 1).await;
    assert_eq!(game.effective_stats(&id).await.critical_chance_percent, 10);
    game.equip_item(&id, 2).await;
    assert_eq!(game.inventories.read().await[&id].equipped.len(), 2);
    assert_eq!(game.effective_stats(&id).await.critical_chance_percent, 10);
    assert!(drain(&mut rx).iter().any(|message| matches!(
        message,
        ServerMessage::EffectiveStatsUpdated {
            critical_chance_percent: 10,
            ..
        }
    )));
    game.unequip_item(&id, EquipSlot::Ring).await;
    assert_eq!(game.effective_stats(&id).await.critical_chance_percent, 10);
    game.unequip_item(&id, EquipSlot::RingLeft).await;
    assert_eq!(game.effective_stats(&id).await.critical_chance_percent, 5);
    assert!(drain(&mut rx).iter().any(|message| matches!(
        message,
        ServerMessage::EffectiveStatsUpdated {
            critical_chance_percent: 5,
            ..
        }
    )));
}

async fn amulet_wearer(game_state: &GameState) -> PlayerId {
    let mut player = make_player("amulet", 100.0, 50.0);
    player.level = 13;
    player.max_health = 100;
    player.health = 100;
    let id = player.id;
    game_state.add_player(player).await;
    let mut inv = PlayerInventory::default();
    inv.bag.push(bag_item(1, "earth_amulet", 1));
    game_state.inventories.write().await.insert(id, inv);
    id
}

async fn vitals(game_state: &GameState, id: &PlayerId) -> (u32, u32) {
    let players = game_state.players.read().await;
    (players[id].health, players[id].max_health)
}

#[tokio::test]
async fn earth_amulet_adds_max_hp_per_level_without_healing() {
    let game_state = make_test_game_state("earth_amulet_equip");
    let id = amulet_wearer(&game_state).await;

    game_state.equip_item(&id, 1).await;
    assert_eq!(vitals(&game_state, &id).await, (100, 113));
    let save = {
        let players = game_state.players.read().await;
        crate::game_state::player::build_save_data(
            &players[&id],
            1,
            0,
            0,
            0,
            (0, None),
            None,
            None,
            None,
            0,
            Default::default(),
        )
    };
    assert_eq!(save.max_hp, 100, "saves keep the rolled base");

    game_state
        .players
        .write()
        .await
        .get_mut(&id)
        .unwrap()
        .health = 113;
    game_state.unequip_item(&id, EquipSlot::Neck).await;
    assert_eq!(vitals(&game_state, &id).await, (100, 100));
}

#[tokio::test]
async fn join_stats_carry_the_gear_max_hp_bonus_before_add_player() {
    let game_state = make_test_game_state("earth_amulet_join");
    let id = pid("rejoin");
    game_state
        .register_player_character(
            &id,
            onlinerpg_shared::xp::xp_for_level(13),
            attrs_with_cha(10),
            0,
            None,
        )
        .await;
    let mut inv = PlayerInventory::default();
    inv.equipped
        .insert(EquipSlot::Neck, bag_item(1, "earth_amulet", 1));
    game_state.inventories.write().await.insert(id, inv);

    let bonus = game_state
        .owner_state_messages(&id)
        .await
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::EffectiveStatsUpdated { max_hp_bonus, .. } => Some(max_hp_bonus),
            _ => None,
        });
    assert_eq!(bonus, Some(13));
}

async fn drop_boots(game: &GameState, player: Player, boots: u64) -> (usize, usize) {
    let id = player.id;
    game.add_player(player).await;
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag: (1..=boots).map(|n| bag_item(n, "old_boot", 1)).collect(),
            ..Default::default()
        },
    );
    let lines = (1..=boots)
        .map(|instance_id| BagLineItem {
            instance_id,
            qty: 1,
        })
        .collect();
    game.drop_items(&id, lines).await;
    let bag = game.get_player_inventory(&id).await.unwrap().bag.len();
    (bag, game.ground_items.read().await.len())
}

#[tokio::test]
async fn a_player_drop_is_capped_at_max_drop_piles() {
    let max = onlinerpg_shared::inventory::MAX_DROP_PILES as u64;
    let game = make_test_game_state("drop_cap_ok");
    assert_eq!(
        drop_boots(&game, make_player("dropper", 0.0, 0.0), max).await,
        (0, max as usize)
    );

    let game = make_test_game_state("drop_cap_over");
    assert_eq!(
        drop_boots(&game, make_player("dropper", 0.0, 0.0), max + 1).await,
        (max as usize + 1, 0),
        "an oversized drop leaves the whole bag untouched"
    );
}

#[tokio::test]
async fn a_stack_counts_as_one_pile() {
    let game = make_test_game_state("drop_cap_stack");
    let id = pid("dropper");
    game.add_player(make_player("dropper", 0.0, 0.0)).await;
    let max = onlinerpg_shared::inventory::MAX_DROP_PILES as u64;
    let mut bag: Vec<_> = (1..max).map(|n| bag_item(n, "old_boot", 1)).collect();
    bag.push(bag_item(100, "healing_potion", 50));
    game.inventories.write().await.insert(
        id,
        PlayerInventory {
            bag,
            ..Default::default()
        },
    );
    let mut lines: Vec<BagLineItem> = (1..max)
        .map(|instance_id| BagLineItem {
            instance_id,
            qty: 1,
        })
        .collect();
    lines.push(BagLineItem {
        instance_id: 100,
        qty: 50,
    });
    game.drop_items(&id, lines).await;
    assert!(game.get_player_inventory(&id).await.unwrap().bag.is_empty());
    assert_eq!(game.ground_items.read().await.len(), max as usize);
}

#[tokio::test]
async fn official_npcs_may_drop_more_than_max_drop_piles() {
    let max = onlinerpg_shared::inventory::MAX_DROP_PILES as u64;
    let game = make_test_game_state("drop_cap_npc");
    let mut tobin = make_player("npc_tobin", 0.0, 0.0);
    tobin.name = "Tobin".into();
    tobin.is_official_npc = true;
    assert_eq!(
        drop_boots(&game, tobin, max + 5).await,
        (0, max as usize + 5)
    );
}
