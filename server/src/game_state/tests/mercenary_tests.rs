use super::*;
use onlinerpg_shared::mercenary::{base_hourly_rate, office_fee, rate_band, MercenaryStance};

const OFFICE: Position = Position {
    x: 10.0,
    y: 0.0,
    z: 10.0,
};

#[allow(clippy::too_many_arguments)]
async fn spawn_actor(
    game: &GameState,
    auth: &crate::auth::AuthService,
    db: &rusqlite::Connection,
    account: &str,
    name: &str,
    level: u32,
    gold: i64,
    official: bool,
) -> (PlayerId, DirectRx) {
    let character = create_test_character(auth, account, name);
    let player_id = PlayerId::of_character(character.id);
    let mut player = make_player(name, OFFICE.x, OFFICE.z);
    player.id = player_id;
    player.level = level;
    player.is_official_npc = official;
    let rx = game.register_direct_channel(&player_id).await;
    game.add_player(player).await;
    game.register_player_character(
        &player_id,
        onlinerpg_shared::xp::xp_for_level(level),
        attrs_with_cha(12),
        gold,
        None,
    )
    .await;
    game.inventories
        .write()
        .await
        .insert(player_id, PlayerInventory::default());
    db.execute(
        "UPDATE characters SET level=?2, gold=?3 WHERE id=?1",
        rusqlite::params![character.id, level, gold],
    )
    .unwrap();
    (player_id, rx)
}

#[tokio::test]
async fn official_mercenary_hire_joins_party_and_attributes_loot_to_employer() {
    let game = make_test_game_state("merc_official");
    let (auth, path) = make_test_auth_with_path("merc_official");
    let db = rusqlite::Connection::open(path).unwrap();
    let mgr_acc = auth.login_google("merc-mgr-1").unwrap();
    let emp_acc = auth.login_google("merc-emp-1").unwrap();
    let willem_acc = auth.login_google("merc-willem-1").unwrap();

    let (mgr, _mgr_rx) = spawn_actor(&game, &auth, &db, &mgr_acc, "Hortensia", 1, 0, true).await;
    let (emp, mut emp_rx) = spawn_actor(&game, &auth, &db, &emp_acc, "Hero", 1, 0, false).await;
    let (willem, mut willem_rx) =
        spawn_actor(&game, &auth, &db, &willem_acc, "Willem", 15, 0, true).await;

    let cora_acc = auth.login_google("merc-cora-1").unwrap();
    let (cora, _) = spawn_actor(&game, &auth, &db, &cora_acc, "Cora", 25, 0, true).await;
    game.mercenary_offer(&emp, &mgr, cora.character_id(), &auth)
        .await;
    assert!(auth.first_official_hire(emp.character_id()).unwrap());

    game.mercenary_offer(&emp, &mgr, willem.character_id(), &auth)
        .await;

    assert_eq!(auth.active_mercenary_contracts().unwrap()[0].escrow, 0);
    assert_eq!(game.player_gold.read().await.get(&emp).copied(), Some(0));
    assert_eq!(game.mercenary_employer_of(&willem), Some(emp));
    assert_eq!(game.other_party_member_ids(&emp).await, vec![willem]);

    let mut saw_posting = false;
    while let Ok(msg) = willem_rx.try_recv() {
        if let ServerMessage::MercenaryPosting { posting: Some(p) } = msg {
            assert_eq!(p.employer_id, emp);
            assert_eq!(p.stance, MercenaryStance::Guard);
            saw_posting = true;
        }
    }
    assert!(
        saw_posting,
        "official mercenary should receive MercenaryPosting"
    );

    let mut contract_id = None;
    while let Ok(msg) = emp_rx.try_recv() {
        if let ServerMessage::MercenaryDuty { duty: Some(d) } = msg {
            assert!(d.as_employer);
            contract_id = Some(d.contract_id);
        }
    }
    let cid = contract_id.expect("employer should receive MercenaryDuty");

    game.mercenary_set_stance(&emp, cid, MercenaryStance::Aggressive)
        .await;
    let mut saw_aggressive = false;
    while let Ok(msg) = willem_rx.try_recv() {
        if let ServerMessage::MercenaryPosting { posting: Some(p) } = msg {
            if p.stance == MercenaryStance::Aggressive {
                saw_aggressive = true;
            }
        }
    }
    assert!(saw_aggressive);

    for floor in [-1, -2, -1, 0] {
        game.teleport_player(&emp, OFFICE, 0.0, floor).await;
        let mut reported = None;
        while let Ok(msg) = willem_rx.try_recv() {
            if let ServerMessage::PartyPositions { members } = msg {
                reported = members.iter().find(|m| m.id == emp).map(|m| m.floor_level);
            }
        }
        assert_eq!(reported, Some(floor), "before the next party tick");
    }

    game.mark_official_mercenary_died(&willem);
    game.tick_mercenaries(&auth).await;
    assert_eq!(game.mercenary_employer_of(&willem), None);
    assert_eq!(game.player_gold.read().await.get(&emp).copied(), Some(0));
    assert!(game.other_party_member_ids(&emp).await.is_empty());
    let other = create_test_character(&auth, &emp_acc, "Other");
    assert!(!auth.first_official_hire(other.id).unwrap());
    let roster = auth
        .mercenary_roster_data(&["Willem".into()], other.id)
        .unwrap();
    assert_eq!(roster.officials[0].hourly_rate, 5_000);
}

