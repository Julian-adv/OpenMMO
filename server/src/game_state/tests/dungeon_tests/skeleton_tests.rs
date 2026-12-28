use super::*;

#[tokio::test]
async fn skeleton_crypt_early_floors_spawn_weaker_skeletons() {
    let game_state = make_test_game_state("skeleton_crypt_early_floors");
    let weak = game_state.monster_defs.get("skeleton_weak").unwrap();
    let regular = game_state.monster_defs.get("skeleton").unwrap();
    assert_eq!(weak.model, regular.model);
    assert_eq!(weak.guard, 14);
    assert_eq!(weak.damage_roll(), "2d6");
    assert_eq!(regular.guard, 20);
    assert_eq!(regular.damage_roll(), "3d6");
    for (depth, allowed) in [
        (1, &["skeleton_weak", "skeleton"][..]),
        (5, &["skeleton_weak", "skeleton"][..]),
        (6, &["skeleton", "skeleton_warrior"][..]),
        (10, &["skeleton", "skeleton_warrior"][..]),
    ] {
        let monsters = floor_monsters(&game_state, "skeleton_crypt", depth).await;
        assert!(!monsters.is_empty());
        for monster in monsters {
            assert!(
                allowed.contains(&monster.monster_type.as_str()),
                "unexpected {} on floor {}",
                monster.monster_type,
                depth
            );
            assert!(monster.aggressive);
        }
    }
}

#[tokio::test]
async fn skeleton_crypt_spawns_its_boss_and_rewards_every_floor_key() {
    let auth = make_test_auth("skeleton_crypt_rewards");
    let account = auth.login_npc("npc_skeleton_crypt_rewards").unwrap();
    create_test_character(&auth, &account, "Delver");
    let game_state = make_test_game_state("skeleton_crypt_rewards");
    let entrance = game_state.dungeon_defs.get("skeleton_crypt").unwrap();
    game_state.ensure_dungeon_runtime(&entrance.id).await;
    let at = {
        let dungeons = game_state.dungeons.read().await;
        let layouts = &dungeons[&entrance.id].layouts;
        assert_eq!(layouts.len(), 20);
        cell_center(&entrance.position(), 20, layouts[19].chest.unwrap())
    };
    let mut player = make_player("Delver", at.x, at.z);
    player.position = at;
    player.floor_level = -20;
    let id = player.id;
    game_state.add_player(player).await;
    game_state
        .register_player_character(&id, 0, attrs_with_cha(12), 0, None)
        .await;
    game_state
        .handle_player_floor_change(&id, 0, -20, &at, &at)
        .await;

    let boss_id = {
        let index = game_state.dungeon_monsters.read().await;
        let bosses: Vec<_> = index
            .iter()
            .filter(|(_, entry)| entry.entrance_id == entrance.id && entry.is_boss)
            .collect();
        assert_eq!(bosses.len(), 1);
        assert_eq!(bosses[0].1.depth, 20);
        bosses[0].0.clone()
    };
    {
        let monsters = game_state.monsters.read().await;
        let boss = monsters.get(&boss_id).unwrap();
        assert_eq!(boss.monster_type, "skeleton_knight");
        assert_eq!(boss.level_override, Some(27));
        assert_eq!(boss.health, 350);
        assert_eq!(boss.max_health, 350);
        assert!(boss.aggressive);
    }

    give_bag(&game_state, &id, None).await;
    for depth in onlinerpg_shared::dungeon::locked_depths(20).filter(|&depth| depth != 20) {
        assert!(
            game_state
                .give_item(&id, &entrance.key_item_id(depth))
                .await
        );
    }
    let mut rx = game_state.register_direct_channel(&id).await;
    game_state
        .open_dungeon_chest(&id, &entrance.id, &auth)
        .await;
    assert!(matches!(
        rx.try_recv(),
        Ok(ServerMessage::InteractionRejected { .. })
    ));
    assert_eq!(game_state.get_player_gold(&id).await, 0);

    assert!(game_state.give_item(&id, &entrance.key_item_id(20)).await);
    game_state
        .open_dungeon_chest(&id, &entrance.id, &auth)
        .await;
    let gold = drain(&mut rx)
        .into_iter()
        .find_map(|message| match message {
            ServerMessage::DungeonChestOpened { gold, .. } => Some(gold),
            _ => None,
        })
        .expect("final key opens the chest while the boss is alive");
    assert!((10_000..=30_000).contains(&gold));
    assert_eq!(game_state.get_player_gold(&id).await, gold);
    let inventories = game_state.inventories.read().await;
    assert!(inventories[&id]
        .bag
        .iter()
        .all(|item| !item.item_def_id.starts_with("skeleton_key_")));
    let table = chest_chances(&game_state, "skeleton_crypt");
    assert_eq!(table["breastplate"], 0.5);
    assert_eq!(table["great_sword"], 0.5);
    assert_eq!(table["crypt_warbow"], 0.2);
    assert_eq!(table["plate_helmet"], 0.3);
    assert_eq!(table["plate_gauntlets"], 0.3);
    assert_eq!(table["plate_boots"], 0.1);
    assert_eq!(table["plate_greaves"], 0.1);
    assert!(!table.contains_key("ring_of_protection"));
    assert!(!table.contains_key("rune_blade"));
}

