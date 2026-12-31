use crate::{inventory::ItemInstance, Position};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

pub const INTERACTION_RANGE: f32 = 3.0;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EstateStorageDefinition {
    pub id: String,
    pub model_id: String,
    pub capacity_kg: f32,
    pub snap_step: f32,
    pub rotation_step: f32,
    pub footprint_width: f32,
    pub footprint_depth: f32,
    pub min_floor: i8,
    pub max_floor: i8,
    pub floor_edge_clearance: f32,
    pub indoor_collision_radius: f32,
    pub outdoor_collision_radius: f32,
    #[serde(default)]
    pub max_height_offset: f32,
    #[serde(default)]
    pub text_label: bool,
}

impl EstateStorageDefinition {
    pub fn footprint(&self) -> crate::furniture::OccupancyRect {
        crate::furniture::solid_occupancy(&self.model_id).unwrap_or(
            crate::furniture::OccupancyRect {
                min_x: -self.footprint_width / 2.0,
                max_x: self.footprint_width / 2.0,
                min_z: -self.footprint_depth / 2.0,
                max_z: self.footprint_depth / 2.0,
                block_height: None,
                cell_coverage: None,
            },
        )
    }

    pub fn max_weight(&self) -> f32 {
        self.capacity_kg * 10.0
    }
}

pub fn estate_storage_defs() -> &'static HashMap<String, EstateStorageDefinition> {
    static DEFINITIONS: OnceLock<HashMap<String, EstateStorageDefinition>> = OnceLock::new();
    DEFINITIONS.get_or_init(|| {
        let definitions: HashMap<String, EstateStorageDefinition> =
            serde_json::from_str(include_str!("../../data/estate_storage.json"))
                .expect("estate_storage.json is malformed");
        for (id, definition) in &definitions {
            assert_eq!(id, &definition.id, "estate storage key and id differ");
            assert!(
                definition.capacity_kg >= 0.0,
                "{id}: capacity must not be negative"
            );
            assert!(
                definition.snap_step > 0.0,
                "{id}: snap step must be positive"
            );
            assert!(
                definition.rotation_step > 0.0,
                "{id}: rotation step must be positive"
            );
            assert!(
                definition.footprint_width > 0.0 && definition.footprint_depth > 0.0,
                "{id}: footprint must be positive"
            );
            assert!(
                definition.min_floor <= definition.max_floor,
                "{id}: invalid floor range"
            );
            assert!(
                definition.floor_edge_clearance >= 0.0
                    && definition.indoor_collision_radius >= 0.0
                    && definition.outdoor_collision_radius >= 0.0,
                "{id}: placement margins must not be negative"
            );
            let Some(occupancy) = crate::furniture::solid_occupancy(&definition.model_id) else {
                assert_eq!(definition.capacity_kg, 0.0);
                continue;
            };
            let measured_width = occupancy.max_x - occupancy.min_x;
            let measured_depth = occupancy.max_z - occupancy.min_z;
            assert!(
                (measured_width - definition.footprint_width).abs() < 0.001
                    && (measured_depth - definition.footprint_depth).abs() < 0.001,
                "{id}: configured footprint differs from the model footprint"
            );
        }
        definitions
    })
}

pub fn estate_storage_def(item_def_id: &str) -> Option<&'static EstateStorageDefinition> {
    estate_storage_defs().get(item_def_id)
}

pub fn is_estate_storage_item(item_def_id: &str) -> bool {
    estate_storage_def(item_def_id).is_some()
}

pub fn is_personal_storage_item(item_def_id: &str) -> bool {
    item_def_id != crate::family::FAMILY_CHEST_ITEM
        && item_def_id != crate::maid::UNIFORM_WARDROBE
        && estate_storage_def(item_def_id).is_some_and(|d| d.capacity_kg > 0.0)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstateChest {
    pub id: i64,
    pub estate_id: i64,
    pub owner_id: i64,
    pub item_def_id: String,
    pub position: Position,
    pub rotation_deg: f32,
    pub floor_level: i8,
    pub overdue: bool,
    pub revision: u64,
    #[serde(default)]
    pub text: Option<String>,
    /// The family that family furniture belongs to.
    #[serde(default)]
    pub family_id: Option<i64>,
    /// What a family banner shows: its family's emblem while it stands on
    /// that family's estate.
    #[serde(default)]
    pub emblem: Option<crate::family::Emblem>,
    /// The lasting id of the item that was placed (doc/ITEM_IDS.md).
    #[serde(default)]
    pub item_id: Option<u64>,
    /// Who may wake on it, for an aid cot.
    #[serde(default)]
    pub shelter: Option<crate::respawn::ShelterAccess>,
}

impl EstateChest {
    pub fn same_placement(&self, other: &Self) -> bool {
        self.item_def_id == other.item_def_id
            && self.position == other.position
            && self.rotation_deg == other.rotation_deg
            && self.floor_level == other.floor_level
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EstateChestState {
    pub chest_id: i64,
    pub item_def_id: String,
    pub revision: u64,
    pub max_weight: f32,
    pub can_deposit: bool,
    pub can_withdraw: bool,
    /// A family chest: deposits and withdrawals follow the viewer's rank.
    pub family: bool,
    pub items: Vec<ItemInstance>,
    /// Server-side: each stored unit's lasting item id, beside `items`.
    #[serde(skip)]
    pub item_ids: Vec<Option<u64>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wooden_storage_definition_is_data_driven() {
        let definition = estate_storage_def("storage_chest").unwrap();
        assert_eq!(definition.model_id, "chest_animated");
        assert_eq!(definition.max_weight(), 500.0);
        assert_eq!(definition.rotation_step, 90.0);
    }
}
