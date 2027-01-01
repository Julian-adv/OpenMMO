use super::inventory::{pickup_quantity, PickupSource, LOOT_CLAIM};
use super::localization::localized;
use super::trading::MAX_TRADE_DISTANCE;
use super::{auth_db, GameState};
use crate::auth::AuthService;
use crate::types::{PlayerId, Position, ServerMessage};
use onlinerpg_shared::{
    pet::{Pet, PetKind, PET_CAPACITY, PET_FETCH_RADIUS, PET_MEAL},
    wrap_world_x, WORLD_WIDTH_X,
};
use std::collections::HashMap;

const RUNAWAY_SECONDS: u32 = 2 * super::time::GAME_SECONDS_PER_DAY as u32;
const PET_FETCH_DELAY_MS: u64 = 1_000;
const MEAL_THRESHOLD: u16 = PET_CAPACITY - PET_MEAL;

#[derive(Hash, PartialEq, Eq)]
pub(super) enum Diner {
    Shelter(PetKind),
    Companion(PlayerId),
}

pub(super) fn treat_for(item: &str) -> Option<PetKind> {
    match item {
        "puppy_treat" => Some(PetKind::Puppy),
        "kitten_treat" => Some(PetKind::Kitten),
        "crow_treat" => Some(PetKind::Crow),
        _ => None,
    }
}

fn in_yard(position: Position, floor: i8) -> bool {
    floor == 0
        && (-1491.5..=-1479.5).contains(&position.x)
        && (4809.6..=4815.5).contains(&position.z)
}

pub(super) struct ShelterMeal {
    kind: PetKind,
    position: Position,
    floor: i8,
    player: PlayerId,
    character: i64,
    instance_id: u64,
    finish: u64,
}

fn cell(pos: Position) -> (i32, i32) {
    (
        (wrap_world_x(pos.x) / PET_FETCH_RADIUS).floor() as i32,
        (pos.z / PET_FETCH_RADIUS).floor() as i32,
    )
}

impl GameState {
    pub(super) async fn visit_pet_shelter(&self, id: &PlayerId, args: &str, auth: &AuthService) {
        let Some(character) = self.character_id_of(id).await else {
            return;
        };
        let Some(name) = crate::npc_defs::npc_defs().npc_name_by_id("pet_keeper") else {
            return;
        };
        let keeper = self.player_id_by_name(name).await;
        let nearby = {
            let players = self.players.read().await;
            let Some(p) = players.get(id) else { return };
            !p.is_official_npc
                && p.health > 0
                && !p.petrified
                && keeper.and_then(|k| players.get(&k)).is_some_and(|k| {
                    k.is_official_npc
                        && k.health > 0
                        && k.floor_level == p.floor_level
                        && (k.position.dist_xz_sq(&p.position)
                            <= MAX_TRADE_DISTANCE * MAX_TRADE_DISTANCE
                            || (in_yard(p.position, p.floor_level)
                                && in_yard(k.position, k.floor_level)))
                })
        };
        if !nearby {
            if args != "adoption" {
                self.send_system_message(id, "Visit Pippa at the animal shelter to do that.")
                    .await;
            }
            return;
        }
        let auth = auth.clone();
        let command = if args == "adoption" {
            String::new()
        } else {
            args.to_owned()
        };
        let guard = self.persistence_lock.lock().await;
        let active = self
            .players
            .read()
            .await
            .get(id)
            .and_then(|p| p.pet.clone());
        let state = match auth_db(move || auth.pet_shelter(character, &command, active)).await {
            Ok(state) => state,
            Err(e) => {
                self.send_system_message(id, e.client_message()).await;
                return;
            }
        };
        let pet = state.pet.clone().filter(|_| !state.boarded);
        self.set_companion(id, pet).await;
        drop(guard);
        self.send_direct_message(id, ServerMessage::PetShelter { state })
            .await;
    }

    async fn set_companion(&self, id: &PlayerId, pet: Option<Pet>) {
        let changed = {
            let mut players = self.players.write().await;
            let Some(p) = players.get_mut(id) else { return };
            if p.pet == pet {
                None
            } else {
                p.pet = pet.clone();
                Some((p.position, p.floor_level))
            }
        };
        if let Some((pos, floor)) = changed {
            self.publish_nearby(
                &pos,
                floor,
                ServerMessage::PlayerPetChanged {
                    player_id: *id,
                    pet,
                },
                None,
            )
            .await;
        }
    }

