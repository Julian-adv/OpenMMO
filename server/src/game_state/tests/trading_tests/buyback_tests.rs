use super::*;

#[tokio::test]
async fn sell_to_merchant_records_buyback_and_restores_item() {
    let game_state = make_test_game_state("buyback_roundtrip");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(ItemInstance {
            locked: false,
            lent: false,
            instance_id: 7,
            item_def_id: "iron_sword".to_string(),
            quantity: 1,
            enchant: 2,
            cape_color: None,
            cape_texture: None,
        });
        inventories.insert(pid("buyer"), inv);
    }

    // Sell rate 40%: 10000 → 4000 payout, recorded for buyback.
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 4_000);
    let entry = {
        let buybacks = game_state.buybacks.read().await;
        let list = &buybacks[&(pid("buyer").character_id(), "Rica".to_string())];
        assert_eq!(list.len(), 1);
        list[0].entry.clone()
    };
    assert_eq!(entry.price, 4_000);
    assert_eq!(entry.enchant, 2);

    // Buying back costs the exact payout and restores the enchanted unit.
    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry.entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 0);
    {
        let inventories = game_state.inventories.read().await;
        let bag = &inventories[&pid("buyer")].bag;
        assert_eq!(bag.len(), 1);
        assert_eq!(bag[0].item_def_id, "iron_sword");
        assert_eq!(bag[0].enchant, 2);
    }
    let buybacks = game_state.buybacks.read().await;
    assert!(buybacks
        .get(&(pid("buyer").character_id(), "Rica".to_string()))
        .is_none_or(|list| list.is_empty()));
}

#[tokio::test]
async fn buyback_returns_the_unit_into_its_stack() {
    let game_state = make_test_game_state("buyback_stacks");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "apple", 2));
        inventories.insert(pid("buyer"), inv);
    }

    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };

    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;

    let inventories = game_state.inventories.read().await;
    let bag = &inventories[&pid("buyer")].bag;
    assert_eq!(bag.len(), 1, "the bought-back apple must rejoin its stack");
    assert_eq!(bag[0].quantity, 2);
}

#[tokio::test]
async fn repeated_stackable_sales_share_one_buyback_entry() {
    let game_state = make_test_game_state("buyback_merge");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "apple", 3));
        inventories.insert(pid("buyer"), inv);
    }
    let start_gold = game_state.get_player_gold(&pid("buyer")).await;

    for _ in 0..3 {
        game_state
            .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
            .await;
    }
    let entry = {
        let buybacks = game_state.buybacks.read().await;
        let list = &buybacks[&(pid("buyer").character_id(), "Rica".to_string())];
        assert_eq!(list.len(), 1);
        list[0].entry.clone()
    };
    assert_eq!(entry.quantity, 3);

    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry.entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, start_gold);
    let inventories = game_state.inventories.read().await;
    let bag = &inventories[&pid("buyer")].bag;
    assert_eq!(bag.len(), 1);
    assert_eq!(bag[0].quantity, 3);
}

#[tokio::test]
async fn stackable_sales_of_different_units_stay_separate() {
    let game_state = make_test_game_state("buyback_no_merge");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "apple", 1));
        inv.bag.push(enchanted_bag_item(8, "apple", 1, 1));
        inv.bag.push(bag_item(9, "apple", 1));
        inventories.insert(pid("buyer"), inv);
    }

    for id in [7, 8, 9] {
        game_state
            .sell_item(&pid("buyer"), &pid("npc_rica"), id)
            .await;
    }
    let buybacks = game_state.buybacks.read().await;
    let list = &buybacks[&(pid("buyer").character_id(), "Rica".to_string())];
    let enchants: Vec<i32> = list.iter().map(|s| s.entry.enchant).collect();
    assert_eq!(enchants, [0, 1, 0], "only the newest entry absorbs a sale");
    assert!(list.iter().all(|s| s.entry.quantity == 1));
}

#[tokio::test]
async fn buyback_rejects_without_enough_gold() {
    let game_state = make_test_game_state("buyback_no_gold");
    let (mut buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }

    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };
    {
        let mut gold = game_state.player_gold.write().await;
        *gold.get_mut(&pid("buyer")).unwrap() = 3_999;
    }

    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 3_999);
    {
        let inventories = game_state.inventories.read().await;
        assert!(inventories[&pid("buyer")].bag.is_empty());
    }
    // The entry survives a failed buyback.
    let buybacks = game_state.buybacks.read().await;
    assert_eq!(
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())].len(),
        1
    );
    drop(buybacks);
    for msg in drain(&mut buyer_rx) {
        if let ServerMessage::TradeError {
            message,
            localization,
        } = msg
        {
            assert_eq!(message, "Not enough gold");
            let localization = localization.expect("localized buyback failure");
            assert_eq!(localization.code, "server.insufficientGold");
            assert!(localization.params.is_empty());
            return;
        }
    }
    panic!("expected a TradeError");
}

