use super::*;
use onlinerpg_shared::estate_storage::EstateChest;
use onlinerpg_shared::maid::{
    next_shift, shift_start_minutes, MaidShift, MAID_RETURN_SCROLL, MAID_SOUP, SHIFT_WAGE,
    SOUP_POT, UNIFORM_WARDROBE,
};
use onlinerpg_shared::respawn::AID_COT;

const COT: Position = Position {
    x: 6.5,
    y: 5.0,
    z: 6.5,
};
const POT: Position = Position {
    x: 3.5,
    y: 5.0,
    z: 6.5,
};

struct Estate {
    game: GameState,
    auth: crate::auth::AuthService,
    db: rusqlite::Connection,
    cot: EstateChest,
    pot: EstateChest,
    contract: i64,
}

/// Keeper owns an estate with an aid cot and a soup pot; Hana is hired for
/// the next day shift, and the clock stands at its start.
async fn hired(tag: &str) -> Estate {
    hire(tag, false).await
}

async fn hire(tag: &str, official: bool) -> Estate {
    let game = make_test_game_state(&format!("maid_{tag}"));
    let (auth, path) = make_test_auth_with_path(&format!("maid_{tag}"));
    let account = auth.login_google(&format!("maid-keeper-{tag}")).unwrap();
    let bag = vec![
        bag_item(1, "land_deed", 1),
        bag_item(2, AID_COT, 1),
        bag_item(3, SOUP_POT, 1),
    ];
    let keeper = estate_owner(&game, &auth, &account, "Keeper", pos3(1.0, 0.0, 1.0), bag).await;
    claim_plot_at(&game, &auth, "Keeper", 1.0, 1.0).await;
    for (slot, at) in [(2, COT), (3, POT)] {
        {
            let mut players = game.players.write().await;
            let player = players.get_mut(&pid("Keeper")).unwrap();
            player.position = at;
            player.floor_level = 0;
        }
        game.place_estate_chest(&pid("Keeper"), slot, at, 90.0, 0, &auth)
            .await;
    }
    let chests = auth.load_estate_chests().unwrap();
    let find = |kind: &str| {
        chests
            .iter()
            .find(|chest| chest.item_def_id == kind)
            .cloned()
            .unwrap_or_else(|| panic!("{kind} placed"))
    };
    let (cot, pot) = (find(AID_COT), find(SOUP_POT));
    let maid_account = auth.login_google(&format!("maid-hana-{tag}")).unwrap();
    estate_owner(&game, &auth, &maid_account, "Hana", POT, vec![]).await;
    game.players
        .write()
        .await
        .get_mut(&pid("Hana"))
        .unwrap()
        .is_official_npc = official;
    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch("UPDATE land_estates SET treasury=1000000")
        .unwrap();
    let first = next_shift(game.game_minutes_now(), MaidShift::Day);
    assert!(
        game.sign_maid_contract(
            &pid("Keeper"),
            keeper,
            pid("Hana").character_id(),
            MaidShift::Day,
            2,
            official,
            &auth,
        )
        .await
    );
    let contract: i64 = db
        .query_row("SELECT id FROM maid_contracts", [], |row| row.get(0))
        .unwrap();
    game.debug_set_game_seconds(shift_start_minutes(first) * 60 + 60);
    Estate {
        game,
        auth,
        db,
        cot,
        pot,
        contract,
    }
}

/// Keeper woke on the aid cot with a death's loss to win back.
async fn keeper_on_cot(estate: &Estate) {
    let game = &estate.game;
    game.register_xp_recovery(
        &pid("Keeper"),
        crate::auth::XpRecoverySave {
            banked_xp: 100_000,
            eat_by_ms: GameState::now_ms() + 600_000,
            ..Default::default()
        },
    )
    .await;
    let mut players = game.players.write().await;
    let keeper = players.get_mut(&pid("Keeper")).unwrap();
    keeper.position = COT;
    keeper.object_type = Some(AID_COT.to_string());
    keeper.object_id = Some(estate.cot.id as u32);
}

async fn soup_held(game: &GameState) -> u32 {
    game.inventories.read().await[&pid("Hana")]
        .bag
        .iter()
        .filter(|item| item.item_def_id == MAID_SOUP)
        .map(|item| item.quantity)
        .sum()
}