    pub(super) async fn offer_shelter_treat(
        &self,
        player: &PlayerId,
        character: i64,
        kind: PetKind,
        instance_id: u64,
        position: Position,
        floor: i8,
    ) {
        let diner = {
            let players = self.players.read().await;
            let Some(p) = players.get(player) else { return };
            if p.health == 0 || p.petrified || p.is_official_npc {
                return;
            }
            if let Some(pet) = &p.pet {
                if pet.kind != kind {
                    return;
                }
                if pet.satiety > MEAL_THRESHOLD {
                    drop(players);
                    self.send_system_message(
                        player,
                        localized("pet.full", "Your pet is full. Pick the food back up."),
                    )
                    .await;
                    return;
                }
                Diner::Companion(*player)
            } else if in_yard(position, floor) {
                Diner::Shelter(kind)
            } else {
                return;
            }
        };
        let meal = ShelterMeal {
            kind,
            position,
            floor,
            player: *player,
            character,
            instance_id,
            finish: Self::now_ms() + 5000,
        };
        self.schedule_meal(diner, meal, false).await;
    }

    async fn schedule_meal(&self, diner: Diner, meal: ShelterMeal, continuing: bool) {
        let ShelterMeal {
            kind,
            position,
            floor,
            instance_id,
            player,
            ..
        } = meal;
        let owner = match diner {
            Diner::Companion(id) => Some(id),
            Diner::Shelter(_) => None,
        };
        {
            let mut meals = self.shelter_meals.lock().await;
            if let Some(current) = meals.get(&diner) {
                if continuing {
                    return;
                }
                if self
                    .ground_items
                    .read()
                    .await
                    .contains_key(&current.instance_id)
                {
                    drop(meals);
                    self.send_system_message(
                        &player,
                        localized(
                            "pet.busy",
                            "This animal is eating. Pick your treat back up and try again shortly.",
                        ),
                    )
                    .await;
                    return;
                }
            }
            meals.insert(diner, meal);
        }
        self.publish_nearby(
            &position,
            floor,
            ServerMessage::ShelterFeeding {
                kind,
                instance_id,
                owner,
            },
            None,
        )
        .await;
    }

    pub(super) async fn finish_shelter_meals(&self, auth: &AuthService, now: u64) {
        let due: Vec<_> = self
            .shelter_meals
            .lock()
            .await
            .extract_if(|_, meal| meal.finish <= now)
            .collect();
        for (diner, mut meal) in due {
            if self.character_id_of(&meal.player).await != Some(meal.character) {
                continue;
            }
            let kind = meal.kind;
            let owned = matches!(diner, Diner::Companion(_));
            if owned {
                let players = self.players.read().await;
                let Some(p) = players.get(&meal.player) else {
                    continue;
                };
                if p.pet.as_ref().map(|pet| pet.kind) != Some(kind)
                    || p.health == 0
                    || p.petrified
                    || p.floor_level != meal.floor
                    || p.position.dist_xz_sq(&meal.position) > PET_FETCH_RADIUS * PET_FETCH_RADIUS
                {
                    continue;
                }
            }
            let id = meal.instance_id;
            let (mut food, update) = {
                let mut ground = self.ground_items.write().await;
                let Some(entry) = ground.get_mut(&id) else {
                    continue;
                };
                let food = entry.item.clone();
                let update = if food.quantity == 1 {
                    ground.remove(&id);
                    ServerMessage::GroundItemRemoved {
                        instance_id: id,
                        picked_up_by: None,
                        pet_name: None,
                    }
                } else {
                    entry.item.quantity -= 1;
                    ServerMessage::GroundItemQuantityChanged {
                        instance_id: id,
                        quantity: entry.item.quantity,
                        picked_up_by: None,
                        pet_name: None,
                    }
                };
                (food, update)
            };
            self.publish_nearby(&food.position, food.floor_level, update, None)
                .await;
            let keep_eating = if owned {
                self.change_satiety(&meal.player, Some(kind))
                    .await
                    .map(|satiety| satiety <= MEAL_THRESHOLD)
            } else {
                let service = auth.clone();
                match auth_db(move || service.feed_shelter_animal(meal.character, kind)).await {
                    Ok(Some(state)) => {
                        if self.character_id_of(&meal.player).await != Some(meal.character) {
                            continue;
                        }
                        let more = state.affinity[kind as usize] < 100;
                        self.send_direct_message(&meal.player, ServerMessage::PetShelter { state })
                            .await;
                        Some(more)
                    }
                    Ok(None) => None,
                    Err(e) => {
                        tracing::warn!(%e, "Could not record feeding");
                        None
                    }
                }
            };
            match keep_eating {
                Some(true) if food.quantity > 1 => {
                    meal.finish = now.saturating_add(2000);
                    self.schedule_meal(diner, meal, true).await;
                }
                None => {
                    food.instance_id = self.next_instance_id().await;
                    food.quantity = 1;
                    self.spawn_ground_item(food).await;
                }
                _ => {}
            }
        }
    }