#[tokio::test]
async fn level_cap_and_player_mercenary_escrow_settlement() {
    let game = make_test_game_state("merc_player");
    let (auth, path) = make_test_auth_with_path("merc_player");
    let db = rusqlite::Connection::open(path).unwrap();
    let mgr_acc = auth.login_google("merc-mgr-2").unwrap();
    let emp_acc = auth.login_google("merc-emp-2").unwrap();
    let merc_acc = auth.login_google("merc-app-2").unwrap();
    let high_acc = auth.login_google("merc-high-2").unwrap();

    let (mgr, _) = spawn_actor(&game, &auth, &db, &mgr_acc, "Hortensia", 1, 0, true).await;
    let (emp, _) = spawn_actor(&game, &auth, &db, &emp_acc, "Rookie", 5, 200_000, false).await;
    let (merc, mut merc_rx) =
        spawn_actor(&game, &auth, &db, &merc_acc, "Blade", 10, 0, false).await;
    let (high, _) = spawn_actor(&game, &auth, &db, &high_acc, "Veteran", 30, 0, false).await;

    let (min_r, max_r) = rate_band(10);
    game.mercenary_apply(&merc, &mgr, max_r + 50_000, "Fast sword", &auth)
        .await;
    let (stored_rate, _) = auth
        .mercenary_listing(merc.character_id())
        .unwrap()
        .unwrap();
    assert_eq!(stored_rate, max_r);
    assert!(min_r < max_r);

    game.mercenary_apply(&high, &mgr, base_hourly_rate(30), "Veteran", &auth)
        .await;
    game.mercenary_offer(&emp, &mgr, high.character_id(), &auth)
        .await;
    assert!(auth
        .mercenary_offers_for(high.character_id())
        .unwrap()
        .is_empty());

    game.mercenary_offer(&emp, &mgr, merc.character_id(), &auth)
        .await;
    let mut offer_id = None;
    while let Ok(msg) = merc_rx.try_recv() {
        if let ServerMessage::MercenaryOfferReceived { offer } = msg {
            offer_id = Some(offer.offer_id);
        }
    }
    let oid = offer_id.expect("applicant should receive MercenaryOfferReceived");
    game.mercenary_offer_respond(&merc, oid, true, &auth).await;

    assert!(auth.first_official_hire(emp.character_id()).unwrap());
    let fee = office_fee(max_r);
    assert_eq!(
        game.player_gold.read().await.get(&emp).copied(),
        Some(200_000 - max_r - fee)
    );
    assert_eq!(game.mercenary_employer_of(&merc), Some(emp));
    assert_eq!(game.other_party_member_ids(&emp).await, vec![merc]);

    game.set_party_loot(&emp, Some(true)).await;
    assert!(!game.loot_sharing_mate_ids(&merc).await.contains(&emp));

    let contract_id = auth.active_mercenary_contracts().unwrap()[0].id;
    game.mercenary_end_contract(&merc, contract_id, &auth).await;
    assert_eq!(game.player_gold.read().await.get(&merc).copied(), Some(0));
    assert_eq!(
        game.player_gold.read().await.get(&emp).copied(),
        Some(200_000 - fee)
    );
}

