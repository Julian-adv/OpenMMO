//! Collision of the decorated yards around dungeon entrances. `yards.json` is
//! generated from the client's decor layout by `dungeon-yard-obstacles.test.ts`.

use std::collections::HashMap;
use std::sync::LazyLock;

use super::{
    dungeon_cache_key, dungeon_origin, entrance, seal_segs, DungeonEntranceDef,
    DUNGEON_WALL_HEIGHT, GRID,
};
use crate::furniture::{footprint_cells, OccupancyRect};
use crate::pathfinding::{
    build_furniture_passability, FurniturePiece, PassabilityCache, RuntimeFloorGrid,
    RuntimePassability,
};

#[derive(serde::Deserialize)]
struct Solid {
    x: f32,
    z: f32,
    rotation: f32,
    #[serde(flatten)]
    rect: OccupancyRect,
}

/// Positions are in dungeon-grid cells.
#[derive(serde::Deserialize)]
struct Yard {
    /// Axis-aligned `[min_x, min_z, max_x, max_z]` lines.
    fences: Vec<[i32; 4]>,
    solids: Vec<Solid>,
}

static YARDS: LazyLock<HashMap<String, Yard>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("yards.json")).expect("yards.json is malformed")
});

fn solids_key(entrance_id: &str) -> String {
    format!("{}:yard", dungeon_cache_key(entrance_id))
}

fn fence_key(entrance_id: &str) -> String {
    format!("{}:yard-fence", dungeon_cache_key(entrance_id))
}

/// Insert a dungeon's entry along with its entrance yard, if it has one.
/// Redrawing the maze replaces only the dungeon entry.
pub fn register_passability(
    cache: &mut PassabilityCache,
    entrance_id: &str,
    dungeon: RuntimePassability,
) {
    cache.insert(dungeon_cache_key(entrance_id), dungeon);
    let (Some(def), Some(yard)) = (entrance(entrance_id), YARDS.get(entrance_id)) else {
        return;
    };
    if let Some(solids) = solids_passability(def, yard) {
        cache.insert(solids_key(entrance_id), solids);
    }
    cache.insert(fence_key(entrance_id), fence_passability(def, yard));
}

pub fn unregister_passability(cache: &mut PassabilityCache, entrance_id: &str) {
    cache.remove(&dungeon_cache_key(entrance_id));
    cache.remove(&solids_key(entrance_id));
    cache.remove(&fence_key(entrance_id));
}

/// World cells of every solid, minus the stairs, which run on under the yard
/// on this same floor level.
fn solid_cells(def: &DungeonEntranceDef, yard: &Yard) -> Vec<(i32, i32)> {
    let (ox, oz) = dungeon_origin(def.x, def.z);
    yard.solids
        .iter()
        .flat_map(|solid| footprint_cells(&solid.rect, solid.x, solid.z, solid.rotation))
        .filter(|&(x, z)| !def.entrance_shaft.contains(x, z))
        .map(|(x, z)| (ox as i32 + x, oz as i32 + z))
        .collect()
}

fn solids_passability(def: &DungeonEntranceDef, yard: &Yard) -> Option<RuntimePassability> {
    build_furniture_passability(&[FurniturePiece {
        cells: solid_cells(def, yard),
        floor_level: 0,
        y_base: def.y,
        wall_height: DUNGEON_WALL_HEIGHT,
    }])
}

