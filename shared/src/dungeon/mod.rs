//! Procedural nethack-style dungeon generation, shared verbatim between
//! the native server and the WASM web client. Layouts are fully
//! deterministic from a seed (derived from the entrance id), so neither
//! side ever sends geometry over the wire — both regenerate the same
//! rooms, corridors and stair shafts and only entity state is networked.
//!
//! Determinism rules (enforced by the golden-hash test in `tests`):
//! - RNG is `ChaCha8Rng` only. `SmallRng` is a different algorithm on
//!   wasm32 vs 64-bit native and must never be used here.
//! - No `HashMap`/`HashSet` iteration, no platform-dependent float math
//!   in anything that influences the layout.
//!
//! Coordinate model: each floor is a `GRID`×`GRID` field of 1m cells
//! centered on the dungeon entrance. Depth `d` (1-based) lives at world
//! `y = entrance.y - d * DUNGEON_FLOOR_HEIGHT` and registers in the
//! passability cache as floor index `passability_floor_for_depth(d)`.
//! The offset keeps dungeon *interior* floors clear of housing floor
//! levels 0-3 — `is_cardinal_move_blocked` matches by floor index alone,
//! so reusing 0..3 would make dungeon walls block players walking on the
//! surface above the dungeon footprint. Index 0 itself is the surface
//! (see `surface_passability_cells`), which is genuinely that floor.
//!
//! Floors connect through 2×`SHAFT_LEN` stair shafts that occupy the
//! same cells on both adjacent floors; the entry landing belongs to the
//! shallower floor, the exit landing to the deeper one, and A* walks
//! them via the existing housing stairwell intermediate-key machinery.

mod doors;
mod gen;
mod registry;
mod stairs;
mod statues;
#[cfg(test)]
mod tests;

pub use doors::{
    closed_door_segs, door_position, interior_doors, locked_door_ids, InteriorDoorSpec,
    ENTRANCE_DOOR_ID,
};
pub use registry::{
    entrance, entrance_at, entrances, footprint_contains, DungeonEntranceDef, LayoutStyle,
};
pub use stairs::{
    entrance_ramp_height_at, floor_height_at, ground_y_for_floor, leg_touches_shaft,
    on_stair_shaft, shaft_run_pos, FLOOR_CHANGE_LEG_MAX, LANDING_CELLS, SHAFT_CHANGE_MARGIN,
};
pub use statues::{statue_capacity, statue_cells};

use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use crate::pathfinding::{
    PassabilityCache, RuntimeFloorGrid, RuntimePassability, StairwellInfo, DIRS, EDGE_E, EDGE_N,
    EDGE_S, EDGE_W,
};
use crate::world::Position;

/// Side length of a dungeon floor in 1m cells.
pub const GRID: i32 = 80;
const HALF_GRID: i32 = GRID / 2;

/// Vertical distance between consecutive dungeon floors.
pub const DUNGEON_FLOOR_HEIGHT: f32 = 4.0;

/// Collision wall height registered in the passability grids. Kept below
/// `DUNGEON_FLOOR_HEIGHT` so the depth-1 Y window tops out 1m under the
/// entrance and never captures players walking on the surface above.
pub const DUNGEON_WALL_HEIGHT: f32 = 3.0;

/// Passability floor index of depth 1. Sits one slot above the housing
/// range (`0..=housing::MAX_FLOOR_LEVEL`) so the two systems can never
/// collide in floor-keyed collision queries. Derived from the housing max
/// so growing housing shifts the dungeon range automatically — this index
/// is recomputed at runtime and never persisted, so the shift is safe.
pub const DUNGEON_FLOOR_INDEX_BASE: u8 = crate::housing::MAX_FLOOR_LEVEL + 1;

/// Floor count for dungeons without a `floors` column. Changing it
/// reshuffles their layouts.
pub const MIN_DRAWN_FLOORS: u8 = 5;
pub const MAX_DRAWN_FLOORS: u8 = 20;
/// Deepest floor a registry `floors` override may ask for.
pub const MAX_FLOORS: u8 = 30;

/// Stair shaft footprint: `SHAFT_W` cells wide, `SHAFT_LEN` along the run.
/// The run must stay ≤ 16 cells — stairwell intermediate floor keys get
/// `FLOOR_SCALE = 16` slots between two regular floors.
pub const SHAFT_W: i32 = 2;
pub const SHAFT_LEN: i32 = 8;

/// Every `LOCKED_FLOOR_INTERVAL`th floor keeps its stair room shut behind a
/// door that only that floor's key opens (doc/DUNGEON_REWARD.md).
pub const LOCKED_FLOOR_INTERVAL: u8 = 5;

pub fn is_locked_depth(depth: u8) -> bool {
    depth > 0 && depth.is_multiple_of(LOCKED_FLOOR_INTERVAL)
}

/// Locked depths of a `total`-floor dungeon, shallowest first.
pub fn locked_depths(total: u8) -> impl Iterator<Item = u8> {
    (1..=total).filter(|d| is_locked_depth(*d))
}

/// The locked floor whose key the monsters of `depth` carry: the next locked
/// floor down, unless `depth` is itself locked (or nothing is locked below).
pub fn key_depth_for(depth: u8, total: u8) -> Option<u8> {
    if is_locked_depth(depth) {
        return None;
    }
    locked_depths(total).find(|&l| l > depth)
}

/// The locked floor that matters on `depth`: itself when locked, else the
/// next one down.
pub fn relevant_key_depth(depth: u8, total: u8) -> Option<u8> {
    if is_locked_depth(depth) {
        Some(depth)
    } else {
        key_depth_for(depth, total)
    }
}

/// The floors whose kills and clutter drop `key_depth`'s key.
pub fn key_drop_floors(key_depth: u8) -> std::ops::RangeInclusive<u8> {
    key_depth + 1 - LOCKED_FLOOR_INTERVAL..=key_depth - 1
}

/// Default final-floor boss, used when a dungeons.csv row leaves its `boss`
/// column blank and by seed-only property tests.
pub const BOSS_MONSTER_TYPE: &str = "goblin_boss";

/// A* node budget for long in-dungeon path queries. Maze floors plus the
/// open-surface leak through the entrance stairwell can exhaust the
/// housing default (2000) on cross-floor routes; short chase paths are
/// unaffected. Searches that exhaust the budget still return a partial
/// path toward the goal.
pub const DUNGEON_PATH_MAX_NODES: usize = 20000;

/// How far (in cells, Chebyshev distance) to search outward from a kill
/// for walkable floor when a loot drop would otherwise land in a wall.
/// Rooms are larger than this, so a carved cell is always found well
/// before the limit; it's only a guard against pathological geometry.
const DROP_SEARCH_RING_MAX: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Room {
    pub x: i32,
    pub z: i32,
    pub w: i32,
    pub d: i32,
}

impl Room {
    pub fn center(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.z + self.d / 2)
    }

    /// Half-open cell membership, mirrored by the client's `rectContains`.
    pub fn contains(&self, x: i32, z: i32) -> bool {
        x >= self.x && x < self.x + self.w && z >= self.z && z < self.z + self.d
    }

    pub fn expanded(&self, by: i32) -> Room {
        Room {
            x: self.x - by,
            z: self.z - by,
            w: self.w + by * 2,
            d: self.d + by * 2,
        }
    }

    pub fn intersects(&self, other: &Room) -> bool {
        self.x < other.x + other.w
            && self.x + self.w > other.x
            && self.z < other.z + other.d
            && self.z + self.d > other.z
    }
}

/// A vertical stair shaft connecting two adjacent floors. The footprint
/// is identical on both floors; `reversed` selects which physical end is
/// the entry landing (on the shallower floor).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StairShaft {
    /// Min-corner cell of the footprint.
    pub x: i32,
    pub z: i32,
    /// Run axis: true = along +Z, false = along +X.
    pub along_z: bool,
    /// false = entry (shallow) landing at the min end, true = at the max end.
    pub reversed: bool,
}