#[tokio::test]
async fn mercenary_earns_full_wage_at_expiry_on_eight_second_ticks() {
    let game = make_test_game_state("merc_expiry");
    let (auth, path) = make_test_auth_with_path("merc_expiry");
    let db = rusqlite::Connection::open(path).unwrap();
    let mgr_acc = auth.login_google("merc-mgr-expiry").unwrap();
    let emp_acc = auth.login_google("merc-emp-expiry").unwrap();
    let merc_acc = auth.login_google("merc-app-expiry").unwrap();
    let (mgr, _) = spawn_actor(&game, &auth, &db, &mgr_acc, "Hortensia", 1, 0, true).await;
    let (emp, _) = spawn_actor(&game, &auth, &db, &emp_acc, "Hero", 10, 100_000, false).await;
    let (merc, _) = spawn_actor(&game, &auth, &db, &merc_acc, "Blade", 10, 0, false).await;
    let wage = base_hourly_rate(10);
    game.mercenary_apply(&merc, &mgr, wage, "", &auth).await;
    game.mercenary_offer(&emp, &mgr, merc.character_id(), &auth)
        .await;
    let offer = auth
        .mercenary_offers_for(merc.character_id())
        .unwrap()
        .remove(0);
    game.mercenary_offer_respond(&merc, offer.id, true, &auth)
        .await;

    let row = auth.active_mercenary_contracts().unwrap().remove(0);
    assert_eq!(row.total_ticks, 50);
    for i in 0..450 {
        let jitter = if i % 2 == 0 { 100 } else { -100 };
        game.tick_mercenaries_at(&auth, row.started_ms + 3500 + i * 8000 + jitter)
            .await;
    }
    assert_eq!(
        auth.active_mercenary_contracts().unwrap()[0].escorted_ticks,
        49
    );
    game.tick_mercenaries_at(&auth, row.ends_ms + 3500).await;
    assert!(auth.active_mercenary_contracts().unwrap().is_empty());
    assert_eq!(game.get_player_gold(&merc).await, wage);
    assert_eq!(
        game.get_player_gold(&emp).await,
        100_000 - wage - office_fee(wage)
    );
}

#[tokio::test]
async fn official_mercenary_roster_uses_issued_gear_and_fixed_rates() {
    let game = make_test_game_state("merc_rates");
    let (auth, path) = make_test_auth_with_path("merc_rates");
    let db = rusqlite::Connection::open(path).unwrap();
    let mgr_acc = auth.login_google("merc-rates-mgr").unwrap();
    let emp_acc = auth.login_google("merc-rates-emp").unwrap();
    let (mgr, _) = spawn_actor(&game, &auth, &db, &mgr_acc, "Hortensia", 1, 0, true).await;
    let (emp, mut rx) = spawn_actor(&game, &auth, &db, &emp_acc, "Hero", 20, 100_000, false).await;
    for (name, level, rate, weapon, guard) in [
        ("Willem", 15, 5_000, "steel_longsword", 18),
        ("Cora", 25, 15_000, "great_sword", 17),
        ("Alric", 35, 30_000, "morningstar", 22),
    ] {
        let def = crate::npc_defs::npc_defs().get_by_npc_name(name).unwrap();
        assert_eq!((def.min_level, def.min_guard), (level, 0));
        let account = auth.login_google(&format!("merc-rates-{name}")).unwrap();
        let (merc, _) = spawn_actor(&game, &auth, &db, &account, name, level, 0, true).await;
        game.seed_npc_loadout(&merc, name).await;
        game.mercenary_desk_visit(&emp, &mgr, &auth).await;
        let entry = drain(&mut rx)
            .into_iter()
            .find_map(|msg| match msg {
                ServerMessage::MercenaryRoster { entries, .. } => {
                    entries.into_iter().find(|e| e.name == name)
                }
                _ => None,
            })
            .unwrap();
        assert_eq!(def.mercenary_rate, Some(rate));
        let rate = if name == "Willem" { 0 } else { rate };
        assert_eq!(entry.hourly_rate, rate);
        assert_eq!(entry.weapon_def_id.as_deref(), Some(weapon));
        assert_eq!(entry.guard, attrs_with_cha(12).guard + guard);
        game.mercenary_offer(&emp, &mgr, merc.character_id(), &auth)
            .await;
        let row = auth.active_mercenary_contracts().unwrap().remove(0);
        assert_eq!((row.escrow, row.fee), (rate, 0));
        assert_eq!(game.get_player_gold(&emp).await, 100_000 - rate);
        game.mercenary_end_contract(&emp, row.id, &auth).await;
        assert_eq!(game.get_player_gold(&emp).await, 100_000);
    }
}
