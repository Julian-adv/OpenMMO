//! Crystals that carry whoever touches them one floor up or down. A crystal
//! stands on the same cells of both floors and seals them for good.

use super::{FloorLayout, StairShaft};

pub const CRYSTAL_SIZE: i32 = 2;

impl StairShaft {
    /// Where a traveller arrives, in front of the crystal.
    pub fn crystal_landing_cell(&self) -> (i32, i32) {
        (self.x, self.z + CRYSTAL_SIZE)
    }

    /// Neither a lift nor a crystal: the only kind that is walked.
    pub fn is_stairs(&self) -> bool {
        !self.lift && !self.crystal
    }
}

impl FloorLayout {
    /// This floor's crystals, each with whether this is its upper floor.
    pub fn crystals(&self) -> impl Iterator<Item = (&StairShaft, bool)> {
        std::iter::once((&self.up_shaft, false))
            .chain(self.down_shaft.as_ref().map(|s| (s, true)))
            .filter(|(s, _)| s.crystal)
    }
}
