//! Server-side passability cache: the same shared `PassabilityCache` the
//! browser (wasm) and agent-client build, fed from the server's own data
//! (housing files, region objects, dungeon layouts). `tick_player_movement`
//! checks untrusted simulated steps against it so players can't walk
//! through walls. Dungeon interior doors seal their corridor mouth while
//! shut — `interior_doors` derives the same door list (and ids) the client
//! renders, and every toggle rebuilds the floor's cells.

use crate::terrain::io::TerrainIO;
use onlinerpg_shared::dungeon::{generate_dungeon_variant, register_passability, set_floor_cells};
use onlinerpg_shared::furniture::{self, FurniturePlacement};
use onlinerpg_shared::housing::{HouseData, MAX_FLOOR_LEVEL};
use onlinerpg_shared::pathfinding;
use onlinerpg_shared::pathfinding::{dungeon_floor_cells, dungeon_passability_with_doorways};
use onlinerpg_shared::{WORLD_MAX_X, WORLD_MIN_X, WORLD_WIDTH_X};
use onlinerpg_terrain::coords::{tile_to_region, world_to_tile};
use serde::Deserialize;
use std::borrow::Cow;
use std::collections::HashMap;
use tracing::{info, warn};

/// Region object file shape (`data/terrain/objects/r{rx}_{rz}.json`).
#[derive(Deserialize)]
struct RegionObjects {
    #[serde(default)]
    placements: Vec<FurniturePlacement>,
}

/// Query a short local movement sweep on both representations of the wrapped
/// X seam. The player's stored position is canonical, while a seam-crossing
/// step is deliberately left unwrapped so it remains a short segment. Shifting
/// that segment by one world width lets it see passability near the destination
/// edge as well as the source edge.
///
/// See `pathfinding::blocking_entry_for_mover` for why a sealed-in player is
/// let out.
pub(super) fn wrapped_block_info<'a>(
    cache: &'a pathfinding::PassabilityCache,
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    y: f32,
) -> Option<pathfinding::BlockInfo<'a>> {
    let on_stairs = floor_level <= onlinerpg_shared::housing::MAX_FLOOR_LEVEL
        && (pathfinding::in_stairwell_span(cache, from_x, from_z, y)
            || pathfinding::in_stairwell_span(cache, to_x, to_z, y));
    let (dx, dz) = (to_x - from_x, to_z - from_z);
    let steps = if on_stairs {
        // A server tick can rise above furniture before crossing its cell edge.
        (dx.hypot(dz) / 0.1).ceil().max(1.0) as usize
    } else {
        1
    };
    let (mut x, mut z) = (from_x, from_z);
    for i in 1..=steps {
        let t = i as f32 / steps as f32;
        let (next_x, next_z) = (from_x + dx * t, from_z + dz * t);
        let step_y = collision_y(cache, x, z, next_x, next_z, floor_level, y);
        if let Some(info) = wrapped_block_info_at(cache, x, z, next_x, next_z, floor_level, step_y)
        {
            return Some(info);
        }
        (x, z) = (next_x, next_z);
    }
    None
}

/// Derive collision height from the floor or stair ramp; retain Y off-grid.
fn collision_y(
    cache: &pathfinding::PassabilityCache,
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    reported: f32,
) -> f32 {
    let Some(floor_y) =
        pathfinding::supporting_floor_y(cache, from_x, from_z, to_x, to_z, floor_level, reported)
    else {
        return reported;
    };
    if pathfinding::in_stairwell_span(cache, from_x, from_z, reported) {
        return pathfinding::storey_ground_y(cache, floor_level, from_x, from_z, reported)
            .unwrap_or(reported);
    }
    floor_y
}

fn query_wrapped_seam<T>(
    from_x: f32,
    to_x: f32,
    mut query: impl FnMut(f32, f32) -> Option<T>,
) -> Option<T> {
    if let Some(hit) = query(from_x, to_x) {
        return Some(hit);
    }
    let seam_offset = if to_x >= WORLD_MAX_X {
        -WORLD_WIDTH_X
    } else if to_x < WORLD_MIN_X {
        WORLD_WIDTH_X
    } else {
        return None;
    };
    query(from_x + seam_offset, to_x + seam_offset)
}

