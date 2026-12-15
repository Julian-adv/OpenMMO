// ---- War-horn estate defenses ----------------------------------------------

use super::*;
use onlinerpg_shared::world::GameDateTime;

const SUMMONER: (f32, f32) = (16.0, 15.0);
const BANNER: (f32, f32) = (16.0, 16.0);

fn night() -> GameDateTime {
    GameDateTime {
        year: 217,
        month: 1,
        day: 10,
        hour: 0,
        minute: 0,
    }
}

fn next_night() -> GameDateTime {
    GameDateTime {
        day: night().day + 1,
        ..night()
    }
}

fn noon() -> GameDateTime {
    GameDateTime {
        hour: 12,
        ..night()
    }
}

async fn lord(name: &str) -> (GameState, crate::auth::AuthService, DirectRx) {
    let game = make_flat_world_game_state(name);
    let auth = make_test_auth(name);
    let account = auth.login_google(name).unwrap();
    estate_owner(
        &game,
        &auth,
        &account,
        "Lord",
        pos3(SUMMONER.0, 5.0, SUMMONER.1),
        vec![bag_item(1, "land_deed", 1), bag_item(2, "war_horn_1", 2)],
    )
    .await;
    claim_plot_at(&game, &auth, "Lord", BANNER.0, BANNER.1).await;
    assert_eq!(auth.owned_land_plots().unwrap().len(), 1);
    game.debug_set_datetime(&night());
    let rx = game.register_direct_channel(&pid("Lord")).await;
    (game, auth, rx)
}

async fn horns(game: &GameState) -> u32 {
    bag_count(game, &pid("Lord"), "war_horn_1").await
}

async fn raiders(game: &GameState) -> Vec<crate::types::Monster> {
    game.monsters
        .read()
        .await
        .values()
        .filter(|m| m.lifecycle == MonsterLifecycle::EstateDefense && m.state != MonsterState::Dead)
        .cloned()
        .collect()
}

async fn tick(game: &GameState, auth: &crate::auth::AuthService, times: u32) {
    for _ in 0..times {
        game.tick_estate_defenses(auth).await;
    }
}

async fn slay_raiders_as(game: &GameState, auth: &crate::auth::AuthService, name: &str) -> bool {
    let alive = raiders(game).await;
    if alive.is_empty() {
        return false;
    }
    for raider in alive {
        game.damage_monster(
            &pid(name),
            name,
            super::super::combat::StruckMonster {
                monster_id: &raider.id,
                monster_type: &raider.monster_type,
                position: raider.position,
                floor_level: 0,
                level_override: raider.level_override,
            },
            raider.health,
            std::time::Duration::ZERO,
            Some(auth),
        )
        .await;
    }
    true
}

async fn slay_raiders(game: &GameState, auth: &crate::auth::AuthService) {
    slay_raiders_as(game, auth, "Lord").await;
}

async fn banner_loot_counts(game: &GameState, owner: &str, ids: &[&str]) -> Vec<usize> {
    let banner = pos3(BANNER.0, 0.0, BANNER.1);
    let claimed = Some(pid(owner));
    let ground = game.ground_items.read().await;
    ids.iter()
        .map(|id| {
            ground
                .values()
                .filter(|g| {
                    g.item.item_def_id == *id
                        && g.item.claimed_by == claimed
                        && g.item.position.dist_xz_sq(&banner) < 4.0 * 4.0
                })
                .count()
        })
        .collect()
}

