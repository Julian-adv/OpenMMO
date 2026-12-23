use super::*;
use crate::auth::{deletion_delay_seconds, DELETION_DELAY_SECONDS, SHORT_DELETION_DELAY_SECONDS};
use std::time::Duration;

#[test]
fn deletion_delay_follows_level_tiers() {
    for (level, delay) in [
        (1, 0),
        (5, 0),
        (6, SHORT_DELETION_DELAY_SECONDS),
        (10, SHORT_DELETION_DELAY_SECONDS),
        (11, DELETION_DELAY_SECONDS),
        (60, DELETION_DELAY_SECONDS),
    ] {
        assert_eq!(deletion_delay_seconds(level), delay, "level {level}");
    }
    const { assert!(0 < SHORT_DELETION_DELAY_SECONDS) };
    const { assert!(SHORT_DELETION_DELAY_SECONDS < DELETION_DELAY_SECONDS) };
    if !cfg!(debug_assertions) {
        assert_eq!(SHORT_DELETION_DELAY_SECONDS, 3600);
        assert_eq!(DELETION_DELAY_SECONDS, 86400);
    }
}

#[tokio::test]
async fn deletion_wait_is_set_by_level_at_request_time() {
    let game = make_test_game_state("character_deletion_levels");
    let auth = make_test_auth("character_deletion_levels");
    for (level, name) in [
        (5, "LevelFive"),
        (6, "LevelSix"),
        (10, "LevelTen"),
        (11, "LevelEleven"),
    ] {
        let account = auth.login_google(&format!("delete-{name}")).unwrap();
        let character = create_test_character(&auth, &account, name);
        auth.set_character_level(character.id, level);
        let before = crate::auth::unix_now();
        let change = game
            .change_character_deletion(&auth, &account, character.id, Some(name))
            .await
            .unwrap();
        let delay = deletion_delay_seconds(level);
        if level == 5 {
            assert_eq!(change, CharacterDeletionChange::Deleted);
            assert!(matches!(
                auth.get_character_for_account(&account, character.id),
                Err(crate::auth::AuthError::CharacterNotFound)
            ));
            continue;
        }
        let CharacterDeletionChange::Scheduled(due) = change else {
            panic!("level {level}: {change:?}");
        };
        assert!(
            (before + delay..=crate::auth::unix_now() + delay).contains(&due),
            "level {level}"
        );
        auth.set_character_level(character.id, 1);
        assert_eq!(
            game.change_character_deletion(&auth, &account, character.id, Some(name))
                .await
                .unwrap(),
            CharacterDeletionChange::Scheduled(due),
            "level {level}"
        );
        game.tick_character_deletions(&auth).await;
        assert_eq!(
            auth.get_character_for_account(&account, character.id)
                .unwrap()
                .deletion_due_at,
            Some(due)
        );
    }
}

#[tokio::test]
async fn deletion_requires_the_exact_character_name() {
    let game = make_test_game_state("character_deletion_name");
    let auth = make_test_auth("character_deletion_name");
    let account = auth.login_google("delete-name").unwrap();
    for level in [1, 11] {
        let name = format!("Named{level}");
        let character = create_test_character(&auth, &account, &name);
        auth.set_character_level(character.id, level);
        for wrong in ["", "Named", &name.to_lowercase(), &format!("{name}x")] {
            let error = game
                .change_character_deletion(&auth, &account, character.id, Some(wrong))
                .await
                .unwrap_err();
            assert!(
                error.client_message().contains("name"),
                "{wrong:?}: {error}"
            );
        }
        assert!(auth
            .get_character_for_account(&account, character.id)
            .unwrap()
            .deletion_due_at
            .is_none());
        let padded = format!(" {name} ");
        let change = game
            .change_character_deletion(&auth, &account, character.id, Some(&padded))
            .await
            .unwrap();
        if level == 1 {
            assert_eq!(change, CharacterDeletionChange::Deleted);
        } else {
            assert!(matches!(change, CharacterDeletionChange::Scheduled(_)));
            assert_eq!(
                game.change_character_deletion(&auth, &account, character.id, None)
                    .await
                    .unwrap(),
                CharacterDeletionChange::Cancelled
            );
        }
    }
}

