//! Table meals: a dish an inn maid sets on the table in front of a seated
//! guest, eaten in place by clicking it (doc/HUNGER.md).

use serde::{Deserialize, Serialize};

/// A served dish standing on a table top. Wire type (positional array — never
/// reorder fields, append only).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meal {
    pub id: u64,
    pub item_def_id: String,
    /// Placement id of the chair or bed it was served to; eating requires
    /// using exactly this seat.
    pub seat_object_id: u32,
    /// The seat's `object_type`: town placement ids and estate furniture ids
    /// can share a number, so both must match.
    pub seat_kind: String,
    pub for_player: crate::entity::PlayerId,
    /// Table top in front of the chair, or the bedside.
    pub position: crate::world::Position,
    /// Yaw facing the guest, in radians.
    pub rotation: f32,
    pub floor_level: i8,
    /// Finished: the plate stays on the table until the maid clears it.
    pub eaten: bool,
}

/// Table-top height above a `table` placement's origin: the GLB's top
/// surface (0.761 measured). 0.80 floated, 0.75 sat sunk in.
pub const TABLE_SURFACE_Y: f32 = 0.761;

/// Plate radius plus a little margin, kept inside the table edge.
pub const MEAL_EDGE_INSET_M: f32 = 0.23;

pub const SAGES_BANQUET: &str = "sages_banquet";
pub const HUNTERS_ROAST: &str = "hunters_roast";

pub const ALDERMARK_INN: &str = "r-23_+74_2";

pub fn is_inn_special(id: &str) -> bool {
    matches!(
        id,
        SAGES_BANQUET
            | HUNTERS_ROAST
            | "ironpot_stew"
            | "swiftfoot_curry"
            | "firepepper_skewers"
            | "moonberry_tart"
            | "honey_herb_porridge"
    )
}

pub const CHAIR: &str = "chair";
pub const TABLE: &str = "table";
pub const NIGHTSTAND: &str = "nightstand";
pub const ESTATE_NIGHTSTAND: &str = "furniture_nightstand";

/// Nightstand top above its placement origin (nightstand.glb).
pub const NIGHTSTAND_SURFACE_Y: f32 = 0.6;
/// A nightstand serves the nearest bed within this range of the bed's
/// footprint centre — a bed origin sits at its foot, two metres from the head.
pub const BED_TABLE_RADIUS_M: f32 = 1.5;

/// A chair belongs to the nearest table within this range (centre to centre).
pub const CHAIR_TABLE_RADIUS_M: f32 = 2.0;

/// How close the maid must stand to the chair to serve or clear.
pub const MEAL_SERVICE_RADIUS_M: f32 = 4.0;

/// A chair holds one of each: the plate to the guest's left, the cup to
/// their right, so an order of both never overlaps. A dish fills the guest
/// whatever they had; a drink only adds its own nutrition and keeps its
/// model when finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MealSlot {
    Dish,
    Drink,
}

impl MealSlot {
    pub fn for_category(category: Option<&str>) -> MealSlot {
        if category == Some("drink") {
            MealSlot::Drink
        } else {
            MealSlot::Dish
        }
    }

    /// Sideways shift along the table edge, positive toward the guest's
    /// left. The cup goes further out than the plate so both fit.
    pub fn lateral_m(self) -> f32 {
        match self {
            MealSlot::Dish => 0.10,
            MealSlot::Drink => -0.25,
        }
    }
}

pub fn is_servable(
    id: &str,
    category: Option<&str>,
    world_model: Option<&str>,
    nutrition: Option<u32>,
    use_debuff: Option<&str>,
) -> bool {
    matches!(category, Some("food" | "drink"))
        && world_model.is_some()
        && nutrition.is_some()
        && (use_debuff.is_none() || is_inn_special(id))
}