#[tokio::test]
async fn bone_ossuary_matches_skeleton_crypt_difficulty_with_independent_keys_and_half_signature_rolls(
) {
    let game_state = make_test_game_state("bone_ossuary_spawns");
    let crypt = game_state.dungeon_defs.get("skeleton_crypt").unwrap();
    let ossuary = game_state.dungeon_defs.get("bone_ossuary").unwrap();
    assert_eq!(ossuary.key_prefix, "ossuary_key");
    assert_eq!(ossuary.spawn_group, crypt.spawn_group);
    assert_eq!(ossuary.depth_offset, crypt.depth_offset);
    assert_eq!(ossuary.level_cap, crypt.level_cap);
    let chances = chest_chances(&game_state, "bone_ossuary");
    assert_eq!(chances, chest_chances(&game_state, "skeleton_crypt"));
    assert_eq!(chances["breastplate"], 0.5);
    assert_eq!(chances["great_sword"], 0.5);
    assert_eq!(chances["crypt_warbow"], 0.2);

    for dungeon_id in ["skeleton_crypt", "bone_ossuary"] {
        let floor_16 = floor_monsters(&game_state, dungeon_id, 16).await;
        assert!(!floor_16.is_empty());
        for monster in floor_16 {
            assert_eq!(monster.monster_type, "skeleton_warrior");
            assert_eq!(monster.level_override, Some(27));
            assert_eq!(monster.max_health, 122);
        }

        let floor_20 = floor_monsters(&game_state, dungeon_id, 20).await;
        let boss = floor_20
            .iter()
            .find(|m| m.monster_type == "skeleton_knight")
            .unwrap_or_else(|| panic!("{dungeon_id} spawns skeleton_knight boss on floor 20"));
        assert_eq!(boss.level_override, Some(27));
        assert_eq!(boss.max_health, 350);
    }
}

#[tokio::test]
async fn separate_dungeons_share_the_nightly_gold_schedule() {
    let auth = make_test_auth("independent_skeleton_chests");
    let account = auth.login_npc("npc_independent_chests").unwrap();
    create_test_character(&auth, &account, "Delver");
    let game_state = make_test_game_state("independent_skeleton_chests");

    let (_, _, crypt_gold) = open_final_chest_in(&game_state, &auth, "skeleton_crypt").await;
    let (_, _, ossuary_gold) = open_final_chest_in(&game_state, &auth, "bone_ossuary").await;
    assert!((10_000..=30_000).contains(&crypt_gold));
    assert!((5_000..=15_000).contains(&ossuary_gold));
    let (_, items, den_gold) = open_final_chest_in(&game_state, &auth, "thieves_den").await;
    assert!((2_500..=7_500).contains(&den_gold));
    assert!(items.iter().any(|id| id == "cutthroat_dirk"));
    assert_gold_production(
        &game_state,
        GoldSource::DungeonChest,
        3,
        crypt_gold + ossuary_gold + den_gold,
    )
    .await;
}