#[tokio::test]
async fn low_level_last_character_is_deleted_at_once_with_its_estate() {
    let (game, auth, _path, account, character, house, chest) =
        furnished_estate("instant_last_character_cleanup").await;
    game.unregister_player_character(&pid("Builder")).await;
    auth.set_character_level(character, 5);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    game.register_account_session(&account, tx, &auth).await;
    assert_eq!(
        game.change_character_deletion(&auth, &account, character, Some("Builder"))
            .await
            .unwrap(),
        CharacterDeletionChange::Deleted
    );
    assert!(rx.try_recv().is_err());
    assert!(auth
        .list_characters_with_equipment(&account)
        .unwrap()
        .is_empty());
    assert!(auth.homestead_plots(character).unwrap().is_empty());
    assert!(game.housing_io.read_all_houses().await.unwrap().is_empty());
    assert!(auth.load_estate_chests().unwrap().is_empty());
    assert!(game.estate_chests.read().await.get(chest).is_none());
    assert!(!game.passability_read().contains_key(&house));
    assert!(auth.load_fences().unwrap().is_empty());
}

#[test]
fn character_deletion_logs_only_committed_changes_with_account_and_character_id() {
    let auth = make_test_auth("character_deletion_logs");
    let account = auth.login_google("deletion-logs").unwrap();
    let character = create_test_character(&auth, &account, "AuditDelete");
    auth.set_character_level(character.id, 11);
    let (subscriber, buffer) = crate::test_util::capture_logs();
    tracing::subscriber::with_default(subscriber, || {
        assert!(auth
            .change_character_deletion("other-account", character.id, false, "AuditDelete")
            .is_err());
        assert!(auth
            .delete_character("other-account", character.id)
            .is_err());
        assert!(buffer.lock().unwrap().is_empty());
        let due = auth
            .change_character_deletion(&account, character.id, false, "AuditDelete")
            .unwrap()
            .unwrap();
        assert_eq!(
            auth.get_character_for_account(&account, character.id)
                .unwrap()
                .deletion_due_at,
            Some(due)
        );
        auth.change_character_deletion(&account, character.id, true, "")
            .unwrap();
        assert!(auth
            .get_character_for_account(&account, character.id)
            .unwrap()
            .deletion_due_at
            .is_none());
        auth.delete_character(&account, character.id).unwrap();
        assert!(matches!(
            auth.get_character_for_account(&account, character.id),
            Err(crate::auth::AuthError::CharacterNotFound)
        ));
        let logs = String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
        let lines: Vec<_> = logs.lines().collect();
        assert_eq!(lines.len(), 3, "{logs}");
        for (line, event) in lines.iter().zip([
            "Character deletion scheduled",
            "Character deletion cancelled",
            "Character deleted",
        ]) {
            assert!(line.contains(event), "{line}");
            assert!(line.contains(&format!("account=\"{account}\"")), "{line}");
            assert!(
                line.contains(&format!("character_id={}", character.id)),
                "{line}"
            );
        }
        assert!(
            lines[0].contains(&format!("deletion_due_at={due}")),
            "{logs}"
        );
    });
}