fn notices(rx: &mut DirectRx) -> Vec<String> {
    drain(rx)
        .into_iter()
        .filter_map(|m| match m {
            ServerMessage::SystemMessage {
                localization: Some(l),
                ..
            } => Some(l.code),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_refused_horn_stays_in_the_bag() {
    let (game, auth, mut rx) = lord("defense_refused").await;
    game.debug_set_datetime(&noon());
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 2);
    assert!(notices(&mut rx).contains(&"server.estateDefense.notNight".to_string()));

    game.debug_set_datetime(&night());
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .position = pos3(80.0, 5.0, 80.0);
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 2);
    let codes = notices(&mut rx);
    assert!(
        codes.contains(&"server.estateDefense.notOwnEstate".to_string()),
        "{codes:?}"
    );
    for (z, rotation) in [(31.5, 0.0), (32.5, std::f32::consts::PI)] {
        game.teleport_player(&pid("Lord"), pos3(16.0, 5.0, z), rotation, 0)
            .await;
        game.blow_war_horn(&pid("Lord"), 2, &auth).await;
        assert!(notices(&mut rx).contains(&"server.estateDefense.notOwnEstate".to_string()));
        assert_eq!(horns(&game).await, 2);
    }
    assert!(raiders(&game).await.is_empty());
}

#[tokio::test]
async fn a_horn_blast_reaches_the_summoner_and_nearby_players_once() {
    let (game, auth, mut summoner) = lord("defense_blast").await;
    game.add_player(make_player("Neighbor", BANNER.0 + 5.0, BANNER.1))
        .await;
    let mut neighbor = game.register_direct_channel(&pid("Neighbor")).await;
    let blasts = |rx: &mut DirectRx| {
        drain(rx)
            .into_iter()
            .filter(|msg| {
                matches!(msg,
                    ServerMessage::WarHornBlown { player_id, position }
                    if *player_id == pid("Lord") && (position.x, position.z) == SUMMONER
                )
            })
            .count()
    };
    for (time, expected) in [(noon(), 0), (night(), 1), (night(), 0)] {
        game.debug_set_datetime(&time);
        game.blow_war_horn(&pid("Lord"), 2, &auth).await;
        assert_eq!(blasts(&mut summoner), expected);
        assert_eq!(blasts(&mut neighbor), expected);
    }
}

#[tokio::test]
async fn holding_the_banner_through_five_waves_pays_the_defender() {
    let (game, auth, mut rx) = lord("defense_held").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 1);
    assert!(game.in_estate_defense_circle(BANNER.0 + 5.0, BANNER.1));
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 1, "one defense per estate");
    assert!(
        notices(&mut rx).contains(&"server.estateDefense.busy".to_string()),
        "active defense reports busy, not alreadyTonight"
    );

    tick(&game, &auth, 32).await;
    let first = raiders(&game).await;
    assert_eq!(first.len(), 6);
    for raider in &first {
        let banner = pos3(BANNER.0, 5.0, BANNER.1);
        assert!((raider.position.dist_xz_sq(&banner).sqrt() - 10.0).abs() < 0.5);
        assert!(raider.siege.is_some());
    }
    assert!(game.is_defending(&pid("Lord")));

    let mut killed = 0;
    for _ in 0..400 {
        slay_raiders(&game, &auth).await;
        killed = killed.max(1);
        tick(&game, &auth, 1).await;
        if !game.in_estate_defense_circle(BANNER.0, BANNER.1) {
            break;
        }
    }
    assert!(killed > 0);
    assert!(!game.in_estate_defense_circle(BANNER.0, BANNER.1));
    let codes = notices(&mut rx);
    assert!(
        codes.contains(&"server.estateDefense.held".to_string()),
        "{codes:?}"
    );
    assert!(codes.contains(&"server.estateDefense.waveAll".to_string()));

    tokio::time::sleep(std::time::Duration::from_millis(1900)).await;
    assert_eq!(
        banner_loot_counts(
            &game,
            "Lord",
            &[
                "healing_potion",
                "defense_purse_1",
                "leather_armor",
                "iron_sword",
            ],
        )
        .await,
        vec![5, 5, 1, 1]
    );
    assert_eq!(bag_count(&game, &pid("Lord"), "trophy_orc_axes").await, 1);
    let trophy = trophy_id(&game).await;
    let record = auth.estate_trophy(trophy).unwrap().expect("trophy record");
    assert_eq!(record.summoner, "Lord");
    assert_eq!(record.defenders, vec!["Lord".to_string()]);
    assert_eq!(record.defended_on.day, night().day);
    let character = game.character_id_of(&pid("Lord")).await.unwrap();
    assert!(auth
        .load_titles(character)
        .unwrap()
        .0
        .contains(&"estate_defender_1".to_string()));
}

fn last_status(
    messages: &[ServerMessage],
) -> Option<&onlinerpg_shared::messages::EstateDefenseState> {
    messages.iter().rev().find_map(|m| match m {
        ServerMessage::EstateDefenseStatus { state } => Some(state),
        _ => None,
    })
}

fn banner_hp(messages: &[ServerMessage]) -> Option<u8> {
    last_status(messages).map(|state| state.banner_hp)
}

