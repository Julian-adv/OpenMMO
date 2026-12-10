use super::{
    auth_db,
    inventory::{hold_one, rows_with_inserts, BagHold, BagInsert},
    GameState,
};
use crate::auth::{AuthError, AuthService};
use crate::types::{PlayerId, ServerMessage};
use onlinerpg_shared::fence::{self, Fence, FenceAxis, FenceEdge};
use onlinerpg_terrain::coords::{world_to_tile, wrap_tile_x};
use std::collections::{HashMap, HashSet};

fn sample_positions(edge: FenceEdge) -> [(f32, f32); 3] {
    [0.0, 0.5, 1.0].map(|t| {
        (
            onlinerpg_shared::wrap_world_x(
                edge.x as f32 + if edge.axis == FenceAxis::X { t } else { 0.0 },
            ),
            edge.z as f32 + if edge.axis == FenceAxis::Z { t } else { 0.0 },
        )
    })
}

#[derive(Default)]
pub(super) struct FenceIndex {
    buckets: HashMap<(i32, i32), HashMap<FenceEdge, Fence>>,
}

impl FenceIndex {
    fn bucket(edge: FenceEdge) -> (i32, i32) {
        (edge.x.div_euclid(32), edge.z.div_euclid(32))
    }

    /// Remove `edges`; returns each touched bucket's key and remaining fences.
    pub(super) fn drop_edges(&mut self, edges: &[FenceEdge]) -> Vec<(String, Vec<Fence>)> {
        let mut touched: HashMap<String, FenceEdge> = HashMap::new();
        for edge in edges {
            self.remove(edge);
            touched.insert(edge.cache_key(), *edge);
        }
        touched
            .into_iter()
            .map(|(key, edge)| (key, self.group(edge)))
            .collect()
    }

    pub(super) fn get(&self, edge: &FenceEdge) -> Option<&Fence> {
        self.buckets.get(&Self::bucket(*edge))?.get(edge)
    }

    fn insert(&mut self, fence: Fence) {
        self.buckets
            .entry(Self::bucket(fence.edge))
            .or_default()
            .insert(fence.edge, fence);
    }

    fn remove(&mut self, edge: &FenceEdge) {
        let key = Self::bucket(*edge);
        if let Some(bucket) = self.buckets.get_mut(&key) {
            bucket.remove(edge);
            if bucket.is_empty() {
                self.buckets.remove(&key);
            }
        }
    }

    fn group(&self, edge: FenceEdge) -> Vec<Fence> {
        self.buckets
            .get(&Self::bucket(edge))
            .map(|bucket| bucket.values().cloned().collect())
            .unwrap_or_default()
    }

    #[cfg(test)]
    pub(super) fn nearby(&self, position: &crate::types::Position) -> Vec<&Fence> {
        self.within(position, super::EVENT_DELIVERY_RADIUS)
    }

    pub(super) fn within(&self, position: &crate::types::Position, radius: f32) -> Vec<&Fence> {
        let mut nearby = Vec::new();
        let min_z = ((position.z - radius) / 32.0).floor() as i32;
        let max_z = ((position.z + radius) / 32.0).floor() as i32;
        for x in ((position.x - radius) / 32.0).floor() as i32
            ..=((position.x + radius) / 32.0).floor() as i32
        {
            let bx = (onlinerpg_shared::wrap_world_x((x * 32) as f32) as i32).div_euclid(32);
            for z in min_z..=max_z {
                if let Some(bucket) = self.buckets.get(&(bx, z)) {
                    nearby.extend(
                        bucket
                            .values()
                            .filter(|f| f.edge.center(f.y).dist_xz_sq(position) <= radius * radius),
                    );
                }
            }
        }
        nearby
    }
}

impl GameState {
    async fn fence_heights(&self, edge: FenceEdge) -> std::io::Result<[f32; 3]> {
        let mut heights = [0.0; 3];
        for (i, (x, z)) in sample_positions(edge).into_iter().enumerate() {
            heights[i] = self.height_sampler.sample_height(x, z).await?;
        }
        Ok(heights)
    }

    pub async fn load_fences(&self, auth: &AuthService) -> Result<(), AuthError> {
        let auth = auth.clone();
        let loaded = auth_db(move || auth.load_fences()).await?;
        let mut groups: HashMap<String, Vec<Fence>> = HashMap::new();
        let mut fences = self.fences.write().await;
        for record in loaded {
            if !record.edge.valid() {
                return Err(AuthError::Database("Invalid saved fence".to_string()));
            }
            let y = self
                .fence_heights(record.edge)
                .await
                .map_err(|e| AuthError::Database(format!("Failed to sample fence terrain: {e}")))?
                .into_iter()
                .fold(f32::INFINITY, f32::min);
            let fence = Fence {
                edge: record.edge,
                owner_id: record.owner_id,
                y,
            };
            groups
                .entry(fence.edge.cache_key())
                .or_default()
                .push(fence.clone());
            self.interest_lock()
                .publish_state(&ServerMessage::FenceVisibility {
                    added: vec![fence.clone()],
                    removed: vec![],
                });
            fences.insert(fence);
        }
        let mut cache = self.passability.write_fences();
        for (key, group) in groups {
            fence::sync_passability(&mut cache, &key, &group);
        }
        Ok(())
    }

