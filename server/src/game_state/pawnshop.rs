//! Consignment pawnshop (doc/PAWNSHOP.md). Lots and proceeds live in the
//! database; every change commits there before the player's bag or gold keeps it.

use super::inventory::{hold_from_bag, rows_with_inserts, serialize_inventory, BagHold, BagInsert};
use super::road_patrol::NpcReach;
use super::{auth_db, GameState};
use crate::auth::{AuthError, AuthService, CharacterSaveData, NewPawnListing, StoredPawnListing};
use crate::metrics::GoldSink;
use crate::types::{PlayerId, ServerMessage};
use crate::world_config::world_config;
use onlinerpg_shared::inventory::PlayerInventory;
use onlinerpg_shared::pawnshop::{
    PawnAction, PawnListing, PawnRefusal, PawnSort, PAWNBROKER, PAWN_FILTER_MAX, PAWN_MAX_PRICE,
};

const TIP_HAT_ITEM: &str = "tip_hat";

fn failed(error: AuthError) -> PawnRefusal {
    tracing::error!(%error, "Pawnshop request failed");
    PawnRefusal::ServerError
}

impl GameState {
    async fn at_pawnbroker(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
    ) -> Result<i64, PawnRefusal> {
        self.at_registry_npc(player_id, npc_player_id, PAWNBROKER)
            .await
            .map_err(|reach| match reach {
                NpcReach::TooFar => PawnRefusal::TooFar,
                NpcReach::Asleep => PawnRefusal::Asleep,
            })?;
        {
            let players = self.players.read().await;
            let player = players.get(player_id).ok_or(PawnRefusal::TooFar)?;
            if player.is_official_npc {
                return Err(PawnRefusal::NotAllowed);
            }
            if player.health == 0 {
                return Err(PawnRefusal::Defeated);
            }
        }
        self.character_id_of(player_id)
            .await
            .ok_or(PawnRefusal::ServerError)
    }

    pub(crate) async fn refuse_pawn(&self, player_id: &PlayerId, reason: PawnRefusal) {
        self.send_direct_message(player_id, ServerMessage::PawnshopRefused { reason })
            .await;
    }

    async fn pawnshop_state(
        &self,
        character_id: i64,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) -> Result<ServerMessage, PawnRefusal> {
        let db = auth.clone();
        let account = auth_db(move || db.pawn_account(character_id))
            .await
            .map_err(failed)?;
        Ok(ServerMessage::PawnshopState {
            npc_player_id: *npc_player_id,
            terms: world_config().pawnshop.terms(),
            listings: account.listings,
            sales: account.sales,
            proceeds: account.proceeds,
        })
    }

    pub async fn open_pawnshop(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        match self.at_pawnbroker(player_id, npc_player_id).await {
            Ok(_) => {
                self.send_pawnshop_state(player_id, npc_player_id, auth)
                    .await
            }
            Err(reason) => self.refuse_pawn(player_id, reason).await,
        }
    }

    async fn send_pawnshop_state(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        let state = match self.character_id_of(player_id).await {
            Some(character_id) => self.pawnshop_state(character_id, npc_player_id, auth).await,
            None => Err(PawnRefusal::ServerError),
        };
        match state {
            Ok(message) => self.send_direct_message(player_id, message).await,
            Err(reason) => self.refuse_pawn(player_id, reason).await,
        }
    }

    pub async fn browse_pawnshop(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        item_def_ids: Vec<String>,
        sort: PawnSort,
        page: u32,
        auth: &AuthService,
    ) {
        let character_id = match self.at_pawnbroker(player_id, npc_player_id).await {
            Ok(id) => id,
            Err(reason) => return self.refuse_pawn(player_id, reason).await,
        };
        let filtered = !item_def_ids.is_empty();
        let mut kinds: Vec<String> = item_def_ids
            .into_iter()
            .take(PAWN_FILTER_MAX)
            .filter(|id| self.item_defs.get(id).is_some())
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        let found = if filtered && kinds.is_empty() {
            Ok((Vec::new(), 0))
        } else {
            let db = auth.clone();
            auth_db(move || db.browse_pawnshop(character_id, &kinds, sort, page)).await
        };
        match found {
            Ok((listings, total)) => {
                self.send_direct_message(
                    player_id,
                    ServerMessage::PawnshopPage {
                        listings,
                        page,
                        total,
                    },
                )
                .await
            }
            Err(error) => self.refuse_pawn(player_id, failed(error)).await,
        }
    }