#[tokio::test]
async fn character_deletion_waits_for_deadline_survives_restart_and_can_be_cancelled() {
    let game = make_test_game_state("character_deletion_delay");
    let (auth, path) = make_test_auth_with_path("character_deletion_delay");
    let account = auth.login_google("delete-delay").unwrap();
    let character = create_test_character(&auth, &account, "Waiting");
    auth.set_character_level(character.id, 11);
    let stranger = auth.login_google("delete-stranger").unwrap();
    let before = crate::auth::unix_now();
    assert!(game
        .change_character_deletion(&auth, &stranger, character.id, Some("Waiting"))
        .await
        .is_err());
    let CharacterDeletionChange::Scheduled(due) = game
        .change_character_deletion(&auth, &account, character.id, Some("Waiting"))
        .await
        .unwrap()
    else {
        panic!("deletion was not scheduled");
    };
    let delay = DELETION_DELAY_SECONDS;
    assert!((before + delay..=crate::auth::unix_now() + delay).contains(&due));
    assert_eq!(
        game.change_character_deletion(&auth, &account, character.id, Some("Waiting"))
            .await
            .unwrap(),
        CharacterDeletionChange::Scheduled(due)
    );
    game.tick_character_deletions(&auth).await;
    assert!(!game
        .delete_character_if_inactive(&auth, &account, character.id)
        .await
        .unwrap());
    let reopened = crate::auth::AuthService::new(path).unwrap();
    assert_eq!(
        reopened.list_characters_with_equipment(&account).unwrap()[0]
            .record
            .deletion_due_at,
        Some(due)
    );
    assert_eq!(
        game.change_character_deletion(&reopened, &account, character.id, None)
            .await
            .unwrap(),
        CharacterDeletionChange::Cancelled
    );
    game.tick_character_deletions(&reopened).await;
    assert!(reopened
        .get_character_for_account(&account, character.id)
        .unwrap()
        .deletion_due_at
        .is_none());
    reopened.make_character_deletion_due(character.id);
    assert!(game
        .change_character_deletion(&reopened, &account, character.id, None)
        .await
        .is_err());
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    game.register_account_session(&account, tx, &reopened).await;
    game.tick_character_deletions(&reopened).await;
    assert!(matches!(
        reopened.get_character_for_account(&account, character.id),
        Err(crate::auth::AuthError::CharacterNotFound)
    ));
    assert!(
        matches!(rx.try_recv(), Ok(KickNotice { keep_open: true, message: ServerMessage::CharacterDeleted { character_id }, .. }) if character_id == character.id)
    );
}

#[tokio::test]
async fn character_deletion_restart_shortens_only_long_development_deadlines() {
    let (auth, path) = make_test_auth_with_path("character_deletion_restart");
    let account = auth.login_google("delete-restart").unwrap();
    let long = create_test_character(&auth, &account, "Long");
    let soon = create_test_character(&auth, &account, "Soon");
    let kept = create_test_character(&auth, &account, "Kept");
    let now = crate::auth::unix_now();
    let long_deadline = now + 86400;
    let soon_deadline = now + 30;
    let conn = rusqlite::Connection::open(&path).unwrap();
    for (id, deadline) in [(long.id, long_deadline), (soon.id, soon_deadline)] {
        conn.execute(
            "UPDATE characters SET deletion_due_at=?2 WHERE id=?1",
            rusqlite::params![id, deadline],
        )
        .unwrap();
    }
    drop(conn);
    drop(auth);
    let before = crate::auth::unix_now();
    let reopened = crate::auth::AuthService::new(path).unwrap();
    let due = reopened
        .get_character_for_account(&account, long.id)
        .unwrap()
        .deletion_due_at
        .unwrap();
    if cfg!(debug_assertions) {
        assert!((before + 60..=crate::auth::unix_now() + 60).contains(&due));
    } else {
        assert_eq!(due, long_deadline);
    }
    assert_eq!(
        reopened
            .get_character_for_account(&account, soon.id)
            .unwrap()
            .deletion_due_at,
        Some(soon_deadline)
    );
    assert!(reopened
        .get_character_for_account(&account, kept.id)
        .unwrap()
        .deletion_due_at
        .is_none());
}

#[tokio::test]
async fn active_character_cannot_be_scheduled_for_deletion() {
    let game = make_test_game_state("character_deletion_active");
    let auth = make_test_auth("character_deletion_active");
    let account = auth.login_google("delete-active").unwrap();
    let character = create_test_character(&auth, &account, "Active");
    game.register_player_character(&pid("Active"), 0, attrs_with_cha(12), 0, None)
        .await;
    assert!(game
        .change_character_deletion(&auth, &account, character.id, Some("Active"))
        .await
        .is_err());
    assert!(auth
        .get_character_for_account(&account, character.id)
        .unwrap()
        .deletion_due_at
        .is_none());
}