/// Check both seam representations at the sampled collision height.
fn wrapped_block_info_at<'a>(
    cache: &'a pathfinding::PassabilityCache,
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    y: f32,
) -> Option<pathfinding::BlockInfo<'a>> {
    query_wrapped_seam(from_x, to_x, |fx, tx| {
        pathfinding::blocking_entry_for_mover(cache, fx, from_z, tx, to_z, floor_level, Some(y))
    })
}

fn wrapped_non_yielding_blocked(
    cache: &pathfinding::PassabilityCache,
    from_x: f32,
    from_z: f32,
    to_x: f32,
    to_z: f32,
    floor_level: u8,
    y: f32,
) -> bool {
    query_wrapped_seam(from_x, to_x, |fx, tx| {
        pathfinding::is_movement_blocked_by_non_yielding(
            cache,
            fx,
            from_z,
            tx,
            to_z,
            floor_level,
            Some(y),
        )
        .then_some(())
    })
    .is_some()
}

fn cell_open_at(cache: &pathfinding::PassabilityCache, x: f32, z: f32, floor: u8, y: f32) -> bool {
    !pathfinding::is_cell_sealed(cache, x, z, floor, Some(y))
        && !pathfinding::is_circle_blocked_on_floor(
            cache,
            x,
            z,
            onlinerpg_shared::occupancy::BODY_RADIUS_M,
            floor,
            Some(y),
        )
}

/// Cache floor index for a player, derived from the server's own position
/// rather than the floor the client reported.
///
/// Underground and in a house the position is server-owned in all three axes
/// (floor changes only on stairs, Y from the storey's own height — see
/// `surface_ground_y`), so this agrees with the validated floor.
pub(super) fn authoritative_floor(
    cache: &pathfinding::PassabilityCache,
    position: &crate::types::Position,
) -> u8 {
    pathfinding::get_floor_at_position(cache, position.x, position.z, position.y)
}

/// Above ground only: depth changes belong to the stair shafts.
pub(super) fn storey_at(
    cache: &pathfinding::PassabilityCache,
    position: &crate::types::Position,
) -> i8 {
    match authoritative_floor(cache, position) {
        floor if floor <= MAX_FLOOR_LEVEL => floor as i8,
        _ => 0,
    }
}

impl super::GameState {
    pub(super) fn house_floor_y_base(
        &self,
        house: &HouseData,
        position: &crate::types::Position,
        floor_level: u8,
    ) -> Option<f32> {
        self.passability_read()
            .get(&house.id)?
            .floors
            .iter()
            .find_map(|grid| {
                let x = onlinerpg_shared::shortest_world_delta_x(house.origin.x, position.x)
                    - grid.origin_x as f32;
                let z = position.z - house.origin.z - grid.origin_z as f32;
                (grid.floor_level == floor_level
                    && x >= 0.0
                    && x < grid.width as f32
                    && z >= 0.0
                    && z < grid.depth as f32)
                    .then_some(grid.y_base)
            })
    }

    async fn dungeon_entrance_ground_y(&self, x: f32, z: f32) -> Option<f32> {
        let entrance = self.dungeon_defs.entrance_at(x, z)?;
        let dungeons = self.dungeons.read().await;
        dungeons.get(&entrance.id).and_then(|rt| {
            onlinerpg_shared::dungeon::ground_y_for_floor(
                &entrance.position(),
                &rt.layouts,
                0,
                x,
                z,
            )
        })
    }

    pub(super) async fn open_ground_y(&self, x: f32, z: f32, terrain_y: f32) -> f32 {
        if let Some(y) = self.dungeon_entrance_ground_y(x, z).await {
            return y;
        }
        let wx = onlinerpg_shared::wrap_world_x(x);
        bridge_deck_y(&self.bridge_decks_read(), wx, z, terrain_y).unwrap_or(terrain_y)
    }

