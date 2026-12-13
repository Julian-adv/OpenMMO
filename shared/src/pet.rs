//! Companion pet rules; see `doc/PETS.md`.

use serde::{Deserialize, Serialize};

/// How far from its owner a pet fetches ground items.
pub const PET_FETCH_RADIUS: f32 = 4.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PetKind {
    Puppy,
    Kitten,
    Bunny,
}

impl PetKind {
    pub const ALL: [Self; 3] = [Self::Puppy, Self::Kitten, Self::Bunny];

    pub fn label(self) -> &'static str {
        match self {
            Self::Puppy => "puppy",
            Self::Kitten => "kitten",
            Self::Bunny => "bunny",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pet {
    pub kind: PetKind,
    pub name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShelterState {
    pub pet: Option<Pet>,
    pub boarded: bool,
    pub fed: [bool; 3],
    pub petted: [bool; 3],
}
