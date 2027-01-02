//! Floor layout generation. Everything here must stay deterministic
//! across native and wasm builds — ChaCha8 RNG only, integer math only,
//! fixed draw order (retries re-draw in the same code path, which is
//! fine; changing the *algorithm* shifts the stream and is gated by the
//! golden-hash test).

use std::ops::RangeInclusive;

use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

use super::doors::wall_openings;
use super::registry::LayoutStyle;
use super::{
    is_locked_depth, FloorLayout, PropKind, PropSpec, Room, SpawnEntry, SpawnSpec, StairShaft,
    BOSS_MONSTER_TYPE, CRYSTAL_SIZE, GRID, LIFT_SIZE, MAX_DRAWN_FLOORS, MAX_FLOORS,
    MIN_DRAWN_FLOORS, SHAFT_LEN, SHAFT_W,
};
use crate::housing::WallDirection;

const ROOM_MIN: i32 = 9;
const ROOM_MAX: i32 = 17;
/// Axial size needed by a room that hosts a stair shaft (run + 1 margin each end).
const SHAFT_ROOM_AXIAL: i32 = SHAFT_LEN + 2;
const FLOOR_ATTEMPTS: u32 = 30;
const ROOM_PLACE_ATTEMPTS: u32 = 60;
/// Widest corridor mouth a room wall may have: a 2-wide corridor plus
/// corner slop. A longer run is a corridor hugging the wall, which tears
/// the wall open along its length; such floors are rejected and redrawn.
pub(super) const CORRIDOR_MOUTH_MAX: i32 = 4;

/// Percent of rooms that stay empty of decorative clutter.
const EMPTY_ROOM_PCT: i32 = 30;
/// Per-room clutter count is drawn from this inclusive range (capped by how
/// many wall/corner cells the room actually has).
const PROPS_PER_ROOM: std::ops::RangeInclusive<i32> = 5..=10;
/// Percent chance each prop is drawn from the corner pool rather than a plain
/// wall cell, when both are available — "주로 구석쪽으로".
const CORNER_BIAS: i32 = 80;
/// Percent chance a barrel/crate prop is doubled into a 2-high stack.
const PROP_STACK_PCT: i32 = 35;

const DEPTH_SALT: u64 = 0x9e37_79b9_7f4a_7c15;

pub(super) mod crystal;
#[cfg(test)]
pub(super) use crystal::MOBS_PER_ROOM;
pub(super) mod mine;
pub(super) mod temple;

#[cfg(test)]
pub fn dungeon_depth(seed: u64) -> u8 {
    let mut rng = ChaCha8Rng::seed_from_u64(seed);
    rng.gen_range(MIN_DRAWN_FLOORS..=MAX_DRAWN_FLOORS)
}

pub(super) fn entrance_shaft(seed: u64, entrance_dir: Option<WallDirection>) -> StairShaft {
    entrance_meta(seed, entrance_dir).1
}

fn entrance_meta(seed: u64, entrance_dir: Option<WallDirection>) -> (u8, StairShaft) {
    let mut meta = ChaCha8Rng::seed_from_u64(seed);
    let drawn = meta.gen_range(MIN_DRAWN_FLOORS..=MAX_DRAWN_FLOORS);
    let drawn_along_z = meta.gen_range(0..2) == 1;
    let drawn_reversed = meta.gen_range(0..2) == 1;
    let (along_z, reversed) = match entrance_dir {
        None => (drawn_along_z, drawn_reversed),
        Some(WallDirection::North) => (true, false),
        Some(WallDirection::South) => (true, true),
        Some(WallDirection::West) => (false, false),
        Some(WallDirection::East) => (false, true),
    };
    let half = GRID / 2;
    let shaft = if along_z {
        StairShaft {
            x: half - 1,
            z: if reversed { half - SHAFT_LEN + 1 } else { half },
            along_z,
            reversed,
            lift: false,
            crystal: false,
        }
    } else {
        StairShaft {
            x: if reversed { half - SHAFT_LEN + 1 } else { half },
            z: half - 1,
            along_z,
            reversed,
            lift: false,
            crystal: false,
        }
    };
    (drawn, shaft)
}

/// `seed` fixes the entrance shaft and drawn depth; `layout_seed` draws the
/// floors, so a rotated maze keeps its surface door.
pub fn generate_dungeon_with(
    seed: u64,
    layout_seed: u64,
    floors_override: Option<u8>,
    boss: &str,
    entrance_dir: Option<WallDirection>,
    spawn_group: &str,
    style: LayoutStyle,
) -> Vec<FloorLayout> {
    let (drawn, entrance_shaft) = entrance_meta(seed, entrance_dir);
    let total = floors_override.map_or(drawn, |f| f.clamp(1, MAX_FLOORS));

    let mut floors = Vec::with_capacity(total as usize);
    let mut up = entrance_shaft;
    for depth in 1..=total {
        let table = super::spawn_table_for(spawn_group, depth);
        let layout = generate_floor(layout_seed, depth, total, up, table, style);
        let dead_end = layout.down_shaft.is_none();
        if let Some(down) = layout.down_shaft {
            up = down;
        }
        floors.push(layout);
        // A fallback floor that couldn't fit a down shaft promotes itself
        // to the final floor (chest + boss); stop descending.
        if dead_end {
            break;
        }
    }
    // The boss type comes from the registry, not the RNG; patch it in after
    // the deterministic rolls so the stream is untouched.
    if let Some(last) = floors.last_mut() {
        for spawn in last.spawns.iter_mut().filter(|s| s.is_boss) {
            spawn.monster_type = boss.to_string();
        }
    }
    floors
}

fn generate_floor(
    seed: u64,
    depth: u8,
    total: u8,
    up_shaft: StairShaft,
    table: &[SpawnEntry],
    style: LayoutStyle,
) -> FloorLayout {
    let mut rng = ChaCha8Rng::seed_from_u64(seed ^ (depth as u64).wrapping_mul(DEPTH_SALT));
    let is_last = depth == total;

    let attempts = match style {
        LayoutStyle::Rooms => FLOOR_ATTEMPTS,
        LayoutStyle::Mine => mine::FLOOR_ATTEMPTS,
        LayoutStyle::Temple => temple::FLOOR_ATTEMPTS,
        LayoutStyle::Crystal => crystal::FLOOR_ATTEMPTS,
    };
    for _ in 0..attempts {
        let layout = match style {
            LayoutStyle::Rooms => try_generate_floor(&mut rng, depth, is_last, up_shaft, table),
            LayoutStyle::Mine => {
                mine::try_generate_floor(&mut rng, depth, is_last, up_shaft, table)
            }
            LayoutStyle::Temple => {
                temple::try_generate_floor(&mut rng, depth, is_last, up_shaft, table)
            }
            LayoutStyle::Crystal => {
                crystal::try_generate_floor(&mut rng, depth, is_last, up_shaft, table)
            }
        };
        if let Some(layout) = layout {
            return layout;
        }
    }
    fallback_floor(&mut rng, depth, is_last, up_shaft, table)
}

