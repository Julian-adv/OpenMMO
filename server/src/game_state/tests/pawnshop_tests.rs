use super::*;
use crate::auth::AuthService;
use crate::world_config::world_config;
use onlinerpg_shared::pawnshop::{
    PawnAction, PawnListing, PawnRefusal, PawnSale, PawnSort, PAWN_MAX_PRICE,
};
use PawnRefusal as Refusal;

struct Shop {
    game: GameState,
    auth: AuthService,
    db_path: std::path::PathBuf,
    seller: PlayerId,
    buyer: PlayerId,
    edda: PlayerId,
}

/// Players are keyed by their database id, as at a real login, so a seller can
/// be found by character.
async fn enter(
    game: &GameState,
    auth: &AuthService,
    account: &str,
    name: &str,
    gold: i64,
) -> PlayerId {
    let record = create_test_character(auth, account, name);
    let id = PlayerId::of_character(record.id);
    let mut player = make_player(name, 0.0, 0.0);
    player.id = id;
    game.add_player(player).await;
    game.register_player_character(&id, 0, attrs_with_cha(12), gold, None)
        .await;
    game.inventories
        .write()
        .await
        .insert(id, PlayerInventory::default());
    id
}

async fn setup(tag: &str, buyer_gold: i64) -> Shop {
    let game = make_flat_world_game_state(tag);
    let (auth, db_path) = make_test_auth_with_path(tag);
    let seller_account = auth.login_google("Seller").unwrap();
    let buyer_account = auth.login_google("Buyer").unwrap();
    let seller = enter(&game, &auth, &seller_account, "Seller", 0).await;
    let buyer = enter(&game, &auth, &buyer_account, "Buyer", buyer_gold).await;
    let mut edda = make_player("Edda", 1.0, 0.0);
    edda.is_official_npc = true;
    game.add_player(edda).await;
    game.init_item_store(&auth).await.unwrap();
    *game.next_item_instance_id.write().await = 1000;
    Shop {
        game,
        auth,
        db_path,
        seller,
        buyer,
        edda: pid("Edda"),
    }
}

impl Shop {
    async fn rx(&self, id: &PlayerId) -> DirectRx {
        self.game.register_direct_channel(id).await
    }

    async fn list(
        &self,
        instance_id: u64,
        quantity: u32,
        price: i64,
    ) -> Result<PawnListing, Refusal> {
        self.list_as(&self.seller, instance_id, quantity, price)
            .await
    }

    async fn list_as(
        &self,
        id: &PlayerId,
        instance_id: u64,
        quantity: u32,
        price: i64,
    ) -> Result<PawnListing, Refusal> {
        let mut rx = self.rx(id).await;
        self.game
            .list_pawn_item(id, &self.edda, instance_id, quantity, price, &self.auth)
            .await;
        outcome(&drain(&mut rx), PawnAction::Listed)
    }

    async fn buy(&self, listing_id: i64, price: i64) -> Result<PawnListing, Refusal> {
        self.buy_as(&self.buyer, listing_id, price).await
    }

    async fn buy_as(
        &self,
        id: &PlayerId,
        listing_id: i64,
        price: i64,
    ) -> Result<PawnListing, Refusal> {
        let mut rx = self.rx(id).await;
        self.game
            .buy_pawn_item(id, &self.edda, listing_id, price, &self.auth)
            .await;
        outcome(&drain(&mut rx), PawnAction::Bought)
    }

    async fn withdraw(&self, id: &PlayerId, listing_id: i64) -> Result<PawnListing, Refusal> {
        let mut rx = self.rx(id).await;
        self.game
            .withdraw_pawn_item(id, &self.edda, listing_id, &self.auth)
            .await;
        outcome(&drain(&mut rx), PawnAction::Withdrawn)
    }

    async fn collect(&self, id: &PlayerId) -> Result<i64, Refusal> {
        let mut rx = self.rx(id).await;
        self.game
            .collect_pawn_proceeds(id, &self.edda, &self.auth)
            .await;
        drain(&mut rx)
            .into_iter()
            .find_map(|message| match message {
                ServerMessage::PawnshopCollected { copper } => Some(Ok(copper)),
                ServerMessage::PawnshopRefused { reason } => Some(Err(reason)),
                _ => None,
            })
            .expect("collection answered")
    }