impl StairShaft {
    pub fn rect(&self) -> Room {
        if self.along_z {
            Room {
                x: self.x,
                z: self.z,
                w: SHAFT_W,
                d: SHAFT_LEN,
            }
        } else {
            Room {
                x: self.x,
                z: self.z,
                w: SHAFT_LEN,
                d: SHAFT_W,
            }
        }
    }

    pub fn contains(&self, x: i32, z: i32) -> bool {
        self.rect().contains(x, z)
    }

    /// Cell at run position `i` (0 = entry end), lateral offset `w`.
    pub fn step_cell(&self, i: i32, w: i32) -> (i32, i32) {
        let run = if self.reversed { SHAFT_LEN - 1 - i } else { i };
        if self.along_z {
            (self.x + w, self.z + run)
        } else {
            (self.x + run, self.z + w)
        }
    }

    /// Entry landing cell (shallower floor), first lateral column.
    pub fn entry_cell(&self) -> (i32, i32) {
        self.step_cell(0, 0)
    }

    /// Exit landing cell (deeper floor), first lateral column.
    pub fn exit_cell(&self) -> (i32, i32) {
        self.step_cell(SHAFT_LEN - 1, 0)
    }

    pub fn surface_drop_position(
        &self,
        entrance: &Position,
        origin: &Position,
        preferred: &Position,
    ) -> Position {
        let (px, pz) = world_to_cell(entrance, preferred.x, preferred.z);
        if !self.contains(px, pz) {
            return *preferred;
        }
        let (ox, oz) = world_to_cell(entrance, origin.x, origin.z);
        if !self.contains(ox, oz) {
            return *origin;
        }
        (0..SHAFT_W)
            .map(|w| cell_center(entrance, 0, self.step_cell(-1, w)))
            .min_by(|a, b| {
                let da = (a.x - preferred.x).powi(2) + (a.z - preferred.z).powi(2);
                let db = (b.x - preferred.x).powi(2) + (b.z - preferred.z).powi(2);
                da.total_cmp(&db)
            })
            .unwrap_or(*origin)
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnSpec {
    pub x: i32,
    pub z: i32,
    pub monster_type: String,
    pub is_boss: bool,
    /// Attacks on sight, as configured by [`spawn_table_for`].
    pub aggressive: bool,
}

/// How long mining a prop takes.
pub const MINING_CAST_MS: u64 = 3000;

/// Clutter prop dropped into a room. Every kind but the decor ones
/// ([`PropKind::is_decor`]) seals its [`PropSpec::cells`] in the passability grid (see
/// [`floor_passability_cells_full`]), so a mover routes around it and a path
/// can never end on its cell (the treasure chest is sealed the same way).
/// Breaking a barrel or crate opens its cell again. The snake_case variant
/// names are the object-catalog ids the client loads the GLB for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PropKind {
    Barrel,
    Crate,
    Chest,
    /// Wall-mounted torch: hangs on a room's north or east wall (one per room).
    /// Never spawned by [`PropKind`] clutter rolls — placed by its own pass.
    TorchWall,
    /// Mine support post standing against a corridor wall, in facing pairs.
    /// Placed by the mine generator's own pass.
    MineTimberPost,
    /// Two-metre mine rail piece down one lane of a corridor, two cells long;
    /// pieces join end to end into a [`RailRun`].
    MineRail,
    /// Ore cart along a mine room wall, two cells long: along Z at yaw 0/180,
    /// along X at 90/270.
    MineCart,
    /// Ore cart on a rail piece, sealing its two cells and leaving the other
    /// lane free; players push it along its [`RailRun`]. Yaw as for `MineRail`.
    MineRailCart,
    /// Miner's tool rack, two cells wide, backed onto a mine room wall; yaw
    /// faces the room like `MineTimberPost`.
    MineToolRack,
    /// Heap of broken ore over 2×2 mine room cells against a wall.
    MineOreHeap,
    /// Collapsed rock fall with snapped beams over 2×2 mine room cells.
    MineRubble,
    /// Black-violet crystal cluster over 2×2 mine room cells; the client
    /// grows it with depth.
    MineCrystalCluster,
    /// Fluted column standing free in a temple chamber. It bars the way but
    /// not the view.
    TempleColumn,
    /// A temple column lying where it fell, three cells long: along Z at
    /// yaw 0, along X at 90.
    TempleFallenColumn,
}

impl PropKind {
    /// Decor: no collision, no break/open state.
    pub fn is_decor(self) -> bool {
        matches!(
            self,
            PropKind::TorchWall | PropKind::MineTimberPost | PropKind::MineRail
        )
    }

    /// Every kind but decor seals its cells.
    pub fn is_solid(self) -> bool {
        !self.is_decor()
    }

    /// Breaks, opens, is mined or pushed, so the server tracks its state.
    pub fn is_interactive(self) -> bool {
        matches!(
            self,
            PropKind::Barrel | PropKind::Crate | PropKind::Chest | PropKind::MineRailCart
        ) || self.is_minable()
    }

    /// Mined with a pickaxe; refills at the sunset reset.
    pub fn is_minable(self) -> bool {
        matches!(self, PropKind::MineOreHeap | PropKind::MineCrystalCluster)
    }