#[tokio::test]
async fn a_raider_by_the_banner_with_nobody_to_fight_strikes_it() {
    let (game, auth, mut rx) = lord("defense_banner_struck").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .position = pos3(BANNER.0 + 20.0, 5.0, BANNER.1);
    let raider = raiders(&game).await.remove(0);
    game.monsters
        .write()
        .await
        .get_mut(&raider.id)
        .unwrap()
        .position = pos3(BANNER.0 + 1.0, 5.0, BANNER.1);
    drain(&mut rx);
    for _ in 0..10 {
        game.tick_monster_ai_by(200.0).await;
    }
    let swung = drain(&mut rx);
    assert!(swung.iter().any(|m| matches!(m,
        ServerMessage::MonsterSwung { monster_id, .. } if *monster_id == raider.id
    )));
    assert_eq!(
        banner_hp(&swung),
        None,
        "the blow lands at the impact frame"
    );
    assert_eq!(
        game.monsters.read().await.get(&raider.id).map(|m| m.state),
        Some(MonsterState::Attack)
    );
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
    let hp = banner_hp(&drain(&mut rx)).expect("the blow landed");
    assert!(hp < 30, "{hp}");
    assert_eq!(raiders(&game).await.len(), 6, "it stays to strike again");
}

#[tokio::test]
async fn a_raider_marches_with_nobody_near() {
    let (game, auth, _rx) = lord("defense_far_side").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .position = pos3(BANNER.0 + 40.0, 5.0, BANNER.1);
    let raider = raiders(&game).await.remove(0);
    let start = pos3(BANNER.0 - 8.0, 5.0, BANNER.1 + 6.0);
    game.monsters
        .write()
        .await
        .get_mut(&raider.id)
        .unwrap()
        .position = start;
    for _ in 0..20 {
        game.tick_monster_ai_by(200.0).await;
    }
    let banner = pos3(BANNER.0, 5.0, BANNER.1);
    let now = game.monsters.read().await.get(&raider.id).unwrap().position;
    assert!(
        now.dist_xz_sq(&banner) < start.dist_xz_sq(&banner) - 1.0,
        "far from everyone, it still walks on the banner: {now:?}"
    );
}

#[tokio::test]
async fn a_wiped_defense_disgraces_the_lord() {
    let (game, auth, mut rx) = lord("defense_wiped").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 0;
    tick(&game, &auth, 10).await;
    tokio::time::sleep(std::time::Duration::from_millis(3500)).await;
    assert!(raiders(&game).await.is_empty());
    assert!(!game.in_estate_defense_circle(BANNER.0, BANNER.1));
    let codes = notices(&mut rx);
    assert!(
        codes.contains(&"server.estateDefense.wiped".to_string()),
        "{codes:?}"
    );
    assert!(codes.contains(&"server.estateDefense.disgraced".to_string()));
    assert_eq!(bag_count(&game, &pid("Lord"), "trophy_orc_axes").await, 0);
    let shown = game
        .players
        .read()
        .await
        .get(&pid("Lord"))
        .and_then(|p| p.title.clone());
    assert_eq!(shown.as_deref(), Some("estate_disgrace"));
    let character = game.character_id_of(&pid("Lord")).await.unwrap();
    assert!(auth
        .active_disgraces(crate::auth::unix_now())
        .unwrap()
        .characters
        .contains_key(&character));
}

#[tokio::test]
async fn holding_the_banner_washes_a_disgrace_away() {
    let (game, auth, mut rx) = lord("defense_redeemed").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 0;
    tick(&game, &auth, 10).await;
    let character = game.character_id_of(&pid("Lord")).await.unwrap();
    let disgraced = |auth: &crate::auth::AuthService| {
        auth.active_disgraces(crate::auth::unix_now())
            .unwrap()
            .characters
            .contains_key(&character)
    };
    assert!(disgraced(&auth));
    drain(&mut rx);

    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 100;
    game.debug_set_datetime(&next_night());
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    for _ in 0..600 {
        slay_raiders(&game, &auth).await;
        tick(&game, &auth, 1).await;
        if !game.in_estate_defense_circle(BANNER.0, BANNER.1) {
            break;
        }
    }
    let codes = notices(&mut rx);
    assert!(
        codes.contains(&"server.estateDefense.disgraceLifted".to_string()),
        "{codes:?}"
    );
    assert!(!disgraced(&auth));
    let shown = game
        .players
        .read()
        .await
        .get(&pid("Lord"))
        .and_then(|p| p.title.clone());
    assert_ne!(shown.as_deref(), Some("estate_disgrace"));
}