fn try_generate_floor(
    rng: &mut ChaCha8Rng,
    depth: u8,
    is_last: bool,
    up_shaft: StairShaft,
    table: &[SpawnEntry],
) -> Option<FloorLayout> {
    let room_count = rng.gen_range(3..=5) as usize;

    // Room 0 wraps the up shaft (its exit landing is this floor's arrival).
    let mut rooms = vec![place_room_around_shaft(rng, &up_shaft)?];

    // Remaining rooms; the last one is sized to host the down shaft
    // (or the boss + chest on the final floor — same generous sizing).
    let down_along_z = rng.gen_range(0..2) == 1;
    while rooms.len() < room_count {
        let (w, d) = if rooms.len() == room_count - 1 {
            shaft_room_size(
                rng,
                down_along_z,
                ROOM_MIN..=ROOM_MAX,
                SHAFT_ROOM_AXIAL..=ROOM_MAX,
            )
        } else {
            (
                rng.gen_range(ROOM_MIN..=ROOM_MAX),
                rng.gen_range(ROOM_MIN..=ROOM_MAX),
            )
        };
        let room = place_room_free(rng, w, d, &rooms, &up_shaft, Spacing::LOOSE)?;
        rooms.push(room);
    }

    let corridors = route_chain(depth, &rooms)?;
    let end_room = rooms.len() - 1;
    let plan = FloorPlan {
        rooms,
        corridors,
        end_room,
        down_along_z,
        way_down: Way::Stairs,
        extra_spawns: 0,
        max_mouths: None,
        pillars: Vec::new(),
        doorways: Vec::new(),
    };
    finish_floor(rng, depth, is_last, up_shaft, table, plan)
}

/// Side of the pillared boss hall that ends a temple.
pub(super) const HALL_SIZE: i32 = 23;
/// Where a hall's 2×2 pillars start, from its centre cell along each axis.
/// The four nearest the centre are left out, so the boss fights in the open
/// with cover a short run away.
const PILLAR_OFFSETS: [i32; 4] = [-9, -4, 3, 8];

/// South-west cells of a hall's pillars.
pub(super) fn hall_pillars(hall: &Room) -> impl Iterator<Item = (i32, i32)> {
    let (cx, cz) = hall.center();
    let inner = |o: i32| o == -4 || o == 3;
    PILLAR_OFFSETS.into_iter().flat_map(move |dx| {
        PILLAR_OFFSETS
            .into_iter()
            .filter(move |&dz| !(inner(dx) && inner(dz)))
            .map(move |dz| (cx + dx, cz + dz))
    })
}

/// Joins each room to the next. A locked floor's stair room keeps a single
/// exit: no later corridor may pass through or hug it, or the locked door
/// would have a way around.
fn route_chain(depth: u8, rooms: &[Room]) -> Option<Vec<Corridor>> {
    let keep_out = is_locked_depth(depth).then(|| rooms[0].expanded(1));
    (0..rooms.len() - 1)
        .map(|a| {
            let (from, to) = (rooms[a].center(), rooms[a + 1].center());
            let blocked = |x_first| {
                keep_out
                    .filter(|_| a > 0)
                    .is_some_and(|r| corridor_intersects(from, to, x_first, &r))
            };
            let x_first = [true, false].into_iter().find(|&x| !blocked(x))?;
            Some((a, a + 1, x_first))
        })
        .collect()
}

/// `(w, d)` of a room that hosts a shaft running along Z (or X): the long
/// side follows the shaft. Draws `w` first.
fn shaft_room_size(
    rng: &mut ChaCha8Rng,
    along_z: bool,
    cross: RangeInclusive<i32>,
    axial: RangeInclusive<i32>,
) -> (i32, i32) {
    if along_z {
        (rng.gen_range(cross), rng.gen_range(axial))
    } else {
        (rng.gen_range(axial), rng.gen_range(cross))
    }
}

/// An L corridor between two room centers: `(from, to, x leg first)`.
type Corridor = (usize, usize, bool);

/// What a floor's way down is.
#[derive(Clone, Copy)]
enum Way {
    Stairs,
    Lift,
    Crystal,
}

/// Rooms and the routed corridors between them, before carving.
struct FloorPlan {
    /// Room 0 wraps the up shaft.
    rooms: Vec<Room>,
    corridors: Vec<Corridor>,
    /// Holds the down shaft, or the chest on the final floor.
    end_room: usize,
    down_along_z: bool,
    way_down: Way,
    extra_spawns: usize,
    /// Most corridor mouths each room may show.
    max_mouths: Option<Vec<usize>>,
    /// South-west cells of 2×2 pillars left as uncarved rock, so they wall
    /// off sight and movement like any other wall.
    pillars: Vec<(i32, i32)>,
    /// See [`FloorLayout::doorways`].
    doorways: Vec<super::InteriorDoorSpec>,
}