    /// Cells covered along X and Z at yaw 0.
    fn footprint(self) -> (i32, i32) {
        match self {
            PropKind::MineCart | PropKind::MineRail | PropKind::MineRailCart => (1, 2),
            PropKind::MineToolRack => (2, 1),
            PropKind::TempleFallenColumn => (1, 3),
            PropKind::MineOreHeap | PropKind::MineRubble | PropKind::MineCrystalCluster => (2, 2),
            _ => (1, 1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PropSpec {
    pub x: i32,
    pub z: i32,
    pub kind: PropKind,
    /// How many of `kind` are stacked vertically (1 or 2). Chests never stack.
    pub stack: u8,
    /// Yaw in whole degrees (0..360). Meaning depends on `kind`: for
    /// barrel/crate it's a random jitter for variety; for `Chest` it's the
    /// back-wall yaw the client seats the hinge by (N 0, S 180, W 90, E 270);
    /// for `TorchWall` it's the room-facing direction the client mounts it by
    /// (north wall → 0, east wall → 270); for `MineTimberPost` it's the
    /// corridor-facing direction (wall on −Z → 0, +X → 270, +Z → 180, −X → 90);
    /// for `MineRail` and `TempleFallenColumn` it's 0 along Z and 90 along X;
    /// mine fixtures see their [`PropKind`] variants.
    pub rotation: u16,
}

impl PropSpec {
    /// Cells covered along X and Z at its yaw.
    pub fn size(&self) -> (i32, i32) {
        let (w, d) = self.kind.footprint();
        if self.rotation % 180 == 90 {
            (d, w)
        } else {
            (w, d)
        }
    }

    /// Cells it stands on, from its own toward +X/+Z.
    pub fn cells(&self) -> impl Iterator<Item = (i32, i32)> {
        let (w, d) = self.size();
        let (x, z) = (self.x, self.z);
        (0..d).flat_map(move |dz| (0..w).map(move |dx| (x + dx, z + dz)))
    }

    /// Rail pieces and carts run along X at yaw 90/270.
    pub fn along_x(&self) -> bool {
        self.rotation % 180 == 90
    }

    /// This prop moved `offset` cells along its rail axis.
    pub fn slid(&self, offset: i32) -> PropSpec {
        let (x, z) = if self.along_x() {
            (self.x + offset, self.z)
        } else {
            (self.x, self.z + offset)
        };
        PropSpec { x, z, ..*self }
    }
}

/// The farthest one push rolls a rail cart.
pub const CART_ROLL_MAX_CELLS: i32 = 12;
/// A pushed cart's average roll speed in m/s: clients speed it up from rest
/// and stop it dead, and a struck player is hit when it arrives.
pub const CART_ROLL_SPEED: f32 = 3.6;

/// Joined rail pieces down one lane of a straight corridor stretch: cells
/// `start..end` along the axis at `lane` across it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RailRun {
    pub along_x: bool,
    pub lane: i32,
    pub start: i32,
    pub end: i32,
}

impl RailRun {
    pub fn len(&self) -> i32 {
        self.end - self.start
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 0
    }

    /// The lane cell `along` cells down the axis.
    pub fn cell(&self, along: i32) -> (i32, i32) {
        if self.along_x {
            (along, self.lane)
        } else {
            (self.lane, along)
        }
    }

    /// Whether the piece at `(x, z)` lies on this run.
    fn holds(&self, along_x: bool, (x, z): (i32, i32)) -> bool {
        let (along, across) = if along_x { (x, z) } else { (z, x) };
        along_x == self.along_x && across == self.lane && (self.start..self.end).contains(&along)
    }
}

/// Every straight run of rail pieces on `layout`.
pub fn rail_runs(layout: &FloorLayout) -> Vec<RailRun> {
    let mut pieces: Vec<(bool, i32, i32)> = layout
        .props
        .iter()
        .filter(|p| p.kind == PropKind::MineRail)
        .map(|p| {
            if p.along_x() {
                (true, p.z, p.x)
            } else {
                (false, p.x, p.z)
            }
        })
        .collect();
    pieces.sort_unstable();
    let mut runs: Vec<RailRun> = Vec::new();
    for (along_x, lane, along) in pieces {
        match runs.last_mut() {
            Some(r) if r.along_x == along_x && r.lane == lane && r.end == along => r.end += 2,
            _ => runs.push(RailRun {
                along_x,
                lane,
                start: along,
                end: along + 2,
            }),
        }
    }
    runs
}

/// The run a rail cart sits on, from its unslid spec.
pub fn cart_rail_run(layout: &FloorLayout, cart: &PropSpec) -> Option<RailRun> {
    rail_runs(layout)
        .into_iter()
        .find(|r| r.holds(cart.along_x(), (cart.x, cart.z)))
}

/// What a push does to a rail cart: it rolls `rolled` cells to `to` cells
/// from its spot and, when a body in its path stopped it, `struck` is that
/// body's cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CartPush {
    pub to: i32,
    pub rolled: u32,
    pub struck: Option<(i32, i32)>,
}

/// A push from `pusher_side` (−1 behind the cart's low end, +1 past its high
/// end) on rail cart `prop_id` now at `offset`: it rolls up to
/// [`CART_ROLL_MAX_CELLS`] away from the pusher, stopping at the run's end, an
/// unbroken solid prop, a monster spawn (a monster spawning there would be
/// sealed in) or a body `occupied` reports, which it strikes. `None` when it
/// neither moves nor strikes.
pub fn cart_push_target(
    layout: &FloorLayout,
    prop_id: u32,
    offset: i32,
    pusher_side: i32,
    broken: &[u32],
    carts: &[(u32, i32)],
    occupied: impl Fn((i32, i32)) -> bool,
) -> Option<CartPush> {
    let cart = layout.props.get(prop_id as usize)?;
    if cart.kind != PropKind::MineRailCart {
        return None;
    }
    let run = cart_rail_run(layout, cart)?;
    let dir = -pusher_side.signum();
    let solid = |cell: (i32, i32)| {
        layout.spawns.iter().any(|s| (s.x, s.z) == cell)
            || layout.props.iter().enumerate().any(|(i, p)| {
                let i = i as u32;
                i != prop_id
                    && p.kind.is_solid()
                    && !broken.contains(&i)
                    && current_spec(p, i, carts).cells().any(|c| c == cell)
            })
    };
    let mut at = offset;
    let mut struck = None;
    for _ in 0..CART_ROLL_MAX_CELLS {
        let next = cart.slid(at + dir);
        let lead = if cart.along_x() { next.x } else { next.z };
        if lead < run.start || lead + 2 > run.end {
            break;
        }
        // A body first: monsters often idle on their own spawn cell.
        if let Some(cell) = next.cells().find(|&c| occupied(c)) {
            struck = Some(cell);
            break;
        }
        if next.cells().any(&solid) {
            break;
        }
        at += dir;
    }
    (at != offset || struck.is_some()).then_some(CartPush {
        to: at,
        rolled: at.abs_diff(offset),
        struck,
    })
}

/// `prop` where it stands now: rail carts slid by their entry in `carts`.
pub fn current_spec(prop: &PropSpec, prop_id: u32, carts: &[(u32, i32)]) -> PropSpec {
    match carts.iter().find(|(id, _)| *id == prop_id) {
        Some(&(_, offset)) => prop.slid(offset),
        None => *prop,
    }
}

/// Also sends [`PropSpec::size`] as `w`/`d`, so the client needs no copy of
/// the footprints.
impl Serialize for PropSpec {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let (w, d) = self.size();
        let mut st = s.serialize_struct("PropSpec", 7)?;
        st.serialize_field("x", &self.x)?;
        st.serialize_field("z", &self.z)?;
        st.serialize_field("kind", &self.kind)?;
        st.serialize_field("stack", &self.stack)?;
        st.serialize_field("rotation", &self.rotation)?;
        st.serialize_field("w", &w)?;
        st.serialize_field("d", &d)?;
        st.end()
    }
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorLayout {
    /// 1-based depth below the surface.
    pub depth: u8,
    pub rooms: Vec<Room>,
    /// GRID*GRID row-major walkability (rooms + corridors + shafts).
    pub carved: Vec<bool>,
    /// Shaft arriving from the floor above (or from the surface at depth 1).
    pub up_shaft: StairShaft,
    /// Shaft descending to the next floor; `None` on the final floor.
    pub down_shaft: Option<StairShaft>,
    /// Treasure chest cell, only on the final floor. A 1×1 collision pillar
    /// like the clutter props, so players walk up to it instead of through it.
    pub chest: Option<(i32, i32)>,
    pub spawns: Vec<SpawnSpec>,
    /// Barrels/crates/chests clustered in room corners — see [`PropSpec`].
    pub props: Vec<PropSpec>,
    /// Openings in the walls rooms share. Where this is set, rooms stand
    /// edge to edge: every edge between two of them is a wall but these.
    pub doorways: Vec<InteriorDoorSpec>,
    /// South-west cells of a boss hall's 2×2 rock pillars, drawn as columns.
    pub pillars: Vec<(i32, i32)>,
}

/// As derived, less `doorways` and `pillars`: [`layout_hash`] reads this
/// form, and they follow from the rooms and the carving.
impl std::fmt::Debug for FloorLayout {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FloorLayout")
            .field("depth", &self.depth)
            .field("rooms", &self.rooms)
            .field("carved", &self.carved)
            .field("up_shaft", &self.up_shaft)
            .field("down_shaft", &self.down_shaft)
            .field("chest", &self.chest)
            .field("spawns", &self.spawns)
            .field("props", &self.props)
            .finish()
    }
}

impl FloorLayout {
    pub fn is_carved(&self, x: i32, z: i32) -> bool {
        (0..GRID).contains(&x) && (0..GRID).contains(&z) && self.carved[(x + z * GRID) as usize]
    }

    /// Room covering this cell. `None` in a corridor or on a stair landing
    /// that no room's rect reaches.
    pub fn room_at(&self, x: i32, z: i32) -> Option<&Room> {
        self.rooms.iter().find(|r| r.contains(x, z))
    }

    fn has_solid_prop(&self, x: i32, z: i32) -> bool {
        self.props
            .iter()
            .any(|p| p.kind.is_solid() && p.cells().any(|c| c == (x, z)))
    }

    fn has_doorway(&self, spans_x: bool, line: i32, lat: i32) -> bool {
        self.doorways.iter().any(|d| {
            d.spans_x() == spans_x && d.wall_line == line && (d.lat0..d.lat0 + d.len).contains(&lat)
        })
    }

    /// Cells a mover can stand in beside `cell` — carved, no solid prop on
    /// them. Where you wait to open or smash whatever seals `cell`.
    pub fn approach_cells(&self, cell: (i32, i32)) -> impl Iterator<Item = (i32, i32)> + '_ {
        DIRS.into_iter()
            .map(move |(dx, dz)| (cell.0 + dx, cell.1 + dz))
            .filter(|&(x, z)| self.is_carved(x, z) && !self.has_solid_prop(x, z))
    }

