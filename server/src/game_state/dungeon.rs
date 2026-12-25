//! Dungeon layouts and spawn state; visits and chest claims persist in the DB.
//! Locked floors, keys and chest rewards: doc/DUNGEON_REWARD.md.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::dungeon::{
    cell_center, dungeon_origin, floor_world_y, generate_dungeon_variant, interior_doors,
    key_depth_for, locked_depths, locked_door_ids, world_to_cell, FloorLayout, LiftState, PropKind,
    PropSpec, ENTRANCE_DOOR_ID, GRID,
};
use onlinerpg_shared::inventory::GroundItem;
use onlinerpg_shared::{wrap_world_x, Position, ServerMessage};
use rand::Rng;
use tokio::sync::RwLock;
use tracing::{info, warn};

use crate::types::{Player, PlayerId};

use super::localization::localized;
use super::GameState;

const MONSTER_RESPAWN_MS_BY_PLAYER_COUNT: [u64; 5] = [
    5 * 60 * 1000,
    4 * 60 * 1000,
    3 * 60 * 1000,
    150 * 1000,
    2 * 60 * 1000,
];
/// Held until `reset_dungeons`: one guardian per night.
pub(super) const BOSS_RESPAWN_NEVER: u64 = u64::MAX;
/// Per-kill chance that a monster in the section above a locked floor drops
/// that floor's key (doc/DUNGEON_REWARD.md — a starting value).
const KEY_DROP_CHANCE: f64 = 0.05;
/// Same, for a barrel, crate or clutter chest cracked open.
const PROP_KEY_DROP_CHANCE: f64 = 0.01;
/// A door opened with a key shuts itself again after this.
pub(super) const LOCKED_DOOR_OPEN_DURATION: Duration = Duration::from_secs(30);
/// How long after arriving on a floor a player in its stair room stays out
/// of monster sight — the floor's loading hitch, not a hideout.
pub(super) const STAIR_ROOM_ARRIVAL_GRACE_MS: u64 = 10_000;
/// Retry delay when a spawn attempt failed (e.g. global monster cap).
const SPAWN_RETRY_MS: u64 = 10 * 1000;
/// Ejected treasure-chest loot lands this far from the chest, scattered at a
/// random angle. The minimum keeps items out from under the chest itself.
const CHEST_LOOT_SCATTER_MIN: f32 = 0.8;
const CHEST_LOOT_SCATTER_MAX: f32 = 3.0;
pub(super) const DUNGEON_RESET_WARNING_DURATION: Duration = Duration::from_millis(4_640);

#[derive(Default)]
pub(super) struct DungeonResetState {
    started_epoch: Option<i64>,
    completed_epoch: Option<i64>,
}

/// How close a player must stand to a prop to break (barrel/crate) or open
/// (chest, the treasure chest included) it.
pub(super) const PROP_INTERACT_RANGE: f32 = 2.5;
/// How close a player must stand to a doorway to work it; the client gates the
/// click at 2m from the leaf it hit. `toggle_dungeon_door` adds half the
/// opening on top, the reach of a leaf standing open.
const DOOR_INTERACT_RANGE: f32 = 2.5;
const ENTRANCE_INTERACT_RANGE: f32 = 32.0;
/// Chance that a freshly-broken barrel/crate spills a loose coin pile.
const BROKEN_PROP_COIN_DROP_CHANCE: f64 = 0.20;

/// A world-X range split at the wrap seam into canonical segments, so cell
/// enumeration over it matches the cells wrapped player positions produce.
fn split_wrapped_x(min_x: f32, max_x: f32) -> Vec<(f32, f32)> {
    use onlinerpg_shared::{WORLD_MAX_X, WORLD_MIN_X};
    if min_x < WORLD_MIN_X {
        vec![(WORLD_MIN_X, max_x), (wrap_world_x(min_x), WORLD_MAX_X)]
    } else if max_x >= WORLD_MAX_X {
        vec![(min_x, WORLD_MAX_X), (WORLD_MIN_X, wrap_world_x(max_x))]
    } else {
        vec![(min_x, max_x)]
    }
}

/// Player-spatial-hash cell → entrances whose discovery region — the sight
/// circle around the entrance plus its grid footprint — overlaps it.
/// Coverage is exact by construction (integer cell enumeration over each
/// region's bounding box); a stray extra cell only costs a redundant precise
/// check, and `discovery_cell_prefilter_covers_the_discovery_region` guards
/// the whole property against regressions.
#[allow(clippy::type_complexity)]
pub(super) fn discovery_cells(
    dungeon_defs: &crate::dungeon_defs::DungeonDefs,
) -> HashMap<super::SpatialCell, Vec<&'static crate::dungeon_defs::DungeonEntranceDef>> {
    let r = super::EVENT_DELIVERY_RADIUS;
    let mut cells: HashMap<_, Vec<&'static crate::dungeon_defs::DungeonEntranceDef>> =
        HashMap::new();
    for e in dungeon_defs.all() {
        let (ox, oz) = dungeon_origin(e.x, e.z);
        let min_z = (e.z - r).min(oz);
        let max_z = (e.z + r).max(oz + GRID as f32);
        for (min_x, max_x) in split_wrapped_x((e.x - r).min(ox), (e.x + r).max(ox + GRID as f32)) {
            for cell in super::SpatialCell::covering(min_x, max_x, min_z, max_z) {
                cells.entry(cell).or_default().push(e);
            }
        }
    }
    cells
}

pub(super) struct DungeonRuntime {
    pub layouts: Vec<FloorLayout>,
    /// Live per-floor state, keyed by depth. Created when a player first
    /// enters the floor.
    pub floors: HashMap<u8, FloorRuntime>,
    /// Broken props per depth (indices into that floor's `props`). Shared across
    /// the instance, persists across re-entry; resets on server restart. Kept on
    /// the dungeon (not the per-floor runtime) so a break still records even if
    /// the floor's `FloorRuntime` hasn't been created (e.g. a relog rehydrate
    /// that didn't replay the floor-entry transition).
    pub broken_props: HashMap<u8, HashSet<u32>>,
    /// Opened chest props per depth (indices into that floor's `props`). Same
    /// lifetime/scope as `broken_props`; chests stay solid when opened (only the
    /// lid animates), so this drives no passability change.
    pub opened_props: HashMap<u8, HashSet<u32>>,
    /// Open doors per depth (depth 0 = the surface entrance door; ≥1 = interior
    /// room doors). Both sides derive `door_id` from the door's geometry, and
    /// `toggle_dungeon_door` only admits ids that resolve, so this stays
    /// bounded by the layout. Same lifetime as `broken_props`.
    pub open_doors: HashMap<u8, HashSet<u32>>,
    /// Rail carts pushed off their spot per depth: prop id → cells moved
    /// along the rail. Same lifetime as `broken_props`; sunset puts them back.
    pub cart_offsets: HashMap<u8, HashMap<u32, i32>>,
    /// Lifts off their upper floor, keyed by it.
    pub lifts: HashMap<u8, LiftState>,
    /// Counts redraws, so a ride outlived by one stops.
    pub lift_generation: u64,
    /// Key-gated door ids per floor (index = depth - 1); empty on unlocked floors.
    pub locked_doors: Vec<Vec<u32>>,
    /// Which opening each open locked door is on, so the timed close can
    /// tell its own opening from a later one.
    pub locked_door_opens: HashMap<(u8, u32), u64>,
    pub locked_door_generation: u64,
}

impl DungeonRuntime {
    fn new(layouts: Vec<FloorLayout>) -> Self {
        Self {
            locked_doors: layouts.iter().map(locked_door_ids).collect(),
            layouts,
            floors: HashMap::new(),
            broken_props: HashMap::new(),
            opened_props: HashMap::new(),
            open_doors: HashMap::new(),
            cart_offsets: HashMap::new(),
            lifts: HashMap::new(),
            lift_generation: 0,
            locked_door_opens: HashMap::new(),
            locked_door_generation: 0,
        }
    }

    pub(super) fn lift(&self, depth: u8) -> LiftState {
        self.lifts.get(&depth).copied().unwrap_or_default()
    }

    /// Floor `depth`'s broken props and pushed carts, as `floor_cells` and
    /// `cart_push_target` take them.
    pub(super) fn floor_props(&self, depth: u8) -> (Vec<u32>, Vec<(u32, i32)>) {
        let broken = self
            .broken_props
            .get(&depth)
            .map(|s| s.iter().copied().collect())
            .unwrap_or_default();
        let carts = self
            .cart_offsets
            .get(&depth)
            .map(|m| m.iter().map(|(&id, &offset)| (id, offset)).collect())
            .unwrap_or_default();
        (broken, carts)
    }