    async fn state(&self, id: &PlayerId) -> (Vec<PawnListing>, Vec<PawnSale>, i64) {
        let mut rx = self.rx(id).await;
        self.game.open_pawnshop(id, &self.edda, &self.auth).await;
        drain(&mut rx)
            .into_iter()
            .find_map(|message| match message {
                ServerMessage::PawnshopState {
                    listings,
                    sales,
                    proceeds,
                    ..
                } => Some((listings, sales, proceeds)),
                _ => None,
            })
            .expect("pawnshop state")
    }

    async fn browse(&self, kinds: &[&str], sort: PawnSort, page: u32) -> (Vec<PawnListing>, u32) {
        let mut rx = self.rx(&self.buyer).await;
        let kinds = kinds.iter().map(|kind| kind.to_string()).collect();
        self.game
            .browse_pawnshop(&self.buyer, &self.edda, kinds, sort, page, &self.auth)
            .await;
        drain(&mut rx)
            .into_iter()
            .find_map(|message| match message {
                ServerMessage::PawnshopPage {
                    listings, total, ..
                } => Some((listings, total)),
                _ => None,
            })
            .expect("pawnshop page")
    }

    async fn bag(&self, id: &PlayerId) -> Vec<ItemInstance> {
        self.game.inventories.read().await[id].bag.clone()
    }

    /// Saved item units, as a restart would load them.
    fn saved(&self, id: &PlayerId) -> Vec<(String, u32)> {
        self.auth
            .load_inventory(id.character_id())
            .unwrap()
            .into_iter()
            .map(|item| (item.item_def_id, item.quantity))
            .collect()
    }

    fn saved_gold(&self, account: &str, id: &PlayerId) -> i64 {
        let account = self.auth.login_google(account).unwrap();
        self.auth
            .get_character_for_account(&account, id.character_id())
            .unwrap()
            .gold
    }

    async fn log_off(&self, id: &PlayerId) {
        self.game
            .kick_player(id, "Logged out", None, &self.auth)
            .await;
        assert!(!self.game.players.read().await.contains_key(id));
    }
}

fn outcome(messages: &[ServerMessage], wanted: PawnAction) -> Result<PawnListing, Refusal> {
    messages
        .iter()
        .find_map(|message| match message {
            ServerMessage::PawnshopDone { action, listing } => {
                assert_eq!(*action, wanted);
                Some(Ok(listing.clone()))
            }
            ServerMessage::PawnshopRefused { reason } => Some(Err(*reason)),
            _ => None,
        })
        .expect("pawnshop answer")
}

#[test]
fn the_shop_opens_with_the_terms_players_were_told() {
    let terms = world_config().pawnshop.terms();
    assert_eq!(
        (
            terms.max_listings,
            terms.listing_days,
            terms.tax_percent,
            terms.listing_fee_bps
        ),
        (15, 7, 5, 50)
    );
    let mut config: serde_json::Value =
        serde_json::from_str(include_str!("../../../../data-src/world.json")).unwrap();
    for (tax, fee) in [(101, 50), (5, 501)] {
        config["pawnshop"]["taxPercent"] = tax.into();
        config["pawnshop"]["listingFeeBps"] = fee.into();
        assert!(
            serde_json::from_value::<crate::world_config::WorldConfig>(config.clone()).is_err()
        );
    }
}

