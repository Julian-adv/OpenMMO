//! Estate maids hired at the hiring office (doc/MAID_HIRE.md): shifts, wages
//! and what the roster, the duty chip and the contracts show.

use serde::{Deserialize, Serialize};

use crate::entity::PlayerId;
use crate::inventory::EquipSlot;

/// `npcs.csv` id of the hiring office's manager.
pub const MAID_MANAGER: &str = "maid_manager";
/// The soup an estate maid ladles from the pot.
pub const MAID_SOUP: &str = "maid_soup";
/// Return scroll issued by the office to commute to the contracted estate.
pub const MAID_RETURN_SCROLL: &str = "scroll_of_maid_return";
/// Estate furniture the maid ladles the soup from.
pub const SOUP_POT: &str = "furniture_soup_pot";
/// Estate furniture storing uniform clothes lent to a hired maid.
pub const UNIFORM_WARDROBE: &str = "furniture_uniform_wardrobe";
pub const OFFICIAL_SHIFT_WAGE: i64 = 1_000;
pub const SHIFT_WAGE: i64 = 20_000;
/// Wage cap when borrowed uniform clothes are not returned before the next shift.
pub const LOST_UNIFORM_WAGE: i64 = 100;
/// The office's fee on an applicant's contract, burned (percent of escrow).
pub const OFFICE_FEE_PERCENT: i64 = 10;
/// Real time a maid has to set soup by a guest's aid cot.
pub const SERVE_WINDOW_MS: u64 = 5 * 60 * 1000;
pub const MAX_DAYS: u32 = 30;
pub const OFFICIAL_MAX_DAYS: u32 = 10;
/// Shifts in a row without clocking in that end a contract.
pub const ABSENT_SHIFTS_END: u32 = 3;
/// Real time after an official maid's contract ends before the same estate
/// may hire her again: one game day.
pub const OFFICIAL_REHIRE_MS: u64 = 3 * 60 * 60 * 1000;
/// An offer to an applicant lapses after one game day.
pub const OFFER_LAPSE_MS: u64 = 3 * 60 * 60 * 1000;
pub const INTRO_MAX_CHARS: usize = 80;

const SHIFT_MINUTES: i64 = 12 * 60;
const DAY_SHIFT_START_MIN: i64 = 6 * 60;

/// Day 06:00–18:00 or night 18:00–06:00.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MaidShift {
    Day,
    Night,
}

impl MaidShift {
    pub fn code(self) -> i64 {
        match self {
            Self::Day => 0,
            Self::Night => 1,
        }
    }

    pub fn from_code(code: i64) -> Self {
        if code == 1 {
            Self::Night
        } else {
            Self::Day
        }
    }
}

/// Every shift since the epoch has a number: even ones are day shifts.
pub fn shift_number(game_minutes: f64) -> i64 {
    ((game_minutes as i64) - DAY_SHIFT_START_MIN).div_euclid(SHIFT_MINUTES)
}

pub fn shift_of(number: i64) -> MaidShift {
    if number.rem_euclid(2) == 0 {
        MaidShift::Day
    } else {
        MaidShift::Night
    }
}

pub fn shift_start_minutes(number: i64) -> i64 {
    number * SHIFT_MINUTES + DAY_SHIFT_START_MIN
}

/// The first `shift` that starts after `game_minutes`.
pub fn next_shift(game_minutes: f64, shift: MaidShift) -> i64 {
    let mut number = shift_number(game_minutes) + 1;
    if shift_of(number) != shift {
        number += 1;
    }
    number
}

pub fn base_wage(official: bool) -> i64 {
    if official {
        OFFICIAL_SHIFT_WAGE
    } else {
        SHIFT_WAGE
    }
}

pub fn shift_wage(official: bool, clocked_in: bool, guests: u32, served: u32) -> i64 {
    let wage = base_wage(official);
    if !clocked_in {
        0
    } else if guests == 0 {
        wage
    } else {
        wage * i64::from(served.min(guests)) / i64::from(guests)
    }
}

pub fn office_fee(escrow: i64) -> i64 {
    escrow * OFFICE_FEE_PERCENT / 100
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MaidEndReason {
    Completed,
    OwnerEnded,
    MaidQuit,
    Absent,
    Foreclosed,
}

impl MaidEndReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::OwnerEnded => "owner_ended",
            Self::MaidQuit => "maid_quit",
            Self::Absent => "absent",
            Self::Foreclosed => "foreclosed",
        }
    }
}

/// A maid's record on the roster.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MaidRecord {
    pub shifts: u32,
    pub absent: u32,
    pub guests: u32,
    pub served: u32,
    pub ended_by_owner: u32,
}