/// Carve a plan, reject it if a door or the stair room breaks, then roll
/// spawns and props.
fn finish_floor(
    rng: &mut ChaCha8Rng,
    depth: u8,
    is_last: bool,
    up_shaft: StairShaft,
    table: &[SpawnEntry],
    plan: FloorPlan,
) -> Option<FloorLayout> {
    let FloorPlan {
        rooms,
        corridors,
        end_room,
        down_along_z,
        way_down,
        extra_spawns,
        max_mouths,
        pillars,
        doorways,
    } = plan;
    let down_shaft = if is_last {
        None
    } else {
        let room = &rooms[end_room];
        Some(match way_down {
            Way::Stairs => place_shaft_in_room(rng, room, down_along_z),
            Way::Lift => place_lift_in_room(rng, room, down_along_z),
            Way::Crystal => place_crystal_in_room(rng, room),
        })
    };

    // Carve rooms, shafts, then corridors.
    let mut carved = vec![false; (GRID * GRID) as usize];
    for room in &rooms {
        carve_rect(&mut carved, room);
    }
    carve_rect(&mut carved, &up_shaft.rect());
    if let Some(ref down) = down_shaft {
        carve_rect(&mut carved, &down.rect());
    }
    for &(a, b, x_first) in &corridors {
        carve_corridor(&mut carved, rooms[a].center(), rooms[b].center(), x_first);
    }

    for &(x, z) in &pillars {
        carve_rect_as(&mut carved, &Room { x, z, w: 2, d: 2 }, false);
    }

    let chest = is_last.then(|| rooms[end_room].center());

    let mut layout = FloorLayout {
        depth,
        rooms,
        carved,
        up_shaft,
        down_shaft,
        chest,
        spawns: Vec::new(),
        props: Vec::new(),
        doorways,
        pillars,
    };

    let openings = wall_openings(&layout);
    let mouths = |room| openings.iter().filter(|o| o.room == room).count();
    if openings.iter().any(|o| o.len > CORRIDOR_MOUTH_MAX)
        || (is_locked_depth(depth) && mouths(0) != 1)
        || max_mouths.is_some_and(|max| max.iter().enumerate().any(|(r, &m)| mouths(r) > m))
        || !floor_is_connected(&layout)
    {
        return None;
    }

    layout.spawns = roll_spawns(rng, &layout, table, extra_spawns);
    layout.props = roll_props(rng, &layout);
    layout.props.extend(roll_wall_torches(rng, &layout));
    Some(layout)
}

/// Room 0: random dims/position constrained to contain the up shaft with
/// a ≥1-cell margin on every side.
fn place_room_around_shaft(rng: &mut ChaCha8Rng, shaft: &StairShaft) -> Option<Room> {
    place_room_around_shaft_in(rng, shaft, ROOM_MIN..=ROOM_MAX, SHAFT_ROOM_AXIAL..=ROOM_MAX)
}

/// As [`place_room_around_shaft`], sized `cross` across the shaft and `axial`
/// along it.
fn place_room_around_shaft_in(
    rng: &mut ChaCha8Rng,
    shaft: &StairShaft,
    cross: RangeInclusive<i32>,
    axial: RangeInclusive<i32>,
) -> Option<Room> {
    let r = shaft.rect();
    let (w, d) = shaft_room_size(rng, shaft.along_z, cross, axial);

    let x = range_pick(rng, (r.x + r.w + 1 - w).max(1), (r.x - 1).min(GRID - 1 - w))?;
    let z = range_pick(rng, (r.z + r.d + 1 - d).max(1), (r.z - 1).min(GRID - 1 - d))?;
    Some(Room { x, z, w, d })
}

/// Where [`place_room_free`] may put a room: its center at least `min` cells
/// (Manhattan) from `anchor`, and `gap` cells clear of other rooms.
#[derive(Clone, Copy)]
struct Spacing {
    anchor: (i32, i32),
    min: i32,
    gap: i32,
}

impl Spacing {
    const LOOSE: Spacing = Spacing {
        anchor: (0, 0),
        min: 0,
        gap: 1,
    };
}

fn place_room_free(
    rng: &mut ChaCha8Rng,
    w: i32,
    d: i32,
    rooms: &[Room],
    up_shaft: &StairShaft,
    Spacing { anchor, min, gap }: Spacing,
) -> Option<Room> {
    let shaft_zone = up_shaft.rect().expanded(1);
    for _ in 0..ROOM_PLACE_ATTEMPTS {
        let x = rng.gen_range(1..=GRID - 1 - w);
        let z = rng.gen_range(1..=GRID - 1 - d);
        let candidate = Room { x, z, w, d };
        let (cx, cz) = candidate.center();
        if (cx - anchor.0).abs() + (cz - anchor.1).abs() < min {
            continue;
        }
        let grown = candidate.expanded(gap);
        if grown.intersects(&shaft_zone) {
            continue;
        }
        if rooms.iter().any(|r| grown.intersects(r)) {
            continue;
        }
        return Some(candidate);
    }
    None
}

fn place_shaft_in_room(rng: &mut ChaCha8Rng, room: &Room, along_z: bool) -> StairShaft {
    let (sw, sl) = if along_z {
        (SHAFT_W, SHAFT_LEN)
    } else {
        (SHAFT_LEN, SHAFT_W)
    };
    // Interior placement with a 1-cell margin; room sizing guarantees fit.
    let x = rng.gen_range(room.x + 1..=room.x + room.w - 1 - sw);
    let z = rng.gen_range(room.z + 1..=room.z + room.d - 1 - sl);
    StairShaft {
        x,
        z,
        along_z,
        reversed: rng.gen_range(0..2) == 1,
        lift: false,
        crystal: false,
    }
}

fn place_lift_in_room(rng: &mut ChaCha8Rng, room: &Room, along_z: bool) -> StairShaft {
    StairShaft {
        x: rng.gen_range(room.x + 1..room.x + room.w - LIFT_SIZE),
        z: rng.gen_range(room.z + 1..room.z + room.d - LIFT_SIZE),
        along_z,
        reversed: false,
        lift: true,
        crystal: false,
    }
}

fn place_crystal_in_room(rng: &mut ChaCha8Rng, room: &Room) -> StairShaft {
    const MARGIN: i32 = crystal::CRYSTAL_MARGIN;
    StairShaft {
        x: rng.gen_range(room.x + MARGIN..=room.x + room.w - MARGIN - CRYSTAL_SIZE),
        z: rng.gen_range(room.z + MARGIN..=room.z + room.d - MARGIN - CRYSTAL_SIZE),
        along_z: true,
        reversed: false,
        lift: false,
        crystal: true,
    }
}

/// A uniform index below `len`. Every index draw goes through here: `usize` is
/// u32 on wasm32 but u64 on native, and `gen_range` over each width consumes a
/// different amount of the RNG stream, so a bare `usize` draw desyncs the
/// client's (wasm) layout from the server's (native) here and in every draw
/// after.
pub(super) fn pick_index(rng: &mut ChaCha8Rng, len: usize) -> usize {
    rng.gen_range(0..len as u32) as usize
}

fn range_pick(rng: &mut ChaCha8Rng, lo: i32, hi: i32) -> Option<i32> {
    if lo > hi {
        return None;
    }
    Some(rng.gen_range(lo..=hi))
}

fn carve_rect(carved: &mut [bool], r: &Room) {
    carve_rect_as(carved, r, true);
}