#[tokio::test]
async fn goods_sell_while_the_seller_is_offline_and_pay_out_once() {
    let shop = setup("pawn_offline", 50_000).await;
    let mut cape = bag_item(7, "wool_cape", 1);
    cape.enchant = 3;
    cape.cape_color = Some("#aabbcc".into());
    cape.cape_texture = Some("texture".into());
    give(&shop.game, &shop.seller, cape.clone()).await;
    shop.game.adjust_gold(&shop.seller, 100).await;
    let listing = shop.list(7, 1, 12_345).await.unwrap();
    assert_eq!((listing.price, listing.tax), (12_345, 556));
    assert_eq!(shop.game.get_player_gold(&shop.seller).await, 39);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 39);
    assert!(listing.own);
    assert_eq!(listing.seller_name, "Seller");
    assert_eq!(listing.secs_left, 7 * 24 * 60 * 60);
    assert!(shop.bag(&shop.seller).await.is_empty());
    assert!(shop.saved(&shop.seller).is_empty());

    shop.log_off(&shop.seller).await;
    let (page, total) = shop.browse(&[], PawnSort::Newest, 0).await;
    assert_eq!((page.len(), total), (1, 1));
    assert!(!page[0].own);
    shop.buy(listing.id, 12_345).await.unwrap();
    let bought = shop.bag(&shop.buyer).await;
    assert_eq!(bought.len(), 1);
    assert_eq!(
        bought[0], cape,
        "enchant, dye, print and lasting id move along"
    );
    assert_eq!(shop.game.get_player_gold(&shop.buyer).await, 37_655);
    assert_eq!(shop.saved_gold("Buyer", &shop.buyer), 37_655);
    assert_eq!(shop.saved(&shop.buyer), [("wool_cape".to_string(), 1)]);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 39);
    assert_gold_consumption(&shop.game, GoldSink::PawnListingFee, 1, 61).await;
    assert_gold_consumption(&shop.game, GoldSink::PawnTax, 1, 556).await;
    assert_eq!(shop.buy(listing.id, 12_345).await, Err(Refusal::Gone));

    // Another character of the account collects.
    let account = shop.auth.login_google("Seller").unwrap();
    let alt = enter(&shop.game, &shop.auth, &account, "SellerAlt", 100).await;
    let notice = shop
        .game
        .pawnshop_notice(alt.character_id(), &shop.auth)
        .await;
    assert!(matches!(
        notice,
        Some(ServerMessage::PawnshopNotice {
            sold: 1,
            proceeds: 11_789,
            expired: 0
        })
    ));
    let (_, sales, proceeds) = shop.state(&alt).await;
    assert_eq!((sales.len(), proceeds), (1, 11_789));
    assert_eq!(shop.collect(&alt).await, Ok(11_789));
    assert_eq!(shop.collect(&alt).await, Err(Refusal::NothingToCollect));
    assert_eq!(shop.game.get_player_gold(&alt).await, 11_889);
    assert_eq!(shop.saved_gold("Seller", &alt), 11_889);
    assert!(shop
        .game
        .pawnshop_notice(alt.character_id(), &shop.auth)
        .await
        .is_none());
}

#[tokio::test]
async fn part_of_a_stack_can_be_listed_and_taken_back() {
    let shop = setup("pawn_stack", 0).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 10)).await;
    assert_eq!(shop.list(1, 11, 50).await, Err(Refusal::BadQuantity));
    assert_eq!(shop.list(1, 0, 50).await, Err(Refusal::BadQuantity));
    let listing = shop.list(1, 4, 50).await.unwrap();
    assert_eq!(shop.bag(&shop.seller).await[0].quantity, 6);
    assert_eq!(shop.saved(&shop.seller), [("apple".to_string(), 6)]);
    assert_eq!(
        shop.withdraw(&shop.buyer, listing.id).await,
        Err(Refusal::Gone),
        "only the owning account takes a lot back"
    );
    shop.withdraw(&shop.seller, listing.id).await.unwrap();
    assert_eq!(
        shop.withdraw(&shop.seller, listing.id).await,
        Err(Refusal::Gone)
    );
    assert_eq!(shop.bag(&shop.seller).await.len(), 1);
    assert_eq!(shop.saved(&shop.seller), [("apple".to_string(), 10)]);
}