    pub async fn save_terrain_heightmap(
        &self,
        tx: i32,
        tz: i32,
        data: &[u8],
    ) -> std::io::Result<()> {
        let _persistence = self.persistence_lock.lock().await;
        self.save_terrain_heightmap_locked(tx, tz, data).await?;
        self.publish_terrain_tiles(&[(tx, tz)]).await
    }

    pub(crate) async fn save_terrain_heightmap_locked(
        &self,
        tx: i32,
        tz: i32,
        data: &[u8],
    ) -> std::io::Result<()> {
        let tx = wrap_tile_x(tx);
        self.terrain_io.write_heightmap(tx, tz, data).await?;
        self.height_sampler.update_tile(tx, tz, data).await?;
        let mut fences = self.fences.write().await;
        let mut changed = Vec::new();
        for bx in (tx * 64 - 33).div_euclid(32)..=(tx * 64 + 32).div_euclid(32) {
            let bx = (onlinerpg_shared::wrap_world_x((bx * 32) as f32) as i32).div_euclid(32);
            for bz in
                (i64::from(tz) * 64 - 33).div_euclid(32)..=(i64::from(tz) * 64 + 32).div_euclid(32)
            {
                let Ok(bz) = i32::try_from(bz) else { continue };
                let Some(bucket) = fences.buckets.get(&(bx, bz)) else {
                    continue;
                };
                for fence in bucket.values() {
                    if !sample_positions(fence.edge)
                        .iter()
                        .any(|&(x, z)| world_to_tile(x) == tx && world_to_tile(z) == tz)
                    {
                        continue;
                    }
                    let y = self
                        .fence_heights(fence.edge)
                        .await?
                        .into_iter()
                        .fold(f32::INFINITY, f32::min);
                    if fence.y != y {
                        changed.push(Fence { y, ..fence.clone() });
                    }
                }
            }
        }
        let mut groups = HashSet::new();
        for fence in &changed {
            fences.insert(fence.clone());
            groups.insert(FenceIndex::bucket(fence.edge));
        }
        for key in groups {
            let group: Vec<_> = fences.buckets[&key].values().cloned().collect();
            fence::sync_passability(
                &mut self.passability.write_fences(),
                &group[0].edge.cache_key(),
                &group,
            );
        }
        self.interest_lock()
            .publish_state(&ServerMessage::FenceVisibility {
                added: changed,
                removed: vec![],
            });
        Ok(())
    }

    pub async fn try_start_fence_mode(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) -> bool {
        let is_fence = self
            .inventories
            .read()
            .await
            .get(player_id)
            .is_some_and(|inv| {
                inv.bag.iter().any(|item| {
                    item.instance_id == instance_id
                        && item.item_def_id == fence::ITEM_ID
                        && item.quantity > 0
                })
            });
        if !is_fence {
            return false;
        }
        self.start_fence_mode(player_id, auth).await;
        true
    }

    pub(super) async fn refresh_fence_owners(&self, auth: &AuthService) -> Result<(), AuthError> {
        let _persistence = self.persistence_lock.lock().await;
        self.refresh_fence_owners_locked(auth).await
    }

    pub(super) async fn refresh_fence_owners_locked(
        &self,
        auth: &AuthService,
    ) -> Result<(), AuthError> {
        let auth = auth.clone();
        let records = auth_db(move || auth.load_fences()).await?;
        let mut fences = self.fences.write().await;
        let mut changed = Vec::new();
        let kept: HashSet<_> = records.iter().map(|record| record.edge).collect();
        let removed: Vec<_> = fences
            .buckets
            .values()
            .flat_map(|bucket| bucket.keys())
            .filter(|edge| !kept.contains(edge))
            .copied()
            .collect();
        for edge in &removed {
            fences.remove(edge);
            fence::sync_passability(
                &mut self.passability.write_fences(),
                &edge.cache_key(),
                &fences.group(*edge),
            );
        }
        for record in records {
            if let Some(fence) = fences.get(&record.edge) {
                if fence.owner_id != record.owner_id {
                    let fence = Fence {
                        owner_id: record.owner_id,
                        ..fence.clone()
                    };
                    fences.insert(fence.clone());
                    changed.push(fence);
                }
            }
        }
        if !changed.is_empty() || !removed.is_empty() {
            self.publish_subject_change(ServerMessage::FenceVisibility {
                added: changed,
                removed,
            });
        }
        Ok(())
    }