fn carve_rect_as(carved: &mut [bool], r: &Room, open: bool) {
    for z in r.z.max(0)..(r.z + r.d).min(GRID) {
        for x in r.x.max(0)..(r.x + r.w).min(GRID) {
            carved[(x + z * GRID) as usize] = open;
        }
    }
}

/// The two 2-wide legs of an L corridor: X leg then Z leg (`x_first`), or
/// Z leg then X leg.
fn corridor_legs(from: (i32, i32), to: (i32, i32), x_first: bool) -> [Room; 2] {
    let (x0, z0) = from;
    let (x1, z1) = to;
    let x_leg = |z: i32| Room {
        x: x0.min(x1),
        z,
        w: (x0 - x1).abs() + 1,
        d: 2,
    };
    let z_leg = |x: i32| Room {
        x,
        z: z0.min(z1),
        w: 2,
        d: (z0 - z1).abs() + 1,
    };
    if x_first {
        [x_leg(z0), z_leg(x1)]
    } else {
        [z_leg(x0), x_leg(z1)]
    }
}

fn corridor_intersects(from: (i32, i32), to: (i32, i32), x_first: bool, rect: &Room) -> bool {
    corridor_legs(from, to, x_first)
        .iter()
        .any(|leg| leg.intersects(rect))
}

/// Grid cells of a 2-cell-wide L corridor.
fn corridor_cells(
    from: (i32, i32),
    to: (i32, i32),
    x_first: bool,
) -> impl Iterator<Item = (i32, i32)> {
    corridor_legs(from, to, x_first)
        .into_iter()
        .flat_map(|leg| {
            (leg.z..leg.z + leg.d)
                .flat_map(move |z| (leg.x..leg.x + leg.w).map(move |x| (x, z)))
                .filter(|&(x, z)| (1..GRID - 1).contains(&x) && (1..GRID - 1).contains(&z))
        })
}

fn carve_corridor(carved: &mut [bool], from: (i32, i32), to: (i32, i32), x_first: bool) {
    for (x, z) in corridor_cells(from, to, x_first) {
        carved[(x + z * GRID) as usize] = true;
    }
}

fn is_shaft_interior(layout: &FloorLayout, x: i32, z: i32) -> bool {
    if layout.lift_at(x, z).is_some() || layout.crystals().any(|(s, _)| s.contains(x, z)) {
        return true;
    }
    if layout.up_shaft.contains(x, z) {
        let exit = layout.up_shaft.exit_cell();
        let on_exit_row = if layout.up_shaft.along_z {
            z == exit.1
        } else {
            x == exit.0
        };
        if !on_exit_row {
            return true;
        }
    }
    if let Some(ref down) = layout.down_shaft {
        if down.contains(x, z) {
            let entry = down.entry_cell();
            let on_entry_row = if down.along_z {
                z == entry.1
            } else {
                x == entry.0
            };
            if !on_entry_row {
                return true;
            }
        }
    }
    false
}

/// Fast local sufficient check: if sealing `(x, z)` cannot disconnect its
/// cardinal neighbors within the 3x3 ring and `(x, z)` is not a target cell,
/// all floor targets remain reachable without running a full-grid BFS.
fn sealing_cell_keeps_targets_reachable(
    layout: &FloorLayout,
    cells: &[u8],
    x: i32,
    z: i32,
) -> bool {
    let cell = (x, z);
    if cell == layout.up_shaft.exit_cell()
        || layout.rooms.iter().any(|r| r.center() == cell)
        || layout
            .down_shaft
            .as_ref()
            .is_some_and(|d| d.entry_cell() == cell)
        || layout
            .chest
            .is_some_and(|c| c == cell || layout.approach_cells(c).any(|a| a == cell))
    {
        return false;
    }

    let walkable = |cx: i32, cz: i32| -> bool {
        (0..GRID).contains(&cx)
            && (0..GRID).contains(&cz)
            && layout.carved[(cx + cz * GRID) as usize]
            && !is_shaft_interior(layout, cx, cz)
    };
    let open = |ax: i32, az: i32, bx: i32, bz: i32, leave: u8, enter: u8| -> bool {
        cells[(ax + az * GRID) as usize] & leave == 0
            && cells[(bx + bz * GRID) as usize] & enter == 0
    };

    const CARD: [(i32, i32, u8, u8); 4] = [
        (0, -1, super::EDGE_N, super::EDGE_S),
        (1, 0, super::EDGE_E, super::EDGE_W),
        (0, 1, super::EDGE_S, super::EDGE_N),
        (-1, 0, super::EDGE_W, super::EDGE_E),
    ];
    let mut card_ok = [false; 4];
    let mut active: u8 = 0;
    for (i, &(dx, dz, leave, enter)) in CARD.iter().enumerate() {
        let (nx, nz) = (x + dx, z + dz);
        if walkable(nx, nz) {
            card_ok[i] = true;
            if open(x, z, nx, nz, leave, enter) {
                active |= 1 << i;
            }
        }
    }
    if active.count_ones() <= 1 {
        return true;
    }

    let arcs = [
        card_ok[0]
            && card_ok[1]
            && walkable(x + 1, z - 1)
            && open(x, z - 1, x + 1, z - 1, super::EDGE_E, super::EDGE_W)
            && open(x + 1, z - 1, x + 1, z, super::EDGE_S, super::EDGE_N),
        card_ok[1]
            && card_ok[2]
            && walkable(x + 1, z + 1)
            && open(x + 1, z, x + 1, z + 1, super::EDGE_S, super::EDGE_N)
            && open(x + 1, z + 1, x, z + 1, super::EDGE_W, super::EDGE_E),
        card_ok[2]
            && card_ok[3]
            && walkable(x - 1, z + 1)
            && open(x, z + 1, x - 1, z + 1, super::EDGE_W, super::EDGE_E)
            && open(x - 1, z + 1, x - 1, z, super::EDGE_N, super::EDGE_S),
        card_ok[3]
            && card_ok[0]
            && walkable(x - 1, z - 1)
            && open(x - 1, z, x - 1, z - 1, super::EDGE_N, super::EDGE_S)
            && open(x - 1, z - 1, x, z - 1, super::EDGE_E, super::EDGE_W),
    ];
    let mut reached: u8 = 1 << active.trailing_zeros();
    for _ in 0..3 {
        for (i, &connected) in arcs.iter().enumerate() {
            if !connected {
                continue;
            }
            let a = 1u8 << i;
            let b = 1u8 << ((i + 1) & 3);
            if reached & (a | b) != 0 {
                reached |= a | b;
            }
        }
    }
    (reached & active) == active
}