    /// Authoritative ground or floating surface Y. `ref_y` selects stacked
    /// bridge decks; unknown terrain or storeys retain the reported Y.
    pub async fn surface_ground_y(
        &self,
        floor: u8,
        to: &crate::types::Position,
        ref_y: f32,
        mount: Option<onlinerpg_shared::mount::MountKind>,
    ) -> f32 {
        if floor == 0 {
            if mount.is_some_and(onlinerpg_shared::mount::MountKind::floats) {
                let wx = onlinerpg_shared::wrap_world_x(to.x);
                if let Some((bed, depth)) = self.ground_and_depth_at(wx, to.z).await {
                    if depth > 0.0 {
                        return bed + depth;
                    }
                }
            }
            if let Some(y) = self.dungeon_entrance_ground_y(to.x, to.z).await {
                return y;
            }
        }
        let storey_y = {
            let cache = self.passability_read();
            pathfinding::storey_ground_y(&cache, floor, to.x, to.z, to.y)
        };
        if let Some(y) = storey_y {
            return y;
        }
        if floor != 0 {
            return to.y;
        }
        let wx = onlinerpg_shared::wrap_world_x(to.x);
        if let Some(y) = bridge_deck_y(&self.bridge_decks_read(), wx, to.z, ref_y) {
            return y;
        }
        self.height_sampler
            .sample_height(wx, to.z)
            .await
            .unwrap_or(to.y)
    }

    pub(crate) fn has_surface_floor(&self, floor: u8, position: &crate::types::Position) -> bool {
        pathfinding::get_floor_y_base(&self.passability_read(), position.x, position.z, floor)
            .is_some()
    }

    pub(crate) async fn escape_furniture_position(
        &self,
        position: crate::types::Position,
        floor_level: i8,
    ) -> Option<crate::types::Position> {
        const MAX_RADIUS: i32 = 3;
        const GRID: usize = (MAX_RADIUS * 2 + 1) as usize;
        const MAX_STEP_RISE_M: f32 = 0.75;

        if floor_level < 0 || !position.is_finite() {
            return None;
        }
        let floor = floor_level as u8;
        let wx0 = onlinerpg_shared::wrap_world_x(position.x);
        let mut candidates: Vec<(u8, f32, f32, f32)> = Vec::new();
        {
            let cache = self.passability_read();
            if !pathfinding::is_cell_under_furniture(
                &cache,
                wx0,
                position.z,
                floor,
                Some(position.y),
            ) {
                return None;
            }
            let sx = wx0.floor() as i32;
            let sz = position.z.floor() as i32;
            let mut visited = [false; GRID * GRID];
            let mut queue = std::collections::VecDeque::with_capacity(GRID * GRID);
            visited[(MAX_RADIUS as usize) + (MAX_RADIUS as usize) * GRID] = true;
            queue.push_back((0i32, 0i32, 0u8));

            while let Some((dx, dz, dist)) = queue.pop_front() {
                let from_x = onlinerpg_shared::wrap_world_x((sx + dx) as f32 + 0.5);
                let from_z = (sz + dz) as f32 + 0.5;
                for &(step_x, step_z) in &pathfinding::DIRS {
                    let ndx = dx + step_x;
                    let ndz = dz + step_z;
                    let idx = (ndx + MAX_RADIUS) as usize + (ndz + MAX_RADIUS) as usize * GRID;
                    if visited[idx] {
                        continue;
                    }
                    let to_x = from_x + step_x as f32;
                    let to_z = from_z + step_z as f32;
                    if wrapped_non_yielding_blocked(
                        &cache, from_x, from_z, to_x, to_z, floor, position.y,
                    ) {
                        continue;
                    }
                    let wx = onlinerpg_shared::wrap_world_x(to_x);
                    if floor > 0
                        && pathfinding::storey_ground_y(&cache, floor, wx, to_z, position.y)
                            .is_none()
                    {
                        continue;
                    }
                    visited[idx] = true;
                    let ndist = dist + 1;
                    if cell_open_at(&cache, wx, to_z, floor, position.y) {
                        let dist_sq = onlinerpg_shared::shortest_world_delta_x(wx0, wx).powi(2)
                            + (to_z - position.z).powi(2);
                        candidates.push((ndist, dist_sq, wx, to_z));
                    }
                    if (ndist as i32) < MAX_RADIUS {
                        queue.push_back((ndx, ndz, ndist));
                    }
                }
            }
        }

        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        for (_, _, x, z) in candidates {
            let mut candidate = crate::types::Position {
                x,
                y: position.y,
                z,
            };
            candidate.y = self
                .surface_ground_y(floor, &candidate, position.y, None)
                .await;
            if !candidate.y.is_finite() || (candidate.y - position.y).abs() > MAX_STEP_RISE_M {
                continue;
            }
            let on_building = {
                let cache = self.passability_read();
                if !cell_open_at(&cache, x, z, floor, candidate.y) {
                    continue;
                }
                if floor == 0 && too_steep(&cache, &self.bridge_decks, floor, &position, &candidate)
                {
                    continue;
                }
                pathfinding::is_on_building_floor(&cache, x, z, floor)
            };
            if floor == 0 && !on_building {
                if let Some((_, depth)) = self.ground_and_depth_at(x, z).await {
                    if depth > 0.1 {
                        continue;
                    }
                }
            }
            return Some(candidate);
        }
        None
    }