    /// Sunset: empty every floor and reset its slots. Returns the occupants
    /// and the monsters still alive down here.
    pub(super) fn evict_all(&mut self) -> (Vec<PlayerId>, Vec<String>) {
        let mut occupants = Vec::new();
        let mut monsters = Vec::new();
        for fr in self.floors.values_mut() {
            occupants.extend(fr.players.drain().map(|(id, _)| id));
            for slot in &mut fr.slots {
                monsters.extend(slot.alive_monster_id.take().filter(|id| !id.is_empty()));
                slot.respawn_at_ms = 0;
            }
        }
        (occupants, monsters)
    }

    /// Swap in a new maze and drop everything keyed to the old one; the
    /// surface door keeps its state. Returns the old layouts.
    pub(super) fn redraw(&mut self, layouts: Vec<FloorLayout>) -> Vec<FloorLayout> {
        let mut old = std::mem::replace(self, Self::new(layouts));
        self.open_doors.extend(old.open_doors.remove_entry(&0));
        self.locked_door_generation = old.locked_door_generation;
        self.lift_generation = old.lift_generation + 1;
        old.layouts
    }
}

pub(super) struct FloorRuntime {
    /// One slot per layout SpawnSpec, same order.
    pub slots: Vec<SpawnSlot>,
    /// Occupants, with when each stepped onto the floor (arrival grace).
    pub players: HashMap<PlayerId, u64>,
}

pub(super) struct SpawnSlot {
    pub alive_monster_id: Option<String>,
    pub respawn_at_ms: u64,
    pub is_boss: bool,
}

/// Reverse index entry: which dungeon slot a live monster belongs to.
pub(super) struct DungeonMonsterRef {
    pub entrance_id: String,
    pub depth: u8,
    pub slot: usize,
    pub is_boss: bool,
}

fn monster_respawn_ms(player_count: usize) -> u64 {
    let index = player_count.clamp(1, MONSTER_RESPAWN_MS_BY_PLAYER_COUNT.len()) - 1;
    MONSTER_RESPAWN_MS_BY_PLAYER_COUNT[index]
}

fn dungeon_depth_band(depth: u8) -> std::ops::RangeInclusive<u8> {
    let start = crate::dungeon_defs::depth_band_start(depth);
    start..=start + crate::dungeon_defs::DEPTH_BAND_FLOORS - 1
}

fn dungeon_floor_cells<'a>(
    cache: &'a onlinerpg_shared::pathfinding::PassabilityCache,
    cache_key: &str,
    depth: u8,
) -> Option<&'a [u8]> {
    let floor_idx = onlinerpg_shared::dungeon::passability_floor_for_depth(depth);
    let rp = cache.get(cache_key)?;
    rp.floors
        .get(depth as usize - 1)
        .filter(|f| f.floor_level == floor_idx)
        .or_else(|| rp.floors.iter().find(|f| f.floor_level == floor_idx))
        .map(|f| f.cells.as_slice())
}

fn prop_wall_opposite_dir(layout: &FloorLayout, x: i32, z: i32) -> (i32, i32) {
    // Pick the adjacent wall the same way the client orients chest props
    // (N, S, W, E), then step toward the opposite/open side.
    if !layout.is_carved(x, z - 1) {
        (0, 1)
    } else if !layout.is_carved(x, z + 1) {
        (0, -1)
    } else if !layout.is_carved(x - 1, z) {
        (1, 0)
    } else if !layout.is_carved(x + 1, z) {
        (-1, 0)
    } else {
        (0, 0)
    }
}

/// Whether `pos` lies in a floor's arrival stair room (`rooms[0]`).
pub(super) fn in_stair_room(
    entrance: &Position,
    stair_room: Option<&onlinerpg_shared::dungeon::Room>,
    pos: &Position,
) -> bool {
    let (cx, cz) = world_to_cell(entrance, pos.x, pos.z);
    stair_room.is_some_and(|room| room.contains(cx, cz))
}

/// Squared XZ distance from `pos` to a door's blocking line, measured to the
/// whole segment so a wide opening is in reach from either end. `seg` is
/// floor-local grid lines, and those sit on integer world coordinates, so
/// cells need no half-cell offset here. `InteriorDoorSpec::seg` always runs
/// low corner to high, which the clamp relies on.
pub(super) fn door_line_dist_sq(entrance: &Position, seg: [i32; 4], pos: &Position) -> f32 {
    let (ox, oz) = dungeon_origin(entrance.x, entrance.z);
    let [ax, az, bx, bz] = seg;
    // Offset past each end, zero along the segment. The fixed axis has zero
    // length, so its offset falls through untouched.
    let dx = onlinerpg_shared::shortest_world_delta_x(ox + ax as f32, pos.x);
    let dz = pos.z - (oz + az as f32);
    let dx = dx - dx.clamp(0.0, (bx - ax) as f32);
    let dz = dz - dz.clamp(0.0, (bz - az) as f32);
    dx * dx + dz * dz
}

/// The world center of `prop`'s footprint if the player stands on its floor
/// within `PROP_INTERACT_RANGE` of any of its cells, else a rejection built
/// from `noun`.
pub(super) fn check_prop_reach(
    entrance: &Position,
    depth: u8,
    prop: &PropSpec,
    player: &Position,
    player_floor: i8,
    noun: &str,
) -> Result<Position, String> {
    if player_floor != -(depth as i8) {
        return Err(format!("You must be on the {noun}'s floor"));
    }
    let centers: Vec<Position> = prop
        .cells()
        .map(|cell| cell_center(entrance, depth, cell))
        .collect();
    let in_reach = centers.iter().any(|c| {
        let dx = onlinerpg_shared::shortest_world_delta_x(c.x, player.x);
        let dz = player.z - c.z;
        dx * dx + dz * dz <= PROP_INTERACT_RANGE * PROP_INTERACT_RANGE
    });
    if !in_reach {
        return Err(format!("Too far from the {noun}"));
    }
    let n = centers.len() as f32;
    Ok(Position {
        x: centers.iter().map(|c| c.x).sum::<f32>() / n,
        y: centers[0].y,
        z: centers.iter().map(|c| c.z).sum::<f32>() / n,
    })
}

impl GameState {
    async fn dungeon_band_population(&self, entrance_id: &str, depth: u8) -> usize {
        let occupants: HashSet<PlayerId> = {
            let dungeons = self.dungeons.read().await;
            let Some(rt) = dungeons.get(entrance_id) else {
                return 0;
            };
            dungeon_depth_band(depth)
                .filter_map(|depth| rt.floors.get(&depth))
                .flat_map(|floor| floor.players.keys().copied())
                .collect()
        };
        let players = self.players.read().await;
        occupants
            .iter()
            .filter(|id| players.get(id).is_some_and(|player| player.health > 0))
            .count()
    }

    /// Lazily generate and cache the layouts for a dungeon.
    pub(super) async fn ensure_dungeon_runtime(&self, entrance_id: &str) {
        loop {
            if self.dungeons.read().await.contains_key(entrance_id) {
                return;
            }
            let variant = self.dungeon_variant(entrance_id);
            let layouts = generate_dungeon_variant(entrance_id, variant);
            let mut dungeons = self.dungeons.write().await;
            // A sunset redraw swaps the variant under this lock.
            if self.dungeon_variant(entrance_id) != variant {
                continue;
            }
            if dungeons.contains_key(entrance_id) {
                return;
            }
            if let Some(entrance) = self.dungeon_defs.get(entrance_id) {
                self.interest_lock()
                    .seed_dungeon(entrance_id, &entrance.position(), &layouts);
            }
            info!(
                "Dungeon '{}' runtime created ({} floors, variant {variant})",
                entrance_id,
                layouts.len()
            );
            dungeons.insert(entrance_id.to_string(), DungeonRuntime::new(layouts));
            return;
        }
    }