fn floor_reachable(
    layout: &FloorLayout,
    cells: &[u8],
    visited: &mut [bool],
    queue: &mut std::collections::VecDeque<(i32, i32)>,
) {
    visited.fill(false);
    queue.clear();
    let start = layout.up_shaft.exit_cell();

    visited[(start.0 + start.1 * GRID) as usize] = true;
    queue.push_back(start);

    const EDGE_BITS: [(i32, i32, u8, u8); 4] = [
        (0, -1, super::EDGE_N, super::EDGE_S),
        (0, 1, super::EDGE_S, super::EDGE_N),
        (1, 0, super::EDGE_E, super::EDGE_W),
        (-1, 0, super::EDGE_W, super::EDGE_E),
    ];

    while let Some((x, z)) = queue.pop_front() {
        for (dx, dz, leave, enter) in EDGE_BITS {
            let nx = x + dx;
            let nz = z + dz;
            if !(0..GRID).contains(&nx) || !(0..GRID).contains(&nz) {
                continue;
            }
            let nidx = (nx + nz * GRID) as usize;
            if visited[nidx] || !layout.carved[nidx] {
                continue;
            }
            if cells[(x + z * GRID) as usize] & leave != 0 || cells[nidx] & enter != 0 {
                continue;
            }
            if is_shaft_interior(layout, nx, nz) {
                continue;
            }
            visited[nidx] = true;
            queue.push_back((nx, nz));
        }
    }
}

/// Whether every room center, the down-shaft entry, and the chest are in a
/// reachable set produced by [`floor_reachable`]. The chest cell is sealed for
/// good, so it counts as reached when a neighbour is — that's where the player
/// stands to open it.
fn floor_targets_reachable(layout: &FloorLayout, visited: &[bool]) -> bool {
    let visited_at =
        |(x, z): (i32, i32)| layout.is_carved(x, z) && visited[(x + z * GRID) as usize];
    let reachable = |cell: (i32, i32)| {
        if layout.chest == Some(cell) {
            layout.approach_cells(cell).any(visited_at)
        } else {
            visited_at(cell)
        }
    };

    for room in &layout.rooms {
        if !reachable(layout.stand_cell(room.center())) {
            return false;
        }
    }
    if let Some(ref down) = layout.down_shaft {
        if !reachable(down.entry_cell()) {
            return false;
        }
    }
    if let Some(chest) = layout.chest {
        if !reachable(chest) {
            return false;
        }
    }
    true
}

/// Edge-aware reachability gate run during generation (before props exist):
/// every room center, the down-shaft entry, and the chest must be reachable
/// from the up-shaft exit landing.
fn floor_is_connected(layout: &FloorLayout) -> bool {
    let cells = super::floor_passability_cells(layout);
    let mut visited = vec![false; (GRID * GRID) as usize];
    let mut queue = std::collections::VecDeque::new();
    floor_reachable(layout, &cells, &mut visited, &mut queue);
    floor_targets_reachable(layout, &visited)
}

fn roll_spawns(
    rng: &mut ChaCha8Rng,
    layout: &FloorLayout,
    table: &[SpawnEntry],
    extra: usize,
) -> Vec<SpawnSpec> {
    let in_shaft = |x: i32, z: i32| cell_in_any_shaft(layout, x, z);

    // Deterministic candidate order: row-major scan.
    let mut candidates: Vec<(i32, i32)> = Vec::new();
    for z in 0..GRID {
        for x in 0..GRID {
            if !layout.carved[(x + z * GRID) as usize] || in_shaft(x, z) {
                continue;
            }
            // Arrivals get a quiet room: nothing spawns where stairs land.
            if cell_in_stair_room(layout, x, z) {
                continue;
            }
            if layout.chest == Some((x, z)) || layout.is_lift_lever(x, z) {
                continue;
            }
            candidates.push((x, z));
        }
    }

    let mut spawns = Vec::new();

    if let Some((cx, cz)) = layout.chest {
        // Boss guards the chest on the final floor.
        let boss_cell = [(cx + 2, cz), (cx - 2, cz), (cx, cz + 2), (cx, cz - 2)]
            .into_iter()
            .find(|&(x, z)| layout.is_carved(x, z) && !in_shaft(x, z))
            .unwrap_or((cx, cz));
        spawns.push(SpawnSpec {
            x: boss_cell.0,
            z: boss_cell.1,
            monster_type: BOSS_MONSTER_TYPE.to_string(),
            is_boss: true,
            // The treasure guardian hunts intruders on sight.
            aggressive: true,
        });
    }

    let total_weight: u32 = table.iter().map(|e| e.weight).sum();
    if total_weight == 0 {
        return spawns;
    }
    // First floor is the entry floor: keep it lighter so newcomers ease in.
    let count = if layout.depth == 1 {
        rng.gen_range(3..=5) as usize
    } else {
        rng.gen_range(5..=9) as usize
    } + extra;

    for _ in 0..count.min(candidates.len()) {
        let idx = pick_index(rng, candidates.len());
        let (x, z) = candidates.swap_remove(idx);
        let chosen = pick_entry(rng, table, total_weight);
        spawns.push(SpawnSpec {
            x,
            z,
            monster_type: chosen.monster_type.clone(),
            is_boss: false,
            aggressive: chosen.aggressive,
        });
    }

    spawns
}

/// A weighted draw from a spawn table whose weights add up to `total`.
fn pick_entry<'a>(rng: &mut ChaCha8Rng, table: &'a [SpawnEntry], total: u32) -> &'a SpawnEntry {
    let mut roll = rng.gen_range(0..total);
    for entry in table {
        if roll < entry.weight {
            return entry;
        }
        roll -= entry.weight;
    }
    &table[0]
}

pub(super) fn cell_in_any_room(layout: &FloorLayout, x: i32, z: i32) -> bool {
    layout.rooms.iter().any(|r| r.contains(x, z))
}

/// Whether the cell lies in a room holding a stair shaft (up or down).
pub(super) fn cell_in_stair_room(layout: &FloorLayout, x: i32, z: i32) -> bool {
    layout.rooms.iter().any(|r| {
        r.contains(x, z)
            && (r.intersects(&layout.up_shaft.rect())
                || layout
                    .down_shaft
                    .as_ref()
                    .is_some_and(|s| r.intersects(&s.rect())))
    })
}