fn fence_passability(def: &DungeonEntranceDef, yard: &Yard) -> RuntimePassability {
    let (ox, oz) = dungeon_origin(def.x, def.z);
    let mut cells = vec![0u8; (GRID * GRID) as usize];
    seal_segs(&mut cells, &yard.fences);
    RuntimePassability {
        house_origin_x: ox,
        house_origin_z: oz,
        min_x: ox,
        max_x: ox + GRID as f32,
        min_z: oz,
        max_z: oz + GRID as f32,
        floors: vec![RuntimeFloorGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: GRID as u8,
            depth: GRID as u8,
            y_base: def.y,
            wall_height: DUNGEON_WALL_HEIGHT,
            cells,
        }],
        stairwells: Vec::new(),
        yields_to_trapped_mover: false,
        allows_projectiles: true,
        is_ground: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dungeon::{
        cell_center, dungeon_passability, generate_dungeon_for, passability_floor_for_depth,
        DUNGEON_PATH_MAX_NODES,
    };
    use crate::pathfinding::{
        find_and_smooth_path, is_cardinal_move_blocked, is_cell_sealed, DIRS,
    };
    use std::collections::HashSet;

    fn yards(
    ) -> impl Iterator<Item = (&'static DungeonEntranceDef, &'static Yard, PassabilityCache)> {
        assert!(YARDS.contains_key("blackvein_mine"));
        YARDS.iter().map(|(id, yard)| {
            let def = entrance(id).unwrap();
            let mut cache = PassabilityCache::new();
            let dungeon = dungeon_passability(&def.position(), &generate_dungeon_for(id));
            register_passability(&mut cache, id, dungeon);
            (def, yard, cache)
        })
    }

    /// Whether the surface joins two grid cells without entering `shut`.
    fn joined(
        cache: &PassabilityCache,
        def: &DungeonEntranceDef,
        from: (i32, i32),
        to: (i32, i32),
        shut: &[(i32, i32)],
    ) -> bool {
        let (ox, oz) = dungeon_origin(def.x, def.z);
        let mut seen = HashSet::from([from]);
        let mut stack = vec![from];
        while let Some((x, z)) = stack.pop() {
            for (dx, dz) in DIRS {
                let next = (x + dx, z + dz);
                if (0..GRID).contains(&next.0)
                    && (0..GRID).contains(&next.1)
                    && !shut.contains(&next)
                    && !is_cardinal_move_blocked(cache, ox as i32 + x, oz as i32 + z, dx, dz, 0)
                    && seen.insert(next)
                {
                    stack.push(next);
                }
            }
        }
        seen.contains(&to)
    }

    #[test]
    fn yards_are_entered_only_through_the_gate() {
        for (def, yard, cache) in yards() {
            let bound = |i: usize| yard.fences.iter().map(move |f| f[i]);
            let xs = bound(0).min().unwrap()..bound(2).max().unwrap();
            let zs = bound(1).min().unwrap()..bound(3).max().unwrap();
            // The row of cells just inside the gate line.
            let gate = (0..)
                .map(|i| [-2, -1, 0, 1, 2, 3].map(|w| def.entrance_shaft.step_cell(-i, w)))
                .take_while(|row| xs.contains(&row[2].0) && zs.contains(&row[2].1))
                .last()
                .unwrap();
            let landing = def.entrance_shaft.step_cell(0, 0);
            assert!(joined(&cache, def, landing, (0, 0), &[]), "{}", def.id);
            assert!(!joined(&cache, def, landing, (0, 0), &gate), "{}", def.id);
        }
    }

    #[test]
    fn stairs_stay_reachable_both_ways() {
        for (def, _, cache) in yards() {
            let below = passability_floor_for_depth(1);
            let out = cell_center(&def.position(), 0, (5, 5));
            let down = cell_center(&def.position(), 1, def.entrance_shaft.exit_cell());
            for (a, af, b, bf) in [(&out, 0, &down, below), (&down, below, &out, 0)] {
                let path = find_and_smooth_path(
                    a.x,
                    a.z,
                    af,
                    b.x,
                    b.z,
                    bf,
                    &cache,
                    DUNGEON_PATH_MAX_NODES,
                );
                assert!(path.found, "{}: stairs cut off", def.id);
            }
        }
    }

    #[test]
    fn solids_block_until_unregistered() {
        for (def, yard, mut cache) in yards() {
            let cells = solid_cells(def, yard);
            assert!(cells.iter().all(|&(x, z)| {
                is_cell_sealed(&cache, x as f32 + 0.5, z as f32 + 0.5, 0, Some(def.y))
            }));
            unregister_passability(&mut cache, &def.id);
            assert!(cache.is_empty());
        }
    }
}