async fn furnished_estate(
    label: &str,
) -> (
    GameState,
    crate::auth::AuthService,
    std::path::PathBuf,
    String,
    i64,
    String,
    i64,
) {
    let game = make_test_game_state(label);
    let (auth, path) = make_test_auth_with_path(label);
    let account = auth.login_google(label).unwrap();
    let character = estate_owner(
        &game,
        &auth,
        &account,
        "Builder",
        pos3(5.0, 5.0, 5.0),
        vec![bag_item(1, "land_deed", 1)],
    )
    .await;
    claim_plot_at(&game, &auth, "Builder", 5.0, 5.0).await;
    game.inventories
        .write()
        .await
        .get_mut(&pid("Builder"))
        .unwrap()
        .bag = vec![
        bag_item(2, "scroll_of_small_house", 1),
        bag_item(3, "storage_chest", 1),
        bag_item(4, onlinerpg_shared::landscaping::TOOLBOX_ITEM, 1),
        bag_item(5, "wooden_fence", 1),
    ];
    game.place_house(&pid("Builder"), 2, pos3(5.0, 5.0, 5.0), 0, &auth)
        .await;
    let house = game.housing_io.read_all_houses().await.unwrap().remove(0);
    game.players
        .write()
        .await
        .get_mut(&pid("Builder"))
        .unwrap()
        .position = pos3(20.5, 5.05, 19.5);
    game.place_estate_chest(&pid("Builder"), 3, pos3(20.5, 5.0, 20.5), 0.0, 0, &auth)
        .await;
    let chest = auth.load_estate_chests().unwrap().remove(0);
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO items(chest_id,item_def_id,quantity,enchant) VALUES (?1,'apple',3,0)",
        [chest.id],
    )
    .unwrap();
    game.edit_fence(
        &pid("Builder"),
        onlinerpg_shared::fence::FenceEdge {
            x: 21,
            z: 21,
            axis: onlinerpg_shared::fence::FenceAxis::X,
        },
        true,
        &auth,
        false,
    )
    .await;
    assert_eq!(auth.load_fences().unwrap().len(), 1);
    (game, auth, path, account, character, house.id, chest.id)
}

#[tokio::test]
async fn sixth_missed_tax_removes_estate_buildings_storage_and_runtime_state() {
    let (game, auth, path, account, character, house, chest) =
        furnished_estate("foreclosure_cleanup").await;
    let conn = rusqlite::Connection::open(&path).unwrap();
    let month: i64 = conn
        .query_row("SELECT month FROM land_tax_periods", [], |row| row.get(0))
        .unwrap();
    conn.execute("UPDATE land_estates SET free_months=0", [])
        .unwrap();
    auth.collect_land_taxes(month + 5, &[character]).unwrap();
    assert_eq!(auth.land_account(character).unwrap().missed, 5);
    assert!(auth.foreclosed_estates().unwrap().is_empty());
    assert_eq!(game.housing_io.read_all_houses().await.unwrap().len(), 1);
    auth.collect_land_taxes(month + 6, &[character]).unwrap();
    assert_eq!(auth.land_account(character).unwrap().missed, 6);
    let save = game.get_player_save_data(&pid("Builder")).await.unwrap();
    assert!(auth
        .transfer_land_gold(save, &[], 1, true)
        .unwrap()
        .is_err());
    let restarted = crate::auth::AuthService::new(path).unwrap();
    game.tick_land_taxes(&restarted).await;
    assert!(auth.homestead_plots(character).unwrap().is_empty());
    assert!(game.housing_io.read_all_houses().await.unwrap().is_empty());
    assert!(auth.load_estate_chests().unwrap().is_empty());
    assert!(game.estate_chests.read().await.get(chest).is_none());
    assert!(!game.passability_read().contains_key(&house));
    assert!(auth.load_fences().unwrap().is_empty());
    assert!(game
        .fences
        .read()
        .await
        .nearby(&pos3(21.0, 5.0, 21.0))
        .is_empty());
    assert_eq!(
        conn.query_row(
            "SELECT COUNT(*) FROM items WHERE chest_id IS NOT NULL",
            [],
            |row| row.get::<_, i64>(0)
        )
        .unwrap(),
        0
    );
    assert!(auth.get_character_for_account(&account, character).is_ok());
    assert!(auth.foreclosed_estates().unwrap().is_empty());
}