    /// Where a mover stands to reach `cell`: the cell itself, unless the chest
    /// seals it for good — then a neighbour.
    pub fn stand_cell(&self, cell: (i32, i32)) -> (i32, i32) {
        if self.chest != Some(cell) {
            return cell;
        }
        self.approach_cells(cell).next().unwrap_or(cell)
    }

    pub fn in_shaft(&self, x: i32, z: i32) -> bool {
        self.up_shaft.contains(x, z) || self.down_shaft.is_some_and(|s| s.contains(x, z))
    }

    /// Pick a reachable flat-floor drop position, excluding stair shafts and walls.
    pub fn walkable_drop_position(
        &self,
        entrance: &Position,
        origin: &Position,
        preferred: &Position,
    ) -> Position {
        self.walkable_drop_position_with_cells(entrance, origin, preferred, None)
    }

    pub fn walkable_drop_position_with_cells(
        &self,
        entrance: &Position,
        origin: &Position,
        preferred: &Position,
        cells: Option<&[u8]>,
    ) -> Position {
        let grid = cells.filter(|g| g.len() == (GRID * GRID) as usize);
        let surface_y = floor_world_y(entrance.y, self.depth);
        let (orig_x, orig_z) = dungeon_origin(entrance.x, entrance.z);
        let (l_orig_x, l_orig_z) = (origin.x - orig_x, origin.z - orig_z);
        let (l_pref_x, l_pref_z) = (preferred.x - orig_x, preferred.z - orig_z);
        let (ox, oz) = (l_orig_x.floor() as i32, l_orig_z.floor() as i32);

        let mut seeds = [(0i32, 0i32); 8];
        let mut seed_len = 0usize;
        let mut push_seed = |cell: (i32, i32)| {
            if seed_len < seeds.len() && !seeds[..seed_len].contains(&cell) {
                seeds[seed_len] = cell;
                seed_len += 1;
            }
        };

        let shaft_landing = if self.up_shaft.contains(ox, oz) {
            Some((self.up_shaft, SHAFT_LEN - 1))
        } else {
            self.down_shaft
                .filter(|s| s.contains(ox, oz))
                .map(|s| (s, 0))
        };

        let mut origin_is_droppable = false;
        if let Some((shaft, step_i)) = shaft_landing {
            for w in 0..SHAFT_W {
                let (lx, lz) = shaft.step_cell(step_i, w);
                for (dx, dz) in DIRS {
                    let (nx, nz) = (lx + dx, lz + dz);
                    if self.is_droppable_cell(grid, nx, nz)
                        && !self.is_drop_step_blocked(grid, lx, lz, dx, dz)
                    {
                        push_seed((nx, nz));
                    }
                }
            }
        } else if self.is_droppable_cell(grid, ox, oz) {
            if self.is_local_drop_segment_clear(grid, l_orig_x, l_orig_z, l_pref_x, l_pref_z) {
                return Position {
                    x: preferred.x,
                    y: surface_y,
                    z: preferred.z,
                };
            }
            origin_is_droppable = true;
            push_seed((ox, oz));
        } else if self.is_carved(ox, oz) {
            // Origin is a sealed prop/chest cell: step out past its own seal,
            // while respecting walls/doors on the neighbor's entering edge.
            for (dx, dz) in DIRS {
                let (nx, nz) = (ox + dx, oz + dz);
                if !self.is_droppable_cell(grid, nx, nz) {
                    continue;
                }
                let wall = match grid {
                    Some(g) => (g[(nx + nz * GRID) as usize] & dir_edge_bits(dx, dz).1) != 0,
                    None => self.is_room_wall_between(ox, oz, dx, dz),
                };
                if !wall {
                    push_seed((nx, nz));
                }
            }
        }

        let (px, pz) = (l_pref_x.floor() as i32, l_pref_z.floor() as i32);
        if !origin_is_droppable && seed_len > 0 && self.is_droppable_cell(grid, px, pz) {
            for &(sx, sz) in &seeds[..seed_len] {
                if (px - sx).abs().max((pz - sz).abs()) <= DROP_SEARCH_RING_MAX
                    && self.is_local_drop_segment_clear(
                        grid,
                        sx as f32 + 0.5,
                        sz as f32 + 0.5,
                        l_pref_x,
                        l_pref_z,
                    )
                {
                    return Position {
                        x: preferred.x,
                        y: surface_y,
                        z: preferred.z,
                    };
                }
            }
        }

        if seed_len > 0 {
            const R: i32 = DROP_SEARCH_RING_MAX;
            const HALF: i32 = R + 2;
            const W: usize = (HALF as usize) * 2 + 1;
            const AREA: usize = W * W;
            let (mut min_sx, mut max_sx) = (seeds[0].0, seeds[0].0);
            let (mut min_sz, mut max_sz) = (seeds[0].1, seeds[0].1);
            for &(sx, sz) in &seeds[1..seed_len] {
                min_sx = min_sx.min(sx);
                max_sx = max_sx.max(sx);
                min_sz = min_sz.min(sz);
                max_sz = max_sz.max(sz);
            }
            let min_x = (min_sx + max_sx) / 2 - HALF;
            let min_z = (min_sz + max_sz) / 2 - HALF;
            let mut visited = [false; AREA];
            let mut queue = [(0i32, 0i32, 0.0f32, 0u8); AREA];
            let mut head = 0usize;
            let mut tail = 0usize;

            for &(sx, sz) in &seeds[..seed_len] {
                let lx = sx - min_x;
                let lz = sz - min_z;
                if (0..W as i32).contains(&lx) && (0..W as i32).contains(&lz) {
                    let idx = lx as usize + lz as usize * W;
                    if !visited[idx] {
                        visited[idx] = true;
                        let d2 = (sx as f32 + 0.5 - l_pref_x).powi(2)
                            + (sz as f32 + 0.5 - l_pref_z).powi(2);
                        queue[tail] = (sx, sz, d2, 0);
                        tail += 1;
                    }
                }
            }

            let mut best_idx = 0usize;
            while head < tail {
                let (cx, cz, d2, dist) = queue[head];
                let (_, _, bd2, bdist) = queue[best_idx];
                if d2 < bd2 - 1e-5 || ((d2 - bd2).abs() <= 1e-5 && dist < bdist) {
                    best_idx = head;
                }
                head += 1;

                if dist < R as u8 {
                    for (dx, dz) in DIRS {
                        let (nx, nz) = (cx + dx, cz + dz);
                        let lx = nx - min_x;
                        let lz = nz - min_z;
                        if !(0..W as i32).contains(&lx) || !(0..W as i32).contains(&lz) {
                            continue;
                        }
                        let idx = lx as usize + lz as usize * W;
                        if visited[idx]
                            || !self.is_droppable_cell(grid, nx, nz)
                            || self.is_drop_step_blocked(grid, cx, cz, dx, dz)
                        {
                            continue;
                        }
                        visited[idx] = true;
                        let nd2 = (nx as f32 + 0.5 - l_pref_x).powi(2)
                            + (nz as f32 + 0.5 - l_pref_z).powi(2);
                        queue[tail] = (nx, nz, nd2, dist + 1);
                        tail += 1;
                    }
                }
            }

            let is_visible = |cx: i32, cz: i32| -> bool {
                let (tx, tz) = (cx as f32 + 0.5, cz as f32 + 0.5);
                if origin_is_droppable {
                    self.is_local_drop_segment_clear(grid, l_orig_x, l_orig_z, tx, tz)
                } else {
                    seeds[..seed_len].iter().any(|&(sx, sz)| {
                        self.is_local_drop_segment_clear(
                            grid,
                            sx as f32 + 0.5,
                            sz as f32 + 0.5,
                            tx,
                            tz,
                        )
                    })
                }
            };

            let (bx, bz, _, _) = queue[best_idx];
            if is_visible(bx, bz) {
                return cell_center(entrance, self.depth, (bx, bz));
            }
            queue[..tail].sort_unstable_by(|a, b| {
                if (a.2 - b.2).abs() <= 1e-5 {
                    a.3.cmp(&b.3)
                } else {
                    a.2.total_cmp(&b.2)
                }
            });
            for &(cx, cz, _, _) in &queue[..tail] {
                if is_visible(cx, cz) {
                    return cell_center(entrance, self.depth, (cx, cz));
                }
            }
        }

        for ring in 1..GRID {
            let mut best: Option<((i32, i32), f32)> = None;
            let mut consider = |cx: i32, cz: i32| {
                if !self.is_droppable_cell(grid, cx, cz) {
                    return;
                }
                let d2 =
                    (cx as f32 + 0.5 - l_pref_x).powi(2) + (cz as f32 + 0.5 - l_pref_z).powi(2);
                if best.is_none_or(|(_, b)| d2 < b) {
                    best = Some(((cx, cz), d2));
                }
            };
            let x0 = (ox - ring).max(0);
            let x1 = (ox + ring).min(GRID - 1);
            let z0 = (oz - ring).max(0);
            let z1 = (oz + ring).min(GRID - 1);
            if oz - ring >= 0 && oz - ring < GRID {
                for cx in x0..=x1 {
                    consider(cx, oz - ring);
                }
            }
            if oz + ring >= 0 && oz + ring < GRID {
                for cx in x0..=x1 {
                    consider(cx, oz + ring);
                }
            }
            if ox - ring >= 0 && ox - ring < GRID {
                for cz in (z0 + 1)..z1 {
                    consider(ox - ring, cz);
                }
            }
            if ox + ring >= 0 && ox + ring < GRID {
                for cz in (z0 + 1)..z1 {
                    consider(ox + ring, cz);
                }
            }
            if let Some((cell, _)) = best {
                return cell_center(entrance, self.depth, cell);
            }
        }

        cell_center(entrance, self.depth, (ox, oz))
    }