#[tokio::test]
async fn fifteen_lots_belong_to_the_account_not_the_character() {
    let shop = setup("pawn_limit", 0).await;
    let account = shop.auth.login_google("Seller").unwrap();
    let alt = enter(&shop.game, &shop.auth, &account, "SellerAlt", 0).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 20)).await;
    give(&shop.game, &alt, bag_item(2, "apple", 20)).await;
    let mut first = None;
    for _ in 0..8 {
        first.get_or_insert(shop.list(1, 1, 10).await.unwrap().id);
    }
    for _ in 0..7 {
        shop.list_as(&alt, 2, 1, 10).await.unwrap();
    }
    shop.game.adjust_gold(&shop.seller, 1).await;
    assert_eq!(shop.list(1, 1, 200).await, Err(Refusal::ListingsFull));
    assert_eq!(shop.game.get_player_gold(&shop.seller).await, 1);
    assert_eq!(
        shop.list_as(&alt, 2, 1, 10).await,
        Err(Refusal::ListingsFull)
    );
    assert_eq!(shop.bag(&alt).await[0].quantity, 13);
    let first = first.unwrap();
    shop.auth.expire_pawn_listing(first);
    assert_eq!(
        shop.list(1, 1, 10).await,
        Err(Refusal::ListingsFull),
        "an expired lot keeps its place until taken back"
    );
    shop.withdraw(&alt, first).await.unwrap();
    shop.list(1, 1, 10).await.unwrap();
}

#[tokio::test]
async fn an_expired_lot_is_kept_for_its_owner_and_cannot_be_bought() {
    let shop = setup("pawn_expiry", 1_000).await;
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    assert_eq!(shop.list(1, 1, 500).await, Err(Refusal::NotEnoughGold));
    assert_eq!(shop.bag(&shop.seller).await[0].instance_id, 1);
    shop.game.adjust_gold(&shop.seller, 4).await;
    let id = shop.list(1, 1, 500).await.unwrap().id;
    shop.auth.expire_pawn_listing(id);
    assert_eq!(shop.browse(&[], PawnSort::Newest, 0).await.1, 0);
    assert_eq!(shop.buy(id, 500).await, Err(Refusal::Gone));
    assert_eq!(shop.game.get_player_gold(&shop.buyer).await, 1_000);
    assert!(matches!(
        shop.game
            .pawnshop_notice(shop.seller.character_id(), &shop.auth)
            .await,
        Some(ServerMessage::PawnshopNotice { expired: 1, .. })
    ));
    assert_eq!(shop.state(&shop.seller).await.0[0].secs_left, 0);
    shop.withdraw(&shop.seller, id).await.unwrap();
    assert_eq!(shop.bag(&shop.seller).await[0].instance_id, 1);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 2);
    let relisted = shop.list(1, 1, 500).await.unwrap();
    shop.withdraw(&shop.seller, relisted.id).await.unwrap();
    assert_eq!(shop.game.get_player_gold(&shop.seller).await, 0);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 0);
    assert_gold_consumption(&shop.game, GoldSink::PawnListingFee, 2, 4).await;
    assert_gold_consumption(&shop.game, GoldSink::PawnTax, 0, 0).await;
}

#[tokio::test]
async fn goods_that_cannot_be_traded_are_refused_and_stay_in_the_bag() {
    let shop = setup("pawn_refusals", 0).await;
    let g = &shop.game;
    let untradeable = g
        .item_defs
        .all()
        .find(|def| def.untradeable)
        .unwrap()
        .id
        .clone();
    let mut locked = bag_item(1, "dagger", 1);
    locked.locked = true;
    let mut lent = bag_item(2, "dagger", 1);
    lent.lent = true;
    give(g, &shop.seller, locked).await;
    give(g, &shop.seller, lent).await;
    give(g, &shop.seller, bag_item(3, &untradeable, 1)).await;
    give(g, &shop.seller, bag_item(4, "peddler_stall", 1)).await;
    give(g, &shop.seller, bag_item(5, "apple", 2)).await;
    give(g, &shop.seller, bag_item(6, "tip_hat", 1)).await;
    g.inventories
        .write()
        .await
        .get_mut(&shop.seller)
        .unwrap()
        .equipped
        .insert(EquipSlot::MainHand, bag_item(9, "dagger", 1));
    g.use_item(&shop.seller, 4).await;
    g.list_stall_item(&shop.seller, 5, 1, 10).await;
    assert_eq!(g.stall_reserved_quantity(&shop.seller, 5).await, 1);
    g.use_item(&shop.seller, 6).await;
    assert!(g.tip_hats.read().await.contains_key(&shop.seller));
    for (instance, reason) in [
        (1, Refusal::ItemLocked),
        (2, Refusal::ItemLent),
        (3, Refusal::ItemUntradeable),
        (4, Refusal::ItemInUse),
        (5, Refusal::ItemInUse),
        (6, Refusal::ItemInUse),
        (9, Refusal::ItemMissing),
        (99, Refusal::ItemMissing),
    ] {
        assert_eq!(
            shop.list(instance, 1, 10).await,
            Err(reason),
            "instance {instance}"
        );
    }
    assert_eq!(shop.list(1, 1, 0).await, Err(Refusal::BadPrice));
    assert_eq!(shop.list(1, 1, -5).await, Err(Refusal::BadPrice));
    assert_eq!(
        shop.list(1, 1, PAWN_MAX_PRICE + 1).await,
        Err(Refusal::BadPrice)
    );
    assert_eq!(shop.bag(&shop.seller).await.len(), 6);
}