#[tokio::test]
async fn raiders_march_on_the_banner() {
    let (game, auth, _rx) = lord("defense_march").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    let banner = pos3(BANNER.0, 5.0, BANNER.1);
    for _ in 0..40 {
        game.tick_monster_ai_by(200.0).await;
    }
    let closest = raiders(&game)
        .await
        .iter()
        .map(|m| m.position.dist_xz_sq(&banner).sqrt())
        .fold(f32::MAX, f32::min);
    assert!(
        closest < 8.0,
        "closest raider {closest:.1} m from the banner"
    );
}

#[tokio::test]
async fn a_practice_defense_needs_no_horn_and_leaves_no_disgrace() {
    let (game, auth, mut rx) = lord("defense_practice").await;
    game.debug_set_datetime(&noon());
    game.teleport_player(
        &pid("Lord"),
        pos3(80.0, 5.0, 80.0),
        std::f32::consts::FRAC_PI_2,
        0,
    )
    .await;
    let reply = game
        .practice_defense_command(&pid("Lord"), "2")
        .await
        .unwrap();
    assert!(reply.contains("defense_2"));
    assert!(drain(&mut rx).iter().any(|msg| matches!(msg,
        ServerMessage::EstateDefenseStatus { state } if (state.banner.x, state.banner.z) == (81.0, 80.0)
    )));
    assert_eq!(horns(&game).await, 2);
    tick(&game, &auth, 32).await;
    assert_eq!(raiders(&game).await.len(), 6);
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 0;
    tick(&game, &auth, 10).await;
    let vanished = drain(&mut rx).into_iter().find_map(|m| match m {
        ServerMessage::EstateDefenseEnded { vanished, .. } => Some(vanished.len()),
        _ => None,
    });
    assert_eq!(vanished, Some(6), "the survivors fade in pillars");
    assert!(
        raiders(&game)
            .await
            .iter()
            .all(|m| m.state == MonsterState::Idle && m.siege.as_ref().is_some_and(|s| s.withdrawn)),
        "they stand still through the defeat"
    );
    tokio::time::sleep(std::time::Duration::from_millis(3500)).await;
    assert!(raiders(&game).await.is_empty());
    let character = game.character_id_of(&pid("Lord")).await.unwrap();
    assert!(!auth
        .active_disgraces(crate::auth::unix_now())
        .unwrap()
        .characters
        .contains_key(&character));
}

async fn trophy_id(game: &GameState) -> u64 {
    game.inventories.read().await[&pid("Lord")]
        .bag
        .iter()
        .find(|item| item.item_def_id == "trophy_orc_axes")
        .map(|item| item.instance_id)
        .expect("trophy in the bag")
}

#[tokio::test]
async fn a_trophy_keeps_its_id_through_a_save_and_the_wall() {
    let (game, auth, _rx) = lord("defense_trophy_id").await;
    game.award_item(&pid("Lord"), "trophy_orc_axes").await;
    let id = trophy_id(&game).await;
    let character = game.character_id_of(&pid("Lord")).await.unwrap();

    game.mark_inventory_dirty(&pid("Lord")).await;
    game.flush_dirty_saves(&auth).await;
    game.load_player_inventory(&pid("Lord"), character, &auth)
        .await;
    assert_eq!(trophy_id(&game).await, id, "reloaded from the database");

    let spot = pos3(BANNER.0 + 2.0, 5.0, BANNER.1);
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .position = spot;
    game.place_estate_chest(&pid("Lord"), id, spot, 0.0, 0, &auth)
        .await;
    let placed = auth
        .load_estate_chests()
        .unwrap()
        .into_iter()
        .find(|chest| chest.item_def_id == "trophy_orc_axes")
        .expect("trophy on the wall");
    assert_eq!(placed.item_id, Some(id));
    assert_eq!(bag_count(&game, &pid("Lord"), "trophy_orc_axes").await, 0);

    game.recover_estate_chest(&pid("Lord"), placed.id, &auth)
        .await;
    assert_eq!(trophy_id(&game).await, id, "taken down again");

    game.drop_items(
        &pid("Lord"),
        vec![onlinerpg_shared::messages::BagLineItem {
            instance_id: id,
            qty: 1,
        }],
    )
    .await;
    assert!(
        game.ground_items.read().await.contains_key(&id),
        "on the ground"
    );
    game.pickup_item(&pid("Lord"), id).await;
    assert_eq!(trophy_id(&game).await, id, "picked up again");
}