#[tokio::test]
async fn buyback_list_keeps_only_the_newest_entries() {
    let game_state = make_test_game_state("buyback_cap");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag
            .push(bag_item(7, "iron_sword", trading::BUYBACK_CAP as u32 + 2));
        inventories.insert(pid("buyer"), inv);
    }

    for _ in 0..trading::BUYBACK_CAP + 2 {
        game_state
            .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
            .await;
    }
    let buybacks = game_state.buybacks.read().await;
    assert_eq!(
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())].len(),
        trading::BUYBACK_CAP
    );
}

/// Backdate every stored entry so it has already expired.
async fn expire_all_buybacks(game_state: &GameState) {
    let mut buybacks = game_state.buybacks.write().await;
    for list in buybacks.values_mut() {
        for stored in list.iter_mut() {
            stored.expires_at_ms = 0;
        }
    }
}

#[tokio::test]
async fn expired_buyback_entries_are_swept_with_their_pair() {
    let game_state = make_test_game_state("buyback_expiry_sweep");
    let (mut buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    assert_eq!(game_state.buybacks.read().await.len(), 1);

    expire_all_buybacks(&game_state).await;
    // A shop opened before the sweep must already hide the expired entry —
    // trades filter expiry inline rather than scanning every character.
    game_state
        .open_shop(&pid("buyer"), &pid("npc_rica"), true)
        .await;
    let buyback = drain(&mut buyer_rx)
        .into_iter()
        .find_map(|m| match m {
            ServerMessage::ShopState { buyback, .. } => Some(buyback),
            _ => None,
        })
        .expect("ShopState");
    assert!(buyback.is_empty(), "expired entries stay out of the shop");

    // The pair itself is retired by the tick, globally — otherwise an offline
    // character's entries would never be reached again.
    game_state.tick_buyback_expiry().await;
    assert!(game_state.buybacks.read().await.is_empty());
}

#[tokio::test]
async fn expired_buyback_cannot_be_repurchased() {
    let game_state = make_test_game_state("buyback_expiry_reject");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };
    let gold_after_sell = game_state.get_player_gold(&pid("buyer")).await;

    expire_all_buybacks(&game_state).await;
    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;

    // Rejected: no item restored and no gold taken.
    assert_eq!(
        game_state.get_player_gold(&pid("buyer")).await,
        gold_after_sell
    );
    assert!(game_state.inventories.read().await[&pid("buyer")]
        .bag
        .is_empty());
}

#[tokio::test]
async fn buyback_survives_a_reconnect() {
    let game_state = make_test_game_state("buyback_reconnect");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };

    // Disconnect, then come back as the same character.
    game_state.remove_player(&pid("buyer")).await;
    game_state.unregister_player_character(&pid("buyer")).await;

    game_state.add_player(make_player("buyer", 1.0, 0.0)).await;
    game_state
        .register_player_character(&pid("buyer"), 0, attrs_with_cha(10), 4_000, None)
        .await;
    {
        let mut inventories = game_state.inventories.write().await;
        inventories.insert(pid("buyer"), Default::default());
    }

    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 0);
    let inventories = game_state.inventories.read().await;
    assert_eq!(inventories[&pid("buyer")].bag[0].item_def_id, "iron_sword");
}

/// The entry is consumed inside the gold/inventory critical section, so two
/// requests racing for one entry_id must restore one unit, not duplicate it.
#[tokio::test]
async fn concurrent_buybacks_of_one_entry_restore_a_single_unit() {
    let game_state = make_test_game_state("buyback_race");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };
    // Fund a second purchase, so only the entry consumption — not the gold
    // check — can stop a duplicate.
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 4_000);
    game_state
        .player_gold
        .write()
        .await
        .insert(pid("buyer"), 8_000);

    let (buyer, npc) = (pid("buyer"), pid("npc_rica"));
    tokio::join!(
        game_state.buyback_item(&buyer, &npc, entry_id),
        game_state.buyback_item(&buyer, &npc, entry_id),
    );

    // One unit back, paid for once — the loser is rejected, not served.
    let inventories = game_state.inventories.read().await;
    assert_eq!(inventories[&pid("buyer")].bag.len(), 1);
    drop(inventories);
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 4_000);
    // The loser's sweep drops the pair once its last entry is consumed.
    assert!(game_state
        .buybacks
        .read()
        .await
        .get(&(pid("buyer").character_id(), "Rica".to_string()))
        .is_none_or(|list| list.is_empty()));
}