#[tokio::test]
async fn a_buyer_needs_the_gold_the_room_the_right_price_and_another_account() {
    let shop = setup("pawn_buyer", 100).await;
    let g = &shop.game;
    give(g, &shop.seller, bag_item(1, "dagger", 1)).await;
    give(g, &shop.seller, bag_item(2, "iron_arrow", 1_000_000)).await;
    let dagger = shop.list(1, 1, 101).await.unwrap().id;
    let arrows = shop.list(2, 1_000_000, 10).await.unwrap().id;
    let alt = {
        let account = shop.auth.login_google("Seller").unwrap();
        enter(g, &shop.auth, &account, "SellerAlt", 1_000).await
    };
    assert_eq!(shop.buy(dagger, 101).await, Err(Refusal::NotEnoughGold));
    assert_eq!(shop.buy(dagger, 100).await, Err(Refusal::PriceChanged));
    assert_eq!(shop.buy(arrows, 10).await, Err(Refusal::TooHeavy));
    assert_eq!(
        shop.buy_as(&alt, dagger, 101).await,
        Err(Refusal::OwnListing)
    );
    assert_eq!(shop.buy(9_999, 1).await, Err(Refusal::Gone));
    assert_eq!(g.get_player_gold(&shop.buyer).await, 100);
    assert_eq!(g.get_player_gold(&alt).await, 1_000);
    assert!(shop.bag(&shop.buyer).await.is_empty());
    assert_eq!(shop.state(&shop.seller).await.0.len(), 2);
}

#[tokio::test]
async fn one_of_two_simultaneous_buyers_gets_the_lot() {
    let shop = setup("pawn_race", 1_000).await;
    shop.game.adjust_gold(&shop.seller, 2).await;
    let account = shop.auth.login_google("Rival").unwrap();
    let rival = enter(&shop.game, &shop.auth, &account, "Rival", 1_000).await;
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    let id = shop.list(1, 1, 400).await.unwrap().id;
    let (a, b) = tokio::join!(shop.buy(id, 400), shop.buy_as(&rival, id, 400));
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
    let bags = shop.bag(&shop.buyer).await.len() + shop.bag(&rival).await.len();
    let gold =
        shop.game.get_player_gold(&shop.buyer).await + shop.game.get_player_gold(&rival).await;
    assert_eq!((bags, gold), (1, 1_600));
    assert_eq!(shop.state(&shop.seller).await.2, 382);
}

#[tokio::test]
async fn a_failed_save_leaves_goods_and_gold_where_they_were() {
    let shop = setup("pawn_save_failure", 1_000).await;
    shop.game.adjust_gold(&shop.seller, 2).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 5)).await;
    let id = shop.list(1, 2, 300).await.unwrap().id;

    shop.auth.break_pawnshop(true);
    assert_eq!(shop.list(1, 3, 300).await, Err(Refusal::ServerError));
    assert_eq!(shop.game.get_player_gold(&shop.seller).await, 1);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 1);
    assert_gold_consumption(&shop.game, GoldSink::PawnListingFee, 1, 1).await;
    assert_eq!(shop.buy(id, 300).await, Err(Refusal::ServerError));
    assert_eq!(
        shop.withdraw(&shop.seller, id).await,
        Err(Refusal::ServerError)
    );
    assert_eq!(shop.bag(&shop.seller).await[0].quantity, 3);
    assert_eq!(shop.game.get_player_gold(&shop.buyer).await, 1_000);
    assert!(shop.bag(&shop.buyer).await.is_empty());
    assert_gold_consumption(&shop.game, GoldSink::PawnTax, 0, 0).await;

    shop.auth.break_pawnshop(false);
    shop.buy(id, 300).await.unwrap();
    shop.auth.break_pawnshop(true);
    assert_eq!(shop.collect(&shop.seller).await, Err(Refusal::ServerError));
    assert_eq!(shop.game.get_player_gold(&shop.seller).await, 1);
    shop.auth.break_pawnshop(false);
    assert_eq!(shop.collect(&shop.seller).await, Ok(286));
}