async fn walk(game: &GameState, name: &str, to: Position) {
    game.players
        .write()
        .await
        .get_mut(&pid(name))
        .unwrap()
        .position = to;
}

fn gold_in_db(db: &rusqlite::Connection, name: &str) -> i64 {
    db.query_row(
        "SELECT gold FROM characters WHERE id=?1",
        [pid(name).character_id()],
        |row| row.get(0),
    )
    .unwrap()
}

fn guest_calls(rx: &mut DirectRx) -> usize {
    drain(rx)
        .iter()
        .filter(|msg| matches!(msg, ServerMessage::SickBedGuest { .. }))
        .count()
}

fn post_before_guest(rx: &mut DirectRx, cot_id: i64) -> onlinerpg_shared::maid::MaidPosting {
    let mut replies = drain(rx).into_iter().filter(|msg| {
        matches!(
            msg,
            ServerMessage::MaidPosting { .. } | ServerMessage::SickBedGuest { .. }
        )
    });
    let Some(ServerMessage::MaidPosting {
        posting: Some(post),
    }) = replies.next()
    else {
        panic!("expected the updated post first");
    };
    assert!(
        matches!(replies.next(), Some(ServerMessage::SickBedGuest { player_id, bed_id, .. })
        if player_id == pid("Keeper") && bed_id == cot_id as u32)
    );
    assert!(replies.next().is_none());
    post
}

#[tokio::test]
async fn removing_the_pot_updates_the_post_before_the_one_time_cot_call() {
    let estate = hire("removed_pot", true).await;
    let (game, auth) = (&estate.game, &estate.auth);
    game.tick_maid_shifts(auth).await;
    let mut rx = game.register_direct_channel(&pid("Hana")).await;
    game.estate_chests.write().await.remove(estate.pot.id);
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert!(post_before_guest(&mut rx, estate.cot.id).pot.is_none());
    assert_eq!(game.maid_waiting(estate.contract).await, 0);
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 0);
}

#[tokio::test]
async fn layout_changes_recall_a_waiting_guest_once_after_the_new_post() {
    let estate = hire("retry_layout", true).await;
    let (game, auth) = (&estate.game, &estate.auth);
    let maid = pid("Hana");
    let keeper = pid("Keeper");
    let mut rx = game.register_direct_channel(&maid).await;
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 1);
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 0);

    game.take_maid_soup(&maid, estate.pot.id).await;
    assert_eq!(soup_held(game).await, 1);
    let target = pos3(8.5, 5.0, 9.5);
    for (i, rotation_deg) in [0., 180.].into_iter().enumerate() {
        game.move_estate_furniture(
            &keeper,
            EstateFurnitureMove {
                furniture_id: estate.pot.id,
                expected_revision: estate.pot.revision + i as u64,
                position: target,
                rotation_deg,
                floor_level: 0,
            },
            auth,
        )
        .await;
    }
    game.tick_maid_shifts(auth).await;
    let pot = post_before_guest(&mut rx, estate.cot.id).pot.unwrap();
    assert_eq!(
        (pot.position.x, pot.position.z, pot.rotation_deg),
        (target.x, target.z, 180.)
    );
    assert_eq!(soup_held(game).await, 1);
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 0);

    game.give_items(&keeper, "storage_chest", 1).await.unwrap();
    let item = game.inventories.read().await[&keeper]
        .bag
        .iter()
        .find(|i| i.item_def_id == "storage_chest")
        .unwrap()
        .instance_id;
    game.place_estate_chest(&keeper, item, pos3(12.5, 5., 8.5), 0., 0, auth)
        .await;
    let chest = auth
        .load_estate_chests()
        .unwrap()
        .into_iter()
        .find(|c| c.item_def_id == "storage_chest")
        .unwrap();
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 1);
    game.recover_estate_chest(&keeper, chest.id, auth).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 1);

    walk(game, "Hana", COT).await;
    game.serve_meal(&maid, estate.cot.id as u32, MAID_SOUP)
        .await;
    assert_eq!(game.maid_waiting(estate.contract).await, 0);
    game.estate_chests.write().await.remove(estate.pot.id);
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 0);
}

