use super::{
    auth_db,
    inventory::{hold_one, serialize_inventory},
    GameState,
};
use crate::auth::{AuthError, AuthService, CharacterSaveData, ItemRow};
use crate::types::{Player, PlayerId, ServerMessage};
use onlinerpg_shared::land::LAND_CLAIM_MIN_LEVEL;
use onlinerpg_terrain::land::{plot_addr, LandGrade, PlotAddr};
use std::{collections::HashSet, sync::LazyLock};

static LAND_CLAIM_LEVEL_ERROR: LazyLock<String> = LazyLock::new(|| {
    format!("You must be level {LAND_CLAIM_MIN_LEVEL} or higher to use a Land Deed.")
});

pub(super) fn plot_key(addr: PlotAddr) -> (i32, i32, u8) {
    let tile = (addr.index / 4) as i32;
    (
        addr.rx * 16 + tile % 16,
        addr.rz * 16 + tile / 16,
        (addr.index % 4) as u8,
    )
}

impl GameState {
    pub async fn tick_land_taxes(&self, auth: &AuthService) {
        let month = self
            .current_game_day()
            .div_euclid(super::time::GAME_DAYS_PER_MONTH);
        let mut last = self.land_tax_last_month.lock().await;
        let _persistence = self.persistence_lock.lock().await;
        if *last != Some(month) {
            let online = self
                .player_characters
                .read()
                .await
                .keys()
                .map(|id| id.character_id())
                .collect::<Vec<_>>();
            let auth_copy = auth.clone();
            match auth_db(move || auth_copy.collect_land_taxes(month, &online)).await {
                Ok(()) => *last = Some(month),
                Err(error) => {
                    tracing::warn!(%error, "Failed to collect land taxes");
                    return;
                }
            }
        }
        let auth_copy = auth.clone();
        match auth_db(move || auth_copy.foreclosed_estates()).await {
            Ok(estates) => {
                for estate in estates {
                    if let Err(error) = self.remove_estate_buildings(auth, &[estate], &[]).await {
                        tracing::warn!(%error, "Failed to clean up foreclosed estate; will retry");
                    }
                }
            }
            Err(error) => tracing::warn!(%error, "Failed to load foreclosed estates"),
        }
        if let Err(error) = self.apply_estate_house_claims(auth).await {
            tracing::warn!(%error, "Failed to apply abandoned house claims; will retry");
        }
        drop(_persistence);
        drop(last);
        self.evacuate_estate_occupants().await;
    }

    pub async fn land_account_action(
        &self,
        player_id: &PlayerId,
        merchant_id: &PlayerId,
        transfer: Option<(i64, bool)>,
        auth: &AuthService,
    ) {
        let result = match self.land_registrar(player_id, merchant_id).await {
            Some(trader) => {
                if !self.has_open_shop(merchant_id, player_id).await {
                    self.tee_shop_state_to_watchers(player_id, merchant_id, &trader)
                        .await;
                }
                self.try_land_account_action(player_id, transfer, auth)
                    .await
            }
            None => Err("Visit the Land Registrar to manage your tax account."),
        };
        let (account, error) = match result {
            Ok(account) => (account, None),
            Err(reason) => (Default::default(), Some(reason.to_string())),
        };
        let now = self.current_total_game_seconds();
        let month_seconds = super::time::GAME_DAYS_PER_MONTH * super::time::GAME_SECONDS_PER_DAY;
        let next = (now.div_euclid(month_seconds) + 1) * month_seconds;
        self.send_direct_message(
            player_id,
            ServerMessage::LandAccountState {
                merchant_player_id: *merchant_id,
                treasury: account.treasury,
                plots: account.plots,
                monthly_tax: account.monthly_tax(),
                next_tax: if account.free_months > 0 {
                    0
                } else {
                    account.monthly_tax()
                },
                next_due: Self::total_game_seconds_to_datetime(next),
                due_in_seconds: ((next - now) as f64 / super::time::GAME_SECONDS_PER_REAL_SECOND)
                    .ceil() as u64,
                missed: account.missed,
                recovery_cost: account.recovery_cost(),
                free_months: account.free_months,
                error,
            },
        )
        .await;
    }