#[tokio::test]
async fn deleting_the_seller_keeps_lots_and_proceeds_for_the_account() {
    let shop = setup("pawn_deletion", 1_000).await;
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    give(&shop.game, &shop.seller, bag_item(2, "apple", 1)).await;
    let dagger = shop.list(1, 1, 100).await.unwrap().id;
    let apple = shop.list(2, 1, 50).await.unwrap().id;
    shop.log_off(&shop.seller).await;
    let account = shop.auth.login_google("Seller").unwrap();
    shop.auth
        .delete_character(&account, shop.seller.character_id())
        .unwrap();
    shop.buy(dagger, 100).await.unwrap();
    let alt = enter(&shop.game, &shop.auth, &account, "SellerAlt", 0).await;
    assert_eq!(shop.collect(&alt).await, Ok(95));
    shop.withdraw(&alt, apple).await.unwrap();
    assert_eq!(shop.saved(&alt), [("apple".to_string(), 1)]);
}

#[tokio::test]
async fn a_restart_keeps_the_shop_and_never_reissues_a_stored_item_id() {
    let shop = setup("pawn_restart", 1_000).await;
    give(&shop.game, &shop.seller, bag_item(5_000, "dagger", 1)).await;
    let id = shop.list(5_000, 1, 100).await.unwrap().id;
    let reopened = AuthService::new(shop.db_path.clone()).unwrap();
    assert_eq!(reopened.last_item_id().unwrap(), 5_000);
    let stored = reopened
        .pawn_listing(shop.buyer.character_id(), id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.item_id, Some(5_000));
}

#[tokio::test]
async fn listing_clears_a_former_holders_unsaved_copy() {
    let shop = setup("pawn_stale_copy", 0).await;
    let row = crate::auth::ItemRow {
        locked: false,
        lent: false,
        item_def_id: "dagger".into(),
        quantity: 1,
        equip_slot: None,
        enchant: 0,
        cape_color: None,
        cape_texture: None,
        item_id: Some(1),
    };
    shop.auth
        .save_batch(
            &[],
            &[(shop.buyer.character_id(), vec![row])],
            &[],
            &[],
            None,
        )
        .unwrap();
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    shop.list(1, 1, 100).await.unwrap();
    assert!(shop.saved(&shop.buyer).is_empty());
}

#[tokio::test]
async fn browsing_filters_sorts_and_pages() {
    let shop = setup("pawn_browse", 0).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 30)).await;
    give(&shop.game, &shop.buyer, bag_item(2, "bread", 30)).await;
    for price in 1..=15 {
        shop.list(1, 1, price * 10).await.unwrap();
        shop.list_as(&shop.buyer, 2, 1, price * 10 + 5)
            .await
            .unwrap();
    }
    let (page, total) = shop.browse(&[], PawnSort::PriceAsc, 0).await;
    assert_eq!((page.len(), total, page[0].price), (20, 30, 10));
    let (rest, _) = shop.browse(&[], PawnSort::PriceAsc, 1).await;
    assert_eq!((rest.len(), rest[9].price), (10, 155));
    let (page, total) = shop.browse(&["bread"], PawnSort::PriceDesc, 0).await;
    assert_eq!((page.len(), total, page[0].price), (15, 15, 155));
    assert!(page.iter().all(|lot| lot.own));
    assert_eq!(shop.browse(&["no_such"], PawnSort::Newest, 0).await.1, 0);
    let (page, _) = shop.browse(&[], PawnSort::Newest, u32::MAX).await;
    assert!(page.is_empty());
}

