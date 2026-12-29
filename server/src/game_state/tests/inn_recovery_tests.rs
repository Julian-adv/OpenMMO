// ---- Inn recovery: lost XP won back with soup and rest (doc/INN_RECOVERY.md)

use super::*;
use crate::game_state::meal::bedside_spot;
use crate::game_state::passability::region_of;
use onlinerpg_shared::furniture::FurniturePlacement;
use onlinerpg_shared::xp::{self, INN_SOUP, INN_SOUP_CAP_PERCENT};
use std::time::Duration;

const BED: u32 = 53;

/// The sick-room bed at the respawn point.
fn sick_bed() -> FurniturePlacement {
    let r = &crate::world_config::world_config().respawn;
    FurniturePlacement {
        id: BED,
        type_id: "rustic_bed".to_string(),
        x: r.x,
        y: r.y,
        z: r.z,
        rotation_deg: 180.0,
        floor_level: 1,
        open_doors: 0,
    }
}

/// One sick-room bed at the respawn point, plus `beside` in its region.
fn sick_room_with(game_state: &GameState, beside: &[FurniturePlacement]) -> Position {
    let bed = sick_bed();
    let at = Position {
        x: bed.x,
        y: bed.y,
        z: bed.z,
    };
    let (rx, rz) = region_of(at.x, at.z);
    let placements: Vec<_> = std::iter::once(bed).chain(beside.iter().cloned()).collect();
    game_state.sync_region_furniture(rx, rz, &placements);
    at
}

fn sick_room(game_state: &GameState) -> Position {
    sick_room_with(game_state, &[])
}

async fn add_at(game_state: &GameState, name: &str, at: Position, npc: bool) -> PlayerId {
    let mut p = make_player(name, at.x, at.z);
    p.position.y = at.y;
    p.floor_level = 1;
    p.is_official_npc = npc;
    let id = p.id;
    game_state.add_player(p).await;
    id
}

async fn xp_of(game_state: &GameState, id: &PlayerId) -> u64 {
    game_state.player_characters.read().await[id].0
}

/// `(banked, buff running)`.
async fn pending(game_state: &GameState, id: &PlayerId) -> (u64, bool) {
    let recovery = game_state.xp_recovery.read().await;
    (recovery[id].banked_xp, recovery[id].buff.is_some())
}

async fn wake_after_death(game_state: &GameState, guest: PlayerId, start: u64) -> u64 {
    game_state
        .register_player_character(&guest, start, attrs_with_cha(10), 0, Some(300))
        .await;
    game_state
        .register_xp_recovery(&guest, Default::default())
        .await;
    game_state.on_player_died(&guest, "a test").await;
    let after = xp_of(game_state, &guest).await;
    {
        let mut players = game_state.players.write().await;
        let p = players.get_mut(&guest).unwrap();
        p.health = p.max_health.max(1);
        p.last_combat_at = 0;
    }
    game_state.start_soup_clock(&guest).await;
    after
}

/// A guest who just died, back on their feet in the sick-room bed.
async fn fallen_guest(game_state: &GameState, at: Position) -> (PlayerId, u64, u64) {
    let guest = add_at(game_state, "guest", at, false).await;
    game_state
        .inventories
        .write()
        .await
        .insert(guest, PlayerInventory::default());
    let start = xp::xp_for_level(20) + 100_000;
    let after = wake_after_death(game_state, guest, start).await;
    game_state
        .set_player_interaction(&guest, Some("rustic_bed".to_string()), Some(BED))
        .await;
    (guest, start, after)
}

async fn served_meal(game_state: &GameState) -> u64 {
    *game_state.meals.read().await.keys().next().unwrap()
}

