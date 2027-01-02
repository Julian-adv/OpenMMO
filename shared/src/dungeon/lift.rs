//! Lever-worked lifts that join mine floors in place of stairs. The car
//! stands on one of the two floors; the other floor's footprint is sealed.

use serde::{Deserialize, Serialize};

use super::{FloorLayout, StairShaft};

/// Side of the square car in cells.
pub const LIFT_SIZE: i32 = 4;
/// From the lever pull until the car leaves, so others can step on.
pub const LIFT_BOARDING_MS: u32 = 1500;
/// One storey up or down.
pub const LIFT_TRAVEL_MS: u32 = 3000;

/// Where the car is. The name ends in the floor it and its riders count as
/// being on, which changes halfway through a ride.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LiftState {
    #[default]
    Upper,
    Lower,
    BoardingUpper,
    BoardingLower,
    DescendingUpper,
    DescendingLower,
    AscendingLower,
    AscendingUpper,
}

/// What a lift's footprint is to movers on one of its floors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiftGate {
    /// The car stands here, open at both ends.
    Open,
    /// The car is on its way: walkable inside, shut all round.
    Shut,
    Absent,
}

impl LiftState {
    /// The next state after a pull; `None` while the car is under way.
    pub fn pulled(self) -> Option<LiftState> {
        match self {
            LiftState::Upper => Some(LiftState::BoardingUpper),
            LiftState::Lower => Some(LiftState::BoardingLower),
            _ => None,
        }
    }

    /// The next stage of a ride; `None` at rest.
    pub fn advanced(self) -> Option<LiftState> {
        match self {
            LiftState::Upper | LiftState::Lower => None,
            LiftState::BoardingUpper => Some(LiftState::DescendingUpper),
            LiftState::DescendingUpper => Some(LiftState::DescendingLower),
            LiftState::DescendingLower => Some(LiftState::Lower),
            LiftState::BoardingLower => Some(LiftState::AscendingLower),
            LiftState::AscendingLower => Some(LiftState::AscendingUpper),
            LiftState::AscendingUpper => Some(LiftState::Upper),
        }
    }

    pub fn on_upper(self) -> bool {
        matches!(
            self,
            LiftState::Upper
                | LiftState::BoardingUpper
                | LiftState::DescendingUpper
                | LiftState::AscendingUpper
        )
    }

    /// Which floors `next` changes passability on, for the lift under `depth`.
    pub fn changed_floors(self, next: LiftState, depth: u8) -> impl Iterator<Item = u8> {
        [(depth, true), (depth + 1, false)]
            .into_iter()
            .filter(move |&(_, upper)| self.gate(upper) != next.gate(upper))
            .map(|(floor, _)| floor)
    }

    pub fn gate(self, on_upper_floor: bool) -> LiftGate {
        if self.on_upper() != on_upper_floor {
            return LiftGate::Absent;
        }
        match self {
            LiftState::Upper
            | LiftState::Lower
            | LiftState::BoardingUpper
            | LiftState::BoardingLower => LiftGate::Open,
            _ => LiftGate::Shut,
        }
    }
}

/// The states of the lifts arriving at and leaving one floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FloorLifts {
    pub above: LiftState,
    pub below: LiftState,
}

impl FloorLifts {
    /// `state` looks a lift up by its upper floor.
    pub fn at(depth: u8, state: impl Fn(u8) -> LiftState) -> Self {
        Self {
            above: state(depth.saturating_sub(1)),
            below: state(depth),
        }
    }
}

/// A lift or crystal also sends its size and the cells it is worked from, so
/// the client needs no copy of them.
impl Serialize for StairShaft {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Lift {
            size: i32,
            boarding: (i32, i32),
            landing: (i32, i32),
            lever: (i32, i32),
        }
        #[derive(Serialize)]
        struct Crystal {
            size: i32,
            landing: (i32, i32),
        }
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Shaft {
            x: i32,
            z: i32,
            along_z: bool,
            reversed: bool,
            lift: Option<Lift>,
            crystal: Option<Crystal>,
        }
        Shaft {
            x: self.x,
            z: self.z,
            along_z: self.along_z,
            reversed: self.reversed,
            lift: self.lift_lever_cell().map(|lever| Lift {
                size: LIFT_SIZE,
                boarding: self.lift_boarding_cell(),
                landing: self.lift_landing_cell(),
                lever,
            }),
            crystal: self.crystal.then(|| Crystal {
                size: super::CRYSTAL_SIZE,
                landing: self.crystal_landing_cell(),
            }),
        }
        .serialize(s)
    }
}

impl StairShaft {
    /// A lift opens at both ends of its axis and keeps its lever by a corner
    /// of the south end, or the west end when `along_z` is off.
    fn lift_cells(&self) -> [(i32, i32); 3] {
        let (x, z, last) = (self.x, self.z, LIFT_SIZE - 1);
        if self.along_z {
            [(x, z + last), (x, z + LIFT_SIZE), (x - 1, z + last)]
        } else {
            [(x, z + last), (x - 1, z + last), (x, z + LIFT_SIZE)]
        }
    }

    /// The car cell next to the lever.
    pub fn lift_boarding_cell(&self) -> (i32, i32) {
        self.lift_cells()[0]
    }

    /// The floor cell in front of the car, within reach of the lever.
    pub fn lift_landing_cell(&self) -> (i32, i32) {
        self.lift_cells()[1]
    }

    pub fn lift_lever_cell(&self) -> Option<(i32, i32)> {
        self.lift.then(|| self.lift_cells()[2])
    }

    /// Floor cells along the car's two open sides, the lever's end first.
    pub fn lift_ends(&self) -> impl Iterator<Item = (i32, i32)> {
        let (x, z, along_z) = (self.x, self.z, self.along_z);
        let lines = if along_z {
            [z + LIFT_SIZE, z - 1]
        } else {
            [x - 1, x + LIFT_SIZE]
        };
        lines.into_iter().flat_map(move |line| {
            (0..LIFT_SIZE).map(move |i| {
                if along_z {
                    (x + i, line)
                } else {
                    (line, z + i)
                }
            })
        })
    }

    /// Edge lines of the footprint as `[ax, az, bx, bz]`, the two closed
    /// sides first.
    pub(super) fn lift_sides(&self) -> [[i32; 4]; 4] {
        let (x0, z0) = (self.x, self.z);
        let (x1, z1) = (x0 + LIFT_SIZE, z0 + LIFT_SIZE);
        let (north, south) = ([x0, z0, x1, z0], [x0, z1, x1, z1]);
        let (west, east) = ([x0, z0, x0, z1], [x1, z0, x1, z1]);
        if self.along_z {
            [west, east, north, south]
        } else {
            [north, south, west, east]
        }
    }
}

impl FloorLayout {
    /// This floor's lifts, each with whether this is its upper floor.
    pub fn lifts(&self) -> impl Iterator<Item = (&StairShaft, bool)> {
        std::iter::once((&self.up_shaft, false))
            .chain(self.down_shaft.as_ref().map(|s| (s, true)))
            .filter(|(s, _)| s.lift)
    }

    /// The lift whose footprint covers this cell.
    pub fn lift_at(&self, x: i32, z: i32) -> Option<&StairShaft> {
        self.lifts().map(|(s, _)| s).find(|s| s.contains(x, z))
    }

    pub fn is_lift_lever(&self, x: i32, z: i32) -> bool {
        self.lifts()
            .any(|(s, _)| s.lift_lever_cell() == Some((x, z)))
    }
}