#[tokio::test]
async fn the_shop_needs_the_pawnbroker_beside_a_living_player() {
    let shop = setup("pawn_reach", 0).await;
    let g = &shop.game;
    give(g, &shop.seller, bag_item(1, "dagger", 1)).await;
    let impostor = enter(
        g,
        &shop.auth,
        &shop.auth.login_google("Fake").unwrap(),
        "Fake",
        0,
    )
    .await;
    let mut rx = shop.rx(&shop.seller).await;
    g.list_pawn_item(&shop.seller, &impostor, 1, 1, 10, &shop.auth)
        .await;
    assert_eq!(
        outcome(&drain(&mut rx), PawnAction::Listed),
        Err(Refusal::TooFar)
    );
    g.players
        .write()
        .await
        .get_mut(&shop.seller)
        .unwrap()
        .health = 0;
    assert_eq!(shop.list(1, 1, 10).await, Err(Refusal::Defeated));
    {
        let mut players = g.players.write().await;
        let seller = players.get_mut(&shop.seller).unwrap();
        seller.health = 10;
        seller.position.x = 50.0;
    }
    assert_eq!(shop.list(1, 1, 10).await, Err(Refusal::TooFar));
    assert_eq!(shop.bag(&shop.seller).await.len(), 1);
}

#[tokio::test]
async fn an_online_seller_hears_of_the_sale() {
    let shop = setup("pawn_notice", 1_000).await;
    shop.game.adjust_gold(&shop.seller, 1).await;
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    let id = shop.list(1, 1, 200).await.unwrap().id;
    let mut rx = shop.rx(&shop.seller).await;
    shop.buy(id, 200).await.unwrap();
    assert!(drain(&mut rx).iter().any(|message| matches!(
        message,
        ServerMessage::PawnshopNotice {
            sold: 1,
            proceeds: 191,
            expired: 0
        }
    )));
}

#[tokio::test]
async fn proceeds_stay_at_the_shop_when_collected_during_a_logout() {
    let shop = setup("pawn_logout_race", 1_000).await;
    shop.game.adjust_gold(&shop.seller, 5).await;
    give(&shop.game, &shop.seller, bag_item(1, "dagger", 1)).await;
    give(&shop.game, &shop.seller, bag_item(2, "peddler_stall", 1)).await;
    let id = shop.list(1, 1, 1_000).await.unwrap().id;
    shop.buy(id, 1_000).await.unwrap();
    shop.game.use_item(&shop.seller, 2).await;
    assert!(shop.game.stall_of(&shop.seller).await.is_some());
    assert_eq!(shop.list(2, 1, 10).await, Err(Refusal::ItemInUse));
    shop.game
        .persist_and_detach_player(&shop.seller, &shop.auth)
        .await;
    assert_eq!(shop.collect(&shop.seller).await, Err(Refusal::ServerError));
    assert_eq!(shop.state(&shop.seller).await.2, 955);
    assert_eq!(shop.saved_gold("Seller", &shop.seller), 0);
}

#[tokio::test]
async fn two_characters_of_one_account_cannot_race_past_the_limit() {
    let shop = setup("pawn_limit_race", 0).await;
    let account = shop.auth.login_google("Seller").unwrap();
    let alt = enter(&shop.game, &shop.auth, &account, "SellerAlt", 0).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 20)).await;
    give(&shop.game, &alt, bag_item(2, "apple", 20)).await;
    for _ in 0..14 {
        shop.list(1, 1, 10).await.unwrap();
    }
    let (a, b) = tokio::join!(shop.list(1, 1, 10), shop.list_as(&alt, 2, 1, 10));
    assert!(a.is_ok() != b.is_ok(), "{a:?} {b:?}");
    let left = shop.bag(&shop.seller).await[0].quantity + shop.bag(&alt).await[0].quantity;
    assert_eq!(left, 25);
}

#[tokio::test]
async fn a_bought_stack_joins_the_one_in_the_bag() {
    let shop = setup("pawn_merge", 100).await;
    give(&shop.game, &shop.seller, bag_item(1, "apple", 4)).await;
    give(&shop.game, &shop.buyer, bag_item(2, "apple", 3)).await;
    let id = shop.list(1, 4, 40).await.unwrap().id;
    shop.buy(id, 40).await.unwrap();
    let bag = shop.bag(&shop.buyer).await;
    assert_eq!((bag.len(), bag[0].quantity), (1, 7));
    assert_eq!(shop.saved(&shop.buyer), [("apple".to_string(), 7)]);
}