#[tokio::test]
async fn the_soup_buff_returns_sixty_percent_away_from_the_inn() {
    let game_state = make_test_game_state("inn_recovery_hour");
    let at = sick_room(&game_state);
    let (guest, start, after) = fallen_guest(&game_state, at).await;
    let lost = start - after;
    assert!(lost > 0);
    assert_eq!(pending(&game_state, &guest).await, (lost, false));

    // Nothing comes back before the soup.
    game_state.tick_xp_recovery(Duration::from_secs(60)).await;
    assert_eq!(xp_of(&game_state, &guest).await, after);

    let maid = add_at(&game_state, "miriel", at, true).await;
    game_state.serve_meal(&maid, BED, INN_SOUP).await;
    let meal_id = served_meal(&game_state).await;
    game_state.eat_meal(&guest, meal_id).await;
    assert_eq!(xp_of(&game_state, &guest).await, after);
    assert_eq!(pending(&game_state, &guest).await, (0, true));

    // The buff goes with the guest: away from the inn it still pays.
    game_state.set_player_interaction(&guest, None, None).await;
    game_state
        .players
        .write()
        .await
        .get_mut(&guest)
        .unwrap()
        .position
        .x += 200.0;
    for _ in 0..509 {
        game_state.tick_xp_recovery(Duration::from_secs(1)).await;
    }
    assert!(pending(&game_state, &guest).await.1);
    game_state.tick_xp_recovery(Duration::from_secs(1)).await;
    assert_eq!(
        xp_of(&game_state, &guest).await,
        after + xp::soup_recovered_by(lost, INN_SOUP_CAP_PERCENT)
    );
    assert_eq!(pending(&game_state, &guest).await, (0, false));
}

#[tokio::test]
async fn combat_ends_the_buff_and_keeps_what_was_paid() {
    let game_state = make_test_game_state("inn_recovery_combat");
    let at = sick_room(&game_state);
    let (guest, start, after) = fallen_guest(&game_state, at).await;
    let lost = start - after;
    let maid = add_at(&game_state, "miriel", at, true).await;
    game_state.serve_meal(&maid, BED, INN_SOUP).await;
    let meal_id = served_meal(&game_state).await;
    game_state.eat_meal(&guest, meal_id).await;

    game_state.tick_xp_recovery(Duration::from_secs(60)).await;
    game_state.tick_xp_recovery(Duration::from_secs(60)).await;
    let paid = xp::soup_recovered_by(lost, 16);
    assert_eq!(xp_of(&game_state, &guest).await, after + paid);

    tokio::time::sleep(Duration::from_millis(5)).await;
    game_state.mark_in_combat(&guest).await;
    game_state.tick_xp_recovery(Duration::from_secs(60)).await;
    assert_eq!(pending(&game_state, &guest).await, (0, false));
    game_state.tick_xp_recovery(Duration::from_secs(60)).await;
    assert_eq!(xp_of(&game_state, &guest).await, after + paid);
}

/// Soup eaten after the ten minutes, or after a fight, only feeds.
#[tokio::test]
async fn late_soup_or_a_fight_first_loses_the_bank() {
    let game_state = make_test_game_state("inn_recovery_window");
    let at = sick_room(&game_state);
    let (guest, _, after) = fallen_guest(&game_state, at).await;
    game_state
        .xp_recovery
        .write()
        .await
        .get_mut(&guest)
        .unwrap()
        .eat_by_ms = 1;
    let maid = add_at(&game_state, "miriel", at, true).await;
    game_state.serve_meal(&maid, BED, INN_SOUP).await;
    let meal_id = served_meal(&game_state).await;
    game_state.eat_meal(&guest, meal_id).await;
    assert!(!pending(&game_state, &guest).await.1);
    game_state.tick_xp_recovery(Duration::from_secs(1)).await;
    assert_eq!(pending(&game_state, &guest).await, (0, false));
    assert_eq!(xp_of(&game_state, &guest).await, after);

    let game_state = make_test_game_state("inn_recovery_fight_first");
    let at = sick_room(&game_state);
    let (guest, _, _) = fallen_guest(&game_state, at).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    game_state.mark_in_combat(&guest).await;
    game_state.tick_xp_recovery(Duration::from_secs(1)).await;
    assert_eq!(pending(&game_state, &guest).await, (0, false));
}

