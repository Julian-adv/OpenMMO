//! Companion pet rules; see `doc/PETS.md`.

use serde::{Deserialize, Serialize};

/// How far from its owner a pet fetches ground items.
pub const PET_FETCH_RADIUS: f32 = 4.0;
pub const PET_MEAL: u16 = 60;
pub const PET_CAPACITY: u16 = PET_MEAL * 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetKind {
    Puppy,
    Kitten,
    Crow,
}

impl PetKind {
    pub const ALL: [Self; 3] = [Self::Puppy, Self::Kitten, Self::Crow];

    pub fn label(self) -> &'static str {
        match self {
            Self::Puppy => "puppy",
            Self::Kitten => "kitten",
            Self::Crow => "crow",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pet {
    pub kind: PetKind,
    pub name: String,
    pub satiety: u16,
    pub hungry_seconds: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelterState {
    pub pet: Option<Pet>,
    pub boarded: bool,
    pub affinity: [u8; 3],
    pub fed_kind: Option<PetKind>,
}
