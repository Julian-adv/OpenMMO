use super::{
    auth_db,
    inventory::{
        hold_from_bag, hold_one, rows_with_inserts, serialize_inventory, BagHold, BagInsert,
    },
    GameState,
};
use crate::auth::{AuthError, AuthService, EstateDeposit};
use crate::types::{PlayerId, Position, ServerMessage};
use onlinerpg_shared::estate_storage::{
    estate_storage_def, is_estate_storage_item, EstateChest, EstateStorageDefinition,
    INTERACTION_RANGE,
};
use onlinerpg_shared::furniture::{
    self, occupancy_fits_house_floor, point_in_house_floor, FurniturePlacement,
};
use onlinerpg_shared::housing::FLOOR_THICKNESS;
use onlinerpg_shared::inventory::GroundItem;
use onlinerpg_shared::messages::BagLineItem;
use onlinerpg_shared::respawn::{ShelterAccess, AID_COT};
use std::collections::{HashMap, HashSet};

const MAX_TRANSFER_LINES: usize = 128;

pub(crate) struct EstateFurnitureMove {
    pub furniture_id: i64,
    pub expected_revision: u64,
    pub position: Position,
    pub rotation_deg: f32,
    pub floor_level: i8,
}

#[derive(Default)]
pub(super) struct EstateChestIndex {
    by_id: HashMap<i64, EstateChest>,
    buckets: HashMap<(i32, i32), Vec<i64>>,
    aid_cots: HashSet<i64>,
    changed_layouts: HashSet<i64>,
}

impl EstateChestIndex {
    pub(super) fn bucket(position: &Position) -> (i32, i32) {
        (
            (onlinerpg_shared::wrap_world_x(position.x) / 32.0).floor() as i32,
            (position.z / 32.0).floor() as i32,
        )
    }

    pub(super) fn take_layout_changes(&mut self) -> HashSet<i64> {
        std::mem::take(&mut self.changed_layouts)
    }

    fn insert(&mut self, chest: EstateChest) {
        if chest.item_def_id == AID_COT {
            self.aid_cots.insert(chest.id);
        }
        if let Some(old) = self.by_id.insert(chest.id, chest.clone()) {
            self.remove_bucket(old.id, Self::bucket(&old.position));
            if old.estate_id != chest.estate_id || !old.same_placement(&chest) {
                self.changed_layouts
                    .extend([old.estate_id, chest.estate_id]);
            }
        } else {
            self.changed_layouts.insert(chest.estate_id);
        }
        self.buckets
            .entry(Self::bucket(&chest.position))
            .or_default()
            .push(chest.id);
    }

    fn remove_bucket(&mut self, id: i64, key: (i32, i32)) {
        if let Some(bucket) = self.buckets.get_mut(&key) {
            bucket.retain(|entry| *entry != id);
            if bucket.is_empty() {
                self.buckets.remove(&key);
            }
        }
    }

    pub(super) fn remove(&mut self, id: i64) -> Option<EstateChest> {
        self.aid_cots.remove(&id);
        let chest = self.by_id.remove(&id)?;
        self.changed_layouts.insert(chest.estate_id);
        self.remove_bucket(id, Self::bucket(&chest.position));
        Some(chest)
    }

    pub(super) fn get(&self, id: i64) -> Option<&EstateChest> {
        self.by_id.get(&id)
    }

    pub(super) fn all(&self) -> impl Iterator<Item = &EstateChest> {
        self.by_id.values()
    }

    pub(super) fn aid_cots(&self) -> impl Iterator<Item = &EstateChest> {
        self.aid_cots.iter().filter_map(|id| self.by_id.get(id))
    }

    /// Set the estate's shelter access on its aid cots; returns those changed.
    pub(super) fn set_shelter(
        &mut self,
        estate_id: i64,
        access: ShelterAccess,
    ) -> Vec<EstateChest> {
        let mut changed = Vec::new();
        for id in &self.aid_cots {
            if let Some(cot) = self.by_id.get_mut(id) {
                if cot.estate_id == estate_id && cot.shelter != Some(access) {
                    cot.shelter = Some(access);
                    changed.push(cot.clone());
                }
            }
        }
        changed
    }

    pub(super) fn group(&self, key: (i32, i32)) -> Vec<EstateChest> {
        self.buckets
            .get(&key)
            .into_iter()
            .flatten()
            .filter_map(|id| self.by_id.get(id).cloned())
            .collect()
    }

    fn overlaps(&self, candidate: &FurniturePlacement, excluding: Option<i64>) -> bool {
        self.by_id.values().any(|chest| {
            let existing = placement(chest);
            Some(chest.id) != excluding && furniture::placements_overlap(candidate, &existing)
        })
    }

    #[cfg(test)]
    pub(super) fn nearby(&self, position: &Position, floor_level: i8) -> Vec<&EstateChest> {
        let mut nearby = self.around(position, super::EVENT_DELIVERY_RADIUS);
        nearby.retain(|chest| chest.floor_level == floor_level);
        nearby
    }

    /// Furniture on any floor within `radius` of `position`.
    pub(super) fn around(&self, position: &Position, radius: f32) -> Vec<&EstateChest> {
        let mut nearby = Vec::new();
        let min_z = ((position.z - radius) / 32.0).floor() as i32;
        let max_z = ((position.z + radius) / 32.0).floor() as i32;
        for x in ((position.x - radius) / 32.0).floor() as i32
            ..=((position.x + radius) / 32.0).floor() as i32
        {
            let bx = Self::bucket(&Position {
                x: (x * 32) as f32,
                y: 0.0,
                z: 0.0,
            })
            .0;
            for z in min_z..=max_z {
                let Some(bucket) = self.buckets.get(&(bx, z)) else {
                    continue;
                };
                nearby.extend(bucket.iter().filter_map(|id| {
                    self.by_id
                        .get(id)
                        .filter(|chest| chest.position.dist_xz_sq(position) <= radius * radius)
                }));
            }
        }
        nearby
    }
}