    /// Validate access, update collision, and publish the door under its runtime lock.
    /// Locked doors require a reusable key and close after `LOCKED_DOOR_OPEN_DURATION`.
    pub async fn toggle_dungeon_door(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        depth: u8,
        door_id: u32,
    ) -> Option<bool> {
        let entrance = self.dungeon_defs.get(entrance_id)?;
        let expected_floor = -i8::try_from(depth).ok()?;
        self.advance_goal_players(&[*player_id]).await;
        if self.player_pose(player_id).await?.2 != expected_floor {
            return None;
        }
        self.ensure_dungeon_runtime(entrance_id).await;
        let segment = self
            .dungeon_door_segment(entrance_id, depth, door_id)
            .await?;
        let center = Position {
            x: (segment[0] + segment[2]) * 0.5,
            z: (segment[1] + segment[3]) * 0.5,
            y: entrance.y,
        };
        let (movement, predictions) = self
            .settle_movement_near(
                &center,
                &self.movement_region_keys(
                    Position {
                        x: segment[0],
                        z: segment[1],
                        ..center
                    },
                    Position {
                        x: segment[2],
                        z: segment[3],
                        ..center
                    },
                    0.31,
                ),
            )
            .await;
        let result = async {
            let (player_pos, _, player_floor, player_name) = self.player_pose(player_id).await?;
            if player_floor != expected_floor {
                warn!(
                    "Door toggle refused: {player_name} on floor {player_floor} asked for '{entrance_id}' depth {depth} door {door_id}"
                );
                return None;
            }

            if depth == 0 {
                // The entrance shed has no server geometry; use marker reach.
                if door_id != ENTRANCE_DOOR_ID {
                    return None;
                }
                if player_pos.dist_xz_sq(&entrance.position()) > ENTRANCE_INTERACT_RANGE.powi(2) {
                    return None;
                }
            }
            self.ensure_dungeon_runtime(entrance_id).await;
            let mut locked = false;
            if depth > 0 {
                let door = {
                    let dungeons = self.dungeons.read().await;
                    let layout = dungeons
                        .get(entrance_id)?
                        .layouts
                        .get((depth - 1) as usize)?;
                    interior_doors(layout)
                        .into_iter()
                        .find(|d| d.door_id == door_id)?
                };
                let reach = DOOR_INTERACT_RANGE + door.len as f32 * 0.5;
                let dist_sq = door_line_dist_sq(&entrance.position(), door.seg(), &player_pos);
                if dist_sq > reach * reach {
                    warn!(
                        "Door toggle refused: {player_name} is {:.1}m from '{entrance_id}' depth {depth} door {door_id} (reach {reach:.1})",
                        dist_sq.sqrt()
                    );
                    return None;
                }
                locked = door.locked;
                if locked
                    && !self
                        .require_key(player_id, entrance, depth, |key| {
                            format!("The door is locked. It takes a {key}.")
                        })
                        .await
                {
                    return None;
                }
            }

            let is_open = self
                .dungeons
                .read()
                .await
                .get(entrance_id)?
                .open_doors
                .get(&depth)
                .is_some_and(|doors| doors.contains(&door_id));
            if is_open {
                if let Some(segment) = self.dungeon_door_segment(entrance_id, depth, door_id).await {
                    if self.doorway_occupied(expected_floor, &[segment]).await {
                        return Some(true);
                    }
                }
            }
            let (is_open, opening) = {
                let mut dungeons = self.dungeons.write().await;
                let rt = dungeons.get_mut(entrance_id)?;
                let set = rt.open_doors.entry(depth).or_default();
                let is_open = if set.remove(&door_id) {
                    false
                } else {
                    set.insert(door_id);
                    true
                };
                let opening = (locked && is_open).then(|| {
                    rt.locked_door_generation += 1;
                    rt.locked_door_opens
                        .insert((depth, door_id), rt.locked_door_generation);
                    rt.locked_door_generation
                });
                if locked && !is_open {
                    rt.locked_door_opens.remove(&(depth, door_id));
                }
                self.publish_subject_change(
                    DoorId::dungeon(entrance_id, depth, door_id).state(Some(is_open)),
                );
                (is_open, opening)
            };
            if let Some(opening) = opening {
                self.send_system_message(
                    player_id,
                    format!(
                        "You unlock the door with your {}. It will lock again in {} seconds.",
                        self.item_name(&entrance.key_item_id(depth)),
                        LOCKED_DOOR_OPEN_DURATION.as_secs()
                    ),
                )
                .await;
                let game_state = self.clone();
                let entrance_id = entrance_id.to_string();
                tokio::spawn(async move {
                    tokio::time::sleep(LOCKED_DOOR_OPEN_DURATION).await;
                    game_state
                        .close_locked_door(&entrance_id, depth, door_id, opening)
                        .await;
                });
            }
            self.rebuild_dungeon_floor_passability(entrance_id, depth)
                .await;
            info!(
                "Player {player_name} {} '{entrance_id}' depth {depth} door {door_id} at ({:.1},{:.1})",
                if is_open { "opened" } else { "closed" },
                player_pos.x,
                player_pos.z
            );
            Some(is_open)
        }
        .await;
        drop(movement);
        self.send_direction_predictions(predictions).await;
        result
    }