#[tokio::test]
async fn last_character_keeps_estate_while_pending_and_removes_it_when_deleted() {
    let (game, auth, path, account, character, house, chest) =
        furnished_estate("last_character_cleanup").await;
    game.unregister_player_character(&pid("Builder")).await;
    auth.set_character_level(character, 11);
    game.change_character_deletion(&auth, &account, character, Some("Builder"))
        .await
        .unwrap();
    game.tick_character_deletions(&auth).await;
    assert_eq!(auth.homestead_plots(character).unwrap().len(), 1);
    assert_eq!(game.housing_io.read_all_houses().await.unwrap().len(), 1);
    assert_eq!(auth.load_estate_chests().unwrap().len(), 1);
    auth.make_character_deletion_due(character);
    game.tick_character_deletions(&auth).await;
    assert!(auth
        .list_characters_with_equipment(&account)
        .unwrap()
        .is_empty());
    assert!(game.housing_io.read_all_houses().await.unwrap().is_empty());
    assert!(auth.load_estate_chests().unwrap().is_empty());
    assert!(game.estate_chests.read().await.get(chest).is_none());
    assert!(!game.passability_read().contains_key(&house));
    let conn = rusqlite::Connection::open(path).unwrap();
    for table in ["land_estates", "land_plots", "items", "land_fences"] {
        assert_eq!(
            conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                .get::<_, i64>(0))
                .unwrap(),
            0,
            "{table}"
        );
    }
}