pub(super) fn cache_key(key: (i32, i32)) -> String {
    format!("furniture:estate-storage:{},{}", key.0, key.1)
}

pub(super) fn placement(chest: &EstateChest) -> FurniturePlacement {
    let definition = estate_storage_def(&chest.item_def_id)
        .expect("loaded estate chest definition was validated");
    FurniturePlacement {
        id: chest.id as u32,
        type_id: definition.model_id.clone(),
        x: chest.position.x,
        y: chest.position.y,
        z: chest.position.z,
        rotation_deg: chest.rotation_deg,
        floor_level: chest.floor_level as u8,
        open_doors: 0,
    }
}

impl GameState {
    async fn movable_estate_furniture(
        &self,
        player_id: &PlayerId,
        furniture_id: i64,
        auth: &AuthService,
    ) -> Result<EstateChest, &'static str> {
        let furniture = self
            .furniture_on_player_floor(player_id, furniture_id)
            .await?;
        let owner_id = self
            .character_id_of(player_id)
            .await
            .ok_or("Character not found.")?;
        let auth = auth.clone();
        let state = auth_db(move || auth.estate_furniture_access(furniture_id, owner_id))
            .await
            .map_err(|_| "Furniture editing is temporarily unavailable.")?;
        if state != Some(true) || furniture.overdue {
            return Err("You can only move furniture on your active estate.");
        }
        let players = self.players.read().await;
        let player = players.get(player_id).ok_or("Character not found.")?;
        if player.health == 0 || player.is_mounted() {
            return Err("Stand alive and dismounted to move furniture.");
        }
        if players.values().any(|player| {
            player.object_type.as_deref() == Some(furniture.item_def_id.as_str())
                && player.object_id.map(i64::from) == Some(furniture_id)
        }) {
            return Err("Someone is using this furniture. Wait until they get up.");
        }
        Ok(furniture)
    }

    pub async fn start_estate_furniture_move(
        &self,
        player_id: &PlayerId,
        furniture_id: i64,
        auth: &AuthService,
    ) {
        self.tick_land_taxes(auth).await;
        let result = async {
            let furniture = self
                .movable_estate_furniture(player_id, furniture_id, auth)
                .await?;
            let owner_id = self
                .character_id_of(player_id)
                .await
                .ok_or("Character not found.")?;
            let auth = auth.clone();
            let def_id = furniture.item_def_id.clone();
            let plots = auth_db(move || auth.estate_storage_plots(owner_id, &def_id))
                .await
                .map_err(|_| "Furniture editing is temporarily unavailable.")?;
            Ok::<_, &'static str>(ServerMessage::EstateFurnitureMoveMode { furniture, plots })
        }
        .await;
        self.send_direct_message(
            player_id,
            result.unwrap_or_else(|error| ServerMessage::EstateChestEditResult {
                error: Some(error.to_string()),
            }),
        )
        .await;
    }

    pub async fn move_estate_furniture(
        &self,
        player_id: &PlayerId,
        request: EstateFurnitureMove,
        auth: &AuthService,
    ) {
        let error = self
            .try_move_estate_furniture(player_id, request, auth)
            .await
            .err()
            .map(str::to_string);
        self.send_direct_message(player_id, ServerMessage::EstateChestEditResult { error })
            .await;
    }

    async fn try_move_estate_furniture(
        &self,
        player_id: &PlayerId,
        request: EstateFurnitureMove,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        let EstateFurnitureMove {
            furniture_id,
            expected_revision,
            position: requested,
            rotation_deg,
            floor_level,
        } = request;
        if self.in_estate_defense_circle(requested.x, requested.z) {
            return Err(super::estate_defense::BANNER_LOCKED);
        }
        self.tick_land_taxes(auth).await;
        let _persistence = self.persistence_lock.lock().await;
        if self.reject_if_trading(player_id, "move furniture").await {
            return Err("Finish your player trade first.");
        }
        let mut furniture = self
            .movable_estate_furniture(player_id, furniture_id, auth)
            .await?;
        if furniture.revision != expected_revision {
            return Err("The furniture changed. Select it again.");
        }
        let definition = estate_storage_def(&furniture.item_def_id)
            .ok_or("This furniture has an unknown type.")?;
        let (position, rotation_deg) = self
            .validate_estate_furniture_placement(
                player_id,
                definition,
                requested,
                rotation_deg,
                floor_level,
                Some(furniture_id),
            )
            .await?;
        if self.players.read().await.values().any(|player| {
            player.object_type.as_deref() == Some(furniture.item_def_id.as_str())
                && player.object_id.map(i64::from) == Some(furniture_id)
        }) {
            return Err("Someone is using this furniture. Wait until they get up.");
        }
        let owner_id = self
            .character_id_of(player_id)
            .await
            .ok_or("Character not found.")?;
        let auth = auth.clone();
        let estate_id = auth_db(move || {
            auth.move_estate_furniture(
                furniture_id,
                owner_id,
                expected_revision,
                position,
                rotation_deg,
                floor_level,
            )
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Failed to move estate furniture");
            "The furniture could not be moved. Its original position was kept."
        })??;
        let old_key = EstateChestIndex::bucket(&furniture.position);
        furniture.estate_id = estate_id;
        furniture.position = position;
        furniture.rotation_deg = rotation_deg;
        furniture.floor_level = floor_level;
        furniture.revision += 1;
        let new_key = EstateChestIndex::bucket(&position);
        let mut chests = self.estate_chests.write().await;
        chests.insert(furniture.clone());
        let old_group = chests.group(old_key);
        let new_group = chests.group(new_key);
        drop(chests);
        self.sync_estate_chest_bucket(old_key, &old_group);
        if new_key != old_key {
            self.sync_estate_chest_bucket(new_key, &new_group);
        }
        self.publish_subject_change(ServerMessage::EstateChestVisibility {
            added: vec![furniture],
            removed: vec![],
        });
        Ok(())
    }

    pub(super) async fn house_contains_estate_chest(
        &self,
        house: &onlinerpg_shared::housing::HouseData,
    ) -> bool {
        self.estate_chests.read().await.by_id.values().any(|chest| {
            u8::try_from(chest.floor_level).is_ok_and(|floor| {
                point_in_house_floor(house, chest.position.x, chest.position.z, floor)
            })
        })
    }

    fn sync_estate_chest_bucket(&self, key: (i32, i32), group: &[EstateChest]) {
        let placements: Vec<_> = group.iter().map(placement).collect();
        let mut passability = self.passability_write();
        let key = cache_key(key);
        match furniture::build_furniture_passability_for_placements(&placements) {
            Some(runtime) => {
                passability.insert(key, runtime);
            }
            None => {
                passability.remove(&key);
            }
        }
    }

    /// Re-read the family and emblem of a family's furniture after the family,
    /// its emblem or its estates changed, and show the result.
    pub(super) async fn refresh_family_furniture(&self, family_id: i64, auth: &AuthService) {
        let ids: Vec<i64> = self
            .estate_chests
            .read()
            .await
            .by_id
            .values()
            .filter(|chest| chest.family_id == Some(family_id))
            .map(|chest| chest.id)
            .collect();
        if ids.is_empty() {
            return;
        }
        let auth = auth.clone();
        let rows = match auth_db(move || auth.estate_furniture_families(&ids)).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(%error, family_id, "Failed to refresh family furniture");
                return;
            }
        };
        let mut index = self.estate_chests.write().await;
        let added: Vec<EstateChest> = rows
            .into_iter()
            .filter_map(|(id, family, emblem)| {
                let chest = index.by_id.get_mut(&id)?;
                if chest.family_id == family && chest.emblem == emblem {
                    return None;
                }
                chest.family_id = family;
                chest.emblem = emblem;
                Some(chest.clone())
            })
            .collect();
        drop(index);
        if !added.is_empty() {
            self.publish_subject_change(ServerMessage::EstateChestVisibility {
                added,
                removed: vec![],
            });
        }
    }

    pub(super) async fn reassign_estate_furniture_owner(&self, previous: i64, replacement: i64) {
        let mut index = self.estate_chests.write().await;
        let mut added = Vec::new();
        for chest in index
            .by_id
            .values_mut()
            .filter(|chest| chest.owner_id == previous)
        {
            chest.owner_id = replacement;
            added.push(chest.clone());
        }
        if !added.is_empty() {
            self.publish_subject_change(ServerMessage::EstateChestVisibility {
                added,
                removed: vec![],
            });
        }
    }

    pub(super) async fn remove_estate_furniture(&self, ids: &[i64]) {
        if ids.is_empty() {
            return;
        }
        let mut index = self.estate_chests.write().await;
        let mut keys = HashSet::new();
        let mut removed = Vec::new();
        for &id in ids {
            if let Some(chest) = index.remove(id) {
                keys.insert(EstateChestIndex::bucket(&chest.position));
                removed.push(id);
            }
        }
        let groups: Vec<_> = keys
            .into_iter()
            .map(|key| (key, index.group(key)))
            .collect();
        drop(index);
        for (key, group) in groups {
            self.sync_estate_chest_bucket(key, &group);
        }
        if !removed.is_empty() {
            self.publish_subject_change(ServerMessage::EstateChestVisibility {
                added: vec![],
                removed,
            });
        }
    }

    pub async fn load_estate_chests(&self, auth: &AuthService) -> Result<(), AuthError> {
        let auth = auth.clone();
        let loaded = auth_db(move || auth.load_estate_chests()).await?;
        let mut index = self.estate_chests.write().await;
        for chest in loaded {
            if chest.floor_level < 0
                || !chest.position.x.is_finite()
                || !chest.position.z.is_finite()
                || estate_storage_def(&chest.item_def_id).is_none()
            {
                return Err(AuthError::Database(
                    "Invalid saved estate chest".to_string(),
                ));
            }
            self.interest_lock()
                .publish_state(&ServerMessage::EstateChestVisibility {
                    added: vec![chest.clone()],
                    removed: vec![],
                });
            index.insert(chest);
        }
        let groups: Vec<_> = index
            .buckets
            .keys()
            .copied()
            .map(|key| (key, index.group(key)))
            .collect();
        drop(index);
        for (key, group) in groups {
            self.sync_estate_chest_bucket(key, &group);
        }
        Ok(())
    }

    pub async fn try_start_estate_chest_mode(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) -> bool {
        let item_def_id = self
            .inventories
            .read()
            .await
            .get(player_id)
            .and_then(|inventory| {
                inventory
                    .bag
                    .iter()
                    .find(|item| item.instance_id == instance_id)
            })
            .filter(|item| item.quantity > 0 && is_estate_storage_item(&item.item_def_id))
            .map(|item| item.item_def_id.clone());
        let Some(item_def_id) = item_def_id else {
            return false;
        };
        if self
            .reject_if_defeated(player_id, "You must be alive to place furniture.")
            .await
            || self.reject_if_trading(player_id, "place furniture").await
        {
            return true;
        }
        self.tick_land_taxes(auth).await;
        let Some(owner_id) = self.character_id_of(player_id).await else {
            return true;
        };
        let auth = auth.clone();
        let def_id = item_def_id.clone();
        match auth_db(move || auth.estate_storage_plots(owner_id, &def_id)).await {
            Ok(plots) if !plots.is_empty() => {
                self.send_direct_message(
                    player_id,
                    ServerMessage::EstateChestMode {
                        instance_id,
                        item_def_id,
                        owner_id,
                        plots,
                    },
                )
                .await;
            }
            Ok(_) => {
                self.send_system_message(player_id, "You need an active estate first.")
                    .await
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to load estate storage permissions");
                self.send_system_message(
                    player_id,
                    "Furniture placement is temporarily unavailable.",
                )
                .await;
            }
        }
        true
    }

    pub async fn place_estate_chest(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        requested: Position,
        rotation_deg: f32,
        floor_level: i8,
        auth: &AuthService,
    ) {
        let error = self
            .try_place_estate_chest(
                player_id,
                instance_id,
                requested,
                rotation_deg,
                floor_level,
                auth,
            )
            .await
            .err()
            .map(str::to_string);
        self.send_direct_message(player_id, ServerMessage::EstateChestEditResult { error })
            .await;
    }

    async fn try_place_estate_chest(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        requested: Position,
        rotation_deg: f32,
        floor_level: i8,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        if !requested.is_finite() || !rotation_deg.is_finite() {
            return Err("Invalid furniture placement.");
        }
        if self.in_estate_defense_circle(requested.x, requested.z) {
            return Err(super::estate_defense::BANNER_LOCKED);
        }
        self.tick_land_taxes(auth).await;
        let _persistence = self.persistence_lock.lock().await;
        if self.reject_if_trading(player_id, "place furniture").await {
            return Err("Finish your player trade first.");
        }
        let item_def_id = self
            .inventories
            .read()
            .await
            .get(player_id)
            .and_then(|inventory| {
                inventory
                    .bag
                    .iter()
                    .find(|item| item.instance_id == instance_id && item.quantity > 0)
            })
            .map(|item| item.item_def_id.clone())
            .ok_or("That furnishing is no longer in your bag.")?;
        let definition =
            estate_storage_def(&item_def_id).ok_or("That item is not placeable furniture.")?;
        let mut character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        let (position, snapped_rotation) = self
            .validate_estate_furniture_placement(
                player_id,
                definition,
                requested,
                rotation_deg,
                floor_level,
                None,
            )
            .await?;
        character.gold = self.gold_balance(player_id).await?;
        let (hold, rows) = {
            let mut inventories = self.inventories.write().await;
            let inventory = inventories
                .get_mut(player_id)
                .ok_or("Inventory not found.")?;
            let hold = hold_one(&mut inventory.bag, |item| {
                item.instance_id == instance_id && item.item_def_id == item_def_id
            })
            .ok_or("That furnishing is no longer in your bag.")?;
            (hold, serialize_inventory(inventory))
        };
        let auth = auth.clone();
        let placed_item_def_id = item_def_id.clone();
        let outcome = auth_db(move || {
            auth.place_estate_chest(
                &character,
                &rows,
                placed_item_def_id,
                instance_id,
                position,
                snapped_rotation,
                floor_level,
            )
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Failed to place estate chest");
            "The furniture could not be saved. Your inventory was not changed."
        })
        .flatten();
        let chest = self.finish_bag_write(player_id, hold, &[], outcome).await?;
        let key = EstateChestIndex::bucket(&chest.position);
        let mut chests = self.estate_chests.write().await;
        chests.insert(chest.clone());
        let group = chests.group(key);
        drop(chests);
        self.sync_estate_chest_bucket(key, &group);
        self.publish_subject_change(ServerMessage::EstateChestVisibility {
            added: vec![chest],
            removed: vec![],
        });
        Ok(())
    }

    async fn validate_estate_furniture_placement(
        &self,
        player_id: &PlayerId,
        definition: &EstateStorageDefinition,
        requested: Position,
        rotation_deg: f32,
        floor_level: i8,
        excluding: Option<i64>,
    ) -> Result<(Position, f32), &'static str> {
        if !requested.is_finite() || !rotation_deg.is_finite() {
            return Err("Invalid furniture placement.");
        }
        let (player_health, player_floor, player_position) = {
            let players = self.players.read().await;
            let player = players.get(player_id).ok_or("Character not found.")?;
            (player.health, player.floor_level, player.position)
        };
        if player_health == 0
            || floor_level < definition.min_floor
            || floor_level > definition.max_floor
            || player_floor != floor_level
        {
            return Err("Stand alive on the floor where you want to place the furniture.");
        }
        let snapped_rotation = ((rotation_deg / definition.rotation_step).round()
            * definition.rotation_step)
            .rem_euclid(360.0);
        let mut position = Position {
            x: onlinerpg_shared::wrap_world_x(
                (requested.x / definition.snap_step).round() * definition.snap_step,
            ),
            y: requested.y,
            z: (requested.z / definition.snap_step).round() * definition.snap_step,
        };
        let houses = self.housing_io.read_all_houses().await.map_err(|error| {
            tracing::warn!(%error, "Failed to read housing for furniture placement");
            "Housing is temporarily unavailable."
        })?;
        let floor = floor_level as u8;
        let player_house = houses
            .iter()
            .find(|house| point_in_house_floor(house, player_position.x, player_position.z, floor));
        let target_house = houses
            .iter()
            .find(|house| point_in_house_floor(house, position.x, position.z, floor));
        if let Some(house) = player_house {
            let occupancy = definition.footprint();
            if !occupancy_fits_house_floor(
                house,
                &occupancy,
                position.x,
                position.z,
                snapped_rotation,
                floor,
                definition.floor_edge_clearance,
            ) {
                return Err("Keep the whole furnishing inside the current building floor.");
            }
        } else if target_house.is_some() || floor_level > 0 {
            return Err("Enter the building floor before placing furniture there.");
        }
        position.y = if let Some(house) = player_house {
            self.house_floor_y_base(house, &position, floor)
                .ok_or("Place the furniture on the current building floor.")?
                + FLOOR_THICKNESS / 2.0
        } else {
            self.height_sampler
                .sample_height(position.x, position.z)
                .await
                .map_err(|_| "Terrain is unavailable here.")?
        };
        if definition.max_height_offset > 0.0 {
            let offset = requested.y - position.y;
            if !(-0.15..=definition.max_height_offset + 0.05).contains(&offset) {
                return Err("Keep decorations within the allowed height above the current floor.");
            }
            position.y += offset.clamp(0.0, definition.max_height_offset);
        }
        let candidate = FurniturePlacement {
            id: 0,
            type_id: definition.model_id.clone(),
            x: position.x,
            y: position.y,
            z: position.z,
            rotation_deg: snapped_rotation,
            floor_level: floor,
            open_doors: 0,
        };
        if self
            .estate_chests
            .read()
            .await
            .overlaps(&candidate, excluding)
        {
            return Err("Another furnishing already occupies this space.");
        }
        let collision_radius = if player_house.is_some() {
            definition.indoor_collision_radius
        } else {
            definition.outdoor_collision_radius
        };
        if furniture::is_solid(&definition.model_id) {
            let replacement = if let Some(id) = excluding {
                let chests = self.estate_chests.read().await;
                chests.get(id).map(|chest| {
                    let key = EstateChestIndex::bucket(&chest.position);
                    let others: Vec<_> = chests
                        .group(key)
                        .iter()
                        .filter(|other| other.id != id)
                        .map(placement)
                        .collect();
                    (
                        cache_key(key),
                        furniture::build_furniture_passability_for_placements(&others),
                    )
                })
            } else {
                None
            };
            let cache = self.passability_read();
            let entries = cache
                .iter()
                .filter(|(key, _)| {
                    replacement
                        .as_ref()
                        .is_none_or(|(replaced, _)| *key != replaced)
                })
                .map(|(_, entry)| entry)
                .chain(replacement.as_ref().and_then(|(_, rest)| rest.as_ref()));
            if onlinerpg_shared::pathfinding::is_circle_blocked_by_passability(
                entries,
                position.x,
                position.z,
                collision_radius,
                floor,
                Some(position.y),
            ) {
                return Err("Something blocks the furniture here.");
            }
        }
        Ok((position, snapped_rotation))
    }

    async fn furniture_on_player_floor(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
    ) -> Result<EstateChest, &'static str> {
        let players = self.players.read().await;
        let player = players.get(player_id).ok_or("Character not found.")?;
        let chests = self.estate_chests.read().await;
        let chest = chests
            .get(chest_id)
            .cloned()
            .ok_or("That furnishing is not here.")?;
        if chest.floor_level != player.floor_level {
            return Err("Select furniture on the current floor.");
        }
        Ok(chest)
    }

    pub(super) async fn reachable_furniture(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
    ) -> Result<EstateChest, &'static str> {
        let chest = self.furniture_on_player_floor(player_id, chest_id).await?;
        let players = self.players.read().await;
        let player = players.get(player_id).ok_or("Character not found.")?;
        if chest.position.dist_xz_sq(&player.position) > INTERACTION_RANGE.powi(2) {
            return Err("Move closer to the furniture.");
        }
        Ok(chest)
    }

    async fn send_estate_chest_state(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
        auth: &AuthService,
    ) {
        let Some(character_id) = self.character_id_of(player_id).await else {
            return;
        };
        let auth = auth.clone();
        let result = auth_db(move || auth.estate_chest_state(chest_id, character_id)).await;
        let (state, error) = match result {
            Ok(Ok(state)) => (Some(state), None),
            Ok(Err(error)) => (None, Some(error.to_string())),
            Err(error) => {
                tracing::warn!(%error, "Failed to load estate chest");
                (
                    None,
                    Some("Storage is temporarily unavailable.".to_string()),
                )
            }
        };
        self.send_direct_message(player_id, ServerMessage::EstateChestState { state, error })
            .await;
    }

    pub async fn open_estate_chest(&self, player_id: &PlayerId, chest_id: i64, auth: &AuthService) {
        if let Err(error) = self.reachable_furniture(player_id, chest_id).await {
            self.send_direct_message(
                player_id,
                ServerMessage::EstateChestState {
                    state: None,
                    error: Some(error.to_string()),
                },
            )
            .await;
            return;
        }
        self.send_estate_chest_state(player_id, chest_id, auth)
            .await;
    }

    pub async fn set_estate_furniture_text(
        &self,
        player_id: &PlayerId,
        furniture_id: i64,
        text: String,
        auth: &AuthService,
    ) {
        let result = self
            .try_set_estate_furniture_text(player_id, furniture_id, text, auth)
            .await;
        self.send_direct_message(
            player_id,
            ServerMessage::EstateChestEditResult {
                error: result.err().map(str::to_string),
            },
        )
        .await;
    }

    async fn try_set_estate_furniture_text(
        &self,
        player_id: &PlayerId,
        furniture_id: i64,
        text: String,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        if text.chars().count() > 120 {
            return Err("Sign text must be at most 120 characters.");
        }
        let _persistence = self.persistence_lock.lock().await;
        let mut furniture = self
            .furniture_on_player_floor(player_id, furniture_id)
            .await?;
        if !estate_storage_def(&furniture.item_def_id).is_some_and(|d| d.text_label) {
            return Err("This furniture has no text label.");
        }
        let owner_id = self
            .character_id_of(player_id)
            .await
            .ok_or("Character not found.")?;
        let text = text.trim().to_string();
        let saved_text = text.clone();
        let auth = auth.clone();
        if !auth_db(move || auth.set_estate_furniture_text(furniture_id, owner_id, &saved_text))
            .await
            .map_err(|_| "The sign could not be saved.")?
        {
            return Err("You can only edit signs on your active estate.");
        }
        furniture.text = Some(text);
        furniture.revision += 1;
        self.estate_chests.write().await.insert(furniture.clone());
        self.publish_subject_change(ServerMessage::EstateChestVisibility {
            added: vec![furniture],
            removed: vec![],
        });
        Ok(())
    }

    pub async fn transfer_estate_items(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
        deposits: Vec<BagLineItem>,
        withdrawals: Vec<BagLineItem>,
        expected_revision: u64,
        auth: &AuthService,
    ) {
        let result = self
            .try_transfer_estate_items(
                player_id,
                chest_id,
                &deposits,
                &withdrawals,
                expected_revision,
                auth,
            )
            .await;
        if let Err(error) = result {
            self.send_direct_message(
                player_id,
                ServerMessage::EstateChestState {
                    state: None,
                    error: Some(error.to_string()),
                },
            )
            .await;
            if self.reachable_furniture(player_id, chest_id).await.is_err() {
                return;
            }
        }
        self.send_estate_chest_state(player_id, chest_id, auth)
            .await;
    }

    async fn try_transfer_estate_items(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
        deposits: &[BagLineItem],
        withdrawals: &[BagLineItem],
        expected_revision: u64,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        self.reachable_furniture(player_id, chest_id).await?;
        if deposits.is_empty() && withdrawals.is_empty() {
            return Err("Select at least one item.");
        }
        if deposits.len() + withdrawals.len() > MAX_TRANSFER_LINES {
            return Err("Too many storage selections.");
        }
        if self
            .reject_if_trading(player_id, "use estate storage")
            .await
        {
            return Err("Finish your player trade first.");
        }
        let incoming_ids = withdrawals
            .iter()
            .try_fold(0u64, |sum, line| sum.checked_add(u64::from(line.qty)))
            .ok_or("Invalid storage quantity.")?;
        let mut next_id = self.reserve_instance_ids(incoming_ids).await;
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let _persistence = self.persistence_lock.lock().await;
        let Some(character_id) = self.character_id_of(player_id).await else {
            return Err("Character not found.");
        };
        let auth_read = auth.clone();
        let state = auth_db(move || auth_read.estate_chest_state(chest_id, character_id))
            .await
            .map_err(|_| "Storage is temporarily unavailable.")??;
        if state.revision != expected_revision {
            return Err("The chest changed. Its contents were refreshed.");
        }
        if !deposits.is_empty() && !state.can_deposit {
            return Err(if state.family {
                "You cannot store items in this family chest."
            } else {
                "Overdue estates can withdraw items but cannot store new ones."
            });
        }
        if !withdrawals.is_empty() && !state.can_withdraw {
            return Err("Your family rank cannot take items from this chest.");
        }
        let mut character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        character.gold = self.gold_balance(player_id).await?;
        let mut inventories = self.inventories.write().await;
        let inventory = inventories
            .get_mut(player_id)
            .ok_or("Inventory not found.")?;
        let mut seen_deposits = HashSet::new();
        let mut deposit_plans = Vec::with_capacity(deposits.len());
        for line in deposits {
            if line.qty == 0 || !seen_deposits.insert(line.instance_id) {
                return Err("Invalid storage selection.");
            }
            let item = inventory
                .bag
                .iter()
                .find(|item| item.instance_id == line.instance_id)
                .cloned()
                .ok_or("An item is no longer in your bag.")?;
            if line.qty > item.quantity {
                return Err("Invalid storage quantity.");
            }
            if item.lent {
                return Err(super::inventory::LENT_ITEM_MESSAGE);
            }
            if is_estate_storage_item(&item.item_def_id)
                || self.item_defs.untradeable(&item.item_def_id)
            {
                return Err("Bound or untradeable items cannot be stored.");
            }
            if state.item_def_id == onlinerpg_shared::maid::UNIFORM_WARDROBE
                && !self
                    .item_defs
                    .get(&item.item_def_id)
                    .and_then(|d| d.equip_slot)
                    .is_some_and(onlinerpg_shared::maid::is_uniform_slot)
            {
                return Err("Only wearable clothing can be stored in the uniform wardrobe.");
            }
            let stackable = self
                .item_defs
                .get(&item.item_def_id)
                .is_some_and(|def| def.stackable);
            if !stackable && line.qty != 1 {
                return Err("Invalid storage quantity.");
            }
            deposit_plans.push(EstateDeposit {
                item,
                quantity: line.qty,
                stackable,
            });
        }

        let mut seen_withdrawals = HashSet::new();
        let mut withdrawal_plans = Vec::with_capacity(withdrawals.len());
        for line in withdrawals {
            if line.qty == 0 || !seen_withdrawals.insert(line.instance_id) {
                return Err("Invalid storage selection.");
            }
            let index = state
                .items
                .iter()
                .position(|item| item.instance_id == line.instance_id)
                .ok_or("An item is no longer in the chest.")?;
            let item = state.items[index].clone();
            let item_id = state.item_ids.get(index).copied().flatten();
            if line.qty > item.quantity {
                return Err("Invalid storage quantity.");
            }
            let stackable = self
                .item_defs
                .get(&item.item_def_id)
                .is_some_and(|def| def.stackable);
            if !stackable && line.qty != 1 {
                return Err("Invalid storage quantity.");
            }
            withdrawal_plans.push((item, line.qty, stackable, item_id));
        }

        let storage_weight: f32 = state
            .items
            .iter()
            .map(|stored| self.item_defs.weight(&stored.item_def_id) * stored.quantity as f32)
            .sum();
        let deposited_weight: f32 = deposit_plans
            .iter()
            .map(|plan| self.item_defs.weight(&plan.item.item_def_id) * plan.quantity as f32)
            .sum();
        let withdrawn_weight: f32 = withdrawal_plans
            .iter()
            .map(|(item, quantity, _, _)| {
                self.item_defs.weight(&item.item_def_id) * *quantity as f32
            })
            .sum();
        let final_storage_weight = storage_weight - withdrawn_weight + deposited_weight;
        if !deposits.is_empty() && final_storage_weight > state.max_weight + f32::EPSILON {
            return Err("The storage chest cannot hold that much weight.");
        }

        let deposited_carry_weight: f32 = deposit_plans
            .iter()
            .map(|plan| {
                self.item_defs
                    .weight_with(&plan.item.item_def_id, armor_mult)
                    * plan.quantity as f32
            })
            .sum();
        let withdrawn_carry_weight: f32 = withdrawal_plans
            .iter()
            .map(|(item, quantity, _, _)| {
                self.item_defs.weight_with(&item.item_def_id, armor_mult) * *quantity as f32
            })
            .sum();
        let final_player_weight = self.calc_total_weight(inventory, armor_mult)
            - deposited_carry_weight
            + withdrawn_carry_weight;
        if !withdrawals.is_empty() && final_player_weight > max_weight + f32::EPSILON {
            return Err("Your bag cannot hold that much weight.");
        }

        let mut inserts = Vec::with_capacity(withdrawal_plans.len());
        for (item, quantity, stackable, item_id) in &withdrawal_plans {
            if *stackable
                && inventory.bag.iter().any(|entry| {
                    entry.item_def_id == item.item_def_id
                        && entry.locked == item.locked
                        && entry.enchant == item.enchant
                        && entry.cape_color == item.cape_color
                        && entry.cape_texture == item.cape_texture
                        && entry.quantity > u32::MAX - *quantity
                })
            {
                return Err("A bag stack is full.");
            }
            let insert = BagInsert {
                locked: item.locked,
                lent: false,
                stackable: *stackable,
                item_def_id: &item.item_def_id,
                enchant: item.enchant,
                cape_color: item.cape_color.clone(),
                cape_texture: item.cape_texture.clone(),
                first_instance_id: next_id,
                quantity: *quantity,
                kept_id: *item_id,
            };
            next_id += insert.ids_reserved();
            inserts.push(insert);
        }
        let hold = hold_from_bag(
            &mut inventory.bag,
            deposit_plans
                .iter()
                .map(|plan| (plan.item.instance_id, plan.quantity)),
        )
        .ok_or("An item is no longer in your bag.")?;
        let rows = rows_with_inserts(inventory, &inserts);
        drop(inventories);
        let auth = auth.clone();
        let audit: Vec<_> = deposit_plans
            .iter()
            .map(|plan| ("deposit", &plan.item, plan.quantity))
            .chain(
                withdrawal_plans
                    .iter()
                    .map(|(item, quantity, ..)| ("withdraw", item, *quantity)),
            )
            .map(|(action, item, quantity)| {
                (action, item.item_def_id.clone(), item.enchant, quantity)
            })
            .collect();
        let deposits = deposit_plans;
        let withdrawals = withdrawals.to_vec();
        let outcome = auth_db(move || {
            auth.transfer_estate_items(
                &character,
                &rows,
                chest_id,
                &deposits,
                &withdrawals,
                expected_revision,
            )
        })
        .await
        .map_err(|error| {
            tracing::warn!(%error, "Failed to transfer estate items");
            "The items could not be transferred. Your inventory was not changed."
        })
        .flatten();
        let revision = self
            .finish_bag_write(player_id, hold, &inserts, outcome)
            .await?;
        let furniture = {
            let mut chests = self.estate_chests.write().await;
            chests.by_id.get_mut(&chest_id).map(|chest| {
                chest.revision = revision;
                chest.clone()
            })
        };
        if let Some(furniture) = furniture {
            self.publish_subject_change(ServerMessage::EstateChestVisibility {
                added: vec![furniture],
                removed: vec![],
            });
        }
        drop(_persistence);
        let name = self.player_name_of(player_id).await;
        for (action, item_def_id, enchant, quantity) in audit {
            tracing::info!(target: "item_audit", action, character_id, %player_id, name,
                chest_id, family = state.family, item_def_id, enchant, quantity,
                "estate chest transfer");
        }
        Ok(())
    }

    pub async fn recover_estate_chest(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
        auth: &AuthService,
    ) {
        let error = self
            .try_recover_estate_chest(player_id, chest_id, auth)
            .await
            .err()
            .map(str::to_string);
        self.send_direct_message(player_id, ServerMessage::EstateChestEditResult { error })
            .await;
    }

    async fn try_recover_estate_chest(
        &self,
        player_id: &PlayerId,
        chest_id: i64,
        auth: &AuthService,
    ) -> Result<(), &'static str> {
        let chest = self.furniture_on_player_floor(player_id, chest_id).await?;
        let definition = estate_storage_def(&chest.item_def_id)
            .ok_or("This storage chest has an unknown type.")?;
        let max_weight = self.max_carry_weight(player_id).await;
        let armor_mult = self.armor_weight_mult(player_id).await;
        let next_id = match chest.item_id {
            Some(id) => id,
            None => self.next_instance_id().await,
        };
        let _persistence = self.persistence_lock.lock().await;
        let mut character = self
            .get_player_save_data(player_id)
            .await
            .ok_or("Character not found.")?;
        if self.players.read().await.values().any(|player| {
            player.object_type.as_deref() == Some(chest.item_def_id.as_str())
                && player.object_id.map(i64::from) == Some(chest_id)
        }) {
            return Err("Someone is using this furniture. Wait until they get up.");
        }
        character.gold = self.gold_balance(player_id).await?;
        let recovered = [BagInsert::one(false, &chest.item_def_id, 0, next_id)];
        let (drop_recovered_chest, rows) = {
            let inventories = self.inventories.read().await;
            let inventory = inventories.get(player_id).ok_or("Inventory not found.")?;
            let drop_recovered_chest = self.calc_total_weight(inventory, armor_mult)
                + self.item_defs.weight(&chest.item_def_id)
                > max_weight;
            let rows = if drop_recovered_chest {
                serialize_inventory(inventory)
            } else {
                rows_with_inserts(inventory, &recovered)
            };
            (drop_recovered_chest, rows)
        };
        let auth = auth.clone();
        let outcome = auth_db(move || auth.recover_estate_chest(&character, &rows, chest_id))
            .await
            .map_err(|error| {
                tracing::warn!(%error, "Failed to recover estate chest");
                "The chest could not be recovered. Your inventory was not changed."
            })
            .flatten();
        if drop_recovered_chest {
            outcome?;
        } else {
            self.finish_bag_write(player_id, BagHold::default(), &recovered, outcome)
                .await?;
        }
        let key = EstateChestIndex::bucket(&chest.position);
        let mut chests = self.estate_chests.write().await;
        chests.remove(chest_id);
        let group = chests.group(key);
        drop(chests);
        self.sync_estate_chest_bucket(key, &group);
        self.publish_subject_change(ServerMessage::EstateChestVisibility {
            added: vec![],
            removed: vec![chest_id],
        });
        if drop_recovered_chest {
            self.spawn_ground_item(GroundItem {
                instance_id: next_id,
                item_def_id: definition.id.clone(),
                position: chest.position,
                floor_level: chest.floor_level,
                quantity: 1,
                enchant: 0,
                cape_color: None,
                cape_texture: None,
                dropped_by: Some(*player_id),
                claimed_by: None,
            })
            .await;
        }
        Ok(())
    }
}