    pub(super) fn passability_read(&self) -> super::passability_snapshot::Read<'_> {
        self.passability.read()
    }

    pub(super) fn passability_write(&self) -> super::passability_snapshot::Write<'_> {
        self.passability.write()
    }

    /// Build the boot-time cache: every house, every region's solid
    /// furniture and every dungeon layout. Read failures propagate — an entry
    /// silently missing from this cache is a wall players can walk through.
    pub async fn init_passability(&self, terrain_io: &TerrainIO) -> std::io::Result<()> {
        let houses = self.housing_io.read_all_houses().await?;
        for house in &houses {
            self.passability_add_house(house).await;
        }
        self.load_field_boss_sites().await;
        self.load_seasonal_props().await;
        let regions = self.load_region_furniture(terrain_io).await?;
        let mut dungeons = 0usize;
        for def in self.dungeon_defs.all() {
            let layouts = generate_dungeon_variant(&def.id, self.dungeon_variant(&def.id));
            self.interest_lock()
                .seed_dungeon(&def.id, &def.position(), &layouts);
            let rp = dungeon_passability_with_doorways(&def.position(), &layouts);
            register_passability(&mut self.passability_write(), &def.id, rp);
            dungeons += 1;
        }
        // Counts are cache entries, not files scanned: most region files hold
        // only decorative objects and seal nothing.
        let snapshot = self.passability.snapshot();
        let cells: usize = snapshot
            .values()
            .flat_map(|entry| &entry.floors)
            .map(|floor| floor.cells.len())
            .sum();
        let started = std::time::Instant::now();
        drop((*snapshot).clone());
        info!(
            "Passability cache ready: {} entries ({} houses, {} furniture regions, {} dungeons), {} cells, full copy {} us",
            houses.len() + regions + dungeons,
            houses.len(),
            regions,
            dungeons,
            cells,
            started.elapsed().as_micros()
        );
        Ok(())
    }

    async fn load_region_furniture(&self, terrain_io: &TerrainIO) -> std::io::Result<usize> {
        let mut count = 0;
        let mut regions = terrain_io.list_object_regions().await?;
        // Fixed placements need no region file of their own.
        for region in self.fixed_regions() {
            if !regions.contains(&region) {
                regions.push(region);
            }
        }
        for (rx, rz) in regions {
            let json = terrain_io.read_object(rx, rz).await?;
            let objs = serde_json::from_value::<RegionObjects>(json).map_err(|e| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("bad region objects r{rx:+03}_{rz:+03}: {e}"),
                )
            })?;
            if self.sync_region_furniture(rx, rz, &objs.placements) {
                count += 1;
            }
        }
        Ok(count)
    }

    fn sync_region_bridges(&self, rx: i32, rz: i32, placements: &[FurniturePlacement]) {
        let decks = onlinerpg_shared::bridge::placed_decks(placements);
        let mut index = self.bridge_decks.write().unwrap_or_else(|e| e.into_inner());
        if decks.is_empty() {
            index.remove(&(rx, rz));
        } else {
            index.insert((rx, rz), decks);
        }
    }

    fn sync_respawn_beds(&self, rx: i32, rz: i32, placements: &[FurniturePlacement]) {
        let respawn = &crate::world_config::world_config().respawn;
        if respawn.region() != (rx, rz) {
            return;
        }
        let beds: Vec<FurniturePlacement> = respawn
            .bed_ids
            .iter()
            .filter_map(|id| placements.iter().find(|p| p.id == *id))
            .cloned()
            .collect();
        if beds.len() != respawn.bed_ids.len() {
            warn!(
                "Respawn beds: {} of {} configured ids found in r{rx:+03}_{rz:+03}",
                beds.len(),
                respawn.bed_ids.len()
            );
        }
        *self.respawn_beds.write().unwrap_or_else(|e| e.into_inner()) = beds;
    }

    pub(super) fn respawn_beds(&self) -> Vec<FurniturePlacement> {
        self.respawn_beds
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub(super) fn bridge_decks_read(&self) -> std::sync::RwLockReadGuard<'_, BridgeDeckIndex> {
        self.bridge_decks.read().unwrap_or_else(|e| e.into_inner())
    }
}