pub(super) fn cell_in_any_shaft(layout: &FloorLayout, x: i32, z: i32) -> bool {
    layout.up_shaft.contains(x, z) || layout.down_shaft.as_ref().is_some_and(|s| s.contains(x, z))
}

/// Carved floor that belongs to a connecting corridor (not a room, not a shaft).
pub(super) fn cell_is_corridor(layout: &FloorLayout, x: i32, z: i32) -> bool {
    layout.is_carved(x, z) && !cell_in_any_room(layout, x, z) && !cell_in_any_shaft(layout, x, z)
}

/// Number of orthogonal neighbours that are solid rock (uncarved). 0 = open
/// floor, 1 = flush against a wall, ≥2 = a corner nook.
pub(super) fn wall_sides(layout: &FloorLayout, x: i32, z: i32) -> u8 {
    let mut n = 0;
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        if !layout.is_carved(x + dx, z + dz) {
            n += 1;
        }
    }
    n
}

/// Wall a chest backs onto, as the cell delta toward it: the first uncarved
/// neighbour in the client's N, S, W, E order (no wall → the client defaults
/// to backing north).
pub(super) fn chest_back_delta(layout: &FloorLayout, x: i32, z: i32) -> (i32, i32) {
    [(0, -1), (0, 1), (-1, 0), (1, 0)]
        .into_iter()
        .find(|&(dx, dz)| !layout.is_carved(x + dx, z + dz))
        .unwrap_or((0, -1))
}

/// Flanks along the chest's long side.
pub(super) fn flank_cells(x: i32, z: i32, back: (i32, i32)) -> [(i32, i32); 2] {
    match back {
        (0, _) => [(x - 1, z), (x + 1, z)],
        _ => [(x, z - 1), (x, z + 1)],
    }
}

/// Keep the body and its wall-offset front clear of other props.
pub(super) fn chest_clearance_cells(x: i32, z: i32, back: (i32, i32)) -> [(i32, i32); 5] {
    let [left, right] = flank_cells(x, z, back);
    [
        left,
        right,
        (x - back.0, z - back.1),
        (left.0 - back.0, left.1 - back.1),
        (right.0 - back.0, right.1 - back.1),
    ]
}

/// Yaw the client renders a wall-backed prop with, its back on the wall at
/// cell offset `back` (N → 0°, S → 180°, W → 90°, E → 270°).
pub(super) fn wall_yaw(back: (i32, i32)) -> u16 {
    match back {
        (0, -1) => 0,
        (0, 1) => 180,
        (-1, 0) => 90,
        _ => 270,
    }
}

/// Whether `(x, z)` is a sound spot to drop a clutter prop: carved room floor,
/// clear of the stairs/chest/monsters, and not standing in a doorway. The last
/// rule is the whole point of the placement constraints — a prop may hug a wall
/// or sit beside the stair shaft, but must never block a corridor mouth or the
/// landing cell you step through to take the stairs.
fn prop_cell_ok(
    layout: &FloorLayout,
    landings: &[(i32, i32)],
    taken: &[bool],
    x: i32,
    z: i32,
) -> bool {
    if !layout.is_carved(x, z) || cell_in_any_shaft(layout, x, z) || layout.is_lift_lever(x, z) {
        return false;
    }
    if layout.chest == Some((x, z)) || taken[(x + z * GRID) as usize] {
        return false;
    }
    if layout.spawns.iter().any(|s| s.x == x && s.z == z) {
        return false;
    }
    // Don't choke a corridor entrance or a stair-landing approach: reject any
    // cell orthogonally touching a corridor cell or a landing cell. Cells beside
    // the (walled-off) shaft body are fine — "계단 옆쪽에 붙이는 것은 괜찮음".
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let (nx, nz) = (x + dx, z + dz);
        if cell_is_corridor(layout, nx, nz) || landings.contains(&(nx, nz)) {
            return false;
        }
    }
    true
}

/// Cells to keep clear of props: stair and crystal landings and the rows at a
/// lift's ends.
fn collect_landing_cells(layout: &FloorLayout) -> Vec<(i32, i32)> {
    let mut landings: Vec<(i32, i32)> = Vec::new();
    for (lift, _) in layout.lifts() {
        landings.extend(lift.lift_ends());
    }
    for (crystal, _) in layout.crystals() {
        let (x, z) = crystal.crystal_landing_cell();
        landings.extend((0..CRYSTAL_SIZE).map(|i| (x + i, z)));
    }
    if layout.up_shaft.is_stairs() {
        landings.extend((0..SHAFT_W).map(|w| layout.up_shaft.step_cell(SHAFT_LEN - 1, w)));
    }
    if let Some(down) = layout.down_shaft.as_ref().filter(|s| s.is_stairs()) {
        landings.extend((0..SHAFT_W).map(|w| down.step_cell(0, w)));
    }
    landings
}

/// Hang at most one wall torch per room at the centre of its north or east wall,
/// the side chosen at random. Purely cosmetic like [`roll_props`] — the torch
/// sits high on the wall and is never added to the passability grid. It still
/// honours the same clutter placement rules ([`prop_cell_ok`]: clear of the
/// chest/spawns/shafts, never choking a corridor mouth or stair landing, and one
/// prop per cell — `taken` is seeded with the clutter already placed), plus a
/// solid cell on the chosen side to actually mount on. The `rotation` field
/// carries the room-facing yaw the client renders with (north wall → 0°, east
/// wall → 270°). Deterministic: rooms visited in order, exactly one integer draw
/// each (the `as u32` cast keeps wasm and native in lockstep — see `roll_props`).
fn roll_wall_torches(rng: &mut ChaCha8Rng, layout: &FloorLayout) -> Vec<PropSpec> {
    let landings = collect_landing_cells(layout);
    // Seed `taken` with the clutter already placed so a torch never shares a cell.
    let mut taken = taken_by_props(layout);

    let mut torches = Vec::new();
    for room in &layout.rooms {
        // North wall centre: top (−Z) row, mid-width. East wall centre: right
        // (+X) column, mid-depth. A side works only when the cell is a sound prop
        // spot and the cell just outside it is solid (a real wall to hang on).
        let (nx, nz) = (room.x + room.w / 2, room.z);
        let (ex, ez) = (room.x + room.w - 1, room.z + room.d / 2);
        // (valid?, x, z, room-facing yaw) for each candidate wall.
        let sides = [
            (
                !layout.is_carved(nx, nz - 1) && prop_cell_ok(layout, &landings, &taken, nx, nz),
                nx,
                nz,
                0u16,
            ),
            (
                !layout.is_carved(ex + 1, ez) && prop_cell_ok(layout, &landings, &taken, ex, ez),
                ex,
                ez,
                270u16,
            ),
        ];
        // Take the first valid side, north-first or east-first per the coin flip.
        let north_first = rng.gen_range(0..2u32) == 0;
        let pick = if north_first {
            sides.iter().find(|s| s.0)
        } else {
            sides.iter().rev().find(|s| s.0)
        };
        if let Some(&(_, x, z, rotation)) = pick {
            taken[(x + z * GRID) as usize] = true;
            torches.push(PropSpec {
                x,
                z,
                kind: PropKind::TorchWall,
                stack: 1,
                rotation,
            });
        }
    }
    torches
}

