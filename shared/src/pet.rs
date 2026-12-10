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

    /// Losing this item sends the pet away.
    pub fn item_id(self) -> &'static str {
        match self {
            Self::Puppy => "pet_puppy",
            Self::Kitten => "pet_kitten",
            Self::Bunny => "pet_bunny",
        }
    }

    pub fn from_item_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.item_id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Puppy => "puppy",
            Self::Kitten => "kitten",
            Self::Bunny => "bunny",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_ids_round_trip() {
        for kind in PetKind::ALL {
            assert_eq!(PetKind::from_item_id(kind.item_id()), Some(kind));
        }
        assert_eq!(PetKind::from_item_id("horse_reins"), None);
    }

    #[test]
    fn wire_names_are_snake_case() {
        assert_eq!(
            serde_json::to_string(&PetKind::Kitten).unwrap(),
            "\"kitten\""
        );
    }
}