    pub async fn list_pawn_item(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        instance_id: u64,
        quantity: u32,
        price: i64,
        auth: &AuthService,
    ) {
        let done = self
            .try_list_pawn_item(player_id, npc_player_id, instance_id, quantity, price, auth)
            .await;
        self.finish_pawn(player_id, npc_player_id, PawnAction::Listed, done, auth)
            .await;
    }

    pub async fn buy_pawn_item(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        listing_id: i64,
        price: i64,
        auth: &AuthService,
    ) {
        let done = self
            .try_take_pawn_item(player_id, npc_player_id, listing_id, Some(price), auth)
            .await;
        self.finish_pawn(player_id, npc_player_id, PawnAction::Bought, done, auth)
            .await;
    }

    pub async fn withdraw_pawn_item(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        listing_id: i64,
        auth: &AuthService,
    ) {
        let done = self
            .try_take_pawn_item(player_id, npc_player_id, listing_id, None, auth)
            .await;
        self.finish_pawn(player_id, npc_player_id, PawnAction::Withdrawn, done, auth)
            .await;
    }

    pub async fn collect_pawn_proceeds(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) {
        match self
            .try_collect_pawn_proceeds(player_id, npc_player_id, auth)
            .await
        {
            Ok(copper) => {
                self.send_direct_message(player_id, ServerMessage::PawnshopCollected { copper })
                    .await;
                self.send_pawnshop_state(player_id, npc_player_id, auth)
                    .await;
            }
            Err(reason) => self.refuse_pawn(player_id, reason).await,
        }
    }

    async fn finish_pawn(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        action: PawnAction,
        done: Result<PawnListing, PawnRefusal>,
        auth: &AuthService,
    ) {
        match done {
            Ok(listing) => {
                self.send_direct_message(
                    player_id,
                    ServerMessage::PawnshopDone { action, listing },
                )
                .await;
                self.send_pawnshop_state(player_id, npc_player_id, auth)
                    .await;
            }
            Err(reason) => self.refuse_pawn(player_id, reason).await,
        }
    }

    /// Called with the persistence lock held.
    async fn pawn_save_data(&self, player_id: &PlayerId) -> Result<CharacterSaveData, PawnRefusal> {
        if self.live_session(player_id).await.is_some() {
            return Err(PawnRefusal::Trading);
        }
        // Logging out: gold may already live on with an offline stall.
        if !self.inventories.read().await.contains_key(player_id) {
            return Err(PawnRefusal::ServerError);
        }
        self.get_player_save_data(player_id)
            .await
            .ok_or(PawnRefusal::ServerError)
    }