    async fn change_satiety(&self, id: &PlayerId, meal: Option<PetKind>) -> Option<u16> {
        let pet = {
            let mut players = self.players.write().await;
            let pet = players.get_mut(id)?.pet.as_mut()?;
            if let Some(kind) = meal {
                if pet.kind != kind || pet.satiety > MEAL_THRESHOLD {
                    return None;
                }
                pet.satiety += PET_MEAL;
                pet.hungry_seconds = 0;
            } else {
                if pet.satiety == 0 {
                    return None;
                }
                pet.satiety -= 1;
            }
            pet.clone()
        };
        self.mark_dirty(id).await;
        let count = pet.satiety;
        self.send_direct_message(
            id,
            ServerMessage::PlayerPetChanged {
                player_id: *id,
                pet: Some(pet),
            },
        )
        .await;
        if meal.is_some() {
            self.send_system_message(
                id,
                localized(
                    "pet.fed",
                    "Your companion finishes the last bite and looks up at you.",
                ),
            )
            .await;
        } else if count == 0 {
            self.send_system_message(
                id,
                localized(
                    "pet.hungry",
                    "Your companion is too hungry to fetch anything. Put some food down nearby.",
                ),
            )
            .await;
        } else if count == MEAL_THRESHOLD || count == 10 {
            let warning = localized(
                "pet.low",
                "Your companion is sniffing around your bag. Time for a meal.",
            );
            self.send_system_message(id, warning).await;
        }
        Some(count)
    }

    async fn advance_pet_hunger(&self, auth: &AuthService) {
        let now = self.current_total_game_seconds();
        let last = self
            .pet_clock
            .swap(now, std::sync::atomic::Ordering::Relaxed);
        if last < 0 || last >= now {
            return;
        }
        let elapsed = (now - last).min(RUNAWAY_SECONDS as i64) as u32;
        let hungry: Vec<_> = {
            let lingering = self.lingering_bodies.read().await;
            self.players
                .read()
                .await
                .values()
                .filter(|p| {
                    p.pet.as_ref().is_some_and(|pet| pet.satiety == 0)
                        && !lingering.contains_key(&p.id)
                })
                .map(|p| p.id)
                .collect()
        };
        for id in hungry {
            let pet = {
                let mut players = self.players.write().await;
                let Some(pet) = players.get_mut(&id).and_then(|p| p.pet.as_mut()) else {
                    continue;
                };
                if pet.satiety != 0 {
                    continue;
                }
                let previous = pet.hungry_seconds;
                pet.hungry_seconds = previous.saturating_add(elapsed).min(RUNAWAY_SECONDS);
                let checkpoint = previous / 3600 != pet.hungry_seconds / 3600;
                if !checkpoint && pet.hungry_seconds < RUNAWAY_SECONDS {
                    continue;
                }
                pet.clone()
            };
            if pet.hungry_seconds < RUNAWAY_SECONDS {
                self.mark_dirty(&id).await;
                if matches!(pet.hungry_seconds / 3600, 24 | 47) {
                    self.send_system_message(
                        &id,
                        localized(
                            "pet.urgent",
                            "Your starving pet may leave soon. Drop food now!",
                        ),
                    )
                    .await;
                }
                continue;
            }
            let _guard = self.persistence_lock.lock().await;
            let Some(character) = self.character_id_of(&id).await else {
                continue;
            };
            if self
                .players
                .read()
                .await
                .get(&id)
                .and_then(|p| p.pet.as_ref())
                != Some(&pet)
            {
                continue;
            }
            let service = auth.clone();
            let name = pet.name.clone();
            match auth_db(move || service.remove_runaway_pet(character, &pet)).await {
                Ok(true) => {
                    self.set_companion(&id, None).await;
                    self.send_system_message(
                        &id,
                        localized(
                            "pet.gone",
                            format!("{name} ran away from hunger and will not return."),
                        )
                        .with_param("name", name),
                    )
                    .await;
                }
                Ok(false) => {}
                Err(e) => tracing::warn!(%e,"Failed to remove runaway pet"),
            }
        }
    }

