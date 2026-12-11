use std::collections::HashMap;

use onlinerpg_shared::pet::{PetKind, PET_FETCH_RADIUS};

use super::localization::localized;
use super::GameState;
use crate::types::{PlayerId, Position, ServerMessage};

struct PetOwner {
    id: PlayerId,
    kind: PetKind,
    position: Position,
    floor_level: i8,
    /// Alive and not petrified: the states that refuse a manual pickup.
    able: bool,
    /// Nearest first once sorted.
    candidates: Vec<(f32, u64, Option<PlayerId>)>,
}

fn fetch_cell(position: &Position) -> (i32, i32) {
    (
        (onlinerpg_shared::wrap_world_x(position.x) / PET_FETCH_RADIUS).floor() as i32,
        (position.z / PET_FETCH_RADIUS).floor() as i32,
    )
}

impl GameState {
    pub(super) async fn toggle_pet(&self, player_id: &PlayerId, kind: PetKind) {
        let current = self.players.read().await.get(player_id).map(|p| p.pet);
        let Some(current) = current else {
            return;
        };
        let (next, message) = if current == Some(kind) {
            (
                None,
                localized("server.petDismissed", "Your pet trots off to rest."),
            )
        } else {
            (
                Some(kind),
                localized(
                    "server.petCalled",
                    "Your pet follows you and fetches loot dropped nearby.",
                ),
            )
        };
        self.set_pet(player_id, next).await;
        self.send_system_message(player_id, message).await;
    }

    pub(super) async fn set_pet(&self, player_id: &PlayerId, pet: Option<PetKind>) {
        let (position, floor_level) = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(player_id) else {
                return;
            };
            if player.pet == pet {
                return;
            }
            player.pet = pet;
            (player.position, player.floor_level)
        };
        self.publish_nearby(
            &position,
            floor_level,
            ServerMessage::PlayerPetChanged {
                player_id: *player_id,
                pet,
            },
            None,
        )
        .await;
    }

    /// Once a second: pets whose item left the bag go away, and each
    /// remaining pet brings its owner the nearest free ground item.
    pub async fn tick_pets(&self) {
        let mut owners: Vec<PetOwner> = {
            let players = self.players.read().await;
            players
                .values()
                .filter_map(|player| {
                    Some(PetOwner {
                        id: player.id,
                        kind: player.pet?,
                        position: player.position,
                        floor_level: player.floor_level,
                        able: player.health > 0 && !player.petrified,
                        candidates: Vec::new(),
                    })
                })
                .collect()
        };
        if owners.is_empty() {
            return;
        }
        let mut lost = Vec::new();
        {
            let inventories = self.inventories.read().await;
            owners.retain(|owner| {
                let held = inventories
                    .get(&owner.id)
                    .is_some_and(|inv| inv.has_item(owner.kind.item_id()));
                if !held {
                    lost.push(owner.id);
                }
                held && owner.able
            });
        }
        for id in lost {
            self.set_pet(&id, None).await;
        }
        if owners.is_empty() {
            return;
        }

        let mut grid: HashMap<(i8, i32, i32), Vec<usize>> = HashMap::new();
        for (index, owner) in owners.iter().enumerate() {
            let (cx, cz) = fetch_cell(&owner.position);
            grid.entry((owner.floor_level, cx, cz))
                .or_default()
                .push(index);
        }
        {
            let ground_items = self.ground_items.read().await;
            for entry in ground_items.values() {
                let item = &entry.item;
                // Only loot and world drops: what a player set down stays put.
                if item.dropped_by.is_some() {
                    continue;
                }
                let (cx, cz) = fetch_cell(&item.position);
                for dx in -1..=1 {
                    for dz in -1..=1 {
                        let Some(cell) = grid.get(&(item.floor_level, cx + dx, cz + dz)) else {
                            continue;
                        };
                        for &index in cell {
                            let owner = &mut owners[index];
                            let distance_sq = item.position.dist_xz_sq(&owner.position);
                            if distance_sq <= PET_FETCH_RADIUS * PET_FETCH_RADIUS {
                                owner.candidates.push((
                                    distance_sq,
                                    item.instance_id,
                                    item.claimed_by.filter(|claimer| *claimer != owner.id),
                                ));
                            }
                        }
                    }
                }
            }
        }

        for mut owner in owners {
            if owner.candidates.is_empty() {
                continue;
            }
            owner
                .candidates
                .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let party = self.loot_sharing_mate_ids(&owner.id).await;
            let mut target = None;
            for (_, instance_id, claimer) in owner.candidates {
                if claimer.is_some_and(|claimer| !party.contains(&claimer)) {
                    continue;
                }
                if self.pet_can_fetch(&owner.id, instance_id, &party).await {
                    target = Some(instance_id);
                    break;
                }
            }
            if let Some(instance_id) = target {
                self.pickup_item_with_range(&owner.id, instance_id, PET_FETCH_RADIUS, &party)
                    .await;
            }
        }
    }

    /// Unclaimed for this owner and light enough to take at least one.
    async fn pet_can_fetch(&self, owner: &PlayerId, instance_id: u64, party: &[PlayerId]) -> bool {
        let def_id = {
            let ground_items = self.ground_items.read().await;
            match ground_items.get(&instance_id) {
                Some(entry) if entry.claim_against(owner, party).is_none() => {
                    entry.item.item_def_id.clone()
                }
                _ => return false,
            }
        };
        if def_id == super::COIN_PILE_ITEM_ID {
            return true;
        }
        let armor_mult = self.armor_weight_mult(owner).await;
        let weight = self.item_defs.weight_with(&def_id, armor_mult);
        if weight <= 0.0 {
            return true;
        }
        let max_weight = self.max_carry_weight(owner).await;
        let inventories = self.inventories.read().await;
        inventories.get(owner).is_some_and(|inv| {
            let headroom = max_weight - self.calc_total_weight(inv, armor_mult);
            (headroom / weight + 1e-3).floor() >= 1.0
        })
    }
}