#[tokio::test]
async fn leaving_the_cot_cancels_a_pending_layout_retry() {
    let estate = hire("retry_left", true).await;
    let (game, auth) = (&estate.game, &estate.auth);
    let mut rx = game.register_direct_channel(&pid("Hana")).await;
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 1);
    game.estate_chests.write().await.remove(estate.pot.id);
    game.players
        .write()
        .await
        .get_mut(&pid("Keeper"))
        .unwrap()
        .object_id = None;
    game.tick_maid_shifts(auth).await;
    assert_eq!(guest_calls(&mut rx), 0);
    assert_eq!(game.maid_waiting(estate.contract).await, 0);
}

#[tokio::test]
async fn the_maid_brings_soup_from_the_pot_and_is_paid_for_the_shift() {
    let estate = hired("served").await;
    let (game, auth) = (&estate.game, &estate.auth);
    let escrow: i64 = estate
        .db
        .query_row("SELECT escrow FROM maid_contracts", [], |row| row.get(0))
        .unwrap();
    assert_eq!(escrow, 2 * SHIFT_WAGE);

    game.tick_maid_shifts(auth).await;
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert!(row.clocked_in, "Hana is on the estate as the shift starts");

    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.maid_waiting(estate.contract).await, 1);

    game.take_maid_soup(&pid("Hana"), estate.pot.id).await;
    game.take_maid_soup(&pid("Hana"), estate.pot.id).await;

    assert_eq!(soup_held(game).await, 1, "one bowl per waiting guest");

    walk(game, "Hana", pos3(5.0, 5.0, 6.5)).await;
    game.serve_meal(&pid("Hana"), estate.cot.id as u32, MAID_SOUP)
        .await;
    assert_eq!(soup_held(game).await, 0);
    game.tick_maid_shifts(auth).await;
    assert_eq!(
        game.maid_waiting(estate.contract).await,
        0,
        "a guest resting by the soup is not waited on again"
    );
    let meal_id = *game.meals.read().await.keys().next().unwrap();
    game.eat_meal(&pid("Keeper"), meal_id).await;
    let buff = game.xp_recovery.read().await[&pid("Keeper")].buff.unwrap();
    assert_eq!(buff.cap, 65, "the estate maid's soup goes to 65%");

    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert_eq!((row.guests, row.served), (1, 1));

    let before = game.player_gold.read().await[&pid("Hana")];
    game.debug_set_game_seconds(shift_start_minutes(row.cur_shift + 1) * 60 + 60);
    game.tick_maid_shifts(auth).await;
    assert_eq!(
        game.player_gold.read().await[&pid("Hana")],
        before + SHIFT_WAGE
    );
    assert_eq!(gold_in_db(&estate.db, "Hana"), before + SHIFT_WAGE);
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert_eq!((row.shifts_done, row.escrow), (1, SHIFT_WAGE));
}

#[tokio::test]
async fn a_guest_left_waiting_while_the_maid_is_away_costs_her_share() {
    let estate = hired("missed").await;
    let (game, auth) = (&estate.game, &estate.auth);
    game.tick_maid_shifts(auth).await;
    walk(game, "Hana", pos3(500.0, 0.0, 500.0)).await;
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.maid_waiting(estate.contract).await, 1);

    // Keeper gives up and goes to the inn: Hana was not there, so it counts.
    {
        let mut players = game.players.write().await;
        let keeper = players.get_mut(&pid("Keeper")).unwrap();
        keeper.object_type = None;
        keeper.object_id = None;
    }
    game.tick_maid_shifts(auth).await;
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert_eq!((row.guests, row.served), (1, 0));

    let before = game.player_gold.read().await[&pid("Hana")];
    game.debug_set_game_seconds(shift_start_minutes(row.cur_shift + 1) * 60 + 60);
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.player_gold.read().await[&pid("Hana")], before);
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert_eq!((row.shifts_done, row.escrow), (1, 2 * SHIFT_WAGE));
}

#[tokio::test]
async fn only_the_maid_on_shift_serves_an_aid_cot() {
    let estate = hired("refused").await;
    let (game, auth) = (&estate.game, &estate.auth);
    game.tick_maid_shifts(auth).await;
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    // Keeper has no pot soup and is no maid; an inn maid cannot serve it either.
    let miriel = {
        let mut npc = make_player("Miriel", 5.0, 6.5);
        npc.is_official_npc = true;
        npc.position.y = 5.0;
        let id = npc.id;
        game.add_player(npc).await;
        id
    };
    game.serve_meal(
        &miriel,
        estate.cot.id as u32,
        onlinerpg_shared::xp::INN_SOUP,
    )
    .await;
    assert!(game.meals.read().await.is_empty());
    game.take_maid_soup(&pid("Keeper"), estate.pot.id).await;
    assert!(!game.inventories.read().await[&pid("Keeper")]
        .bag
        .iter()
        .any(|item| item.item_def_id == MAID_SOUP));
}