    fn is_room_wall_between(&self, x: i32, z: i32, dx: i32, dz: i32) -> bool {
        if self.doorways.is_empty() {
            return false;
        }
        let Some(ra) = self.rooms.iter().position(|r| r.contains(x, z)) else {
            return false;
        };
        let Some(rb) = self.rooms.iter().position(|r| r.contains(x + dx, z + dz)) else {
            return false;
        };
        if ra == rb {
            return false;
        }
        let (spans_x, line, lat) = match (dx, dz) {
            (0, 1) => (true, z + 1, x),
            (0, -1) => (true, z, x),
            (1, 0) => (false, x + 1, z),
            (-1, 0) => (false, x, z),
            _ => return false,
        };
        !self.has_doorway(spans_x, line, lat)
    }

    fn is_drop_step_blocked(&self, grid: Option<&[u8]>, x: i32, z: i32, dx: i32, dz: i32) -> bool {
        let (nx, nz) = (x + dx, z + dz);
        if !(0..GRID).contains(&x)
            || !(0..GRID).contains(&z)
            || !(0..GRID).contains(&nx)
            || !(0..GRID).contains(&nz)
        {
            return true;
        }
        if let Some(g) = grid {
            let (leave, enter) = dir_edge_bits(dx, dz);
            (g[(x + z * GRID) as usize] & leave) != 0 || (g[(nx + nz * GRID) as usize] & enter) != 0
        } else {
            !self.is_carved(x, z)
                || !self.is_carved(nx, nz)
                || self.is_room_wall_between(x, z, dx, dz)
        }
    }

    fn is_sealed_for_drop(&self, grid: Option<&[u8]>, x: i32, z: i32) -> bool {
        if !(0..GRID).contains(&x) || !(0..GRID).contains(&z) {
            return true;
        }
        if let Some(g) = grid {
            (g[(x + z * GRID) as usize] & EDGE_ALL) == EDGE_ALL
        } else {
            self.chest == Some((x, z)) || self.has_solid_prop(x, z)
        }
    }

    fn is_droppable_cell(&self, grid: Option<&[u8]>, x: i32, z: i32) -> bool {
        self.is_carved(x, z) && !self.in_shaft(x, z) && !self.is_sealed_for_drop(grid, x, z)
    }