/// The object region holding a world point.
pub(super) fn region_of(wx: f32, z: f32) -> (i32, i32) {
    (
        tile_to_region(world_to_tile(wx)),
        tile_to_region(world_to_tile(z)),
    )
}

/// The 3×3 region neighbourhood around a world point.
pub(super) fn regions_around(wx: f32, z: f32) -> impl Iterator<Item = (i32, i32)> {
    let (rx, rz) = region_of(wx, z);
    (rx - 1..=rx + 1).flat_map(move |x| (rz - 1..=rz + 1).map(move |zz| (x, zz)))
}

/// Bridge decks by owning region.
pub(super) type BridgeDeckIndex = HashMap<(i32, i32), Vec<onlinerpg_shared::bridge::PlacedDeck>>;

/// Deck-top Y for a mover at server height `ref_y` on a bridge over the
/// wrapped-x surface point, if any (`PlacedDeck::stand_y`). Decks reach at
/// most a few metres past their region's edge, so the 3×3 neighbourhood
/// covers every candidate.
pub(super) fn bridge_deck_y(index: &BridgeDeckIndex, wx: f32, z: f32, ref_y: f32) -> Option<f32> {
    regions_around(wx, z)
        .filter_map(|key| index.get(&key))
        .flatten()
        .find_map(|d| d.stand_y(wx, z, ref_y))
}

/// Tallest lip a mover steps up from the bank onto a deck end.
const DECK_STEP_M: f32 = 0.6;

/// Open ground rising more than 50° stops a mover; stairs, storeys and the
/// lip of a bridge deck do not.
pub(super) fn too_steep(
    cache: &pathfinding::PassabilityCache,
    decks: &std::sync::RwLock<BridgeDeckIndex>,
    floor: u8,
    from: &crate::types::Position,
    to: &crate::types::Position,
) -> bool {
    let rise = to.y - from.y;
    let run = onlinerpg_shared::shortest_world_delta_x(from.x, to.x).hypot(to.z - from.z);
    rise > run * 50_f32.to_radians().tan() + 0.01
        && !pathfinding::in_stairwell_span(cache, from.x, from.z, from.y)
        && pathfinding::storey_ground_y(cache, floor, from.x, from.z, from.y).is_none()
        && !(rise <= DECK_STEP_M
            && bridge_deck_y(
                &decks.read().unwrap_or_else(|e| e.into_inner()),
                onlinerpg_shared::wrap_world_x(to.x),
                to.z,
                to.y,
            )
            .is_some_and(|deck| (deck - to.y).abs() < 0.01))
}

impl super::GameState {
    /// Insert or replace a house's cache entry: base grids plus the door
    /// overlays persisted in its data. The house's live door state is re-seeded
    /// from the data's `is_open` flags.
    pub async fn passability_add_house(&self, house: &HouseData) {
        self.reset_open_doors_for_house(house).await;
        self.sync_rain_shelters(house);
        let rp = pathfinding::build_runtime_passability(house);
        let mut cache = self.passability_write();
        cache.insert(house.id.clone(), rp);
        pathfinding::apply_door_overlays(&mut cache, house);
        drop(cache);
        self.publish_house(house);
    }

    pub async fn passability_remove_house(&self, house_id: &str) {
        self.remove_house_subject(house_id);
        self.clear_open_doors_for_house(house_id).await;
        self.passability_write().remove(house_id);
        self.rain_shelters
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(house_id);
    }

    /// Mirror of the client's `passability_set_furniture` for one region:
    /// solid placements become sealed cells, empty regions clear the entry.
    /// Returns whether the region left an entry behind — most regions hold only
    /// decorative objects and contribute nothing.
    pub fn sync_region_furniture(
        &self,
        rx: i32,
        rz: i32,
        file_placements: &[FurniturePlacement],
    ) -> bool {
        // The region file plus this region's fixed placements, which no file holds.
        let sites = self.fixed_placements_in(rx, rz);
        let placements: Cow<[FurniturePlacement]> = if sites.is_empty() {
            Cow::Borrowed(file_placements)
        } else {
            file_placements.iter().cloned().chain(sites).collect()
        };
        let placements = &*placements;
        {
            let mut index = self
                .interaction_furniture
                .write()
                .unwrap_or_else(|e| e.into_inner());
            if placements.is_empty() {
                index.remove(&(rx, rz));
            } else {
                index.insert((rx, rz), placements.to_vec());
            }
        }
        self.prune_object_doors(rx, rz, placements);
        self.sync_region_bridges(rx, rz, placements);
        self.sync_respawn_beds(rx, rz, placements);
        self.sync_beds(rx, rz, placements);
        self.sync_dining(rx, rz, placements);
        self.rebuild_region_furniture_passability(rx, rz, placements)
    }