#[tokio::test]
async fn clearing_a_wave_early_starts_the_next_after_ten_seconds() {
    let (game, auth, mut rx) = lord("defense_early_wave").await;
    let wave_announced = |rx: &mut DirectRx| {
        notices(rx)
            .iter()
            .any(|code| code.starts_with("server.estateDefense.wave."))
    };
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;
    assert_eq!(raiders(&game).await.len(), 6);
    drain(&mut rx);

    slay_raiders(&game, &auth).await;
    tick(&game, &auth, 1).await;
    assert_eq!(
        last_status(&drain(&mut rx)).and_then(|s| s.next_wave_in_ms),
        Some(10_000)
    );

    tick(&game, &auth, 9).await;
    assert!(raiders(&game).await.is_empty());
    assert!(notices(&mut rx).is_empty());

    tick(&game, &auth, 1).await;
    assert!(wave_announced(&mut rx));
    tick(&game, &auth, 2).await;
    assert_eq!(raiders(&game).await.len(), 6);

    // Clearing Wave 2 with fewer than 10s left must not delay Wave 3.
    tick(&game, &auth, 72).await;
    drain(&mut rx);
    slay_raiders(&game, &auth).await;
    tick(&game, &auth, 1).await;
    assert!(
        last_status(&drain(&mut rx)).is_none(),
        "no reschedule when fewer than 10s remain"
    );
    tick(&game, &auth, 5).await;
    assert!(wave_announced(&mut rx));
}

#[tokio::test]
async fn an_estate_may_defend_only_once_per_night() {
    let (game, auth, mut rx) = lord("defense_nightly").await;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 1);
    tick(&game, &auth, 32).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 0;
    tick(&game, &auth, 10).await;
    assert!(!game.in_estate_defense_circle(BANNER.0, BANNER.1));
    drain(&mut rx);

    game.players
        .write()
        .await
        .get_mut(&pid("Lord"))
        .unwrap()
        .health = 100;
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 1, "second horn same night stays in bag");
    assert!(
        notices(&mut rx).contains(&"server.estateDefense.alreadyTonight".to_string()),
        "refused on the same night even after a loss"
    );

    game.debug_set_datetime(&next_night());
    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    assert_eq!(horns(&game).await, 0, "next night accepts the horn");
    assert!(game.in_estate_defense_circle(BANNER.0, BANNER.1));
}

#[tokio::test(start_paused = true)]
async fn a_party_shares_one_chest_while_both_defenders_keep_credit() {
    let (game, auth, _rx) = lord("defense_party_chest").await;
    let ally_account = auth.login_google("defense_party_chest_ally").unwrap();
    estate_owner(
        &game,
        &auth,
        &ally_account,
        "Ally",
        pos3(BANNER.0 + 1.0, 5.0, BANNER.1),
        vec![],
    )
    .await;
    game.invite_to_party(&pid("Lord"), "Ally").await;
    game.respond_to_party_invite(&pid("Ally"), &pid("Lord"), true)
        .await;

    game.blow_war_horn(&pid("Lord"), 2, &auth).await;
    tick(&game, &auth, 32).await;

    let mut turn = 0usize;
    for _ in 0..400 {
        let slayer = if turn.is_multiple_of(2) {
            "Lord"
        } else {
            "Ally"
        };
        if slay_raiders_as(&game, &auth, slayer).await {
            turn += 1;
        }
        tick(&game, &auth, 1).await;
        if !game.in_estate_defense_circle(BANNER.0, BANNER.1) {
            break;
        }
    }
    assert!(!game.in_estate_defense_circle(BANNER.0, BANNER.1));

    tokio::time::sleep(std::time::Duration::from_millis(1900)).await;
    assert_eq!(
        banner_loot_counts(&game, "Lord", &["healing_potion", "defense_purse_1"]).await,
        vec![5, 5],
        "one shared chest claimed by the summoner, not doubled per defender"
    );

    let trophy = trophy_id(&game).await;
    let record = auth.estate_trophy(trophy).unwrap().expect("trophy record");
    assert_eq!(record.defenders.len(), 2);
    assert!(record.defenders.contains(&"Lord".to_string()));
    assert!(record.defenders.contains(&"Ally".to_string()));
    for name in ["Lord", "Ally"] {
        let character = game.character_id_of(&pid(name)).await.unwrap();
        assert!(auth
            .load_titles(character)
            .unwrap()
            .0
            .contains(&"estate_defender_1".to_string()));
    }
}