/// Cells the layout's props already stand on.
fn taken_by_props(layout: &FloorLayout) -> Vec<bool> {
    let mut taken = vec![false; (GRID * GRID) as usize];
    for (x, z) in layout.props.iter().flat_map(PropSpec::cells) {
        taken[(x + z * GRID) as usize] = true;
    }
    taken
}

/// Places solid props after [`roll_props`] and the torches, keeping each only
/// if every room, the stairs and the chest stay reachable.
pub(super) struct PropPlacer<'a> {
    layout: &'a FloorLayout,
    landings: Vec<(i32, i32)>,
    taken: Vec<bool>,
    cells: Vec<u8>,
    visited: Vec<bool>,
    queue: std::collections::VecDeque<(i32, i32)>,
    pub placed: Vec<PropSpec>,
}

impl<'a> PropPlacer<'a> {
    pub fn new(layout: &'a FloorLayout) -> Self {
        Self {
            layout,
            landings: collect_landing_cells(layout),
            taken: taken_by_props(layout),
            cells: super::floor_passability_cells(layout),
            visited: vec![false; (GRID * GRID) as usize],
            queue: std::collections::VecDeque::new(),
            placed: Vec::new(),
        }
    }

    pub fn fits(&self, spec: &PropSpec) -> bool {
        spec.cells()
            .all(|(x, z)| prop_cell_ok(self.layout, &self.landings, &self.taken, x, z))
    }

    pub fn place(&mut self, spec: PropSpec) -> bool {
        debug_assert!(self.fits(&spec));
        if spec.size() == (1, 1) {
            let i = (spec.x + spec.z * GRID) as usize;
            if sealing_cell_keeps_targets_reachable(self.layout, &self.cells, spec.x, spec.z) {
                self.cells[i] |= super::EDGE_ALL;
                self.taken[i] = true;
                self.placed.push(spec);
                return true;
            }
            let saved = self.cells[i];
            self.cells[i] |= super::EDGE_ALL;
            floor_reachable(self.layout, &self.cells, &mut self.visited, &mut self.queue);
            if !floor_targets_reachable(self.layout, &self.visited) {
                self.cells[i] = saved;
                return false;
            }
            self.taken[i] = true;
            self.placed.push(spec);
            return true;
        }
        let idx: Vec<usize> = spec.cells().map(|(x, z)| (x + z * GRID) as usize).collect();
        let saved: Vec<u8> = idx.iter().map(|&i| self.cells[i]).collect();
        for &i in &idx {
            self.cells[i] |= super::EDGE_ALL;
        }
        floor_reachable(self.layout, &self.cells, &mut self.visited, &mut self.queue);
        if !floor_targets_reachable(self.layout, &self.visited) {
            for (&i, &c) in idx.iter().zip(&saved) {
                self.cells[i] = c;
            }
            return false;
        }
        for i in idx {
            self.taken[i] = true;
        }
        self.placed.push(spec);
        true
    }
}

fn pick_prop_kind(rng: &mut ChaCha8Rng) -> PropKind {
    // Barrels and crates are the common dungeon clutter; chests are the rare
    // find. Weighted 5 : 4 : 2 over a draw of 11.
    match rng.gen_range(0..11) {
        0..=4 => PropKind::Barrel,
        5..=8 => PropKind::Crate,
        _ => PropKind::Chest,
    }
}

/// Place solid clutter deterministically without blocking routes or chest clearance.
fn roll_props(rng: &mut ChaCha8Rng, layout: &FloorLayout) -> Vec<PropSpec> {
    // Landing cells (this floor's own up-shaft exit row + the down-shaft entry
    // row): the spots a prop in front of would wall off the stairs.
    let landings = collect_landing_cells(layout);

    let mut taken = vec![false; (GRID * GRID) as usize];
    // The treasure chest faces south.
    if let Some((cx, cz)) = layout.chest {
        for (fx, fz) in chest_clearance_cells(cx, cz, (0, -1)) {
            if layout.is_carved(fx, fz) {
                taken[(fx + fz * GRID) as usize] = true;
            }
        }
    }
    let mut props = Vec::new();
    // Base passability for the connectivity backstop. `layout.props` is empty at
    // this point, so this has no prop seals yet; we add each kept prop's seal as
    // we commit it and test a tentative seal before committing. The BFS buffers
    // are allocated once and reused across every tentative check.
    let mut cells = super::floor_passability_cells(layout);
    let mut visited = vec![false; (GRID * GRID) as usize];
    let mut queue = std::collections::VecDeque::new();

    for room in &layout.rooms {
        if rng.gen_range(0..100) < EMPTY_ROOM_PCT {
            continue;
        }

        // Partition the room's eligible cells into corner nooks and plain wall
        // cells (row-major scan keeps the order stable across builds).
        let mut corners: Vec<(i32, i32)> = Vec::new();
        let mut edges: Vec<(i32, i32)> = Vec::new();
        for z in room.z..room.z + room.d {
            for x in room.x..room.x + room.w {
                if !prop_cell_ok(layout, &landings, &taken, x, z) {
                    continue;
                }
                match wall_sides(layout, x, z) {
                    n if n >= 2 => corners.push((x, z)),
                    1 => edges.push((x, z)),
                    _ => {}
                }
            }
        }
        if corners.is_empty() && edges.is_empty() {
            continue;
        }

        let target = rng.gen_range(PROPS_PER_ROOM);
        for _ in 0..target {
            // Prefer a corner; fall back to a wall cell (and vice-versa when one
            // pool runs dry).
            let from_corner = if corners.is_empty() {
                false
            } else if edges.is_empty() {
                true
            } else {
                rng.gen_range(0..100) < CORNER_BIAS
            };
            let pool = if from_corner {
                &mut corners
            } else {
                &mut edges
            };
            if pool.is_empty() {
                break;
            }
            let (x, z) = pool.swap_remove(pick_index(rng, pool.len()));
            let idx = (x + z * GRID) as usize;
            taken[idx] = true;

            let saved = cells[idx];
            if !sealing_cell_keeps_targets_reachable(layout, &cells, x, z) {
                cells[idx] |= super::EDGE_ALL;
                floor_reachable(layout, &cells, &mut visited, &mut queue);
                if !floor_targets_reachable(layout, &visited) {
                    cells[idx] = saved;
                    continue;
                }
            } else {
                cells[idx] |= super::EDGE_ALL;
            }

            // Reserve the chest's flanks and front, or fall back to a crate.
            let mut kind = pick_prop_kind(rng);
            let mut chest_back = None;
            if kind == PropKind::Chest {
                let back = chest_back_delta(layout, x, z);
                let clearance = chest_clearance_cells(x, z, back);
                let front = (x - back.0, z - back.1);
                if clearance
                    .iter()
                    .any(|&(fx, fz)| taken[(fx + fz * GRID) as usize])
                    || cell_in_any_shaft(layout, front.0, front.1)
                {
                    kind = PropKind::Crate;
                } else {
                    for (fx, fz) in clearance {
                        taken[(fx + fz * GRID) as usize] = true;
                        corners.retain(|&c| c != (fx, fz));
                        edges.retain(|&c| c != (fx, fz));
                    }
                    chest_back = Some(back);
                }
            }
            let stack = if kind != PropKind::Chest && rng.gen_range(0..100) < PROP_STACK_PCT {
                2
            } else {
                1
            };
            // Chests carry their back-wall yaw (like torches) so the client
            // never re-derives the wall pick; the draw still happens to keep
            // the stream layout-independent.
            let mut rotation = rng.gen_range(0..360) as u16;
            if let Some(back) = chest_back {
                rotation = wall_yaw(back);
            }
            props.push(PropSpec {
                x,
                z,
                kind,
                stack,
                rotation,
            });
        }
    }

    props
}