/// However the player got back on their feet, the ten minutes start.
#[tokio::test]
async fn the_soup_clock_starts_for_anyone_alive_with_a_bank() {
    let game_state = make_test_game_state("inn_recovery_clock");
    let at = sick_room(&game_state);
    let guest = add_at(&game_state, "guest", at, false).await;
    game_state
        .register_xp_recovery(
            &guest,
            crate::auth::XpRecoverySave {
                banked_xp: 100,
                ..Default::default()
            },
        )
        .await;
    game_state.tick_xp_recovery(Duration::from_secs(1)).await;
    let eat_by = game_state.xp_recovery.read().await[&guest].eat_by_ms;
    assert!(eat_by > GameState::now_ms());
}

#[tokio::test]
async fn other_dishes_and_npcs_restore_nothing() {
    let game_state = make_test_game_state("inn_recovery_dish");
    let at = sick_room(&game_state);
    let (guest, _, after) = fallen_guest(&game_state, at).await;
    let maid = add_at(&game_state, "miriel", at, true).await;
    game_state.serve_meal(&maid, BED, "chicken_rice").await;
    let meal_id = served_meal(&game_state).await;
    game_state.eat_meal(&guest, meal_id).await;
    assert_eq!(xp_of(&game_state, &guest).await, after);
    assert!(pending(&game_state, &guest).await.0 > 0);

    // Official NPCs are never registered, so a death banks nothing.
    assert!(!game_state.xp_recovery.read().await.contains_key(&maid));
}

#[tokio::test]
async fn lying_down_in_a_sick_room_bed_calls_the_maid_downstairs() {
    let game_state = make_test_game_state("inn_recovery_call");
    let at = sick_room(&game_state);
    let mut maid = make_player("cocoly", at.x, at.z);
    maid.is_official_npc = true;
    maid.class = CharacterClass::Maid;
    let maid_id = maid.id;
    game_state.add_player(maid).await;
    let mut maid_rx = game_state.register_direct_channel(&maid_id).await;

    let guest = add_at(&game_state, "guest", at, false).await;
    game_state
        .register_xp_recovery(
            &guest,
            crate::auth::XpRecoverySave {
                banked_xp: 100,
                ..Default::default()
            },
        )
        .await;
    game_state
        .set_player_interaction(&guest, Some("rustic_bed".to_string()), Some(BED))
        .await;

    let calls = drain(&mut maid_rx)
        .into_iter()
        .filter(|message| {
            matches!(message, ServerMessage::SickBedGuest { player_id, bed_id, .. }
                if *player_id == guest && *bed_id == BED)
        })
        .count();
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn maids_are_called_again_until_the_owed_soup_is_at_the_bed() {
    let game_state = make_test_game_state("inn_recovery_recall");
    let at = sick_room(&game_state);
    let (guest, _, _) = fallen_guest(&game_state, at).await;
    let maid_id = add_at(&game_state, "cocoly", at, true).await;
    game_state
        .players
        .write()
        .await
        .get_mut(&maid_id)
        .unwrap()
        .class = CharacterClass::Maid;
    let mut maid_rx = game_state.register_direct_channel(&maid_id).await;
    let calls = |rx: &mut DirectRx| {
        drain(rx)
            .into_iter()
            .filter(|m| matches!(m, ServerMessage::SickBedGuest { player_id, .. } if *player_id == guest))
            .count()
    };

    game_state.tick_sickbed_calls().await;
    assert_eq!(calls(&mut maid_rx), 1);

    game_state.serve_meal(&maid_id, BED, INN_SOUP).await;
    game_state.tick_sickbed_calls().await;
    assert_eq!(calls(&mut maid_rx), 0, "a bowl is waiting");

    let meal_id = served_meal(&game_state).await;
    game_state.eat_meal(&guest, meal_id).await;
    game_state.tick_sickbed_calls().await;
    assert_eq!(calls(&mut maid_rx), 0, "nothing owed");
}

/// A nightstand at the head of the bed, as placed in the inn, takes the bowl.
#[tokio::test]
async fn the_soup_goes_on_the_nightstand_at_the_head_of_the_bed() {
    let game_state = make_test_game_state("inn_recovery_nightstand");
    let bed = sick_bed();
    let stand = FurniturePlacement {
        id: 166,
        type_id: onlinerpg_shared::meal::NIGHTSTAND.to_string(),
        x: bed.x + 0.71,
        z: bed.z + 1.84,
        ..bed.clone()
    };
    let at = sick_room_with(&game_state, std::slice::from_ref(&stand));
    let (guest, _, _) = fallen_guest(&game_state, at).await;
    let maid = add_at(&game_state, "miriel", at, true).await;
    game_state.serve_meal(&maid, BED, INN_SOUP).await;

    let meals = game_state.meals.read().await;
    let bowl = &meals.values().next().unwrap().meal;
    assert_eq!(bowl.for_player, guest);
    assert_eq!(bowl.position, bedside_spot(&bed, Some(&stand)).0);
}

#[tokio::test]
async fn soup_keeps_the_pre_death_level_and_paid_share_across_login() {
    let game = make_test_game_state("soup_reload");
    let (auth, _) = crate::test_util::temp_auth("soup_reload");
    let account = auth.login_google("soup_reload").unwrap();
    let record = create_test_character(&auth, &account, "Aster");
    let guest = add_at(&game, "Aster", sick_room(&game), false).await;
    let start = xp::xp_for_level(20);
    let after = wake_after_death(&game, guest, start).await;
    assert_eq!(xp::level_from_xp(after), 19);
    game.start_soup_buff(&guest, 60).await;
    game.tick_xp_recovery(Duration::from_secs(17)).await;
    let save = game.get_player_save_data(&guest).await.unwrap();
    assert_eq!(save.xp_recovery.death_level, 20);
    assert_eq!(save.xp_recovery.buff_percent, 2);
    auth.save_batch(&[save], &[], &[], &[], None).unwrap();
    let saved = auth
        .get_character_for_account(&account, record.id)
        .unwrap()
        .xp_recovery;
    let mut rx = game.register_direct_channel(&guest).await;
    game.register_xp_recovery(&guest, saved).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::XpRecoveryUpdate {
            buff_secs_left: 493,
            ..
        }
    )));
    game.set_player_interaction(&guest, Some("rustic_bed".into()), Some(BED))
        .await;
    game.tick_xp_recovery(Duration::from_secs(1)).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::XpRecoveryUpdate {
            buff_secs_left: 410,
            ..
        }
    )));
    for _ in 0..410 {
        game.tick_xp_recovery(Duration::from_secs(1)).await;
    }
    assert_eq!(
        xp_of(&game, &guest).await,
        after + xp::soup_recovered_by(start - after, 60)
    );
    assert_eq!(pending(&game, &guest).await, (0, false));
}

