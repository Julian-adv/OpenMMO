use super::trading::MAX_TRADE_DISTANCE;
use super::{auth_db, GameState};
use crate::auth::AuthService;
use crate::types::{PlayerId, Position, ServerMessage};
use onlinerpg_shared::{pet::PET_FETCH_RADIUS, wrap_world_x, WORLD_WIDTH_X};
use std::collections::HashMap;

const PET_FETCH_DELAY_MS: u64 = 1_000;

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
                        && k.position.dist_xz_sq(&p.position)
                            <= MAX_TRADE_DISTANCE * MAX_TRADE_DISTANCE
                })
        };
        if !nearby {
            self.send_system_message(id, "Visit Pippa at the animal shelter to do that.")
                .await;
            return;
        }
        let auth = auth.clone();
        let command = args.to_owned();
        let state = match auth_db(move || auth.pet_shelter(character, &command)).await {
            Ok(state) => state,
            Err(e) => {
                self.send_system_message(id, e.client_message()).await;
                return;
            }
        };
        let pet = state.pet.clone().filter(|_| !state.boarded);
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
        self.send_direct_message(id, ServerMessage::PetShelter { state })
            .await;
    }

    pub async fn tick_pets(&self) {
        self.tick_pets_at(Self::now_ms()).await;
    }

    pub(super) async fn tick_pets_at(&self, now_ms: u64) {
        let owners: Vec<_> = {
            let lingering = self.lingering_bodies.read().await;
            self.players
                .read()
                .await
                .values()
                .filter(|p| {
                    p.pet.is_some()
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
                            && weight > 0.0
                            && room / weight + 1e-3 < 1.0
                        {
                            return None;
                        }
                        Some((dist, *key))
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
            };
            if let Some((_, key)) = target {
                self.pickup_item_with_range(&id, key, PET_FETCH_RADIUS, &party)
                    .await;
            }
        }
    }
}