/// Guaranteed-valid degenerate layout: one large room wrapping the up
/// shaft (clamped to the grid), with the down shaft placed by
/// deterministic scan. Only reached if `FLOOR_ATTEMPTS` randomized
/// layouts all failed validation, which should be vanishingly rare.
fn fallback_floor(
    rng: &mut ChaCha8Rng,
    depth: u8,
    is_last: bool,
    up_shaft: StairShaft,
    table: &[SpawnEntry],
) -> FloorLayout {
    let r = up_shaft.rect();
    let x0 = (r.x - 8).max(1);
    let z0 = (r.z - 8).max(1);
    let x1 = (r.x + r.w + 8).min(GRID - 1);
    let z1 = (r.z + r.d + 8).min(GRID - 1);
    let room = Room {
        x: x0,
        z: z0,
        w: x1 - x0,
        d: z1 - z0,
    };

    let down_shaft = if is_last {
        None
    } else {
        let up_zone = r.expanded(1);
        let mut found = None;
        'scan: for z in room.z + 1..room.z + room.d - 1 - SHAFT_LEN {
            for x in room.x + 1..room.x + room.w - 1 - SHAFT_W {
                let cand = StairShaft {
                    x,
                    z,
                    along_z: true,
                    reversed: false,
                    lift: false,
                    crystal: false,
                };
                if !cand.rect().expanded(1).intersects(&up_zone) {
                    found = Some(cand);
                    break 'scan;
                }
            }
        }
        // The wrap room is ≥17 cells on each axis around the shaft, so a
        // slot virtually always exists; if not, this floor promotes
        // itself to the final floor (generate_dungeon stops descending).
        found
    };

    let mut carved = vec![false; (GRID * GRID) as usize];
    carve_rect(&mut carved, &room);
    carve_rect(&mut carved, &up_shaft.rect());
    if let Some(ref down) = down_shaft {
        carve_rect(&mut carved, &down.rect());
    }

    let in_shaft = |x: i32, z: i32| {
        up_shaft.contains(x, z) || down_shaft.as_ref().is_some_and(|s| s.contains(x, z))
    };
    let chest = if is_last || down_shaft.is_none() {
        let (cx, cz) = room.center();

        [
            (cx, cz),
            (room.x + 2, room.z + 2),
            (room.x + room.w - 3, room.z + 2),
            (room.x + 2, room.z + room.d - 3),
            (room.x + room.w - 3, room.z + room.d - 3),
        ]
        .into_iter()
        .find(|&(x, z)| !in_shaft(x, z))
    } else {
        None
    };

    let mut layout = FloorLayout {
        depth,
        rooms: vec![room],
        carved,
        up_shaft,
        down_shaft,
        chest,
        spawns: Vec::new(),
        props: Vec::new(),
        doorways: Vec::new(),
        pillars: Vec::new(),
    };
    layout.spawns = roll_spawns(rng, &layout, table, 0);
    layout.props = roll_props(rng, &layout);
    layout.props.extend(roll_wall_torches(rng, &layout));
    layout
}

#[cfg(test)]
mod fast_reachability_tests {
    use super::*;

    #[test]
    fn local_ring_check_never_false_positives() {
        let styles = [
            LayoutStyle::Rooms,
            LayoutStyle::Mine,
            LayoutStyle::Temple,
            LayoutStyle::Crystal,
        ];
        let mut visited = vec![false; (GRID * GRID) as usize];
        let mut queue = std::collections::VecDeque::new();
        for style in styles {
            let floors = generate_dungeon_with(7, 7, Some(3), BOSS_MONSTER_TYPE, None, "", style);
            for layout in &floors {
                let mut cells = super::super::floor_passability_cells(layout);
                for z in 1..GRID - 1 {
                    for x in 1..GRID - 1 {
                        let idx = (x + z * GRID) as usize;
                        if !layout.carved[idx]
                            || !sealing_cell_keeps_targets_reachable(layout, &cells, x, z)
                        {
                            continue;
                        }
                        let saved = cells[idx];
                        cells[idx] |= super::super::EDGE_ALL;
                        floor_reachable(layout, &cells, &mut visited, &mut queue);
                        assert!(
                            floor_targets_reachable(layout, &visited),
                            "style={style:?} depth={} cell=({x}, {z}) disconnected floor",
                            layout.depth
                        );
                        cells[idx] = saved;
                    }
                }
            }
        }
    }
}