    async fn try_list_pawn_item(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        instance_id: u64,
        quantity: u32,
        price: i64,
        auth: &AuthService,
    ) -> Result<PawnListing, PawnRefusal> {
        let character_id = self.at_pawnbroker(player_id, npc_player_id).await?;
        if !(1..=PAWN_MAX_PRICE).contains(&price) {
            return Err(PawnRefusal::BadPrice);
        }
        if quantity == 0 {
            return Err(PawnRefusal::BadQuantity);
        }
        let _persistence = self.persistence_lock.lock().await;
        let character = self.pawn_save_data(player_id).await?;
        let stall_locked = self.stall_locked_instances(player_id).await;
        let tip_hat_out = self.tip_hats.read().await.contains_key(player_id);
        let (hold, rows, lot) = {
            let mut inventories = self.inventories.write().await;
            let inventory = inventories
                .get_mut(player_id)
                .ok_or(PawnRefusal::ServerError)?;
            let item = inventory
                .bag
                .iter()
                .find(|item| item.instance_id == instance_id)
                .ok_or(PawnRefusal::ItemMissing)?;
            if item.lent {
                return Err(PawnRefusal::ItemLent);
            }
            if item.locked {
                return Err(PawnRefusal::ItemLocked);
            }
            if self.item_defs.untradeable(&item.item_def_id) {
                return Err(PawnRefusal::ItemUntradeable);
            }
            if stall_locked.contains(&instance_id)
                || (tip_hat_out && item.item_def_id == TIP_HAT_ITEM)
            {
                return Err(PawnRefusal::ItemInUse);
            }
            if quantity > item.quantity {
                return Err(PawnRefusal::BadQuantity);
            }
            let lot = NewPawnListing {
                item_def_id: item.item_def_id.clone(),
                quantity,
                enchant: item.enchant,
                cape_color: item.cape_color.clone(),
                cape_texture: item.cape_texture.clone(),
                item_id: (!self.item_defs.stackable(&item.item_def_id)).then_some(instance_id),
                price,
            };
            let hold = hold_from_bag(&mut inventory.bag, [(instance_id, quantity)])
                .ok_or(PawnRefusal::ItemMissing)?;
            (hold, serialize_inventory(inventory), lot)
        };
        let db = auth.clone();
        let item_id = lot.item_id;
        let saved = auth_db(move || {
            db.list_pawn_item(&character, &rows, &lot, &world_config().pawnshop.terms())
        })
        .await
        .unwrap_or_else(|error| Err(failed(error)));
        let listing = self.finish_bag_write(player_id, hold, &[], saved).await?;
        self.mark_dirty(player_id).await;
        tracing::info!(target: "item_audit", action = "pawn_list", listing = listing.id,
            character_id, item_def_id = listing.item_def_id, quantity, enchant = listing.enchant,
            ?item_id, price, "pawnshop");
        Ok(listing)
    }

    /// Move a lot into the player's bag: a purchase at `price`, or their own
    /// account's lot back when `None`.
    async fn try_take_pawn_item(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        listing_id: i64,
        price: Option<i64>,
        auth: &AuthService,
    ) -> Result<PawnListing, PawnRefusal> {
        let character_id = self.at_pawnbroker(player_id, npc_player_id).await?;
        let db = auth.clone();
        let StoredPawnListing { listing, item_id } =
            auth_db(move || db.pawn_listing(character_id, listing_id))
                .await
                .map_err(failed)?
                .ok_or(PawnRefusal::Gone)?;
        match price {
            Some(_) if listing.own => return Err(PawnRefusal::OwnListing),
            Some(_) if listing.secs_left == 0 => return Err(PawnRefusal::Gone),
            Some(price) if price != listing.price => return Err(PawnRefusal::PriceChanged),
            None if !listing.own => return Err(PawnRefusal::Gone),
            _ => {}
        }
        let cost = price.unwrap_or(0);
        let stackable = self.item_defs.stackable(&listing.item_def_id);

        let persistence = self.persistence_lock.lock().await;
        let mut character = self.pawn_save_data(player_id).await?;
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let insert = BagInsert {
            quantity: listing.quantity,
            kept_id: item_id,
            ..BagInsert::one(stackable, &listing.item_def_id, listing.enchant, 0)
        }
        .with_cape_skin(listing.cape_color.clone(), listing.cape_texture.clone());
        let first_id = self.reserve_instance_ids(insert.ids_reserved()).await;
        let inserts = [BagInsert {
            first_instance_id: first_id,
            ..insert
        }];
        let rows = {
            let mut gold = self.player_gold.write().await;
            let balance = gold.get_mut(player_id).ok_or(PawnRefusal::ServerError)?;
            if *balance < cost {
                return Err(PawnRefusal::NotEnoughGold);
            }
            let inventories = self.inventories.read().await;
            let inventory = inventories.get(player_id).ok_or(PawnRefusal::ServerError)?;
            let added = self.item_defs.weight_with(&listing.item_def_id, armor_mult)
                * listing.quantity as f32;
            if self.calc_total_weight(inventory, armor_mult) + added > max_weight
                || !stack_has_room(inventory, &listing)
            {
                return Err(PawnRefusal::TooHeavy);
            }
            *balance -= cost;
            character.gold = *balance;
            rows_with_inserts(inventory, &inserts)
        };
        let db = auth.clone();
        let saved = auth_db(move || match price {
            Some(price) => db.buy_pawn_item(&character, &rows, listing_id, price),
            None => Ok(db
                .withdraw_pawn_item(&character, &rows, listing_id)?
                .map(|()| Vec::new())),
        })
        .await
        .unwrap_or_else(|error| Err(failed(error)));
        if saved.is_err() && cost > 0 {
            self.adjust_gold(player_id, cost).await;
        }
        let sellers = self
            .finish_bag_write(player_id, BagHold::default(), &inserts, saved)
            .await?;
        self.mark_dirty(player_id).await;
        drop(persistence);
        let action = if price.is_some() {
            "pawn_buy"
        } else {
            "pawn_withdraw"
        };
        tracing::info!(target: "item_audit", action, listing = listing_id, character_id,
            item_def_id = listing.item_def_id, quantity = listing.quantity,
            enchant = listing.enchant, ?item_id, price = cost, "pawnshop");
        if price.is_some() {
            self.send_gold_update(player_id).await;
            if listing.tax > 0 {
                self.record_gold_sink(GoldSink::PawnTax, 1, listing.tax)
                    .await;
            }
            for seller in sellers {
                if let Some(seller_id) = self.player_id_of_character(seller).await {
                    if let Some(notice) = self.pawnshop_notice(seller, auth).await {
                        self.send_direct_message(&seller_id, notice).await;
                    }
                }
            }
        }
        Ok(listing)
    }