    async fn try_land_account_action(
        &self,
        player_id: &PlayerId,
        transfer: Option<(i64, bool)>,
        auth: &AuthService,
    ) -> Result<crate::auth::LandAccount, &'static str> {
        self.tick_land_taxes(auth).await;
        let auth = auth.clone();
        let Some((amount, deposit)) = transfer else {
            let character_id = self
                .character_id_of(player_id)
                .await
                .ok_or("Character not found.")?;
            return auth_db(move || auth.land_account(character_id))
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "Failed to read land account");
                    "Tax account is temporarily unavailable."
                });
        };
        // A deposit is held before the write; a withdrawal lands after it.
        let (held, credit) = if deposit {
            (amount.max(0), 0)
        } else {
            (0, amount)
        };
        let account = self
            .estate_gold_write(player_id, held, credit, move |character, rows| {
                Ok(auth
                    .transfer_land_gold(character, &rows, amount, deposit)?
                    .map(|(_, account)| account))
            })
            .await?;
        let player = self.player_name_of(player_id).await;
        let action = if deposit { "deposit" } else { "withdraw" };
        tracing::info!(
            %player,
            action,
            amount,
            treasury = account.treasury,
            "estate tax account transfer"
        );
        Ok(account)
    }

    /// Move gold between a player and an estate tax account. `held` leaves
    /// the live balance before `write` and returns if it refuses or fails;
    /// `credit` lands once it succeeds. `write` is handed the balance from
    /// before the hold, which the DB re-checks the amount against.
    pub(super) async fn estate_gold_write<T, F>(
        &self,
        player_id: &PlayerId,
        held: i64,
        credit: i64,
        write: F,
    ) -> Result<T, &'static str>
    where
        T: Send + 'static,
        F: FnOnce(CharacterSaveData, Vec<ItemRow>) -> Result<Result<T, &'static str>, AuthError>
            + Send
            + 'static,
    {
        let _persistence = self.persistence_lock.lock().await;
        if self
            .reject_if_trading(player_id, "transfer tax funds")
            .await
        {
            return Err("Finish your player trade before transferring tax funds.");
        }
        let mut character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        let rows = {
            let inventories = self.inventories.read().await;
            serialize_inventory(inventories.get(player_id).ok_or("Inventory not found.")?)
        };
        {
            let mut gold = self.player_gold.write().await;
            let balance = gold.get_mut(player_id).ok_or("Gold balance not found.")?;
            if *balance < held {
                return Err("You do not have enough gold.");
            }
            character.gold = *balance;
            *balance -= held;
        }
        let outcome = auth_db(move || write(character, rows))
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Failed to transfer estate gold");
                "Transfer could not be saved. Your gold was not moved."
            })
            .flatten();
        match outcome {
            Ok(value) => {
                self.adjust_gold(player_id, credit).await;
                self.mark_dirty(player_id).await;
                self.send_gold_update(player_id).await;
                Ok(value)
            }
            Err(error) => {
                self.adjust_gold(player_id, held).await;
                Err(error)
            }
        }
    }

    pub async fn try_preview_land_claim(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) -> bool {
        let is_document = self
            .inventories
            .read()
            .await
            .get(player_id)
            .is_some_and(|inv| {
                inv.bag.iter().any(|item| {
                    item.instance_id == instance_id
                        && item.item_def_id == "land_deed"
                        && item.quantity == 1
                })
            });
        if !is_document {
            return false;
        }
        let players = self.players.read().await;
        let Some(player) = players.get(player_id).cloned() else {
            return true;
        };
        drop(players);
        let plot @ (tile_x, tile_z, quadrant) =
            plot_key(plot_addr(player.position.x, player.position.z));
        let reason = self
            .check_land_preview(player_id, instance_id, &player, plot, auth)
            .await
            .err()
            .map(str::to_string);
        self.send_direct_message(
            player_id,
            ServerMessage::LandClaimPrompt {
                instance_id,
                tile_x,
                tile_z,
                quadrant,
                reason,
            },
        )
        .await;
        true
    }

    async fn check_land_preview(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        player: &Player,
        plot: (i32, i32, u8),
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        if self.trade_reserved_quantity(player_id, instance_id).await > 0 {
            return Err("This Land Deed is reserved for trade.");
        }
        let addr = claim_location(player, plot)?;
        self.check_land_grade(addr).await?;
        let character_id = self
            .character_id_of(player_id)
            .await
            .ok_or("Character not found.")?;
        let auth = auth.clone();
        auth_db(move || auth.check_homestead_claim(character_id, plot))
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Failed to check land claim");
                "Land registration is temporarily unavailable."
            })?
    }

    async fn check_land_grade(&self, addr: PlotAddr) -> Result<(), &'static str> {
        let grades = self
            .terrain_io
            .read_land_grades(addr.rx, addr.rz)
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Failed to read land grades");
                "Land registration is temporarily unavailable."
            })?;
        let grade = match grades {
            Some(grades) => LandGrade::try_from(grades[addr.index])
                .map_err(|_| "This plot has an invalid land grade.")?,
            None => crate::land_grades::default_grade(addr),
        };
        match grade {
            LandGrade::Homestead => Ok(()),
            LandGrade::Crown => Err("Crown land cannot be claimed with a Land Deed."),
            LandGrade::Reserved => Err("This plot is reserved and cannot be claimed."),
        }
    }

    pub async fn claim_land(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        plot: (i32, i32, u8),
        auth: &AuthService,
    ) {
        let result = self
            .try_claim_land(player_id, instance_id, plot, auth)
            .await;
        match result {
            Ok(estate_id) => {
                let (tile_x, tile_z, quadrant) = plot;
                self.send_direct_message(
                    player_id,
                    ServerMessage::LandClaimed {
                        estate_id,
                        tile_x,
                        tile_z,
                        quadrant,
                    },
                )
                .await;
            }
            Err(reason) => {
                self.send_direct_message(
                    player_id,
                    ServerMessage::LandRejected {
                        reason: reason.to_string(),
                    },
                )
                .await
            }
        }
    }

    async fn try_claim_land(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        plot: (i32, i32, u8),
        auth: &AuthService,
    ) -> Result<i64, &'static str> {
        self.tick_land_taxes(auth).await;
        if self.trade_reserved_quantity(player_id, instance_id).await > 0 {
            return Err("This Land Deed is reserved for trade.");
        }
        let persistence = self.persistence_lock.lock().await;
        let character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        let addr = {
            let players = self.players.read().await;
            let player = players.get(player_id).ok_or("Character not found.")?;
            claim_location(player, plot)?
        };
        self.check_land_grade(addr).await?;
        let houses = self
            .abandoned_houses_for_claim(character.character_id, plot, auth)
            .await?;
        let (hold, rows) = {
            let mut inventories = self.inventories.write().await;
            let inventory = inventories
                .get_mut(player_id)
                .ok_or("Inventory not found.")?;
            let hold = hold_one(&mut inventory.bag, |item| {
                item.instance_id == instance_id
                    && item.item_def_id == "land_deed"
                    && item.quantity == 1
            })
            .ok_or("Land Deed not found in your bag.")?;
            (hold, serialize_inventory(inventory))
        };
        let auth_copy = auth.clone();
        let month = self
            .current_game_day()
            .div_euclid(super::time::GAME_DAYS_PER_MONTH);
        let outcome =
            auth_db(move || auth_copy.claim_homestead(&character, plot, &rows, month, &houses))
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "Failed to commit land claim");
                    "Land registration could not be saved. Your Land Deed was not consumed."
                })
                .flatten();
        let estate_id = self.finish_bag_write(player_id, hold, &[], outcome).await?;
        if let Err(error) = self.apply_estate_house_claims(auth).await {
            tracing::warn!(%error, "Failed to apply abandoned house claims; will retry");
        }
        drop(persistence);
        Ok(estate_id)
    }

    async fn abandoned_houses_for_claim(
        &self,
        character_id: i64,
        plot: (i32, i32, u8),
        auth: &AuthService,
    ) -> Result<Vec<(String, String)>, &'static str> {
        let houses = self.housing_io.read_all_houses().await.map_err(|error| {
            tracing::warn!(%error, "Failed to load houses for land claim");
            "Land registration could not check existing houses. Your Land Deed was not consumed."
        })?;
        let houses: Vec<_> = houses
            .into_iter()
            .filter_map(|house| {
                let owner_id = house.owner_id.parse::<i64>().ok().filter(|id| *id > 0)?;
                Some((house, owner_id))
            })
            .collect();
        if houses.is_empty() {
            return Ok(Vec::new());
        }
        let owner_ids: Vec<_> = houses
            .iter()
            .map(|(_, owner_id)| *owner_id)
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        let auth_copy = auth.clone();
        let (owners, plots) = auth_db(move || {
            Ok::<_, crate::auth::AuthError>((
                auth_copy.character_names(&owner_ids)?,
                auth_copy.homestead_plots(character_id)?,
            ))
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Failed to check abandoned house ownership");
            "Land registration could not check existing houses. Your Land Deed was not consumed."
        })?;
        let mut plots: HashSet<_> = plots.into_iter().collect();
        plots.insert(plot);
        Ok(houses
            .into_iter()
            .filter(|(house, owner_id)| {
                if owners.contains_key(owner_id) {
                    return false;
                }
                let cells = super::house_building::foundation_cells(house);
                !cells.is_empty()
                    && cells
                        .into_iter()
                        .all(|(x, z)| plots.contains(&plot_key(plot_addr(x, z))))
            })
            .map(|(house, _)| (house.id, house.owner_id))
            .collect())
    }
}

fn claim_location(player: &Player, plot: (i32, i32, u8)) -> Result<PlotAddr, &'static str> {
    if player.health == 0 {
        return Err("You must be alive to claim land.");
    }
    if player.level < LAND_CLAIM_MIN_LEVEL {
        return Err(&LAND_CLAIM_LEVEL_ERROR);
    }
    if player.floor_level != 0 {
        return Err("Stand on outdoor ground to claim land.");
    }
    let addr = plot_addr(player.position.x, player.position.z);
    if !player.position.x.is_finite()
        || !player.position.z.is_finite()
        || !(-16..16).contains(&addr.rz)
    {
        return Err("This location is outside the claimable world.");
    }
    if plot_key(addr) != plot {
        return Err("You left the selected plot. Use the Land Deed again.");
    }
    Ok(addr)
}