/// One maid on the roster: an official maid or an applicant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidRosterEntry {
    pub character_id: i64,
    pub name: String,
    pub official: bool,
    pub female: bool,
    pub level: u32,
    pub intro: String,
    /// The shift she works now, if under contract.
    pub hired: Option<MaidShift>,
    pub record: MaidRecord,
}

/// An offer an applicant has received.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidOfferView {
    pub offer_id: i64,
    pub estate_name: String,
    pub owner_name: String,
    pub shift: MaidShift,
    pub days: u32,
}

/// A running contract, seen by its owner or its maid.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidContractView {
    pub contract_id: i64,
    pub estate_name: String,
    pub owner_name: String,
    pub maid_name: String,
    pub official: bool,
    pub shift: MaidShift,
    pub days: u32,
    pub shifts_done: u32,
    pub escrow: i64,
    pub paid: i64,
    /// The viewer is the estate's owner (may end it) rather than the maid
    /// (may quit).
    pub as_owner: bool,
}

pub fn is_uniform_slot(slot: EquipSlot) -> bool {
    matches!(
        slot,
        EquipSlot::Head
            | EquipSlot::Chest
            | EquipSlot::Pants
            | EquipSlot::Boots
            | EquipSlot::Hands
            | EquipSlot::Back
            | EquipSlot::Shirt
            | EquipSlot::Belt
    )
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaidUniformState {
    #[default]
    None,
    NeedDraw,
    NeedWear,
    Worn,
    NeedReturn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniformWardrobeItem {
    pub item_id: u64,
    pub item_def_id: String,
    #[serde(default)]
    pub enchant: i32,
    #[serde(default)]
    pub cape_color: Option<String>,
    #[serde(default)]
    pub cape_texture: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UniformWardrobeView {
    pub wardrobe_id: i64,
    pub estate_name: String,
    pub available: Vec<UniformWardrobeItem>,
    pub borrowed: Vec<UniformWardrobeItem>,
    pub returnable: bool,
}

/// The maid's duty chip while under contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidDutyView {
    pub contract_id: i64,
    pub estate_id: i64,
    pub estate_name: String,
    pub shift: MaidShift,
    pub on_shift: bool,
    pub on_estate: bool,
    pub clocked_in: bool,
    #[serde(default)]
    pub uniform: MaidUniformState,
    pub guests: u32,
    pub served: u32,
    /// Guests lying on the aid cots now, with the seconds left to serve each.
    pub waiting: Vec<MaidWaitingGuest>,
}

/// A place on the estate an official maid works at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidSpot {
    pub id: i64,
    pub position: crate::world::Position,
    pub rotation_deg: f32,
    pub floor_level: i8,
}

/// Where a dispatched official maid works, sent to her agent; it stands in
/// for her schedule while the contract runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidPosting {
    pub contract_id: i64,
    pub estate_name: String,
    pub shift: MaidShift,
    pub pot: Option<MaidSpot>,
    pub cots: Vec<MaidSpot>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaidWaitingGuest {
    pub player_id: PlayerId,
    pub name: String,
    pub cot_id: i64,
    pub secs_left: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_alternate_day_and_night() {
        let day = 6.0 * 60.0;
        assert_eq!(shift_of(shift_number(day)), MaidShift::Day);
        assert_eq!(shift_of(shift_number(day - 1.0)), MaidShift::Night);
        assert_eq!(shift_of(shift_number(18.0 * 60.0)), MaidShift::Night);
        assert_eq!(
            shift_of(shift_number(24.0 * 60.0 + 5.9 * 60.0)),
            MaidShift::Night
        );
        assert_eq!(shift_start_minutes(shift_number(9.0 * 60.0)), 6 * 60);
        let n = next_shift(9.0 * 60.0, MaidShift::Day);
        assert_eq!(shift_start_minutes(n), 24 * 60 + 6 * 60);
        let n = next_shift(9.0 * 60.0, MaidShift::Night);
        assert_eq!(shift_start_minutes(n), 18 * 60);
    }

    #[test]
    fn missed_guests_cost_their_share() {
        assert_eq!(shift_wage(false, false, 0, 0), 0);
        assert_eq!(shift_wage(false, true, 0, 0), SHIFT_WAGE);
        assert_eq!(shift_wage(false, true, 2, 1), SHIFT_WAGE / 2);
        assert_eq!(shift_wage(false, true, 1, 0), 0);
        assert_eq!(shift_wage(true, false, 0, 0), 0);
        assert_eq!(shift_wage(true, true, 0, 0), 1_000);
        assert_eq!(shift_wage(true, true, 2, 1), 500);
        assert_eq!(office_fee(10 * SHIFT_WAGE), 20_000);
    }
}