#[tokio::test]
async fn ending_early_returns_the_unpaid_escrow() {
    let estate = hired("ended").await;
    let (game, auth) = (&estate.game, &estate.auth);
    let treasury = |db: &rusqlite::Connection| -> i64 {
        db.query_row("SELECT treasury FROM land_estates", [], |row| row.get(0))
            .unwrap()
    };
    let after_signing = treasury(&estate.db);
    game.tick_maid_shifts(auth).await;
    game.maid_end_contract(&pid("Keeper"), estate.contract, auth)
        .await;
    assert!(game.maid_contract_row(estate.contract).await.is_none());
    // The shift under way is paid by what was done (no guests: full), the rest returns.
    assert_eq!(treasury(&estate.db), after_signing + SHIFT_WAGE);
}

#[tokio::test]
async fn a_guest_already_waiting_when_the_shift_starts_is_counted_from_then() {
    let estate = hired("early").await;
    let (game, auth) = (&estate.game, &estate.auth);
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    // Before the shift: told the maid is away, but not forgotten.
    game.debug_set_game_seconds(shift_start_minutes(row.first_shift - 1) * 60 + 60);
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.maid_waiting(estate.contract).await, 0);
    game.debug_set_game_seconds(shift_start_minutes(row.first_shift) * 60 + 60);
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.maid_waiting(estate.contract).await, 1);
}

#[tokio::test]
async fn without_a_pot_no_guest_is_put_on_the_maid() {
    let estate = hired("nopot").await;
    let (game, auth) = (&estate.game, &estate.auth);
    game.estate_chests.write().await.remove(estate.pot.id);
    game.tick_maid_shifts(auth).await;
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    assert_eq!(game.maid_waiting(estate.contract).await, 0);
}

#[tokio::test]
async fn aid_cot_soup_uses_estate_nightstand_or_head_beside_floor() {
    use crate::game_state::meal::bedside_spot;
    use onlinerpg_shared::meal::{Meal, ESTATE_NIGHTSTAND, NIGHTSTAND_SURFACE_Y};

    async fn serve_cot_soup(estate: &Estate) -> Meal {
        estate.game.tick_maid_shifts(&estate.auth).await;
        keeper_on_cot(estate).await;
        estate.game.tick_maid_shifts(&estate.auth).await;
        estate
            .game
            .take_maid_soup(&pid("Hana"), estate.pot.id)
            .await;
        walk(&estate.game, "Hana", COT).await;
        estate
            .game
            .serve_meal(&pid("Hana"), estate.cot.id as u32, MAID_SOUP)
            .await;
        estate
            .game
            .meals
            .read()
            .await
            .values()
            .next()
            .unwrap()
            .meal
            .clone()
    }

    let without = hired("no_stand").await;
    let bowl = serve_cot_soup(&without).await;
    let cot_placement = crate::game_state::estate_storage::placement(&without.cot);
    assert_eq!(bowl.position, bedside_spot(&cot_placement, None).0);
    assert!((bowl.position.y - without.cot.position.y).abs() < 1e-4);

    let with = hired("with_stand").await;
    let stand_pos = pos3(4.8, 5.0, 5.7);
    with.game
        .inventories
        .write()
        .await
        .get_mut(&pid("Keeper"))
        .unwrap()
        .bag
        .push(bag_item(50, ESTATE_NIGHTSTAND, 1));
    walk(&with.game, "Keeper", stand_pos).await;
    with.game
        .place_estate_chest(&pid("Keeper"), 50, stand_pos, 0.0, 0, &with.auth)
        .await;
    assert!(
        with.game
            .estate_chests
            .read()
            .await
            .all()
            .any(|c| c.item_def_id == ESTATE_NIGHTSTAND),
        "nightstand should be placed"
    );
    let bowl = serve_cot_soup(&with).await;
    assert!((bowl.position.x - stand_pos.x).abs() < 1e-4);
    assert!((bowl.position.z - stand_pos.z).abs() < 1e-4);
    assert!((bowl.position.y - (stand_pos.y + NIGHTSTAND_SURFACE_Y)).abs() < 1e-4);
}