#[tokio::test]
async fn collecting_proceeds_saves_a_recent_merchant_sale() {
    let shop = setup("pawn_merchant", 1_000).await;
    let mut rica = make_player("npc_rica", 0.0, 0.0);
    rica.is_official_npc = true;
    rica.name = "Rica".into();
    shop.game.add_player(rica).await;
    give(&shop.game, &shop.seller, bag_item(7, "iron_sword", 1)).await;
    give(&shop.game, &shop.seller, bag_item(8, "apple", 1)).await;
    let id = shop.list(8, 1, 100).await.unwrap().id;
    shop.buy(id, 100).await.unwrap();
    shop.game.sell_item(&shop.seller, &pid("npc_rica"), 7).await;
    assert!(shop.bag(&shop.seller).await.is_empty());
    let payout = shop.game.get_player_gold(&shop.seller).await;
    assert!(payout > 0);
    assert_eq!(shop.collect(&shop.seller).await, Ok(95));
    let gold = shop.saved_gold("Seller", &shop.seller);
    assert_eq!(gold, payout + 95);
    assert_eq!(
        shop.saved(&shop.seller),
        vec![],
        "saved gold {gold}, payout {payout}"
    );
}

#[tokio::test]
async fn listing_a_picked_up_stack_leaves_no_copy_with_the_dropper() {
    let shop = setup("pawn_stack_transfer", 1_000).await;
    give(&shop.game, &shop.buyer, bag_item(7, "apple", 10)).await;
    let id = shop.list_as(&shop.buyer, 7, 1, 100).await.unwrap().id;
    shop.withdraw(&shop.buyer, id).await.unwrap();
    assert_eq!(shop.saved(&shop.buyer), [("apple".to_string(), 10)]);
    shop.game
        .drop_items(
            &shop.buyer,
            vec![BagLineItem {
                instance_id: 7,
                qty: 10,
            }],
        )
        .await;
    assert!(shop.bag(&shop.buyer).await.is_empty());
    shop.game.pickup_nearby_items(&shop.seller).await;
    let taken = shop.bag(&shop.seller).await[0].clone();
    shop.list(taken.instance_id, 10, 100).await.unwrap();
    assert_eq!(shop.state(&shop.seller).await.0[0].quantity, 10);
    assert_eq!(shop.saved(&shop.buyer), vec![]);
}

#[tokio::test]
async fn a_failed_stack_drop_restores_the_whole_batch() {
    let shop = setup("pawn_stack_rollback", 0).await;
    let game = &shop.game;
    let seller = &shop.seller;
    give(game, seller, bag_item(1, "iron_arrow", 10)).await;
    give(game, seller, bag_item(2, "dagger", 1)).await;
    give(game, seller, bag_item(3, "iron_sword", 1)).await;
    game.equip_item(seller, 3).await;
    let before = game.get_player_inventory(seller).await.unwrap();
    assert!(before.equipped.contains_key(&EquipSlot::MainHand));
    let conn = rusqlite::Connection::open(&shop.db_path).unwrap();
    conn.execute_batch(
        "CREATE TRIGGER fail_drop BEFORE INSERT ON items BEGIN SELECT RAISE(ABORT, 'down'); END;",
    )
    .unwrap();
    let lines = vec![
        BagLineItem {
            instance_id: 1,
            qty: 4,
        },
        BagLineItem {
            instance_id: 2,
            qty: 1,
        },
        BagLineItem {
            instance_id: 3,
            qty: 1,
        },
    ];
    game.drop_items(seller, lines.clone()).await;
    let after = game.get_player_inventory(seller).await.unwrap();
    assert_eq!(after.bag, before.bag);
    assert_eq!(after.equipped, before.equipped);
    assert_eq!(game.ground_items.read().await.all_items().count(), 0);
    conn.execute_batch("DROP TRIGGER fail_drop").unwrap();
    game.drop_items(seller, lines).await;
    assert_eq!(shop.saved(seller), [("iron_arrow".to_string(), 6)]);
    assert_eq!(game.ground_items.read().await.all_items().count(), 3);
}