    pub async fn tick_pets(&self, auth: &AuthService) {
        let now = Self::now_ms();
        self.finish_shelter_meals(auth, now).await;
        self.advance_pet_hunger(auth).await;
        self.tick_pets_at(now).await;
    }

    pub(super) async fn tick_pets_at(&self, now_ms: u64) {
        let owners: Vec<_> = {
            let lingering = self.lingering_bodies.read().await;
            self.players
                .read()
                .await
                .values()
                .filter(|p| {
                    p.pet.as_ref().is_some_and(|pet| pet.satiety > 0)
                        && p.health > 0
                        && !p.petrified
                        && !lingering.contains_key(&p.id)
                })
                .map(|p| (p.id, p.position, p.floor_level))
                .collect()
        };
        if owners.is_empty() {
            return;
        }
        let width = (WORLD_WIDTH_X / PET_FETCH_RADIUS) as i32;
        let mut grid: HashMap<_, Vec<u64>> = HashMap::new();
        for entry in self.ground_items.read().await.values() {
            let item = &entry.item;
            if item.dropped_by.is_none()
                && now_ms.saturating_sub(entry.spawned_at_ms) >= PET_FETCH_DELAY_MS
            {
                let (x, z) = cell(item.position);
                grid.entry((item.floor_level, x.rem_euclid(width), z))
                    .or_default()
                    .push(item.instance_id);
            }
        }
        if grid.is_empty() {
            return;
        }
        for (id, pos, floor) in owners {
            let (x, z) = cell(pos);
            let nearby = (-1..=1)
                .flat_map(|dx| (-1..=1).map(move |dz| (floor, x + dx, z + dz)))
                .filter_map(|(floor, x, z)| grid.get(&(floor, x.rem_euclid(width), z)))
                .flatten();
            if nearby.clone().next().is_none() {
                continue;
            }
            let party = self.loot_sharing_mate_ids(&id).await;
            let armor = self.armor_weight_mult(&id).await;
            let max = self.max_carry_weight(&id).await;
            let room = {
                let inventories = self.inventories.read().await;
                let Some(inv) = inventories.get(&id) else {
                    continue;
                };
                max - self.calc_total_weight(inv, armor)
            };
            let mut overweight_claim = false;
            let target = {
                let ground = self.ground_items.read().await;
                nearby
                    .filter_map(|key| {
                        let entry = ground.get(key)?;
                        let item = &entry.item;
                        let dist = item.position.dist_xz_sq(&pos);
                        if dist > PET_FETCH_RADIUS * PET_FETCH_RADIUS
                            || entry.claim_against(&id, &party).is_some()
                        {
                            return None;
                        }
                        let weight = self.item_defs.weight_with(&item.item_def_id, armor);
                        if item.item_def_id != super::COIN_PILE_ITEM_ID
                            && pickup_quantity(1, room, weight) == 0
                        {
                            overweight_claim |= item.claimed_by == Some(id);
                            return None;
                        }
                        Some((dist, *key))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            };
            if let Some((_, key)) = target {
                if self
                    .collect_ground_item(&id, key, PickupSource::Pet, &party)
                    .await
                {
                    self.change_satiety(&id, None).await;
                }
            } else if overweight_claim
                && self
                    .pet_weight_warnings
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .try_start(id, LOOT_CLAIM, std::time::Instant::now())
            {
                let warning = if armor > 1.0 {
                    localized(
                        "pet.tooHeavyWet",
                        "Your pet can't fetch more loot at your carry limit. Wet armor weighs more.",
                    )
                } else {
                    localized(
                        "pet.tooHeavy",
                        "Your pet can't fetch the remaining loot. Lighten your bag first.",
                    )
                };
                self.send_system_message(&id, warning).await;
            }
        }
    }
}