#[tokio::test]
async fn hired_maid_receives_return_scrolls_and_loses_them_when_contract_ends() {
    let estate = hired("return_scroll").await;
    let (game, auth) = (&estate.game, &estate.auth);
    assert_eq!(
        bag_count(game, &pid("Hana"), MAID_RETURN_SCROLL).await,
        2,
        "one scroll per contracted day"
    );

    let scroll_id = game.inventories.read().await[&pid("Hana")]
        .bag
        .iter()
        .find(|item| item.item_def_id == MAID_RETURN_SCROLL)
        .unwrap()
        .instance_id;
    let far = pos3(500.0, 0.0, 500.0);
    walk(game, "Hana", far).await;
    game.use_estate_return_scroll(&pid("Hana"), scroll_id, auth)
        .await;

    let landed = game.players.read().await[&pid("Hana")].position;
    assert!(
        (landed.x - POT.x).abs() < 20.0 && (landed.z - POT.z).abs() < 20.0,
        "scroll should carry Hana to Keeper's estate, got {landed:?}"
    );
    assert_eq!(bag_count(game, &pid("Hana"), MAID_RETURN_SCROLL).await, 1);

    game.maid_end_contract(&pid("Hana"), estate.contract, auth)
        .await;
    assert_eq!(
        bag_count(game, &pid("Hana"), MAID_RETURN_SCROLL).await,
        0,
        "leftover scrolls vanish on end"
    );

    // A leftover scroll cannot teleport once the contract is over.
    game.inventories
        .write()
        .await
        .get_mut(&pid("Hana"))
        .unwrap()
        .bag
        .push(bag_item(777, MAID_RETURN_SCROLL, 1));
    walk(game, "Hana", far).await;
    game.use_estate_return_scroll(&pid("Hana"), 777, auth).await;
    assert_eq!(game.players.read().await[&pid("Hana")].position, far);
}