    fn is_local_drop_segment_clear(
        &self,
        grid: Option<&[u8]>,
        lx0: f32,
        lz0: f32,
        lx1: f32,
        lz1: f32,
    ) -> bool {
        let (mut cx, mut cz) = (lx0.floor() as i32, lz0.floor() as i32);
        let (tx, tz) = (lx1.floor() as i32, lz1.floor() as i32);
        if !self.is_droppable_cell(grid, cx, cz) || !self.is_droppable_cell(grid, tx, tz) {
            return false;
        }
        if (cx, cz) == (tx, tz) {
            return true;
        }
        let dx = lx1 - lx0;
        let dz = lz1 - lz0;
        let step_x = if dx > 0.0 { 1 } else { -1 };
        let step_z = if dz > 0.0 { 1 } else { -1 };
        let t_delta_x = if dx != 0.0 {
            (1.0 / dx).abs()
        } else {
            f32::INFINITY
        };
        let t_delta_z = if dz != 0.0 {
            (1.0 / dz).abs()
        } else {
            f32::INFINITY
        };
        let mut t_max_x = if cx == tx || dx == 0.0 {
            f32::INFINITY
        } else {
            let next = if dx > 0.0 { (cx + 1) as f32 } else { cx as f32 };
            (next - lx0) / dx
        };
        let mut t_max_z = if cz == tz || dz == 0.0 {
            f32::INFINITY
        } else {
            let next = if dz > 0.0 { (cz + 1) as f32 } else { cz as f32 };
            (next - lz0) / dz
        };

        while cx != tx || cz != tz {
            let x_rem = cx != tx;
            let z_rem = cz != tz;
            if x_rem && (!z_rem || t_max_x < t_max_z - 1e-6) {
                if self.is_drop_step_blocked(grid, cx, cz, step_x, 0) {
                    return false;
                }
                cx += step_x;
                t_max_x += t_delta_x;
                if (cx, cz) != (tx, tz) && !self.is_droppable_cell(grid, cx, cz) {
                    return false;
                }
            } else if z_rem && (!x_rem || t_max_z < t_max_x - 1e-6) {
                if self.is_drop_step_blocked(grid, cx, cz, 0, step_z) {
                    return false;
                }
                cz += step_z;
                t_max_z += t_delta_z;
                if (cx, cz) != (tx, tz) && !self.is_droppable_cell(grid, cx, cz) {
                    return false;
                }
            } else {
                let path_x = !self.is_drop_step_blocked(grid, cx, cz, step_x, 0)
                    && self.is_droppable_cell(grid, cx + step_x, cz)
                    && !self.is_drop_step_blocked(grid, cx + step_x, cz, 0, step_z);
                let path_z = !self.is_drop_step_blocked(grid, cx, cz, 0, step_z)
                    && self.is_droppable_cell(grid, cx, cz + step_z)
                    && !self.is_drop_step_blocked(grid, cx, cz + step_z, step_x, 0);
                if !path_x || !path_z {
                    return false;
                }
                cx += step_x;
                cz += step_z;
                t_max_x += t_delta_x;
                t_max_z += t_delta_z;
                if (cx, cz) != (tx, tz) && !self.is_droppable_cell(grid, cx, cz) {
                    return false;
                }
            }
        }
        true
    }
}

fn dir_edge_bits(dx: i32, dz: i32) -> (u8, u8) {
    match (dx, dz) {
        (1, 0) => (EDGE_E, EDGE_W),
        (-1, 0) => (EDGE_W, EDGE_E),
        (0, 1) => (EDGE_S, EDGE_N),
        (0, -1) => (EDGE_N, EDGE_S),
        _ => (0, 0),
    }
}

/// FNV-1a 64 over the entrance id — see `crate::fnv` for why not
/// `DefaultHasher`.
pub fn dungeon_seed(entrance_id: &str) -> u64 {
    crate::fnv::fnv1a64(crate::fnv::FNV_OFFSET, entrance_id.bytes())
}

/// Total floor count for a dungeon, 5..=20, derived from the seed.
#[cfg(test)]
pub(crate) fn dungeon_depth(seed: u64) -> u8 {
    gen::dungeon_depth(seed)
}

/// Seed-only generation for property tests; real dungeons use the registry.
#[cfg(test)]
pub(crate) fn generate_dungeon(seed: u64) -> Vec<FloorLayout> {
    gen::generate_dungeon_with(
        seed,
        seed,
        None,
        BOSS_MONSTER_TYPE,
        None,
        "",
        LayoutStyle::Rooms,
    )
}

/// Generate a dungeon's fixed layout by entrance id: seed derived from the
/// id, floor count, boss and entrance orientation from the registry.
pub fn generate_dungeon_for(entrance_id: &str) -> Vec<FloorLayout> {
    generate_dungeon_variant(entrance_id, 0)
}

/// Variant 0 is the fixed layout. Any other variant redraws the floors
/// behind the same entrance; the server picks it and tells every client
/// (`ServerMessage::DungeonLayoutVariants`).
pub fn generate_dungeon_variant(entrance_id: &str, variant: u32) -> Vec<FloorLayout> {
    let def = entrance(entrance_id);
    let floors = def.and_then(|d| d.floors);
    let boss = def.map_or(BOSS_MONSTER_TYPE, |d| d.boss.as_str());
    let dir = def.and_then(|d| d.entrance_dir);
    let group = def.map_or("", |d| d.spawn_group.as_str());
    let style = def.map_or(LayoutStyle::Rooms, |d| d.layout_style);
    let seed = dungeon_seed(entrance_id);
    let layout_seed = match variant {
        0 => seed,
        v => crate::fnv::fnv1a64(seed, v.to_le_bytes()),
    };
    gen::generate_dungeon_with(seed, layout_seed, floors, boss, dir, group, style)
}

/// `dungeon_passability` with every interior door open: doors ship shut but
/// are player-openable, so connectivity is judged without them.
fn passability_with_doors_open(entrance: &Position, floors: &[FloorLayout]) -> RuntimePassability {
    let mut rp = dungeon_passability(entrance, floors);
    for f in floors {
        let fl = passability_floor_for_depth(f.depth);
        if let Some(g) = rp.floors.iter_mut().find(|g| g.floor_level == fl) {
            g.cells = floor_passability_cells(f);
        }
    }
    rp
}

/// Whether the descent from the surface to the chest is walkable with every
/// interior door open.
pub fn layout_is_traversable(entrance: &Position, floors: &[FloorLayout]) -> bool {
    let Some(first) = floors.first() else {
        return false;
    };
    let mut cache = PassabilityCache::new();
    cache.insert(
        dungeon_cache_key("traversal"),
        passability_with_doors_open(entrance, floors),
    );
    let reachable = |from: Position, from_floor: u8, to: Position, to_floor: u8| {
        crate::pathfinding::find_and_smooth_path(
            from.x,
            from.z,
            from_floor,
            to.x,
            to.z,
            to_floor,
            &cache,
            DUNGEON_PATH_MAX_NODES,
        )
        .found
    };
    let surface = cell_center(entrance, 0, first.up_shaft.entry_cell());
    let arrival = cell_center(entrance, 1, first.up_shaft.exit_cell());
    if !reachable(surface, 0, arrival, passability_floor_for_depth(1)) {
        return false;
    }
    floors.iter().all(|f| {
        let goal = match (&f.down_shaft, f.chest) {
            (Some(down), _) => down.entry_cell(),
            (None, Some(chest)) => f.stand_cell(chest),
            (None, None) => return false,
        };
        let floor = passability_floor_for_depth(f.depth);
        reachable(
            cell_center(entrance, f.depth, f.up_shaft.exit_cell()),
            floor,
            cell_center(entrance, f.depth, goal),
            floor,
        )
    })
}

/// FNV-1a over every floor's `Debug` form: a fingerprint of the whole
/// layout, the same on wasm and native when generation is deterministic.
pub fn layout_hash(floors: &[FloorLayout]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for f in floors {
        for b in format!("{f:?}").bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    h
}

/// [`layout_hash`] as `0x`-prefixed hex; a u64 does not fit a JS number.
pub fn layout_hash_hex(floors: &[FloorLayout]) -> String {
    format!("{:#018x}", layout_hash(floors))
}

pub fn passability_floor_for_depth(depth: u8) -> u8 {
    DUNGEON_FLOOR_INDEX_BASE + depth - 1
}

/// Map an entity's wire `floor_level` onto its passability floor index.
/// The wire encodes dungeons as negative depth, while the passability cache
/// stacks them above housing — so the two disagree exactly underground.
pub fn passability_floor_for_level(floor_level: i8) -> u8 {
    if floor_level < 0 {
        passability_floor_for_depth(floor_level.unsigned_abs())
    } else {
        floor_level as u8
    }
}

/// Inverse of [`passability_floor_for_level`]: recover the wire `floor_level`
/// a passability floor index stands for. Path waypoints carry cache indices,
/// so anything turning a path back into move packets needs this.
pub fn floor_level_for_passability(floor: u8) -> i8 {
    if floor >= DUNGEON_FLOOR_INDEX_BASE {
        -((floor - DUNGEON_FLOOR_INDEX_BASE + 1) as i8)
    } else {
        floor as i8
    }
}

/// A* node budget for a search between two passability floors. Dungeon routes
/// are long mazes that also leak into the open surface through the entrance
/// shaft, and exhaust the housing default; anything above ground does not.
/// Lives here so every caller — agent, browser and the shared monster brains —
/// gets the same budget instead of each remembering the rule.
pub fn path_max_nodes(start_floor: u8, goal_floor: u8) -> usize {
    if start_floor >= DUNGEON_FLOOR_INDEX_BASE || goal_floor >= DUNGEON_FLOOR_INDEX_BASE {
        DUNGEON_PATH_MAX_NODES
    } else {
        crate::pathfinding::DEFAULT_MAX_NODES
    }
}

pub fn floor_world_y(entrance_y: f32, depth: u8) -> f32 {
    entrance_y - depth as f32 * DUNGEON_FLOOR_HEIGHT
}

/// World min-corner of the cell grid. Floored so cell edges sit on
/// integer world coordinates like housing grids do.
pub fn dungeon_origin(entrance_x: f32, entrance_z: f32) -> (f32, f32) {
    (
        entrance_x.floor() - HALF_GRID as f32,
        entrance_z.floor() - HALF_GRID as f32,
    )
}

/// World-space center of a grid cell.
pub fn cell_center(entrance: &Position, depth: u8, cell: (i32, i32)) -> Position {
    let (ox, oz) = dungeon_origin(entrance.x, entrance.z);
    Position {
        x: ox + cell.0 as f32 + 0.5,
        y: floor_world_y(entrance.y, depth),
        z: oz + cell.1 as f32 + 0.5,
    }
}

/// Grid cell containing a world-space XZ position (inverse of `cell_center`).
pub fn world_to_cell(entrance: &Position, x: f32, z: f32) -> (i32, i32) {
    let (ox, oz) = dungeon_origin(entrance.x, entrance.z);
    ((x - ox).floor() as i32, (z - oz).floor() as i32)
}

/// Passability cache key for a dungeon (one entry covers every floor).
pub fn dungeon_cache_key(entrance_id: &str) -> String {
    format!("dungeon:{entrance_id}")
}

/// One weighted entry in a depth's spawn table. `aggressive` makes that dungeon
/// spawn proactive (선공형 — attacks on sight). Sourced from
/// `data-src/dungeon_spawns.csv`.
#[derive(Debug, Clone)]
pub struct SpawnEntry {
    pub monster_type: String,
    pub weight: u32,
    pub aggressive: bool,
}

/// Embedded groups preserve CSV order for identical native/WASM draws.
static SPAWN_TABLES: LazyLock<HashMap<String, Vec<Vec<SpawnEntry>>>> =
    LazyLock::new(|| build_spawn_tables(include_str!("../../../data-src/dungeon_spawns.csv")));

fn build_spawn_tables(csv: &str) -> HashMap<String, Vec<Vec<SpawnEntry>>> {
    let mut groups = HashMap::new();
    let mut lines = csv.lines();
    let Some(header) = lines.next() else {
        return groups;
    };
    let cols: Vec<&str> = header.split(',').map(str::trim).collect();
    let col = |name: &str| {
        cols.iter()
            .position(|c| *c == name)
            .unwrap_or_else(|| panic!("dungeon_spawns.csv missing `{name}` column"))
    };
    let (group_col, id_col, min_col, max_col, weight_col, aggr_col) = (
        col("group"),
        col("monster"),
        col("minDepth"),
        col("maxDepth"),
        col("weight"),
        col("aggressive"),
    );

    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let fields: Vec<&str> = line.split(',').collect();
        let field = |i: usize| fields.get(i).map(|s| s.trim()).unwrap_or("");
        let min = field(min_col)
            .parse::<u8>()
            .unwrap_or_else(|_| panic!("dungeon_spawns.csv: bad minDepth in `{line}`"));
        // Blank (or anything past the deepest floor) means "down to the
        // bottom"; values above MAX_FLOORS clamp rather than extend it.
        let max = field(max_col)
            .parse::<u8>()
            .unwrap_or(MAX_FLOORS)
            .min(MAX_FLOORS);
        let entry = SpawnEntry {
            monster_type: field(id_col).to_string(),
            weight: field(weight_col).parse::<u32>().unwrap_or(1).max(1),
            aggressive: field(aggr_col) == "true",
        };
        let tables = groups
            .entry(field(group_col).to_string())
            .or_insert_with(|| vec![Vec::new(); MAX_FLOORS as usize + 1]);
        for depth in min..=max {
            tables[depth as usize].push(entry.clone());
        }
    }
    groups
}

/// Weighted entries for a group and depth, in stable CSV order.
pub fn spawn_table_for(group: &str, depth: u8) -> &'static [SpawnEntry] {
    SPAWN_TABLES
        .get(group)
        .and_then(|tables| tables.get(depth as usize))
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Where depth stops raising monster levels unless a dungeon sets its own cap.
pub const DEPTH_LEVEL_CAP: u8 = 25;

/// A monster's level at a depth on the shared curve; the surface passes its
/// distance-equivalent depth.
pub fn monster_level_for_depth(def_level: u8, depth: u8) -> u8 {
    monster_level_at(def_level, depth, DEPTH_LEVEL_CAP)
}

/// Depth bonuses stop at `cap` without lowering a monster's base level.
pub fn monster_level_at(def_level: u8, depth: u8, cap: u8) -> u8 {
    if depth <= 4 {
        def_level
    } else {
        ((def_level as u32 + (depth as u32 - 4) / 2).min(u32::from(cap)) as u8).max(def_level)
    }
}

/// All four edge bits set: a fully sealed, impassable cell — uncarved rock,
/// or a decorative prop's 1×1 collision pillar (see `roll_props`).
pub(crate) const EDGE_ALL: u8 = EDGE_N | EDGE_E | EDGE_S | EDGE_W;

/// Floor edge bits: only this floor's stair landings open to the room.
/// Ramp sides and the far run-end stay sealed; lengthwise stair movement stays open.
pub fn floor_passability_cells(layout: &FloorLayout) -> Vec<u8> {
    floor_passability_cells_inner(layout, &[], &[], &[])
}

/// OR an edge bit into a floor cell, ignoring out-of-grid coordinates. Shared by
/// every sealing pass below (shafts, props, chest, doors).
fn or_edge_bit(cells: &mut [u8], x: i32, z: i32, bit: u8) {
    if (0..GRID).contains(&x) && (0..GRID).contains(&z) {
        cells[(x + z * GRID) as usize] |= bit;
    }
}

/// Like [`floor_passability_cells`] but leaves the cells of broken props open
/// and seals shut interior doors. `broken` holds indices into `layout.props`
/// whose 1×1 collision pillar has been destroyed, restoring movement through
/// them (recomputing from the carved mask, rather than clearing the cell's
/// edges, keeps any genuine wall the prop sat against intact).
/// `closed_door_segs` is a flat list of floor-local grid quads
/// `(ax, az, bx, bz)`, one per *closed* corridor-mouth door, matching the
/// client's `DungeonDoorSeg` (open doors are omitted by the caller). A
/// horizontal run (`az == bz`) is a north-wall door; a vertical run
/// (`ax == bx`) an east-wall door. Used to rebuild a floor's passability so
/// pathfinding (and thus monster AI) treats a shut door as a wall.
/// `carts` lists rail carts pushed off their spot as `(prop_id, offset)`.
pub fn floor_passability_cells_full(
    layout: &FloorLayout,
    broken: &[u32],
    closed_door_segs: &[i32],
    carts: &[(u32, i32)],
) -> Vec<u8> {
    floor_passability_cells_inner(layout, broken, closed_door_segs, carts)
}

fn floor_passability_cells_inner(
    layout: &FloorLayout,
    broken: &[u32],
    closed_door_segs: &[i32],
    carts: &[(u32, i32)],
) -> Vec<u8> {
    let mut cells = vec![0u8; (GRID * GRID) as usize];

    // Rock is sealed on every side, so a mover put there cannot roam it.
    for z in 0..GRID {
        for x in 0..GRID {
            let idx = (x + z * GRID) as usize;
            if !layout.is_carved(x, z) {
                cells[idx] = EDGE_ALL;
                continue;
            }
            if !layout.is_carved(x, z - 1) {
                cells[idx] |= EDGE_N;
            }
            if !layout.is_carved(x, z + 1) {
                cells[idx] |= EDGE_S;
            }
            if !layout.is_carved(x + 1, z) {
                cells[idx] |= EDGE_E;
            }
            if !layout.is_carved(x - 1, z) {
                cells[idx] |= EDGE_W;
            }
        }
    }

    if !layout.doorways.is_empty() {
        let room_of = |x: i32, z: i32| layout.rooms.iter().position(|r| r.contains(x, z));
        for z in 0..GRID {
            for x in 0..GRID {
                let Some(room) = room_of(x, z) else {
                    continue;
                };
                if room_of(x, z + 1).is_some_and(|r| r != room)
                    && !layout.has_doorway(true, z + 1, x)
                {
                    or_edge_bit(&mut cells, x, z, EDGE_S);
                    or_edge_bit(&mut cells, x, z + 1, EDGE_N);
                }
                if room_of(x + 1, z).is_some_and(|r| r != room)
                    && !layout.has_doorway(false, x + 1, z)
                {
                    or_edge_bit(&mut cells, x, z, EDGE_E);
                    or_edge_bit(&mut cells, x + 1, z, EDGE_W);
                }
            }
        }
    }

    // Open only this floor's landing to the room; keep the ramp walkable lengthwise.
    let mut wall_shaft = |shaft: &StairShaft, legit_is_exit: bool| {
        let r = shaft.rect();
        let (own, far) = if legit_is_exit {
            (shaft.exit_cell(), shaft.entry_cell())
        } else {
            (shaft.entry_cell(), shaft.exit_cell())
        };
        if shaft.along_z {
            for z in r.z..r.z + r.d {
                if z != own.1 {
                    or_edge_bit(&mut cells, r.x, z, EDGE_W);
                    or_edge_bit(&mut cells, r.x - 1, z, EDGE_E);
                    or_edge_bit(&mut cells, r.x + r.w - 1, z, EDGE_E);
                    or_edge_bit(&mut cells, r.x + r.w, z, EDGE_W);
                }
            }
            // Seal the landing that belongs to the other floor.
            for x in r.x..r.x + r.w {
                if far.1 == r.z {
                    or_edge_bit(&mut cells, x, far.1, EDGE_N);
                    or_edge_bit(&mut cells, x, far.1 - 1, EDGE_S);
                } else {
                    or_edge_bit(&mut cells, x, far.1, EDGE_S);
                    or_edge_bit(&mut cells, x, far.1 + 1, EDGE_N);
                }
            }
        } else {
            for x in r.x..r.x + r.w {
                if x != own.0 {
                    or_edge_bit(&mut cells, x, r.z, EDGE_N);
                    or_edge_bit(&mut cells, x, r.z - 1, EDGE_S);
                    or_edge_bit(&mut cells, x, r.z + r.d - 1, EDGE_S);
                    or_edge_bit(&mut cells, x, r.z + r.d, EDGE_N);
                }
            }
            for z in r.z..r.z + r.d {
                if far.0 == r.x {
                    or_edge_bit(&mut cells, far.0, z, EDGE_W);
                    or_edge_bit(&mut cells, far.0 - 1, z, EDGE_E);
                } else {
                    or_edge_bit(&mut cells, far.0, z, EDGE_E);
                    or_edge_bit(&mut cells, far.0 + 1, z, EDGE_W);
                }
            }
        }
    };

    wall_shaft(&layout.up_shaft, true);
    if let Some(ref down) = layout.down_shaft {
        wall_shaft(down, false);
    }

    // Decorative props are solid obstacles: seal every edge of their cell so a
    // player or monster can neither enter nor leave it. Sealing the prop cell
    // alone is enough — the move check ORs both cells' edge bits, so it becomes
    // a 1×1 pillar. `prop_cell_ok` keeps props off corridor mouths and stair
    // landings, but those local rules can't guarantee global connectivity on
    // their own, so `roll_props` runs a reachability backstop (with each prop's
    // seal applied here) and rejects any prop that would close a route.
    for (i, p) in layout.props.iter().enumerate() {
        if p.kind.is_solid() && !broken.contains(&(i as u32)) {
            for (x, z) in current_spec(p, i as u32, carts).cells() {
                or_edge_bit(&mut cells, x, z, EDGE_ALL);
            }
        }
    }

    // The chest never breaks open, so its cell stays sealed for good.
    if let Some((cx, cz)) = layout.chest {
        or_edge_bit(&mut cells, cx, cz, EDGE_ALL);
    }

    // Seal shut interior doors at corridor mouths. The carve pass above leaves a
    // mouth fully open (both the room cell and the corridor cell are carved), so
    // a closed door has to *add* the boundary's edge bits — the inverse of a
    // housing door, which is shut by default and clears bits when opened. Each
    // quad mirrors `buildInteriorDoor`'s seg: a north-wall door seals EDGE_N on
    // the room cell and EDGE_S on the corridor cell across the opening; an
    // east-wall door seals EDGE_E / EDGE_W across the two columns. ORing both
    // cells' bits is what `is_*_blocked` checks, so sealing one side suffices,
    // but we seal both for symmetry with the carve pass.
    for q in closed_door_segs.as_chunks::<4>().0 {
        let (ax, az, bx, bz) = (q[0], q[1], q[2], q[3]);
        if az == bz {
            // North-wall door: opening spans x in [ax, bx) on wall line z = az.
            let z = az;
            for x in ax..bx {
                or_edge_bit(&mut cells, x, z, EDGE_N);
                or_edge_bit(&mut cells, x, z - 1, EDGE_S);
            }
        } else if ax == bx {
            // East-wall door: opening spans z in [az, bz) on wall line x = ax.
            let x = ax;
            for z in az..bz {
                or_edge_bit(&mut cells, x - 1, z, EDGE_E);
                or_edge_bit(&mut cells, x, z, EDGE_W);
            }
        }
    }

    cells
}

/// Surface grid: open entry landing, sealed ramp sides.
/// This grid keeps surface movers from colliding with underground walls.
fn surface_passability_cells(up_shaft: &StairShaft) -> Vec<u8> {
    let mut cells = vec![0u8; (GRID * GRID) as usize];
    let (near, far) = if up_shaft.along_z {
        (EDGE_W, EDGE_E)
    } else {
        (EDGE_N, EDGE_S)
    };
    for i in 1..SHAFT_LEN {
        for (w, bit) in [(0, near), (SHAFT_W - 1, far)] {
            let (x, z) = up_shaft.step_cell(i, w);
            or_edge_bit(&mut cells, x, z, bit);
        }
    }
    cells
}

/// Build the runtime passability entry covering every floor of the
/// dungeon, including the surface-entrance stairwell (floor 0 → depth 1)
/// and one stairwell per inter-floor shaft. Register it under
/// `dungeon_cache_key(..)` in the same cache houses live in; all existing
/// collision/A* queries then work unchanged. Interior doors are sealed
/// shut (their default state); callers with live door/prop state rebuild
/// floors via `floor_passability_cells_full`.
pub fn dungeon_passability(entrance: &Position, layouts: &[FloorLayout]) -> RuntimePassability {
    let (ox, oz) = dungeon_origin(entrance.x, entrance.z);

    let mut floors: Vec<RuntimeFloorGrid> = layouts
        .iter()
        .map(|layout| RuntimeFloorGrid {
            floor_level: passability_floor_for_depth(layout.depth),
            origin_x: 0,
            origin_z: 0,
            width: GRID as u8,
            depth: GRID as u8,
            y_base: floor_world_y(entrance.y, layout.depth),
            wall_height: DUNGEON_WALL_HEIGHT,
            cells: floor_passability_cells_full(layout, &[], &closed_door_segs(layout, None), &[]),
        })
        .collect();

    let shaft_info = |shaft: &StairShaft, lower_floor: u8, upper_floor: u8| {
        let r = shaft.rect();
        StairwellInfo {
            local_min_x: r.x,
            local_min_z: r.z,
            local_max_x: r.x + r.w,
            local_max_z: r.z + r.d,
            lower_floor,
            upper_floor,
            along_z: shaft.along_z,
            reversed: shaft.reversed,
        }
    };

    let mut stairwells = Vec::new();
    if let Some(first) = layouts.first() {
        // Surface (floor 0) down to depth 1. In the stairwell encoding
        // "lower" is the entry end: i=0 lands on the surface.
        floors.push(RuntimeFloorGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: GRID as u8,
            depth: GRID as u8,
            y_base: entrance.y,
            wall_height: DUNGEON_WALL_HEIGHT,
            cells: surface_passability_cells(&first.up_shaft),
        });
        stairwells.push(shaft_info(
            &first.up_shaft,
            0,
            passability_floor_for_depth(1),
        ));
    }
    for layout in layouts {
        if let Some(ref down) = layout.down_shaft {
            stairwells.push(shaft_info(
                down,
                passability_floor_for_depth(layout.depth),
                passability_floor_for_depth(layout.depth + 1),
            ));
        }
    }

