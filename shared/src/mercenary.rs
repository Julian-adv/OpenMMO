use serde::{Deserialize, Serialize};

use crate::character::CharacterClass;
use crate::entity::PlayerId;

pub const CONTRACT_DURATION_MS: u64 = 60 * 60 * 1000;
pub const ESCORT_TICK_MS: u64 = 72 * 1000;
pub const TOTAL_TICKS: u32 = (CONTRACT_DURATION_MS / ESCORT_TICK_MS) as u32;
pub const ESCORT_RANGE_M: f32 = 40.0;
pub const MAX_LEVEL_ABOVE_EMPLOYER: u32 = 15;
pub const LEVEL_TOO_HIGH: &str = "That mercenary is more than 15 levels above you.";
pub const OFFICE_FEE_PERCENT: i64 = 10;
pub const OFFER_LAPSE_MS: u64 = 90 * 1000;
pub const OFFICIAL_REHIRE_MS: u64 = 3 * 60 * 60 * 1000;
pub const INTRO_MAX_CHARS: usize = 80;

pub const BASE_RATE_COPPER: i64 = 10_000;
pub const RATE_PER_LEVEL_COPPER: i64 = 2_500;
pub const RATE_BAND_MIN_PERCENT: i64 = 50;
pub const RATE_BAND_MAX_PERCENT: i64 = 150;
pub const RATE_STEP_COPPER: i64 = 100;

pub fn base_hourly_rate(level: u32) -> i64 {
    BASE_RATE_COPPER + i64::from(level.max(1)) * RATE_PER_LEVEL_COPPER
}

fn round_step(copper: i64) -> i64 {
    ((copper + RATE_STEP_COPPER / 2) / RATE_STEP_COPPER).max(1) * RATE_STEP_COPPER
}

pub fn rate_band(level: u32) -> (i64, i64) {
    let base = base_hourly_rate(level);
    (
        round_step(base * RATE_BAND_MIN_PERCENT / 100),
        round_step(base * RATE_BAND_MAX_PERCENT / 100),
    )
}

pub fn clamp_rate(level: u32, rate: i64) -> i64 {
    let (min, max) = rate_band(level);
    round_step(rate.clamp(min, max))
}

pub fn office_fee(escrow: i64) -> i64 {
    escrow * OFFICE_FEE_PERCENT / 100
}

pub fn level_allowed(employer_level: u32, mercenary_level: u32) -> bool {
    mercenary_level <= employer_level.saturating_add(MAX_LEVEL_ABOVE_EMPLOYER)
}

pub fn contract_wage(escrow: i64, escorted_ticks: u32, total_ticks: u32) -> i64 {
    if escrow <= 0 || total_ticks == 0 {
        return 0;
    }
    escrow * i64::from(escorted_ticks.min(total_ticks)) / i64::from(total_ticks)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MercenaryStance {
    #[default]
    Guard,
    Aggressive,
    Follow,
}

impl MercenaryStance {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Guard => "guard",
            Self::Aggressive => "aggressive",
            Self::Follow => "follow",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MercenaryEndReason {
    Completed,
    EmployerEnded,
    MercenaryQuit,
    OfficialDied,
}

impl MercenaryEndReason {
    pub fn code(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::EmployerEnded => "employer_ended",
            Self::MercenaryQuit => "mercenary_quit",
            Self::OfficialDied => "official_died",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MercenaryRecord {
    pub contracts: u32,
    pub completed: u32,
    pub quit: u32,
    pub escorted_ticks: u32,
    pub total_ticks: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryRosterEntry {
    pub character_id: i64,
    pub name: String,
    pub official: bool,
    pub class: CharacterClass,
    pub female: bool,
    pub level: u32,
    pub guard: u8,
    pub weapon_def_id: Option<String>,
    pub weapon_enchant: i32,
    pub hourly_rate: i64,
    pub intro: String,
    pub online: bool,
    pub hired: bool,
    pub record: MercenaryRecord,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryOfferView {
    pub offer_id: i64,
    pub employer_name: String,
    pub employer_level: u32,
    pub hourly_rate: i64,
    pub expires_in_secs: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryContractView {
    pub contract_id: i64,
    pub employer_name: String,
    pub mercenary_name: String,
    pub official: bool,
    pub class: CharacterClass,
    pub level: u32,
    pub hourly_rate: i64,
    pub secs_left: u32,
    pub escorted_ticks: u32,
    pub total_ticks: u32,
    pub stance: MercenaryStance,
    pub as_employer: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryDutyView {
    pub contract_id: i64,
    pub partner_name: String,
    pub partner_level: u32,
    pub official: bool,
    pub as_employer: bool,
    pub secs_left: u32,
    pub escorted_ticks: u32,
    pub total_ticks: u32,
    pub in_range: bool,
    pub stance: MercenaryStance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MercenaryPosting {
    pub contract_id: i64,
    pub employer_id: PlayerId,
    pub employer_name: String,
    pub stance: MercenaryStance,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_scales_with_level_and_band_bounds_it() {
        assert_eq!(base_hourly_rate(1), 12_500);
        assert_eq!(base_hourly_rate(8), 30_000);
        assert_eq!(base_hourly_rate(18), 55_000);
        assert_eq!(base_hourly_rate(30), 85_000);
        assert_eq!(rate_band(8), (15_000, 45_000));
        assert_eq!(clamp_rate(8, 1_000), 15_000);
        assert_eq!(clamp_rate(8, 999_999), 45_000);
        assert_eq!(clamp_rate(8, 30_049), 30_000);
    }

    #[test]
    fn level_cap_blocks_high_level_bus() {
        assert!(level_allowed(1, 15));
        assert!(level_allowed(1, 16));
        assert!(!level_allowed(1, 17));
        assert!(level_allowed(50, 8));
    }

    #[test]
    fn pro_rata_wage_tracks_escort_ticks() {
        assert_eq!(contract_wage(30_000, 60, 60), 30_000);
        assert_eq!(contract_wage(30_000, 30, 60), 15_000);
        assert_eq!(contract_wage(30_000, 0, 60), 0);
        assert_eq!(contract_wage(30_000, 90, 60), 30_000);
        assert_eq!(office_fee(30_000), 3_000);
    }
}