    pub async fn start_fence_mode(&self, player_id: &PlayerId, auth: &AuthService) {
        self.start_landscaping_mode(
            player_id,
            auth,
            onlinerpg_shared::landscaping::LandscapingTool::Fence,
            false,
        )
        .await;
    }

    pub async fn edit_fence(
        &self,
        player_id: &PlayerId,
        edge: FenceEdge,
        place: bool,
        auth: &AuthService,
        is_admin: bool,
    ) {
        let error = self
            .try_edit_fence(player_id, edge, place, auth, is_admin)
            .await
            .err()
            .map(str::to_string);
        self.send_direct_message(player_id, ServerMessage::FenceEditResult { error })
            .await;
    }

    async fn try_edit_fence(
        &self,
        player_id: &PlayerId,
        edge: FenceEdge,
        place: bool,
        auth: &AuthService,
        is_admin: bool,
    ) -> Result<(), &'static str> {
        if !edge.valid() {
            return Err("Invalid fence edge.");
        }
        let center = edge.center(0.0);
        if place && self.in_estate_defense_circle(center.x, center.z) {
            return Err(super::estate_defense::BANNER_LOCKED);
        }
        self.tick_land_taxes(auth).await;
        let _persistence = self.persistence_lock.lock().await;
        if self.reject_if_trading(player_id, "edit fences").await {
            return Err("Finish your player trade first.");
        }
        let mut character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let next_id = self.next_instance_id().await;
        {
            let players = self.players.read().await;
            let player = players.get(player_id).ok_or("Character not found.")?;
            if player.health == 0 || player.floor_level != 0 {
                return Err("Stand on outdoor ground while alive to edit fences.");
            }
        }
        let existing = self.fences.read().await.get(&edge).cloned();
        if place && existing.is_some() {
            return Err("A fence is already on that edge.");
        }
        if !place && existing.is_none() {
            return Err("That fence has already been removed.");
        }
        let y = if let Some(fence) = &existing {
            fence.y
        } else {
            let heights = self
                .fence_heights(edge)
                .await
                .map_err(|_| "Terrain is unavailable here.")?;
            for (x, z) in sample_positions(edge) {
                if self
                    .water_depth_at(x, z)
                    .await
                    .is_none_or(|depth| depth > 0.1)
                {
                    return Err("Fences need dry ground.");
                }
            }
            let min = heights.iter().copied().fold(f32::INFINITY, f32::min);
            let max = heights.iter().copied().fold(f32::NEG_INFINITY, f32::max);
            if max - min > 0.5 {
                return Err("This edge is too steep for a fence.");
            }
            min
        };
        let fence = Fence {
            edge,
            y,
            owner_id: character.character_id,
        };
        character.gold = self.gold_balance(player_id).await?;
        let inserts = if place {
            Vec::new()
        } else {
            vec![BagInsert::one(true, fence::ITEM_ID, 0, next_id)]
        };
        let (hold, rows) = {
            let mut inventories = self.inventories.write().await;
            let inventory = inventories
                .get_mut(player_id)
                .ok_or("Inventory not found.")?;
            let hold = if place {
                hold_one(&mut inventory.bag, |i| {
                    i.item_def_id == fence::ITEM_ID && i.quantity > 0
                })
                .ok_or("You have no wooden fences left. Recover one or leave placement mode.")?
            } else {
                if self.calc_total_weight(inventory, armor_mult)
                    + self.item_defs.weight(fence::ITEM_ID)
                    > max_weight
                {
                    return Err("Your bag is too heavy to recover this fence.");
                }
                if inventory
                    .bag
                    .iter()
                    .any(|i| i.item_def_id == fence::ITEM_ID && i.quantity == u32::MAX)
                {
                    return Err("Your fence stack is full.");
                }
                BagHold::default()
            };
            (hold, rows_with_inserts(inventory, &inserts))
        };
        let auth = auth.clone();
        let saved = fence.clone();
        let outcome =
            auth_db(move || auth.save_fence_edit(&character, &rows, &saved, place, is_admin))
                .await
                .map_err(|error| {
                    tracing::warn!(%error, "Failed to save fence edit");
                    "The fence edit could not be saved. Your inventory was not changed."
                })
                .flatten();
        self.finish_bag_write(player_id, hold, &inserts, outcome)
            .await?;
        let mut fences = self.fences.write().await;
        if place {
            fences.insert(fence.clone());
        } else {
            fences.remove(&edge);
        }
        let key = edge.cache_key();
        let group = fences.group(edge);
        fence::sync_passability(&mut self.passability.write_fences(), &key, &group);
        self.publish_subject_change(ServerMessage::FenceVisibility {
            added: if place { vec![fence] } else { vec![] },
            removed: if place { vec![] } else { vec![edge] },
        });
        drop(fences);
        Ok(())
    }
}