#[tokio::test]
async fn uniform_wardrobe_lends_enforces_wearing_blocks_abuse_and_settles_on_return() {
    use onlinerpg_shared::inventory::EquipSlot;
    use onlinerpg_shared::messages::BagLineItem;

    let estate = hired("uniform").await;
    let (game, auth) = (&estate.game, &estate.auth);
    let wardrobe_pos = pos3(2.5, 5.0, 2.5);
    {
        let mut invs = game.inventories.write().await;
        let bag = &mut invs.get_mut(&pid("Keeper")).unwrap().bag;
        bag.push(bag_item(60, UNIFORM_WARDROBE, 1));
        bag.push(bag_item(61, "maid_top", 1));
        bag.push(bag_item(62, "maid_pants", 1));
        bag.push(bag_item(63, "apple", 1));
    }
    walk(game, "Keeper", wardrobe_pos).await;
    game.place_estate_chest(&pid("Keeper"), 60, wardrobe_pos, 0.0, 0, auth)
        .await;
    let wardrobe_id = auth
        .load_estate_chests()
        .unwrap()
        .into_iter()
        .find(|c| c.item_def_id == UNIFORM_WARDROBE)
        .unwrap()
        .id;

    // Non-clothing items cannot be stored in the uniform wardrobe.
    game.transfer_estate_items(
        &pid("Keeper"),
        wardrobe_id,
        vec![BagLineItem {
            instance_id: 63,
            qty: 1,
        }],
        vec![],
        0,
        auth,
    )
    .await;
    assert_eq!(auth.wardrobe_uniform_items(wardrobe_id).unwrap().len(), 0);

    // Keeper stores maid_top and maid_pants in the wardrobe.
    game.transfer_estate_items(
        &pid("Keeper"),
        wardrobe_id,
        vec![
            BagLineItem {
                instance_id: 61,
                qty: 1,
            },
            BagLineItem {
                instance_id: 62,
                qty: 1,
            },
        ],
        vec![],
        0,
        auth,
    )
    .await;
    assert_eq!(auth.wardrobe_uniform_items(wardrobe_id).unwrap().len(), 2);

    // Shift begins: uniform slots are recorded, and standing on the estate does
    // not clock Hana in until she draws the uniform.
    game.tick_maid_shifts(auth).await;
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert!(!row.clocked_in, "must draw uniform to clock in");
    assert!(row.has_uniform());

    // Without wearing the uniform, Hana cannot ladle soup.
    keeper_on_cot(&estate).await;
    game.tick_maid_shifts(auth).await;
    game.take_maid_soup(&pid("Hana"), estate.pot.id).await;
    assert_eq!(soup_held(game).await, 0);

    // Hana draws and wears the uniform from the wardrobe -> clocked in!
    walk(game, "Hana", wardrobe_pos).await;
    game.uniform_wardrobe_use(&pid("Hana"), wardrobe_id, auth)
        .await;
    let row = game.maid_contract_row(estate.contract).await.unwrap();
    assert!(row.clocked_in, "borrowing full uniform clocks Hana in");
    let hana_inv = game.get_player_inventory(&pid("Hana")).await.unwrap();
    let worn_top = hana_inv.equipped.get(&EquipSlot::Chest).unwrap();
    assert_eq!(worn_top.item_def_id, "maid_top");
    assert!(worn_top.lent);
    assert!(hana_inv.equipped.get(&EquipSlot::Pants).unwrap().lent);
    assert_eq!(auth.wardrobe_uniform_items(wardrobe_id).unwrap().len(), 0);

    // Lent uniform cannot be dropped, and the wardrobe cannot be recovered while lent out.
    let top_id = worn_top.instance_id;
    game.drop_items(
        &pid("Hana"),
        vec![BagLineItem {
            instance_id: top_id,
            qty: 1,
        }],
    )
    .await;
    assert!(game
        .get_player_inventory(&pid("Hana"))
        .await
        .unwrap()
        .equipped
        .get(&EquipSlot::Chest)
        .is_some_and(|i| i.lent));
    game.recover_estate_chest(&pid("Keeper"), wardrobe_id, auth)
        .await;
    assert!(auth
        .load_estate_chests()
        .unwrap()
        .iter()
        .any(|c| c.id == wardrobe_id));

    // Wearing the full uniform, Hana ladles and serves soup.
    walk(game, "Hana", POT).await;
    game.take_maid_soup(&pid("Hana"), estate.pot.id).await;
    assert_eq!(soup_held(game).await, 1);
    walk(game, "Hana", COT).await;
    game.serve_meal(&pid("Hana"), estate.cot.id as u32, MAID_SOUP)
        .await;

    // Shift ends (+12 game hours): wage waits until the uniform is returned.
    let gold_before = gold_in_db(&estate.db, "Hana");
    let shift_end = shift_start_minutes(row.cur_shift + 1) * 60 + 60;
    game.debug_set_game_seconds(shift_end);
    game.tick_maid_shifts(auth).await;
    assert_eq!(
        gold_in_db(&estate.db, "Hana"),
        gold_before,
        "wage waits for uniform return"
    );

    // Hana returns the uniform at the wardrobe -> pieces go back and full wage is paid!
    walk(game, "Hana", wardrobe_pos).await;
    game.uniform_wardrobe_use(&pid("Hana"), wardrobe_id, auth)
        .await;
    assert_eq!(auth.wardrobe_uniform_items(wardrobe_id).unwrap().len(), 2);
    let hana_inv = game.get_player_inventory(&pid("Hana")).await.unwrap();
    assert!(!hana_inv.equipped.values().any(|i| i.lent));
    assert!(!hana_inv.bag.iter().any(|i| i.lent));
    assert_eq!(gold_in_db(&estate.db, "Hana"), gold_before + SHIFT_WAGE);
}