    RuntimePassability {
        house_origin_x: ox,
        house_origin_z: oz,
        min_x: ox,
        max_x: ox + GRID as f32,
        min_z: oz,
        max_z: oz + GRID as f32,
        floors,
        stairwells,
        yields_to_trapped_mover: false,
        allows_projectiles: false,
        is_ground: false,
    }
}

/// One dungeon floor's cells under its current dynamic state: `broken` props
/// (indices into that floor's `props`) open their cells, every interior
/// door not in `open_doors` seals its corridor mouth, and pushed `carts`
/// seal where they now stand. `None` when the dungeon
/// has no such floor (depth 0 is the cosmetic surface entrance door).
///
/// Both sets go through this one call because the floor is regenerated from
/// the layout each time — applying one alone would drop the other.
///
/// Split from [`set_floor_cells`] so a caller never has to compute 6400 cells
/// while holding its passability lock: the server's movement tick reads that
/// same lock for every moving player.
pub fn floor_cells(
    layouts: &[FloorLayout],
    depth: u8,
    broken: &[u32],
    open_doors: Option<&HashSet<u32>>,
    carts: &[(u32, i32)],
) -> Option<Vec<u8>> {
    let layout = layouts.get(depth.checked_sub(1)? as usize)?;
    Some(floor_passability_cells_full(
        layout,
        broken,
        &closed_door_segs(layout, open_doors),
        carts,
    ))
}

/// Install [`floor_cells`]' result over the dungeon's registered floor. A
/// no-op when the dungeon isn't in `cache` (nobody is near it).
pub fn set_floor_cells(cache: &mut PassabilityCache, entrance_id: &str, depth: u8, cells: Vec<u8>) {
    let floor_level = passability_floor_for_depth(depth);
    if let Some(rp) = cache.get_mut(&dungeon_cache_key(entrance_id)) {
        if let Some(floor) = rp.floors.iter_mut().find(|f| f.floor_level == floor_level) {
            floor.cells = cells;
        }
    }
}