#[tokio::test]
async fn buyback_after_haggled_sell_is_gold_neutral() {
    let game_state = make_test_game_state("buyback_deal_neutral");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 18, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .offer_deal(
            &pid("npc_rica"),
            &pid("buyer"),
            "iron_sword",
            DealKind::Sell,
            25,
            "today's wanted item",
        )
        .await;

    // Boosted payout: 10000 * 0.4 * 1.25 = 5000. Buying back costs the
    // same 5000, so the deal cannot be turned into a money pump.
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 5_000);
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        let entry = &buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0].entry;
        assert_eq!(entry.price, 5_000);
        entry.entry_id
    };
    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, 0);
    let inventories = game_state.inventories.read().await;
    assert_eq!(inventories[&pid("buyer")].bag.len(), 1);
}

#[tokio::test]
async fn buyback_rejects_when_too_heavy_and_keeps_the_entry() {
    let game_state = make_test_game_state("buyback_overweight");
    let (mut buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 100_000).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };

    // Fill the bag right up to the carry limit so the returning sword
    // cannot fit.
    {
        let max_weight = game_state.max_carry_weight(&pid("buyer")).await;
        let sword_weight = game_state.item_defs.weight("iron_sword");
        let fill = (max_weight / sword_weight) as u32;
        let mut inventories = game_state.inventories.write().await;
        inventories.get_mut(&pid("buyer")).unwrap().bag = vec![bag_item(8, "iron_sword", fill)];
    }

    let gold_before = game_state.get_player_gold(&pid("buyer")).await;
    game_state
        .buyback_item(&pid("buyer"), &pid("npc_rica"), entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("buyer")).await, gold_before);
    let buybacks = game_state.buybacks.read().await;
    assert_eq!(
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())].len(),
        1
    );
    drop(buybacks);
    for msg in drain(&mut buyer_rx) {
        if let ServerMessage::TradeError { message, .. } = msg {
            assert_eq!(message, "Too heavy to carry");
            return;
        }
    }
    panic!("expected a TradeError");
}

#[tokio::test]
async fn buyback_is_scoped_to_the_selling_character() {
    let game_state = make_test_game_state("buyback_scoped");
    let (_buyer_rx, _npc_rx) = setup_haggle(&game_state, 10, 0).await;
    {
        let mut inventories = game_state.inventories.write().await;
        let mut inv: onlinerpg_shared::inventory::PlayerInventory = Default::default();
        inv.bag.push(bag_item(7, "iron_sword", 1));
        inventories.insert(pid("buyer"), inv);
    }
    game_state
        .sell_item(&pid("buyer"), &pid("npc_rica"), 7)
        .await;
    let entry_id = {
        let buybacks = game_state.buybacks.read().await;
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())][0]
            .entry
            .entry_id
    };

    // A different character (id 2) cannot take the seller's entry, even
    // with the exact entry id and enough gold.
    game_state.add_player(make_player("other", 1.0, 0.5)).await;
    game_state
        .register_player_character(&pid("other"), 0, attrs_with_cha(10), 100_000, None)
        .await;
    {
        let mut inventories = game_state.inventories.write().await;
        inventories.insert(pid("other"), Default::default());
    }
    let mut other_rx = game_state.register_direct_channel(&pid("other")).await;
    game_state
        .buyback_item(&pid("other"), &pid("npc_rica"), entry_id)
        .await;
    assert_eq!(game_state.get_player_gold(&pid("other")).await, 100_000);
    let buybacks = game_state.buybacks.read().await;
    assert_eq!(
        buybacks[&(pid("buyer").character_id(), "Rica".to_string())].len(),
        1
    );
    drop(buybacks);
    for msg in drain(&mut other_rx) {
        if let ServerMessage::TradeError { message, .. } = msg {
            assert_eq!(message, "That item is no longer available");
            return;
        }
    }
    panic!("expected a TradeError");
}