    /// Placements no region file holds: field-boss sites and the seasonal
    /// props standing today.
    pub(crate) fn fixed_placements_in(&self, rx: i32, rz: i32) -> Vec<FurniturePlacement> {
        let mut placements = self.field_boss_placements_in(rx, rz);
        placements.extend(self.seasonal_placements_in(rx, rz));
        placements
    }

    /// Regions a fixed placement can stand in.
    fn fixed_regions(&self) -> Vec<(i32, i32)> {
        let mut regions = self.field_boss_regions();
        regions.extend(self.seasonal_regions());
        regions.sort_unstable();
        regions.dedup();
        regions
    }

    /// Region furniture collision alone, for a stand-in waking or sleeping.
    pub(super) fn rebuild_region_furniture_passability(
        &self,
        rx: i32,
        rz: i32,
        placements: &[FurniturePlacement],
    ) -> bool {
        let key = furniture::region_cache_key(rx, rz);
        let solid = self.with_object_door_state(rx, rz, self.without_woken_stand_in(placements));
        let mut cache = self.passability_write();
        furniture::sync_passability(&mut cache, &key, &solid)
    }

    /// Validate the map editor's region-object payload before it is persisted,
    /// returning only the fields needed by collision caching.
    pub(crate) fn parse_region_furniture(
        body: &serde_json::Value,
    ) -> Result<Vec<FurniturePlacement>, serde_json::Error> {
        RegionObjects::deserialize(body).map(|objects| objects.placements)
    }

    /// Re-derive one dungeon floor's cells from its current dynamic state
    /// (shared `dungeon::floor_cells`); this is the adapter that hands it the
    /// server's own live door/prop state.
    ///
    /// The cells are computed before the passability write lock is taken:
    /// `tick_player_movement` holds that lock read-side for every moving
    /// player, so a 6400-cell rebuild under it would stall the whole tick.
    pub(super) async fn rebuild_dungeon_floor_passability(&self, entrance_id: &str, depth: u8) {
        let cells = {
            let dungeons = self.dungeons.read().await;
            let Some(rt) = dungeons.get(entrance_id) else {
                return;
            };
            let (broken, carts) = rt.floor_props(depth);
            dungeon_floor_cells(
                &rt.layouts,
                depth,
                &broken,
                rt.open_doors.get(&depth),
                &carts,
                onlinerpg_shared::dungeon::FloorLifts::at(depth, |d| rt.lift(d)),
            )
        };
        let Some(cells) = cells else {
            return;
        };
        set_floor_cells(&mut self.passability_write(), entrance_id, depth, cells);
    }
}

#[cfg(test)]
mod tests {
    use super::{collision_y, storey_at, wrapped_block_info};
    use onlinerpg_shared::dungeon::{
        dungeon_cache_key, dungeon_passability, entrance, generate_dungeon_for,
        DUNGEON_FLOOR_HEIGHT,
    };
    use onlinerpg_shared::pathfinding::{
        build_furniture_passability, FurniturePiece, PassabilityCache, RuntimeFloorGrid,
        RuntimePassability, StairwellInfo,
    };

    #[test]
    fn a_surface_walker_nearer_the_first_depth_stays_on_the_surface() {
        let def = entrance("old_crypt").unwrap();
        let mut cache = PassabilityCache::new();
        cache.insert(
            dungeon_cache_key(&def.id),
            dungeon_passability(&def.position(), &generate_dungeon_for(&def.id)),
        );
        let mut position = def.position();
        assert_eq!(storey_at(&cache, &position), 0);
        position.y -= DUNGEON_FLOOR_HEIGHT * 0.75;
        assert_eq!(storey_at(&cache, &position), 0);
    }