#[cfg(test)]
mod index_tests {
    use super::*;
    use onlinerpg_shared::{WORLD_MAX_X, WORLD_MIN_X};

    fn chest(id: i64, x: f32, z: f32, floor_level: i8) -> EstateChest {
        EstateChest {
            id,
            estate_id: 1,
            owner_id: 1,
            item_def_id: "storage_chest".to_string(),
            position: Position { x, y: 0.0, z },
            rotation_deg: 0.0,
            floor_level,
            overdue: false,
            revision: 0,
            text: None,
            family_id: None,
            emblem: None,
            item_id: None,
            shelter: None,
        }
    }

    #[test]
    fn layout_changes_track_both_estates_and_ignore_metadata() {
        let mut index = EstateChestIndex::default();
        let mut item = chest(1, 1.5, 2.5, 0);
        index.insert(item.clone());
        assert_eq!(index.take_layout_changes(), HashSet::from([1]));
        item.revision += 1;
        item.text = Some("new label".into());
        index.insert(item.clone());
        assert!(index.take_layout_changes().is_empty());
        item.rotation_deg = 90.;
        index.insert(item.clone());
        assert_eq!(index.take_layout_changes(), HashSet::from([1]));
        item.estate_id = 2;
        item.position.x = 34.5;
        index.insert(item);
        assert_eq!(index.take_layout_changes(), HashSet::from([1, 2]));
        index.remove(1);
        assert_eq!(index.take_layout_changes(), HashSet::from([2]));
    }

    #[test]
    fn nearby_uses_spatial_buckets_across_the_world_seam() {
        let mut index = EstateChestIndex::default();
        index.insert(chest(1, WORLD_MAX_X - 2.0, 0.0, 0));
        index.insert(chest(2, 100.0, 100.0, 0));
        index.insert(chest(3, WORLD_MAX_X - 2.0, 0.0, 1));

        let found = index.nearby(
            &Position {
                x: WORLD_MIN_X + 2.0,
                y: 0.0,
                z: 0.0,
            },
            0,
        );

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, 1);
    }
}
