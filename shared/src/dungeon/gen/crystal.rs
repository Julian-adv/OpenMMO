//! Crystal cave floors: six wide rooms on a 3×3 board, each joined to the
//! next by a short passage. Every room but the arrival one is packed with
//! monsters, and the way down is a crystal in the last room.

use rand::Rng;
use rand_chacha::ChaCha8Rng;

use super::{cell_in_any_shaft, finish_floor, pick_index, route_chain, FloorPlan, PropPlacer, Way};
use crate::dungeon::{FloorLayout, PropKind, PropSpec, Room, SpawnEntry, SpawnSpec, StairShaft};

pub(super) const FLOOR_ATTEMPTS: u32 = 100;
const ROOMS: usize = 6;
const BOARD: i32 = 3;
const SLOT: i32 = 26;
/// Rock kept between a room and the edge of its slot.
const SLOT_MARGIN: i32 = 2;
const ROOM_MIN: i32 = 18;
const ROOM_MAX: i32 = SLOT - 2 * SLOT_MARGIN;
/// Floor between a crystal and the walls of its room.
pub(super) const CRYSTAL_MARGIN: i32 = 3;
pub(in crate::dungeon) const MOBS_PER_ROOM: usize = 10;
/// Monsters stand at least this far apart and from a crystal.
const MOB_GAP: i32 = 2;
const CLUSTERS_PER_ROOM: i32 = 7;

pub(super) fn try_generate_floor(
    rng: &mut ChaCha8Rng,
    depth: u8,
    is_last: bool,
    up_shaft: StairShaft,
    table: &[SpawnEntry],
) -> Option<FloorLayout> {
    let arrival = up_shaft.rect();
    let slot_of = |at: i32| ((at - 1) / SLOT).clamp(0, BOARD - 1);
    let (cx, cz) = arrival.center();
    let mut slots = vec![(slot_of(cx), slot_of(cz))];
    while slots.len() < ROOMS {
        let (sx, sz) = slots[slots.len() - 1];
        let free: Vec<(i32, i32)> = [(0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .map(|(dx, dz)| (sx + dx, sz + dz))
            .filter(|s| (0..BOARD).contains(&s.0) && (0..BOARD).contains(&s.1))
            .filter(|s| !slots.contains(s))
            .collect();
        if free.is_empty() {
            return None;
        }
        slots.push(free[pick_index(rng, free.len())]);
    }

    let margin = if up_shaft.crystal { CRYSTAL_MARGIN } else { 1 };
    let mut rooms = Vec::with_capacity(ROOMS);
    for (i, &(sx, sz)) in slots.iter().enumerate() {
        let (w, d) = (
            rng.gen_range(ROOM_MIN..=ROOM_MAX),
            rng.gen_range(ROOM_MIN..=ROOM_MAX),
        );
        // `hold` is the span along one axis the arrival room must cover.
        let mut place = |slot: i32, size: i32, hold: (i32, i32)| {
            let start = 1 + slot * SLOT;
            let (mut lo, mut hi) = (start + SLOT_MARGIN, start + SLOT - SLOT_MARGIN - size);
            if i == 0 {
                lo = lo.max(hold.0 + hold.1 + margin - size);
                hi = hi.min(hold.0 - margin);
            }
            super::range_pick(rng, lo, hi)
        };
        let x = place(sx, w, (arrival.x, arrival.w))?;
        let z = place(sz, d, (arrival.z, arrival.d))?;
        rooms.push(Room { x, z, w, d });
    }

    let corridors = route_chain(depth, &rooms)?;
    let plan = FloorPlan {
        rooms,
        corridors,
        end_room: ROOMS - 1,
        down_along_z: true,
        way_down: Way::Crystal,
        extra_spawns: 0,
        max_mouths: None,
        pillars: Vec::new(),
        doorways: Vec::new(),
    };
    let mut layout = finish_floor(rng, depth, is_last, up_shaft, table, plan)?;
    layout.props.clear();
    layout.props = roll_clusters(rng, &layout);
    layout.spawns.retain(|s| s.is_boss);
    let mobs = roll_mobs(rng, &layout, table);
    layout.spawns.extend(mobs);
    Some(layout)
}

/// Crystal clusters along the walls.
fn roll_clusters(rng: &mut ChaCha8Rng, layout: &FloorLayout) -> Vec<PropSpec> {
    let mut placer = PropPlacer::new(layout);
    for room in &layout.rooms {
        let (right, bottom) = (room.x + room.w - 2, room.z + room.d - 2);
        for _ in 0..CLUSTERS_PER_ROOM {
            let (x, z) = match rng.gen_range(0..4) {
                0 => (rng.gen_range(room.x..=right), room.z),
                1 => (rng.gen_range(room.x..=right), bottom),
                2 => (room.x, rng.gen_range(room.z..=bottom)),
                _ => (right, rng.gen_range(room.z..=bottom)),
            };
            let spec = PropSpec {
                x,
                z,
                kind: PropKind::CaveCrystal,
                stack: 1,
                rotation: rng.gen_range(0..360u32) as u16,
            };
            if placer.fits(&spec) {
                placer.place(spec);
            }
        }
    }
    placer.placed
}

fn roll_mobs(rng: &mut ChaCha8Rng, layout: &FloorLayout, table: &[SpawnEntry]) -> Vec<SpawnSpec> {
    let total: u32 = table.iter().map(|e| e.weight).sum();
    if total == 0 {
        return Vec::new();
    }
    let crystals: Vec<Room> = layout.crystals().map(|(s, _)| s.rect()).collect();
    let mut mobs = Vec::new();
    for room in &layout.rooms[1..] {
        let inner = room.expanded(-1);
        let mut cells: Vec<(i32, i32)> = (inner.z..inner.z + inner.d)
            .flat_map(|z| (inner.x..inner.x + inner.w).map(move |x| (x, z)))
            .filter(|&(x, z)| {
                layout.is_carved(x, z)
                    && !cell_in_any_shaft(layout, x, z)
                    && !layout.has_solid_prop(x, z)
                    && layout.chest != Some((x, z))
                    && !crystals.iter().any(|c| c.expanded(MOB_GAP).contains(x, z))
            })
            .collect();
        for _ in 0..MOBS_PER_ROOM {
            if cells.is_empty() {
                break;
            }
            let (x, z) = cells[pick_index(rng, cells.len())];
            cells.retain(|c| (c.0 - x).abs().max((c.1 - z).abs()) >= MOB_GAP);
            let entry = super::pick_entry(rng, table, total);
            mobs.push(SpawnSpec {
                x,
                z,
                monster_type: entry.monster_type.clone(),
                is_boss: false,
                aggressive: entry.aggressive,
            });
        }
    }
    mobs
}