    /// One storey at y_base 0 over cells x 0..2, z 0..4, with a stairwell up to
    /// a second storey at 3.1 occupying x 0..1.
    fn two_storey_cache() -> PassabilityCache {
        let grid = |floor_level, y_base| RuntimeFloorGrid {
            floor_level,
            origin_x: 0,
            origin_z: 0,
            width: 2,
            depth: 4,
            y_base,
            wall_height: 3.0,
            cells: vec![0u8; 8],
        };
        let mut cache = PassabilityCache::new();
        cache.insert(
            "house".to_string(),
            RuntimePassability {
                house_origin_x: 0.0,
                house_origin_z: 0.0,
                min_x: 0.0,
                max_x: 2.0,
                min_z: 0.0,
                max_z: 4.0,
                floors: vec![grid(0, 0.0), grid(1, 3.1)],
                stairwells: vec![StairwellInfo {
                    local_min_x: 0,
                    local_min_z: 0,
                    local_max_x: 1,
                    local_max_z: 4,
                    lower_floor: 0,
                    upper_floor: 1,
                    along_z: true,
                    reversed: false,
                }],
                yields_to_trapped_mover: false,
                allows_projectiles: false,
                is_ground: true,
            },
        );
        cache
    }

    #[test]
    fn a_forged_height_is_pulled_down_to_the_storey_it_claims() {
        let cache = two_storey_cache();
        // Off the stairwell (x 1.5), so nothing holds the mover up: both a
        // hand's breadth over the wall tops and an absurd claim collapse to
        // the storey's own floor height.
        assert_eq!(collision_y(&cache, 1.5, 0.5, 1.5, 1.5, 0, 3.5), 0.0);
        assert_eq!(collision_y(&cache, 1.5, 0.5, 1.5, 1.5, 0, 1000.0), 0.0);
        // Keyed to the upper storey, it is held to that one instead.
        assert_eq!(collision_y(&cache, 1.5, 0.5, 1.5, 1.5, 1, 1000.0), 3.1);
        // An honest Y survives unchanged.
        assert_eq!(collision_y(&cache, 1.5, 0.5, 1.5, 1.5, 0, 0.0), 0.0);
    }

    #[test]
    fn a_climber_mid_flight_uses_the_ramp_height() {
        let cache = two_storey_cache();
        assert_eq!(collision_y(&cache, 0.5, 2.0, 0.5, 2.5, 0, 2.0), 1.55);
        // Above the flight entirely: no flight to be on.
        assert_eq!(collision_y(&cache, 0.5, 0.5, 0.5, 1.5, 0, 1000.0), 0.0);
    }

    #[test]
    fn a_climber_clears_furniture_after_rising_during_a_step() {
        let mut cache = two_storey_cache();
        let furniture = build_furniture_passability(&[FurniturePiece {
            cells: vec![(0, 2)],
            floor_level: 0,
            y_base: 0.0,
            wall_height: 1.0,
        }])
        .unwrap();
        cache.insert("furniture".into(), furniture);

        assert!(wrapped_block_info(&cache, 0.5, 1.4, 0.5, 2.3, 0, 0.9).is_none());
        assert!(wrapped_block_info(&cache, 0.5, 2.3, 0.5, 1.4, 0, 1.9).is_none());
    }

    #[test]
    fn stair_furniture_still_blocks_before_the_climber_rises_above_it() {
        let mut cache = two_storey_cache();
        let furniture = build_furniture_passability(&[FurniturePiece {
            cells: vec![(0, 1)],
            floor_level: 0,
            y_base: 0.0,
            wall_height: 1.0,
        }])
        .unwrap();
        cache.insert("furniture".into(), furniture);

        assert!(wrapped_block_info(&cache, 0.5, 0.5, 0.5, 2.3, 0, 0.0).is_some());
    }

    #[test]
    fn a_leg_crossing_no_floor_keeps_its_reported_height() {
        let cache = two_storey_cache();
        assert_eq!(collision_y(&cache, 50.0, 50.0, 51.0, 50.0, 0, 7.0), 7.0);
    }