    /// Close this opening after the timeout, once the doorway is clear.
    async fn close_locked_door(&self, entrance_id: &str, depth: u8, door_id: u32, opening: u64) {
        let Some(entrance) = self.dungeon_defs.get(entrance_id) else {
            return;
        };
        loop {
            let Some(segment) = self.dungeon_door_segment(entrance_id, depth, door_id).await else {
                return;
            };
            let center = Position {
                x: (segment[0] + segment[2]) * 0.5,
                z: (segment[1] + segment[3]) * 0.5,
                y: entrance.y,
            };
            let (movement, predictions) = self
                .settle_movement_near(
                    &center,
                    &self.movement_region_keys(
                        Position {
                            x: segment[0],
                            z: segment[1],
                            ..center
                        },
                        Position {
                            x: segment[2],
                            z: segment[3],
                            ..center
                        },
                        0.31,
                    ),
                )
                .await;
            let finished = async {
                let current = self
                    .dungeons
                    .read()
                    .await
                    .get(entrance_id)
                    .and_then(|rt| rt.locked_door_opens.get(&(depth, door_id)).copied());
                if current != Some(opening) {
                    return true;
                }
                if let Some(segment) = self.dungeon_door_segment(entrance_id, depth, door_id).await
                {
                    if self.doorway_occupied(-(depth as i8), &[segment]).await {
                        return false;
                    }
                }
                {
                    let mut dungeons = self.dungeons.write().await;
                    let Some(rt) = dungeons.get_mut(entrance_id) else {
                        return true;
                    };
                    if rt.locked_door_opens.get(&(depth, door_id)) != Some(&opening) {
                        return true;
                    }
                    rt.locked_door_opens.remove(&(depth, door_id));
                    if !rt
                        .open_doors
                        .get_mut(&depth)
                        .is_some_and(|set| set.remove(&door_id))
                    {
                        return true;
                    }
                };
                self.rebuild_dungeon_floor_passability(entrance_id, depth)
                    .await;
                info!("'{entrance_id}' depth {depth} door {door_id} locked itself again");
                self.publish_subject_change(
                    DoorId::dungeon(entrance_id, depth, door_id).state(Some(false)),
                );
                true
            }
            .await;
            drop(movement);
            self.send_direction_predictions(predictions).await;
            if finished {
                return;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    /// The key gate: whether the player carries the key to `entrance`'s
    /// locked floor `depth`; a refusal shows `reason` for the key's name.
    async fn require_key(
        &self,
        player_id: &PlayerId,
        entrance: &crate::dungeon_defs::DungeonEntranceDef,
        depth: u8,
        reason: impl FnOnce(&str) -> String,
    ) -> bool {
        let key = entrance.key_item_id(depth);
        if self.holds_item(player_id, &key).await {
            return true;
        }
        self.send_direct_message(
            player_id,
            ServerMessage::InteractionRejected {
                reason: reason(&self.item_name(&key)),
            },
        )
        .await;
        false
    }

    async fn chest_opened_tonight(
        &self,
        character_id: i64,
        entrance_id: &str,
        tonight: i64,
    ) -> bool {
        Self::opened_since(
            self.chest_opens
                .read()
                .await
                .get(&(character_id, entrance_id.to_string())),
            tonight,
        )
    }

    /// Spend one of each of the dungeon's floor keys and push the bag; the
    /// caller has checked the player carries them all.
    async fn take_dungeon_keys(
        &self,
        player_id: &PlayerId,
        entrance: &crate::dungeon_defs::DungeonEntranceDef,
        total: u8,
    ) {
        let snapshot = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return;
            };
            for depth in locked_depths(total) {
                super::inventory::draw_from_bag(
                    &mut inv.bag,
                    &entrance.key_item_id(depth),
                    1,
                    true,
                );
            }
            inv.clone()
        };
        self.mark_dirty(player_id).await;
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
    }

    /// Players in a floor's arrival stair room (`rooms[0]`) that monsters
    /// outside it must not see: fresh arrivals (`STAIR_ROOM_ARRIVAL_GRACE_MS`)
    /// and anyone behind shut locked doors (doc/DUNGEON_REWARD.md §4).
    pub(super) async fn players_hidden_in_stair_rooms(
        &self,
        underground: &[(PlayerId, Position, i8)],
    ) -> HashSet<PlayerId> {
        let mut hidden = HashSet::new();
        if underground.is_empty() {
            return hidden;
        }
        let now = Self::now_ms();
        let dungeons = self.dungeons.read().await;
        for (id, pos, floor) in underground {
            let depth = floor.unsigned_abs();
            let Some(entrance) = self.dungeon_defs.entrance_at(pos.x, pos.z) else {
                continue;
            };
            let Some(rt) = dungeons.get(&entrance.id) else {
                continue;
            };
            let Some(layout) = rt.layouts.get(depth as usize - 1) else {
                continue;
            };
            if !in_stair_room(&entrance.position(), layout.rooms.first(), pos) {
                continue;
            }
            let just_arrived = rt
                .floors
                .get(&depth)
                .and_then(|fr| fr.players.get(id))
                .is_some_and(|&at| now.saturating_sub(at) < STAIR_ROOM_ARRIVAL_GRACE_MS);
            let open = rt.open_doors.get(&depth);
            let sealed = rt.locked_doors.get(depth as usize - 1).is_some_and(|ids| {
                !ids.is_empty() && !ids.iter().any(|d| open.is_some_and(|o| o.contains(d)))
            });
            if just_arrived || sealed {
                hidden.insert(*id);
            }
        }
        hidden
    }

    /// Currently open (depth, door_id) pairs for test assertions.
    #[cfg(test)]
    pub async fn dungeon_open_doors(&self, entrance_id: &str) -> Vec<(u8, u32)> {
        let dungeons = self.dungeons.read().await;
        let Some(rt) = dungeons.get(entrance_id) else {
            return Vec::new();
        };
        rt.open_doors
            .iter()
            .flat_map(|(depth, ids)| ids.iter().map(move |id| (*depth, *id)))
            .collect()
    }

    /// Seed a character's chest history at login. Without it a reconnect
    /// would read as "never opened".
    pub async fn set_chest_opens(&self, character_id: i64, opens: Vec<(String, i64)>) {
        if opens.is_empty() {
            return;
        }
        let mut chest_opens = self.chest_opens.write().await;
        for (entrance_id, opened_game_seconds) in opens {
            chest_opens.insert((character_id, entrance_id), opened_game_seconds);
        }
    }

    /// Seed a player's discovered-entrance set at login so known entrances
    /// are not re-announced. A load failure refuses game entry, so this
    /// always receives the character's full persisted history.
    pub async fn set_dungeon_discoveries(&self, player_id: &PlayerId, ids: Vec<String>) {
        let mut discoveries = self.dungeon_discoveries.write().await;
        discoveries.insert(*player_id, ids.into_iter().collect());
    }

    pub async fn remove_dungeon_discoveries(&self, player_id: &PlayerId) {
        let mut discoveries = self.dungeon_discoveries.write().await;
        discoveries.remove(player_id);
    }

    /// Record the first time a player comes within event-delivery range of a
    /// dungeon entrance (or stands on its footprint, which rehydrated logins
    /// deep inside a dungeon may reach first) and push the updated snapshot
    /// to them. Runs on every position change: the static cell index rejects
    /// moves nowhere near an entrance without touching a lock, and the
    /// near-entrance case tests only that cell's entrances under a read
    /// lock, geometry before id hashing.
    pub(super) async fn check_dungeon_discovery(&self, player_id: &PlayerId, position: &Position) {
        let Some(candidates) = self
            .dungeon_discovery_cells
            .get(&super::SpatialCell::from_position(position))
        else {
            return;
        };
        let radius_sq = super::EVENT_DELIVERY_RADIUS * super::EVENT_DELIVERY_RADIUS;
        let entrance = {
            let discoveries = self.dungeon_discoveries.read().await;
            let known = discoveries.get(player_id);
            let Some(entrance) = candidates.iter().find(|e| {
                (position.dist_xz_sq(&e.position()) <= radius_sq
                    || e.footprint_contains(position.x, position.z))
                    && !known.is_some_and(|k| k.contains(&e.id))
            }) else {
                return;
            };
            *entrance
        };
        let ids = {
            let mut discoveries = self.dungeon_discoveries.write().await;
            let known = discoveries.entry(*player_id).or_default();
            // Re-checked under the write lock: a concurrent update may have
            // recorded the same entrance between the two locks.
            if !known.insert(entrance.id.clone()) {
                return;
            }
            known.iter().cloned().collect::<Vec<String>>()
        };
        if let Some(character_id) = self.character_id_of(player_id).await {
            let mut pending = self.pending_discovery_saves.write().await;
            pending.push((character_id, entrance.id.clone()));
        }
        self.send_direct_message(
            player_id,
            ServerMessage::DungeonDiscoveries { entrance_ids: ids },
        )
        .await;
    }

    /// Drain the queued discovery rows for the next `save_batch`.
    pub(super) async fn take_pending_discovery_saves(&self) -> Vec<(i64, String)> {
        std::mem::take(&mut *self.pending_discovery_saves.write().await)
    }

    /// Re-queue rows whose batch failed, like the other dirty-set restores.
    pub(super) async fn restore_pending_discovery_saves(&self, rows: Vec<(i64, String)>) {
        self.pending_discovery_saves.write().await.extend(rows);
    }

    /// Drop queued rows for a deleted character. The insert's EXISTS guard
    /// already skips them, but a row left queued until SQLite reuses the rowid
    /// would credit the discovery to an unrelated new character.
    pub(super) async fn discard_pending_discovery_saves(&self, character_id: i64) {
        self.pending_discovery_saves
            .write()
            .await
            .retain(|(id, _)| *id != character_id);
    }

    /// Claim this character's chest open for the current night, returning
    /// false when they already took it. The chest refills at nightfall, so
    /// two opens are only ever a night apart.
    ///
    /// Entries from earlier nights carry no information — the chest has
    /// already refilled — so the claim drops them on its way through,
    /// keeping the map bounded without a logout hook (see `buybacks` for the
    /// same sweep-as-you-touch-it approach).
    async fn claim_chest_open(
        &self,
        character_id: i64,
        entrance_id: &str,
        now_seconds: i64,
    ) -> bool {
        Self::claim_nightly(&self.chest_opens, character_id, entrance_id, now_seconds).await
    }

    /// Record `(character_id, id)` for the current night; false when tonight
    /// already holds it. Sweeps earlier nights on the way through.
    async fn claim_nightly(
        claims: &RwLock<HashMap<(i64, String), i64>>,
        character_id: i64,
        id: &str,
        now_seconds: i64,
    ) -> bool {
        let tonight = Self::night_epoch(now_seconds);
        let key = (character_id, id.to_string());
        let mut claims = claims.write().await;
        if Self::opened_since(claims.get(&key), tonight) {
            return false;
        }
        claims.retain(|_, &mut claimed| Self::night_epoch(claimed) >= tonight);
        claims.insert(key, now_seconds);
        true
    }

    /// Whether a recorded chest open falls on or after the night `epoch`.
    fn opened_since(opened: Option<&i64>, epoch: i64) -> bool {
        opened.is_some_and(|&opened| Self::night_epoch(opened) >= epoch)
    }

    /// Release a claim whose DB write failed, so a repaired storage layer can
    /// retry tonight. Removes only the timestamp this attempt inserted — a
    /// relog can rehydrate the key from the DB mid-write (`set_chest_opens`),
    /// and that value is the durable one.
    async fn rollback_chest_open_claim(
        &self,
        character_id: i64,
        entrance_id: &str,
        opened_game_seconds: i64,
    ) {
        let key = (character_id, entrance_id.to_string());
        let mut chest_opens = self.chest_opens.write().await;
        if chest_opens.get(&key) == Some(&opened_game_seconds) {
            chest_opens.remove(&key);
        }
    }

    /// Spend dungeon keys for the nightly chest reward; repeat opens show an empty chest.
    pub async fn open_dungeon_chest(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        auth_service: &crate::auth::AuthService,
    ) {
        let Some(entrance) = self.dungeon_defs.get(entrance_id) else {
            return;
        };
        let Some(character_id) = self.character_id_of(player_id).await else {
            return;
        };
        self.ensure_dungeon_runtime(entrance_id).await;

        let (player_pos, player_floor) = {
            let players = self.players.read().await;
            match players.get(player_id) {
                Some(p) if p.health > 0 => (p.position, p.floor_level),
                _ => return,
            }
        };

        let (chest_pos, total, position_check) = {
            let dungeons = self.dungeons.read().await;
            let Some(rt) = dungeons.get(entrance_id) else {
                return;
            };
            let total = rt.layouts.len() as u8;
            let last = match rt.layouts.last() {
                Some(l) => l,
                None => return,
            };
            let Some(chest) = last.chest else { return };
            let chest_pos = cell_center(&entrance.position(), total, chest);

            let check = if player_floor != -(total as i8) {
                Some("You must be on the deepest floor")
            } else {
                let dx = onlinerpg_shared::shortest_world_delta_x(chest_pos.x, player_pos.x);
                let dz = player_pos.z - chest_pos.z;
                (dx * dx + dz * dz > PROP_INTERACT_RANGE * PROP_INTERACT_RANGE)
                    .then_some("Too far from the chest")
            };
            (chest_pos, total, check)
        };
        if let Some(reason) = position_check {
            self.send_direct_message(
                player_id,
                ServerMessage::InteractionRejected {
                    reason: reason.to_string(),
                },
            )
            .await;
            return;
        }
        for depth in locked_depths(total) {
            if !self
                .require_key(player_id, entrance, depth, |key| {
                    format!("The chest is locked. It takes every floor key; you lack a {key}.")
                })
                .await
            {
                return;
            }
        }
        let now_seconds = self.current_total_game_seconds();
        if !self
            .claim_chest_open(character_id, entrance_id, now_seconds)
            .await
        {
            // Already claimed tonight: an item-less open swings the lid on
            // an empty box, for the clicker only.
            self.send_direct_message(
                player_id,
                ServerMessage::DungeonChestOpened {
                    entrance_id: entrance_id.to_string(),
                    player_id: *player_id,
                    item_def_ids: Vec::new(),
                    gold: 0,
                },
            )
            .await;
            return;
        }
        // Persist the claim before handing out loot: a crash between the two
        // costs the player a chest, the other order costs everyone a refill.
        let auth = auth_service.clone();
        let owner = entrance_id.to_string();
        if let Err(err) = super::auth_db(move || {
            auth.record_dungeon_chest_open(character_id, &owner, now_seconds)
        })
        .await
        {
            warn!("Failed to persist chest open for character {character_id}: {err}");
            self.rollback_chest_open_claim(character_id, entrance_id, now_seconds)
                .await;
            self.send_direct_message(
                player_id,
                ServerMessage::InteractionRejected {
                    reason: "The chest could not be saved; try again".to_string(),
                },
            )
            .await;
            return;
        }

        self.take_dungeon_keys(player_id, entrance, total).await;

        // Roll loot: guaranteed signature drops, then an independent chance
        // roll per pool item (doc/ITEM_TIERS.md — 던전당 기대 ~5회).
        let depth = total as i64;
        let (item_def_ids, gold) = {
            use rand::Rng;
            let mut rng = rand::thread_rng();
            let items = crate::world_drop_defs::roll_independent(
                self.item_defs
                    .dungeon_chest_chances(entrance)
                    .iter()
                    .map(|(id, chance)| (id.as_str(), *chance)),
                &mut rng,
            );
            let gold = rng.gen_range(depth * 500..=depth * 1500);
            (items, gold)
        };

        self.record_item_drops(&item_def_ids, false);
        self.eject_chest_loot(item_def_ids.clone(), chest_pos, player_floor, *player_id);
        let new_gold = {
            let mut gold_map = self.player_gold.write().await;
            let wallet = gold_map.entry(*player_id).or_insert(0);
            *wallet += gold;
            *wallet
        };
        self.record_gold_source(crate::metrics::GoldSource::DungeonChest, 1, gold)
            .await;
        self.mark_dirty(player_id).await;
        self.send_direct_message(player_id, ServerMessage::GoldUpdate { gold: new_gold })
            .await;

        info!(
            "Player {} opened dungeon chest '{}': {:?} + {} gold",
            self.player_name_of(player_id).await,
            entrance_id,
            item_def_ids,
            gold
        );
        self.publish_nearby(
            &player_pos,
            player_floor,
            ServerMessage::DungeonChestOpened {
                entrance_id: entrance_id.to_string(),
                player_id: *player_id,
                item_def_ids,
                gold,
            },
            None,
        )
        .await;
    }

    /// Eject reserved loot after the chest lid opens.
    fn eject_chest_loot(
        &self,
        item_def_ids: Vec<String>,
        chest_pos: Position,
        floor_level: i8,
        player_id: PlayerId,
    ) {
        let game_state = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(*super::combat::CHEST_LOOT_EJECT_DELAY).await;
            game_state
                .spawn_scattered_items(
                    item_def_ids,
                    chest_pos,
                    floor_level,
                    CHEST_LOOT_SCATTER_MIN,
                    CHEST_LOOT_SCATTER_MAX,
                    player_id,
                    true,
                )
                .await;
            game_state
                .spawn_world_drops(
                    chest_pos,
                    floor_level,
                    None,
                    Vec::new(),
                    player_id,
                    true,
                    true,
                )
                .await;
        });
    }

    /// Break a barrel/crate prop: holds swings for `PROP_SWING_IMPACT_DELAY`,
    /// broadcasts immediately, and opens the cell + spawns drops at impact.
    pub async fn break_dungeon_prop(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        depth: u8,
        prop_id: u32,
    ) {
        if Self::now_ms() < self.player_attack_hold(player_id).await {
            self.send_direct_message(
                player_id,
                ServerMessage::InteractionRejected {
                    reason: "Still swinging".to_string(),
                },
            )
            .await;
            return;
        }
        let broken_at = self
            .interact_with_dungeon_prop(
                player_id,
                entrance_id,
                depth,
                prop_id,
                "prop",
                |kind| matches!(kind, PropKind::Barrel | PropKind::Crate),
                |rt| &mut rt.broken_props,
                ServerMessage::DungeonPropBroken {
                    entrance_id: entrance_id.to_string(),
                    depth,
                    prop_id,
                    player_id: *player_id,
                },
            )
            .await;

        if let Some(prop_pos) = broken_at {
            let impact_delay = *super::combat::PROP_SWING_IMPACT_DELAY;
            self.hold_player_attack(player_id, impact_delay.as_millis() as u64)
                .await;
            let game_state = self.clone();
            let entrance_id = entrance_id.to_string();
            let player_id = *player_id;
            tokio::spawn(async move {
                tokio::time::sleep(impact_delay).await;
                game_state
                    .rebuild_dungeon_floor_passability(&entrance_id, depth)
                    .await;
                let drop_coin = rand::thread_rng().gen_bool(BROKEN_PROP_COIN_DROP_CHANCE);
                if drop_coin {
                    let drop_pos = game_state
                        .prop_wall_opposite_drop_position(&entrance_id, depth, prop_id, prop_pos)
                        .await;
                    game_state
                        .spawn_dungeon_coin_pile(drop_pos, -(depth as i8), player_id)
                        .await;
                }
                game_state
                    .spawn_prop_drops(&player_id, &entrance_id, depth, prop_pos, false)
                    .await;
            });
        }
    }

    /// Open a chest prop once; its drops are claimed by the opener.
    pub async fn open_dungeon_prop(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        depth: u8,
        prop_id: u32,
    ) {
        let opened_at = self
            .interact_with_dungeon_prop(
                player_id,
                entrance_id,
                depth,
                prop_id,
                "chest",
                |kind| matches!(kind, PropKind::Chest),
                |rt| &mut rt.opened_props,
                ServerMessage::DungeonPropOpened {
                    entrance_id: entrance_id.to_string(),
                    depth,
                    prop_id,
                },
            )
            .await;

        if let Some(chest_pos) = opened_at {
            let drop_pos = self
                .prop_wall_opposite_drop_position(entrance_id, depth, prop_id, chest_pos)
                .await;
            self.spawn_dungeon_coin_pile(drop_pos, -(depth as i8), *player_id)
                .await;
            self.spawn_prop_drops(player_id, entrance_id, depth, chest_pos, true)
                .await;
        }
    }

    /// A prop's key roll and world drops, claimed by whoever broke or opened it.
    async fn spawn_prop_drops(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        depth: u8,
        position: Position,
        chest: bool,
    ) {
        if let Some((recipient, key)) = self
            .roll_dungeon_key(
                player_id,
                entrance_id,
                depth,
                position,
                PROP_KEY_DROP_CHANCE,
            )
            .await
        {
            self.grant_dungeon_key(&recipient, &key, false).await;
        }
        self.spawn_world_drops(
            position,
            -(depth as i8),
            None,
            Vec::new(),
            *player_id,
            true,
            chest,
        )
        .await;
    }

    async fn spawn_dungeon_coin_pile(&self, position: Position, floor_level: i8, owner: PlayerId) {
        let instance_id = self.next_instance_id().await;
        self.spawn_ground_item(GroundItem {
            instance_id,
            item_def_id: super::COIN_PILE_ITEM_ID.to_string(),
            position,
            floor_level,
            quantity: 1,
            enchant: 0,
            dropped_by: None,
            claimed_by: Some(owner),
            cape_color: None,
            cape_texture: None,
        })
        .await;
    }

    async fn prop_wall_opposite_drop_position(
        &self,
        entrance_id: &str,
        depth: u8,
        prop_id: u32,
        cell_center_pos: Position,
    ) -> Position {
        const DROP_DIST: f32 = 0.85;
        let Some(entrance) = self.dungeon_defs.get(entrance_id) else {
            return cell_center_pos;
        };
        let dungeons = self.dungeons.read().await;
        let Some(layout) = dungeons
            .get(entrance_id)
            .and_then(|rt| rt.layouts.get((depth - 1) as usize))
        else {
            return cell_center_pos;
        };
        let preferred = layout
            .props
            .get(prop_id as usize)
            .and_then(|prop| {
                let (cdx, cdz) = prop_wall_opposite_dir(layout, prop.x, prop.z);
                ((cdx, cdz) != (0, 0)
                    && layout.is_carved(prop.x + cdx, prop.z + cdz)
                    && !layout.in_shaft(prop.x + cdx, prop.z + cdz))
                .then_some(Position {
                    x: cell_center_pos.x + cdx as f32 * DROP_DIST,
                    y: cell_center_pos.y,
                    z: cell_center_pos.z + cdz as f32 * DROP_DIST,
                })
            })
            .unwrap_or(cell_center_pos);
        let cache = self.passability_read();
        let cells = dungeon_floor_cells(&cache, &entrance.cache_key, depth);
        layout.walkable_drop_position_with_cells(
            &entrance.position(),
            &cell_center_pos,
            &preferred,
            cells,
        )
    }

    /// Shared handler for a click-to-interact dungeon prop (break a barrel/crate
    /// or open a chest). Validates the prop's kind, the player's floor and
    /// proximity to it, then claims the interaction in the runtime set chosen by
    /// `select_state`. On a fresh claim it broadcasts `on_success` to nearby
    /// players (the actor included) and returns the prop's world position (so
    /// the caller can spawn loot there); a failed check rejects the actor with a
    /// reason built from `noun`. Returns `None` (silent no-op) for a missing
    /// dungeon/prop/player, the wrong prop kind, or an already-claimed prop.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn interact_with_dungeon_prop(
        &self,
        player_id: &PlayerId,
        entrance_id: &str,
        depth: u8,
        prop_id: u32,
        noun: &str,
        is_kind: impl Fn(PropKind) -> bool,
        select_state: impl Fn(&mut DungeonRuntime) -> &mut HashMap<u8, HashSet<u32>>,
        on_success: ServerMessage,
    ) -> Option<Position> {
        if depth == 0 {
            return None;
        }
        let entrance = self.dungeon_defs.get(entrance_id)?;
        self.ensure_dungeon_runtime(entrance_id).await;

        let (player_pos, player_floor) = {
            let players = self.players.read().await;
            match players.get(player_id) {
                Some(p) if p.health > 0 => (p.position, p.floor_level),
                _ => return None,
            }
        };

        // Validate against the layout + claim the interaction under the dungeon
        // lock. `Some(Err)` → reject with a reason, `Some(Ok(pos))` → newly
        // claimed (with the prop's world position), `None` → already claimed or
        // missing (silent no-op).
        let outcome: Option<Result<Position, String>> = {
            let mut dungeons = self.dungeons.write().await;
            let rt = dungeons.get_mut(entrance_id)?;
            let prop = match rt
                .layouts
                .get((depth - 1) as usize)
                .and_then(|l| l.props.get(prop_id as usize))
            {
                Some(p) => *p,
                None => return None,
            };
            if !is_kind(prop.kind) {
                return None;
            }
            match check_prop_reach(
                &entrance.position(),
                depth,
                &prop,
                &player_pos,
                player_floor,
                noun,
            ) {
                Err(reason) => Some(Err(reason)),
                Ok(prop_pos) => select_state(rt)
                    .entry(depth)
                    .or_default()
                    .insert(prop_id)
                    .then_some(Ok(prop_pos)),
            }
        };

        match outcome {
            Some(Err(reason)) => {
                self.send_direct_message(player_id, ServerMessage::InteractionRejected { reason })
                    .await;
                None
            }
            Some(Ok(prop_pos)) => {
                self.publish_nearby(&player_pos, player_floor, on_success, None)
                    .await;
                Some(prop_pos)
            }
            None => None,
        }
    }

    /// Debug helper: reset all destructible/openable prop state for a dungeon
    /// instance and push empty snapshots to players currently on its floors.
    pub async fn debug_reset_dungeon_props(&self, entrance_id: &str) {
        if self.dungeon_defs.get(entrance_id).is_none() {
            return;
        }
        self.ensure_dungeon_runtime(entrance_id).await;
        let layouts = {
            let mut dungeons = self.dungeons.write().await;
            let Some(rt) = dungeons.get_mut(entrance_id) else {
                return;
            };
            rt.broken_props.clear();
            rt.opened_props.clear();
            rt.cart_offsets.clear();
            rt.layouts.clone()
        };
        for layout in &layouts {
            self.rebuild_dungeon_floor_passability(entrance_id, layout.depth)
                .await;
        }
        self.interest_lock()
            .reset_dungeon_props(entrance_id, &layouts, PropKind::is_interactive);
    }

    /// Sunset: mined ore heaps and crystals fill back in and pushed carts
    /// roll back to their spots.
    pub(super) async fn restore_mine_props(&self) {
        let restored: Vec<(String, Vec<FloorLayout>)> = {
            let mut dungeons = self.dungeons.write().await;
            dungeons
                .iter_mut()
                .filter_map(|(id, rt)| {
                    let mut depths: HashSet<u8> = rt.cart_offsets.drain().map(|(d, _)| d).collect();
                    for (depth, ids) in rt.broken_props.iter_mut() {
                        let Some(layout) = rt.layouts.get((*depth - 1) as usize) else {
                            continue;
                        };
                        let before = ids.len();
                        ids.retain(|&i| {
                            !layout
                                .props
                                .get(i as usize)
                                .is_some_and(|p| p.kind.is_minable())
                        });
                        if ids.len() != before {
                            depths.insert(*depth);
                        }
                    }
                    let layouts: Vec<FloorLayout> = depths
                        .into_iter()
                        .filter_map(|d| rt.layouts.get((d - 1) as usize).cloned())
                        .collect();
                    (!layouts.is_empty()).then(|| (id.clone(), layouts))
                })
                .collect()
        };
        for (id, layouts) in restored {
            for layout in &layouts {
                self.rebuild_dungeon_floor_passability(&id, layout.depth)
                    .await;
            }
            self.interest_lock()
                .reset_dungeon_props(&id, &layouts, |k| {
                    k.is_minable() || k == PropKind::MineRailCart
                });
        }
    }

    /// Track floor occupancy and monster lifecycles across dungeon floor
    /// changes (stairs, death respawn, disconnect, login rehydrate).
    /// `old_pos`/`new_pos` locate the dungeon for each side — on respawn
    /// the new position is the world spawn, far from the footprint.
    pub(crate) async fn handle_player_floor_change(
        &self,
        player_id: &PlayerId,
        old_floor: i8,
        new_floor: i8,
        old_pos: &Position,
        new_pos: &Position,
    ) {
        if old_floor >= 0 && new_floor >= 0 {
            return;
        }
        if old_floor < 0 {
            if let Some(entrance) = self.dungeon_defs.entrance_at(old_pos.x, old_pos.z) {
                self.leave_dungeon_floor(player_id, &entrance.id, (-old_floor) as u8)
                    .await;
            }
        }
        if new_floor < 0 {
            if let Some(entrance) = self.dungeon_defs.entrance_at(new_pos.x, new_pos.z) {
                self.enter_dungeon_floor(player_id, &entrance.id, (-new_floor) as u8)
                    .await;
            }
        }
    }

    async fn enter_dungeon_floor(&self, player_id: &PlayerId, entrance_id: &str, depth: u8) {
        self.ensure_dungeon_runtime(entrance_id).await;
        {
            let mut dungeons = self.dungeons.write().await;
            let Some(rt) = dungeons.get_mut(entrance_id) else {
                return;
            };
            let Some(layout) = rt.layouts.get((depth - 1) as usize) else {
                return;
            };
            let slots: Vec<SpawnSlot> = layout
                .spawns
                .iter()
                .map(|s| SpawnSlot {
                    alive_monster_id: None,
                    respawn_at_ms: 0,
                    is_boss: s.is_boss,
                })
                .collect();
            rt.floors
                .entry(depth)
                .or_insert_with(|| FloorRuntime {
                    slots,
                    players: HashMap::new(),
                })
                .players
                .insert(*player_id, Self::now_ms());
        }
        self.reconcile_view(player_id).await;
        self.populate_dungeon_floor(entrance_id, depth).await;
        self.send_floor_statues(player_id, entrance_id, depth).await;
    }

    /// Claim free slots, spawn their monsters, and record the ids.
    pub(crate) async fn populate_dungeon_floor(&self, entrance_id: &str, depth: u8) {
        let Some(entrance) = self.dungeon_defs.get(entrance_id) else {
            return;
        };
        let now = Self::now_ms();

        let to_spawn: Vec<(usize, i32, i32, String, bool)> = {
            let mut dungeons = self.dungeons.write().await;
            let Some(rt) = dungeons.get_mut(entrance_id) else {
                return;
            };
            let Some(layout) = rt.layouts.get((depth - 1) as usize) else {
                return;
            };
            let specs = layout.spawns.clone();
            let Some(fr) = rt.floors.get_mut(&depth) else {
                return;
            };
            let mut claimed = Vec::new();
            for (i, slot) in fr.slots.iter_mut().enumerate() {
                if slot.alive_monster_id.is_none() && now >= slot.respawn_at_ms {
                    // Claim under the lock so concurrent callers can't
                    // double-spawn the slot.
                    slot.alive_monster_id = Some(String::new());
                    let spec = &specs[i];
                    claimed.push((
                        i,
                        spec.x,
                        spec.z,
                        spec.monster_type.clone(),
                        spec.aggressive,
                    ));
                }
            }
            claimed
        };

        for (slot_idx, cx, cz, monster_type, aggressive) in to_spawn {
            let level = entrance.monster_level(self.def_level(&monster_type), depth);
            let pos = cell_center(&entrance.position(), depth, (cx, cz));
            let spawned = self
                .spawn_monster(
                    monster_type,
                    pos,
                    0.0,
                    -(depth as i8),
                    crate::types::MonsterLifecycle::DungeonSlot,
                    Some(level),
                    aggressive,
                )
                .await;

            let mut dungeons = self.dungeons.write().await;
            let slot = if let Some(fr) = dungeons
                .get_mut(entrance_id)
                .and_then(|rt| rt.floors.get_mut(&depth))
            {
                fr.slots.get_mut(slot_idx)
            } else {
                None
            };
            match (slot, spawned) {
                (Some(slot), Some(monster)) => {
                    slot.alive_monster_id = Some(monster.id.clone());
                    let is_boss = slot.is_boss;
                    drop(dungeons);
                    let mut index = self.dungeon_monsters.write().await;
                    index.insert(
                        monster.id.clone(),
                        DungeonMonsterRef {
                            entrance_id: entrance_id.to_string(),
                            depth,
                            slot: slot_idx,
                            is_boss,
                        },
                    );
                    drop(index);
                }
                (Some(slot), None) => {
                    slot.alive_monster_id = None;
                    slot.respawn_at_ms = now + SPAWN_RETRY_MS;
                }
                _ => {}
            }
        }
    }

    /// Warning-time saves still belong to the visit being evicted.
    pub(super) async fn dungeon_save_epoch(&self) -> i64 {
        self.dungeon_reset
            .read()
            .await
            .completed_epoch
            .unwrap_or_else(|| Self::night_epoch(self.current_total_game_seconds()))
    }

    /// Sunset returns occupants to the entrance and revives the guardians.
    pub async fn tick_dungeon_reset(&self) {
        let epoch = Self::night_epoch(self.current_total_game_seconds());
        {
            let mut reset = self.dungeon_reset.write().await;
            match reset.started_epoch {
                None => {
                    reset.started_epoch = Some(epoch);
                    reset.completed_epoch = Some(epoch);
                    return;
                }
                Some(seen) if seen >= epoch => return,
                Some(_) => reset.started_epoch = Some(epoch),
            }
        }
        self.reset_dungeons(epoch).await;
    }

    /// Evict occupants before clearing empty floors; props and doors persist
    /// except mined ore and pushed carts, which are restored.
    async fn reset_dungeons(&self, epoch: i64) {
        let warned: Vec<PlayerId> = {
            let dungeons = self.dungeons.read().await;
            dungeons
                .values()
                .flat_map(|rt| rt.floors.values())
                .flat_map(|fr| fr.players.keys().copied())
                .collect::<HashSet<_>>()
                .into_iter()
                .collect()
        };
        let warning = async {
            if !warned.is_empty() {
                self.send_direct_message_to_players(&warned, ServerMessage::DungeonReset)
                    .await;
                tokio::time::sleep(DUNGEON_RESET_WARNING_DURATION).await;
            }
        };
        let (_, mazes) = tokio::join!(warning, self.prepare_night_mazes(epoch));

        // Finish in-flight logins before collecting occupants.
        let _sessions = self.lock_character_sessions().await;
        let evicted = self.evict_and_swap_dungeons(epoch, mazes).await;
        for (player_id, at) in &evicted {
            // A corpse revives at the entrance rather than where it fell.
            self.teleport_player(player_id, *at, 0.0, 0).await;
            // Sunset can empty every dungeon at once; don't hold the tick.
            tokio::task::yield_now().await;
        }
        let evicted_ids: Vec<PlayerId> = evicted.iter().map(|(id, _)| *id).collect();
        self.send_direct_message_to_players(
            &evicted_ids,
            ServerMessage::SystemMessage {
                localization: None,
                message: "A roar wakes far below, the dark takes you, and you come to at the \
                          entrance."
                    .to_string(),
            },
        )
        .await;

        self.clear_boss_damage().await;
        self.restore_mine_props().await;
        self.dungeon_reset.write().await.completed_epoch = Some(epoch);
        info!(
            "Dungeons reset for the new night; {} occupant(s) returned to the surface",
            evicted.len()
        );
    }

    async fn leave_dungeon_floor(&self, player_id: &PlayerId, entrance_id: &str, depth: u8) {
        let alive_ids = {
            let mut dungeons = self.dungeons.write().await;
            let Some(fr) = dungeons
                .get_mut(entrance_id)
                .and_then(|rt| rt.floors.get_mut(&depth))
            else {
                return;
            };
            fr.players.remove(player_id);
            if !fr.players.is_empty() {
                return;
            }
            // Preserve respawn timers when clearing the floor.
            fr.slots
                .iter_mut()
                .filter_map(|slot| slot.alive_monster_id.take())
                .filter(|id| !id.is_empty())
                .collect::<Vec<_>>()
        };

        self.despawn_dungeon_monsters(alive_ids).await;
    }

    pub(super) async fn despawn_dungeon_monsters(&self, ids: Vec<String>) {
        {
            let mut index = self.dungeon_monsters.write().await;
            for id in &ids {
                index.remove(id);
            }
        }
        self.despawn_monsters(ids).await;
    }

    /// Periodic tick: refill expired spawn slots on occupied floors so
    /// monsters respawn while players camp a floor.
    pub async fn tick_dungeons(&self) {
        let occupied: Vec<(String, u8)> = {
            let dungeons = self.dungeons.read().await;
            dungeons
                .iter()
                .flat_map(|(id, rt)| {
                    rt.floors
                        .iter()
                        .filter(|(_, fr)| !fr.players.is_empty())
                        .map(|(depth, _)| (id.clone(), *depth))
                })
                .collect()
        };
        for (entrance_id, depth) in occupied {
            self.populate_dungeon_floor(&entrance_id, depth).await;
        }
    }

    /// Clamp loot drops onto reachable non-shaft floor, respecting walls and closed doors.
    pub(super) async fn loot_drop_position(
        &self,
        origin: Position,
        floor_level: i8,
        preferred: Position,
    ) -> Position {
        let mut batch = [preferred];
        self.loot_drop_positions(origin, floor_level, &mut batch)
            .await;
        batch[0]
    }

    pub(super) async fn loot_drop_positions(
        &self,
        origin: Position,
        floor_level: i8,
        positions: &mut [Position],
    ) {
        if positions.is_empty() || floor_level > 0 {
            return;
        }
        if floor_level == 0 {
            for pos in positions {
                if let Some(entrance) = self.dungeon_defs.entrance_at(pos.x, pos.z) {
                    *pos = entrance.entrance_shaft.surface_drop_position(
                        &entrance.position(),
                        &origin,
                        pos,
                    );
                }
            }
            return;
        }
        let Some(entrance) = self.dungeon_defs.entrance_at(origin.x, origin.z) else {
            return;
        };
        let depth = floor_level.unsigned_abs();
        let mut dungeons = self.dungeons.read().await;
        if !dungeons.contains_key(&entrance.id) {
            drop(dungeons);
            self.ensure_dungeon_runtime(&entrance.id).await;
            dungeons = self.dungeons.read().await;
        }
        let Some(layout) = dungeons
            .get(&entrance.id)
            .and_then(|rt| rt.layouts.get(depth as usize - 1))
        else {
            return;
        };
        let cache = self.passability_read();
        let cells = dungeon_floor_cells(&cache, &entrance.cache_key, depth);
        let entrance_pos = entrance.position();
        for pos in positions {
            *pos = layout.walkable_drop_position_with_cells(&entrance_pos, &origin, pos, cells);
        }
    }

    /// Mark a dungeon monster's slot for respawn and roll its floor key for
    /// `finder`, the loot owner: who gets which key once the blow lands.
    pub(super) async fn on_dungeon_monster_dead(
        &self,
        monster_id: &str,
        finder: &PlayerId,
        position: Position,
        auth: Option<&crate::auth::AuthService>,
    ) -> Option<(PlayerId, String)> {
        let entry = {
            let mut index = self.dungeon_monsters.write().await;
            index.remove(monster_id)
        };
        let entry = entry?;
        let respawn_at_ms = if entry.is_boss {
            BOSS_RESPAWN_NEVER
        } else {
            let respawn_ms = monster_respawn_ms(
                self.dungeon_band_population(&entry.entrance_id, entry.depth)
                    .await,
            );
            Self::now_ms() + respawn_ms
        };

        {
            let mut dungeons = self.dungeons.write().await;
            let rt = dungeons.get_mut(&entry.entrance_id)?;
            let slot = rt.floors.get_mut(&entry.depth)?.slots.get_mut(entry.slot)?;
            slot.alive_monster_id = None;
            slot.respawn_at_ms = respawn_at_ms;
        }
        if entry.is_boss {
            info!(
                "Guardian of '{}' fell at depth {}",
                entry.entrance_id, entry.depth
            );
            if let Some(def) = self.dungeon_defs.get(&entry.entrance_id) {
                // Off the kill path: the killer's loot and XP don't wait on
                // the title writes.
                let game_state = self.clone();
                let monster_id = monster_id.to_string();
                let boss = def.boss.clone();
                let auth = auth.cloned();
                tokio::spawn(async move {
                    game_state
                        .grant_boss_kill_titles(&monster_id, &boss, auth.as_ref())
                        .await;
                });
            }
            return None;
        }
        self.roll_dungeon_key(
            finder,
            &entry.entrance_id,
            entry.depth,
            position,
            KEY_DROP_CHANCE,
        )
        .await
    }

    /// One key roll for a loot event at `depth`, claimed for `finder` or a
    /// party member sharing the kill. Dice first: the checks take locks.
    pub(super) async fn roll_dungeon_key(
        &self,
        finder: &PlayerId,
        entrance_id: &str,
        depth: u8,
        position: Position,
        chance: f64,
    ) -> Option<(PlayerId, String)> {
        if !rand::thread_rng().gen_bool(chance) {
            return None;
        }
        let total = self.dungeons.read().await.get(entrance_id)?.layouts.len() as u8;
        let mut candidates = vec![*finder];
        candidates.extend(
            self.party_members_sharing_kill(finder, position, -(depth as i8))
                .await,
        );
        let now_seconds = self.current_total_game_seconds();
        for candidate in candidates {
            let Some(key) = self
                .dungeon_key_candidate(&candidate, entrance_id, depth, total)
                .await
            else {
                continue;
            };
            let Some(character_id) = self.character_id_of(&candidate).await else {
                continue;
            };
            if Self::claim_nightly(&self.key_finds, character_id, &key, now_seconds).await {
                return Some((candidate, key));
            }
        }
        None
    }

    /// Put a rolled key straight in the bag, where it cannot be missed.
    /// Carry weight is not checked: a key on the floor is anyone's.
    pub(super) async fn grant_dungeon_key(&self, player_id: &PlayerId, key: &str, from_kill: bool) {
        self.record_item_drops(&[key.to_string()], from_kill);
        if let Some((position, _, floor_level, name)) = self.player_pose(player_id).await {
            info!(
                "{name} found {key} at {}",
                crate::dungeon_defs::place_label(&position, floor_level)
            );
        }
        if !self.give_item(player_id, key).await {
            return;
        }
        self.send_system_message(
            player_id,
            localized(
                "server.dungeonKeyFound",
                format!("You found a {}.", self.item_name(key)),
            )
            .with_param("item", key.to_string()),
        )
        .await;
    }

    /// The key `finder` could use from a drop at `depth`: none while they
    /// carry it or once tonight's chest is spent.
    pub(super) async fn dungeon_key_candidate(
        &self,
        finder: &PlayerId,
        entrance_id: &str,
        depth: u8,
        total: u8,
    ) -> Option<String> {
        let entrance = self.dungeon_defs.get(entrance_id)?;
        let key = entrance.key_item_id(key_depth_for(depth, total)?);
        if self.holds_item(finder, &key).await {
            return None;
        }
        let character_id = self.character_id_of(finder).await?;
        let tonight = Self::night_epoch(self.current_total_game_seconds());
        (!self
            .chest_opened_tonight(character_id, entrance_id, tonight)
            .await)
            .then_some(key)
    }

    /// Infer the dungeon floor for an arbitrary position (used by debug
    /// teleports): if it lies in a dungeon footprint and its Y matches a
    /// floor's world Y, return that floor; otherwise 0 (surface). The only
    /// place a floor is read off a Y — everywhere else it is server state.
    pub(crate) async fn dungeon_floor_for_position(&self, position: &Position) -> i8 {
        /// How near a floor's world Y a position must sit to read as that floor.
        const FLOOR_Y_TOLERANCE: f32 = 2.5;
        let Some(entrance) = self.dungeon_defs.entrance_at(position.x, position.z) else {
            return 0;
        };
        self.ensure_dungeon_runtime(&entrance.id).await;
        let total = {
            let dungeons = self.dungeons.read().await;
            dungeons
                .get(&entrance.id)
                .map(|d| d.layouts.len())
                .unwrap_or(0)
        };
        for depth in 1..=total {
            let y = floor_world_y(entrance.y, depth as u8);
            if (position.y - y).abs() <= FLOOR_Y_TOLERANCE {
                return -(depth as i8);
            }
        }
        0
    }

    /// Restore a dungeon visit, or return an expired visit to its entrance.
    pub(crate) async fn rehydrate_dungeon_player(
        &self,
        player: &mut Player,
        saved_epoch: Option<i64>,
    ) -> bool {
        let Some(entrance) = self
            .dungeon_defs
            .entrance_at(player.position.x, player.position.z)
        else {
            warn!(
                "Player {} saved at dungeon floor {} but no entrance covers ({:.1}, {:.1})",
                player.id, player.floor_level, player.position.x, player.position.z
            );
            return false;
        };
        let epoch = Self::night_epoch(self.current_total_game_seconds());
        let to_entrance = |player: &mut Player| {
            player.position = entrance.position();
            player.rotation = 0.0;
            player.floor_level = 0;
        };
        if saved_epoch.is_none_or(|saved| saved < epoch) {
            to_entrance(player);
            info!(player = %player.name, dungeon = %entrance.id, "Offline dungeon visit reset");
            return true;
        }
        self.ensure_dungeon_runtime(&entrance.id).await;
        let depth = (-i16::from(player.floor_level)) as usize;
        let known_floor = {
            let dungeons = self.dungeons.read().await;
            dungeons
                .get(&entrance.id)
                .is_some_and(|d| depth >= 1 && depth <= d.layouts.len())
        };
        if !known_floor {
            return false;
        }
        // The maze can differ within one night across a restart; rock and
        // prop cells are sealed on every side.
        let sealed = onlinerpg_shared::pathfinding::is_cell_sealed(
            &self.passability_read(),
            player.position.x,
            player.position.z,
            onlinerpg_shared::dungeon::passability_floor_for_level(player.floor_level),
            None,
        );
        // The lift left, or the restart sent it back up.
        let beside_lift = if sealed {
            let dungeons = self.dungeons.read().await;
            let origin = entrance.position();
            let (x, z) = world_to_cell(&origin, player.position.x, player.position.z);
            dungeons
                .get(&entrance.id)
                .and_then(|d| d.layouts[depth - 1].lift_at(x, z))
                .map(|lift| cell_center(&origin, depth as u8, lift.lift_landing_cell()))
        } else {
            None
        };
        if let Some(landing) = beside_lift {
            player.position = landing;
        } else if sealed {
            info!(
                player = %player.name,
                dungeon = %entrance.id,
                depth,
                "Dungeon visit reset: saved cell is sealed in tonight's maze"
            );
            to_entrance(player);
            return true;
        }
        info!(
            "Player {} rehydrated in dungeon '{}' at depth {}",
            player.name, entrance.id, depth
        );
        true
    }
}