#[tokio::test]
async fn estate_soup_keeps_its_speed_across_login_and_bed_changes() {
    let game = make_test_game_state("estate_soup");
    let guest = add_at(&game, "Aster", sick_room(&game), false).await;
    let start = xp::xp_for_level(42);
    let after = wake_after_death(&game, guest, start).await;
    let mut rx = game.register_direct_channel(&guest).await;
    let cap = game
        .soup_cap_percent(onlinerpg_shared::maid::MAID_SOUP)
        .unwrap();
    game.start_soup_buff(&guest, cap).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::XpRecoveryUpdate {
            buff_secs_left: 2600,
            buff_xp_left: 126_750,
            ..
        }
    )));
    game.tick_xp_recovery(Duration::from_secs(40)).await;
    assert_eq!(xp_of(&game, &guest).await, after + 1950);
    let save = game.get_player_save_data(&guest).await.unwrap();
    game.register_xp_recovery(&guest, save.xp_recovery).await;
    game.set_player_interaction(&guest, Some("rustic_bed".into()), Some(BED))
        .await;
    game.tick_xp_recovery(Duration::from_secs(1)).await;
    assert!(drain(&mut rx).iter().any(|m| matches!(
        m,
        ServerMessage::XpRecoveryUpdate {
            buff_secs_left: 2133,
            buff_xp_left: 124_800,
            ..
        }
    )));
}