#[tokio::test]
async fn foreclosure_retries_failed_database_cleanup_in_the_same_month() {
    let (game, auth, path, _, character, _, chest) = furnished_estate("foreclosure_retry").await;
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE land_estates SET missed=6", [])
        .unwrap();
    conn.execute_batch("CREATE TRIGGER reject_foreclosure BEFORE DELETE ON land_estates BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    game.tick_land_taxes(&auth).await;
    assert_eq!(auth.homestead_plots(character).unwrap().len(), 1);
    assert_eq!(auth.load_estate_chests().unwrap().len(), 1);
    assert!(game.estate_chests.read().await.get(chest).is_some());
    conn.execute_batch("DROP TRIGGER reject_foreclosure;")
        .unwrap();
    game.tick_land_taxes(&auth).await;
    assert!(auth.homestead_plots(character).unwrap().is_empty());
    assert!(game.estate_chests.read().await.get(chest).is_none());
    assert!(auth.load_estate_chests().unwrap().is_empty());
}

#[tokio::test]
async fn estate_removal_is_logged_only_after_it_commits() {
    let (_, auth, path, account, _, _, _) = furnished_estate("foreclosure_log").await;
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute("UPDATE land_estates SET missed=6, treasury=900", [])
        .unwrap();
    let id = auth.foreclosed_estates().unwrap()[0].id;
    conn.execute_batch("CREATE TRIGGER reject_foreclosure BEFORE DELETE ON land_estates BEGIN SELECT RAISE(ABORT, 'test failure'); END;").unwrap();
    let (subscriber, buffer) = crate::test_util::capture_logs();
    let _guard = tracing::subscriber::set_default(subscriber);
    let logged = || String::from_utf8(buffer.lock().unwrap().clone()).unwrap();
    assert!(auth.remove_estates(&[id]).is_err());
    assert!(!logged().contains("Estate removed"));
    conn.execute_batch("DROP TRIGGER reject_foreclosure;")
        .unwrap();
    auth.remove_estates(&[id]).unwrap();
    let logs = logged();
    let line = logs
        .lines()
        .find(|line| line.contains("Estate removed"))
        .unwrap();
    for field in [
        format!("estate_id={id}"),
        format!("account={account:?}"),
        "owner=\"Builder\"".into(),
        "foreclosed=true".into(),
        "missed=6".into(),
        "treasury=900".into(),
        "plots=1".into(),
        "chest_items=1".into(),
    ] {
        assert!(line.contains(&field), "{field}: {line}");
    }
}

#[tokio::test]
async fn foreclosure_preserves_nearby_estates_and_evacuates_house_occupants() {
    let (game, auth, path, _, character, _, _) = furnished_estate("foreclosure_neighbor").await;
    let mut house = game.housing_io.read_all_houses().await.unwrap().remove(0);
    let room = house
        .rooms
        .iter()
        .find(|room| {
            room.floor_level == 0 && room.room_type == onlinerpg_shared::housing::RoomType::Normal
        })
        .unwrap();
    game.players
        .write()
        .await
        .get_mut(&pid("Builder"))
        .unwrap()
        .position = Position {
        x: house.origin.x + room.local_x as f32 + 0.5,
        y: house.origin.y,
        z: house.origin.z + room.local_z as f32 + 0.5,
    };
    let mut rx = game.register_direct_channel(&pid("Builder")).await;
    let neighbor_account = auth.login_google("foreclosure-neighbor").unwrap();
    let neighbor = estate_owner(
        &game,
        &auth,
        &neighbor_account,
        "Neighbor",
        pos3(69.0, 5.0, 5.0),
        vec![bag_item(1, "land_deed", 1), bag_item(2, "storage_chest", 1)],
    )
    .await;
    claim_plot_at(&game, &auth, "Neighbor", 69.0, 5.0).await;
    game.place_estate_chest(&pid("Neighbor"), 2, pos3(70.5, 5.0, 5.5), 0.0, 0, &auth)
        .await;
    house.id = "neighbor-house".to_string();
    house.owner_id = neighbor.to_string();
    house.origin.x += 64.0;
    game.housing_io.write_house(&house).await.unwrap();
    game.passability_add_house(&house).await;
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.execute(
        "UPDATE land_estates SET missed=6 WHERE owner_id=?1",
        [character],
    )
    .unwrap();
    tokio::time::timeout(Duration::from_secs(10), game.tick_land_taxes(&auth))
        .await
        .unwrap();
    let messages = drain(&mut rx);
    assert!(messages
        .iter()
        .any(|message| matches!(message, ServerMessage::HouseRemoved { .. })));
    assert!(messages.iter().any(|message| matches!(message, ServerMessage::EstateChestVisibility { removed, .. } if !removed.is_empty())));
    assert_eq!(auth.homestead_plots(neighbor).unwrap().len(), 1);
    assert_eq!(
        game.housing_io.read_all_houses().await.unwrap()[0].id,
        house.id
    );
    assert_eq!(auth.load_estate_chests().unwrap()[0].owner_id, neighbor);
    assert!(game.passability_read().contains_key(&house.id));
    let player = game
        .players
        .read()
        .await
        .get(&pid("Builder"))
        .unwrap()
        .clone();
    assert!(
        player.position.dist_xz_sq(
            &crate::world_config::world_config()
                .spawn_position
                .position()
        ) < 0.01
    );
    assert_eq!(player.floor_level, 0);
}

#[tokio::test]
async fn character_deletion_impact_detects_empty_and_owned_assets() {
    let auth = make_test_auth("deletion_impact");
    let account = auth.login_google("impact-empty").unwrap();
    let plain = create_test_character(&auth, &account, "PlainOne");
    let empty_impact = auth
        .delete_character_with_impact(&account, plain.id)
        .unwrap();
    assert!(!empty_impact.had_family);
    assert!(!empty_impact.fences_affected);
    assert!(!empty_impact.chests_reassigned);

    let (game, auth, _path, account, builder, _house, chest) =
        furnished_estate("deletion_impact_heir").await;
    game.unregister_player_character(&pid("Builder")).await;
    let heir = create_test_character(&auth, &account, "Heir");
    auth.set_character_level(builder, 5);
    assert_eq!(
        game.change_character_deletion(&auth, &account, builder, Some("Builder"))
            .await
            .unwrap(),
        CharacterDeletionChange::Deleted
    );
    assert_eq!(
        game.estate_chests.read().await.get(chest).unwrap().owner_id,
        heir.id
    );
    let stored_fences = auth.load_fences().unwrap();
    assert_eq!(stored_fences.len(), 1);
    assert_eq!(stored_fences[0].owner_id, heir.id);
    assert_eq!(
        game.fences
            .read()
            .await
            .get(&stored_fences[0].edge)
            .unwrap()
            .owner_id,
        heir.id
    );
}