    #[tokio::test]
    async fn escape_furniture_respects_walls_heights_and_upper_storeys() {
        use crate::game_state::tests::make_flat_world_game_state;
        use crate::types::Position;

        let game = make_flat_world_game_state("escape_furniture_walls");
        // 3x3 room (x=0..3, z=0..3) with solid perimeter walls.
        let mut room_cells = vec![0u8; 9];
        for z in 0..3 {
            for x in 0..3 {
                let mut mask = 0u8;
                if z == 0 {
                    mask |= 1;
                }
                if x == 2 {
                    mask |= 2;
                }
                if z == 2 {
                    mask |= 4;
                }
                if x == 0 {
                    mask |= 8;
                }
                room_cells[x + z * 3] = mask;
            }
        }
        let room_rp = RuntimePassability {
            house_origin_x: 0.0,
            house_origin_z: 0.0,
            min_x: 0.0,
            max_x: 3.0,
            min_z: 0.0,
            max_z: 3.0,
            floors: vec![
                RuntimeFloorGrid {
                    floor_level: 0,
                    origin_x: 0,
                    origin_z: 0,
                    width: 3,
                    depth: 3,
                    y_base: 5.0,
                    wall_height: 3.0,
                    cells: room_cells.clone(),
                },
                RuntimeFloorGrid {
                    floor_level: 1,
                    origin_x: 0,
                    origin_z: 0,
                    width: 3,
                    depth: 3,
                    y_base: 8.1,
                    wall_height: 3.0,
                    cells: room_cells,
                },
            ],
            stairwells: Vec::new(),
            yields_to_trapped_mover: false,
            allows_projectiles: false,
            is_ground: true,
        };
        let furniture = build_furniture_passability(&[
            FurniturePiece {
                cells: vec![(0, 0), (1, 0), (0, 1)],
                floor_level: 0,
                y_base: 5.0,
                wall_height: 1.0,
            },
            FurniturePiece {
                cells: vec![(0, 0)],
                floor_level: 1,
                y_base: 8.1,
                wall_height: 1.0,
            },
        ])
        .unwrap();
        {
            let mut cache = game.passability_write();
            cache.insert("room".into(), room_rp);
            cache.insert("furniture".into(), furniture);
        }

        // Corner (0, 0) is walled on N/W and blocked by furniture on E/S; must escape inside the room.
        let escaped = game
            .escape_furniture_position(
                Position {
                    x: 0.4,
                    y: 5.0,
                    z: 0.4,
                },
                0,
            )
            .await
            .expect("should escape through adjacent furniture into open room cell");
        assert!(escaped.x >= 0.0 && escaped.x < 3.0 && escaped.z >= 0.0 && escaped.z < 3.0);
        assert_eq!(escaped.y, 5.0);
        assert!(!onlinerpg_shared::pathfinding::is_cell_sealed(
            &game.passability_read(),
            escaped.x,
            escaped.z,
            0,
            Some(5.0)
        ));

        // Above furniture height (e.g. mid-stairs): no nudge.
        assert!(game
            .escape_furniture_position(
                Position {
                    x: 0.5,
                    y: 6.5,
                    z: 0.5,
                },
                0,
            )
            .await
            .is_none());

        // Upper storey stays on floor 1 and inside the room.
        let upstairs = game
            .escape_furniture_position(
                Position {
                    x: 0.5,
                    y: 8.1,
                    z: 0.5,
                },
                1,
            )
            .await
            .expect("should escape upstairs furniture inside room");
        assert!(upstairs.x >= 0.0 && upstairs.x < 3.0 && upstairs.z >= 0.0 && upstairs.z < 3.0);
        assert_eq!(upstairs.y, 8.1);

        // Completely sealed by non-yielding walls: returns None, never crosses wall.
        game.passability_write().insert(
            "room".into(),
            RuntimePassability {
                house_origin_x: 0.0,
                house_origin_z: 0.0,
                min_x: 0.0,
                max_x: 3.0,
                min_z: 0.0,
                max_z: 3.0,
                floors: vec![RuntimeFloorGrid {
                    floor_level: 0,
                    origin_x: 0,
                    origin_z: 0,
                    width: 3,
                    depth: 3,
                    y_base: 5.0,
                    wall_height: 3.0,
                    cells: vec![15u8; 9],
                }],
                stairwells: Vec::new(),
                yields_to_trapped_mover: false,
                allows_projectiles: false,
                is_ground: true,
            },
        );
        assert!(game
            .escape_furniture_position(
                Position {
                    x: 0.5,
                    y: 5.0,
                    z: 0.5,
                },
                0,
            )
            .await
            .is_none());
    }
}