    async fn try_collect_pawn_proceeds(
        &self,
        player_id: &PlayerId,
        npc_player_id: &PlayerId,
        auth: &AuthService,
    ) -> Result<i64, PawnRefusal> {
        let character_id = self.at_pawnbroker(player_id, npc_player_id).await?;
        let db = auth.clone();
        let standing = auth_db(move || db.pawn_standing(character_id))
            .await
            .map_err(failed)?;
        if standing.sold == 0 {
            return Err(PawnRefusal::NothingToCollect);
        }
        let _persistence = self.persistence_lock.lock().await;
        let character = self.pawn_save_data(player_id).await?;
        let db = auth.clone();
        let copper = auth_db(move || db.collect_pawn_proceeds(character))
            .await
            .map_err(failed)??;
        self.adjust_gold(player_id, copper).await;
        self.mark_dirty(player_id).await;
        self.send_gold_update(player_id).await;
        tracing::info!(target: "item_audit", action = "pawn_collect", character_id, copper,
            "pawnshop");
        Ok(copper)
    }

    /// `PawnshopNotice` when the account has proceeds or expired lots waiting.
    pub async fn pawnshop_notice(
        &self,
        character_id: i64,
        auth: &AuthService,
    ) -> Option<ServerMessage> {
        let db = auth.clone();
        match auth_db(move || db.pawn_standing(character_id)).await {
            Ok(standing) if standing.sold == 0 && standing.expired == 0 => None,
            Ok(standing) => Some(ServerMessage::PawnshopNotice {
                sold: standing.sold,
                proceeds: standing.proceeds,
                expired: standing.expired,
            }),
            Err(error) => {
                failed(error);
                None
            }
        }
    }
}

/// Whether merging the lot into a stack in the bag keeps every unit.
fn stack_has_room(inventory: &PlayerInventory, listing: &PawnListing) -> bool {
    inventory
        .bag
        .iter()
        .filter(|item| item.item_def_id == listing.item_def_id)
        .all(|item| item.quantity.checked_add(listing.quantity).is_some())
}