#[tokio::test]
async fn official_maid_dispatch_prefers_hearthbound_rug_and_falls_back_to_pot_plot() {
    use crate::auth::ESTATE_RETURN_RUG;

    let game = make_flat_world_game_state("official_maid_dispatch");
    let (auth, path) = make_test_auth_with_path("official_maid_dispatch");
    let owner_account = auth.login_google("maid-dispatch-owner").unwrap();
    let pot_pos = pos3(40.5, 5.0, 10.5);
    let rug_pos = pos3(42.5, 5.0, 12.5);
    let bag = vec![
        bag_item(1, "land_deed", 1),
        bag_item(10, "land_deed", 1),
        bag_item(2, SOUP_POT, 1),
        bag_item(3, ESTATE_RETURN_RUG, 1),
    ];
    let keeper = estate_owner(
        &game,
        &auth,
        &owner_account,
        "Keeper",
        pos3(1.0, 5.0, 1.0),
        bag,
    )
    .await;
    claim_plot_at(&game, &auth, "Keeper", 1.0, 1.0).await;
    walk(&game, "Keeper", pos3(40.0, 5.0, 10.0)).await;
    game.claim_land(
        &pid("Keeper"),
        10,
        super::super::land::plot_key(plot_addr(40.0, 10.0)),
        &auth,
    )
    .await;
    assert_eq!(auth.homestead_destination(keeper).unwrap().0.len(), 2);
    for (slot, at) in [(2, pot_pos), (3, rug_pos)] {
        walk(&game, "Keeper", at).await;
        game.place_estate_chest(&pid("Keeper"), slot, at, 90.0, 0, &auth)
            .await;
    }

    let db = rusqlite::Connection::open(path).unwrap();
    db.execute_batch("UPDATE land_estates SET treasury=1000000")
        .unwrap();

    let far = pos3(500.0, 5.0, 500.0);
    let hire_official = |npc_key: &'static str, name: &'static str, shift: MaidShift| {
        let game = &game;
        let auth = &auth;
        async move {
            let account = auth.login_npc(npc_key).unwrap();
            let maid = estate_owner(game, auth, &account, name, far, vec![]).await;
            game.players
                .write()
                .await
                .get_mut(&pid(name))
                .unwrap()
                .is_official_npc = true;
            assert!(
                game.sign_maid_contract(&pid("Keeper"), keeper, maid, shift, 2, true, auth)
                    .await
            );
        }
    };

    hire_official("npc_maid_briony", "Briony", MaidShift::Day).await;
    game.tick_maid_shifts(&auth).await;
    let landed = game.players.read().await[&pid("Briony")].clone();
    assert!((landed.position.x - rug_pos.x).abs() < 0.01, "{landed:?}");
    assert!((landed.position.z - rug_pos.z).abs() < 0.01, "{landed:?}");
    assert!(
        (landed.rotation - 90.0_f32.to_radians()).abs() < 0.01,
        "{landed:?}"
    );

    let rug_id = auth
        .load_estate_chests()
        .unwrap()
        .into_iter()
        .find(|c| c.item_def_id == ESTATE_RETURN_RUG)
        .unwrap()
        .id;
    walk(&game, "Keeper", rug_pos).await;
    game.recover_estate_chest(&pid("Keeper"), rug_id, &auth)
        .await;
    hire_official("npc_maid_tessaly", "Tessaly", MaidShift::Night).await;
    game.tick_maid_shifts(&auth).await;
    let fallback = game.players.read().await[&pid("Tessaly")].position;
    assert!(
        (32.0..64.0).contains(&fallback.x) && (0.0..32.0).contains(&fallback.z),
        "expected fallback on soup-pot plot [32..64, 0..32), got {fallback:?}"
    );
}

#[tokio::test]
async fn foreclosure_sends_the_official_maid_home_to_terrain_nobody_has_loaded() {
    let estate = hired("foreclosed_recall").await;
    let (game, auth) = (&estate.game, &estate.auth);
    let maid = pid("Tessaly");
    let home = pos3(500.0, 0.0, 500.0);
    let account = auth.login_npc("npc_maid_tessaly").unwrap();
    let maid_character = estate_owner(game, auth, &account, "Tessaly", POT, vec![]).await;
    game.players
        .write()
        .await
        .get_mut(&maid)
        .unwrap()
        .is_official_npc = true;
    assert!(
        game.sign_maid_contract(
            &pid("Keeper"),
            pid("Keeper").character_id(),
            maid_character,
            MaidShift::Night,
            2,
            true,
            auth,
        )
        .await
    );
    game.npc_schedules.write().unwrap().insert(
        "Tessaly".to_string(),
        vec![serde_json::from_value(
            serde_json::json!({ "at": "00:00", "pos": [500.0, 0.0, 500.0] }),
        )
        .unwrap()],
    );
    let _rx = game.register_direct_channel(&maid).await;
    game.reset_world_view(&maid).await;
    estate
        .db
        .execute_batch("UPDATE land_estates SET missed=6")
        .unwrap();

    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        game.tick_land_taxes(auth),
    )
    .await
    .expect("foreclosure deadlocked");

    let at = game.players.read().await[&maid].position;
    assert!(at.dist_xz_sq(&home) < 0.01, "{at:?}");
}
