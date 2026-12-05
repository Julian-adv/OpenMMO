//! Server-approved walking and door handling for fixed and moving targets.
//! [`WalkTo`] and [`Tuning`] define arrival and retry behavior.

use std::sync::Arc;

const WALK_SEGMENT_DISTANCE: f32 = 27.0;
use std::time::{Duration, Instant};

use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::housing::WallDirection;
use onlinerpg_shared::messages::MoveStatus;
use onlinerpg_shared::pathfinding;
use onlinerpg_shared::{ClientMessage, PlayerId, Position};
use tokio::sync::Mutex;

use super::long_route::{toward, LongRoute, MAX_LEG};
use crate::dungeon::{DoorApproach, Dungeon};
use crate::geom::PlanarDelta;
use crate::state::SharedState;

const APPROACH_RANGE: f32 = 1.0;

const PICKUP_ARRIVE_RANGE: f32 = 2.0;
/// The server stands bodies on a 1 m grid, so a walk to an exact point can
/// end up to half a cell diagonal away from it.
const PLACE_ARRIVE_RANGE: f32 = 0.75;

const SCHEDULE_ARRIVAL_RADIUS: f32 = 2.0;

const MAX_CHASE_DISTANCE: f32 = 20.0;

const REROUTE_THRESHOLD: f32 = 1.5;

const MAX_CHASE_SECS: f32 = 15.0;

const MAX_APPROACH_SECS: f32 = 30.0;

const MAX_PICKUP_WALK_SECS: f32 = 12.0;

const MAX_POINT_WALK_SECS: f32 = 15.0;

pub const MAX_DOORS_PER_WALK: usize = 6;

const MAX_CHASE_DOORS: usize = 2;

const DOOR_TOGGLE_WAIT: Duration = Duration::from_millis(400);

const MAX_DOOR_PROBES: usize = 6;

const MAX_DOOR_SEARCH_DIST: f32 = 40.0;

/// A shut door is opened as a shortcut when the walk through it is this
/// fraction of the open route or less, and shorter by `SHORTCUT_MIN_SAVING`.
const SHORTCUT_RATIO: f32 = 0.6;

const SHORTCUT_MIN_SAVING: f32 = 15.0;

const MAX_SHORTCUT_DOORS: usize = 3;

pub enum WalkTo<'a> {
    Monster(&'a str),
    Character(&'a PlayerId),
    GroundItem(u64),

    Point {
        pos: Position,
        floor_level: i8,
        arrive_range: f32,
    },

    Place {
        x: f32,
        z: f32,
        floor: u8,
    },

    Schedule {
        x: f32,
        z: f32,
        floor: u8,
    },
}

struct Tuning {
    arrive_range: f32,

    max_distance: f32,
    max_secs: f32,

    needs_clear_line: bool,
    max_doors: usize,
}

impl WalkTo<'_> {
    fn position(&self, s: &SharedState) -> Option<Position> {
        match self {
            Self::Monster(id) => s.live_monster(*id).map(|m| m.position),
            Self::Character(id) => s.nearby_players.get(*id).map(|p| p.position),
            Self::GroundItem(id) => s.ground_item(*id).map(|i| i.position),
            Self::Point { pos, .. } => Some(*pos),
            Self::Place { x, z, .. } | Self::Schedule { x, z, .. } => Some(Position {
                x: *x,
                y: 0.0,
                z: *z,
            }),
        }
    }

    fn floor(&self, s: &SharedState) -> u8 {
        let level = match self {
            Self::Monster(id) => s.nearby_monsters.get(*id).map(|m| m.floor_level),
            Self::Character(id) => s.nearby_players.get(*id).map(|p| p.floor_level),
            Self::GroundItem(id) => s.ground_item(*id).map(|i| i.floor_level),
            Self::Point { floor_level, .. } => Some(*floor_level),
            Self::Place { floor, .. } | Self::Schedule { floor, .. } => return *floor,
        };
        onlinerpg_shared::dungeon::passability_floor_for_level(level.unwrap_or(0))
    }

    fn tuning(&self, s: &SharedState) -> Tuning {
        match self {
            // Characters carry a little arrive slack over APPROACH_RANGE so
            // reaching the pulled-back path goal always counts as in range.
            Self::Character(_) => Tuning {
                arrive_range: APPROACH_RANGE + 0.2,
                max_distance: WALK_SEGMENT_DISTANCE,
                max_secs: MAX_APPROACH_SECS,
                needs_clear_line: false,
                max_doors: MAX_CHASE_DOORS,
            },
            Self::Monster(id) => Tuning {
                arrive_range: if s.retry_closer_for(id) {
                    (s.attack_approach_range() - 0.5).max(0.5)
                } else {
                    s.attack_approach_range()
                },
                max_distance: MAX_CHASE_DISTANCE,
                max_secs: MAX_CHASE_SECS,
                needs_clear_line: true,
                max_doors: MAX_CHASE_DOORS,
            },
            Self::GroundItem(_) => Tuning {
                arrive_range: PICKUP_ARRIVE_RANGE,
                max_distance: WALK_SEGMENT_DISTANCE,
                max_secs: MAX_PICKUP_WALK_SECS,
                needs_clear_line: false,
                max_doors: MAX_CHASE_DOORS,
            },
            // A fixed point is only ever offered once we share its room, so
            // the sight radius is slack, not a leash.
            Self::Point { arrive_range, .. } => Tuning {
                arrive_range: *arrive_range,
                max_distance: WALK_SEGMENT_DISTANCE,
                max_secs: MAX_POINT_WALK_SECS,
                needs_clear_line: false,
                max_doors: MAX_CHASE_DOORS,
            },
            Self::Place { .. } | Self::Schedule { .. } => Tuning {
                arrive_range: PLACE_ARRIVE_RANGE,
                max_distance: f32::INFINITY,
                max_secs: f32::INFINITY,
                needs_clear_line: false,
                max_doors: MAX_DOORS_PER_WALK,
            },
        }
    }
}

impl std::fmt::Display for WalkTo<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Monster(id) => f.write_str(id),
            Self::Character(id) => write!(f, "{id}"),
            Self::GroundItem(id) => write!(f, "item {id}"),
            Self::Point { pos, .. } => write!(f, "point ({:.1}, {:.1})", pos.x, pos.z),
            Self::Place { x, z, .. } | Self::Schedule { x, z, .. } => {
                write!(f, "({x:.1}, {z:.1})")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LostReason {
    TargetGone,

    PlayerDied,

    TooFar(f32),

    Timeout,

    NoPath,

    LockedDoor,

    Desynced,
}

impl LostReason {
    pub fn clause(&self) -> String {
        match self {
            Self::TargetGone => "your target is no longer there".to_string(),
            Self::PlayerDied => "you died on the way".to_string(),
            Self::TooFar(d) => format!("your target is {d:.0}m away, beyond your reach"),
            Self::Timeout => "you ran out of time before arriving".to_string(),
            Self::NoPath => "no route leads there from here".to_string(),
            Self::LockedDoor => {
                "the way on is a locked door and you hold no key for it".to_string()
            }
            Self::Desynced => "the ground kept refusing your steps".to_string(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Walked {
    Arrived,

    Lost(LostReason),
    Error,
}

pub async fn walk(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    background: bool,
    sprint: Option<bool>,
) -> Walked {
    let mut owned_request = None;
    let result = walk_inner(state, to, background, sprint, &mut owned_request).await;
    let mut s = state.lock().await;
    if owned_request == Some(s.move_request_id)
        && s.move_status
            .is_none_or(|status| matches!(status, MoveStatus::Moving | MoveStatus::Searching))
    {
        let _ = s
            .send_flagged_command(ClientMessage::PlayerMoveStop { request_id: 0 }, background)
            .await;
    }
    result
}

async fn walk_inner(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    background: bool,
    sprint: Option<bool>,
    owned_request: &mut Option<u32>,
) -> Walked {
    let tuning = to.tuning(&*state.lock().await);
    let schedule = matches!(to, WalkTo::Schedule { .. });
    let fixed = matches!(to, WalkTo::Place { .. } | WalkTo::Schedule { .. });
    let started = Instant::now();
    let mut last_goal: Option<(f32, f32)> = None;
    let mut request_id = None;
    let mut request_is_final = false;
    let mut request_from: Option<(f32, f32)> = None;
    let mut sent_at = Instant::now();
    let mut doors_opened = 0;
    let mut shortcut_checked = false;
    let mut long_route = LongRoute::default();
    let mut request_is_planned = false;
    let relocations = state.lock().await.relocations;
    loop {
        if started.elapsed().as_secs_f32() > tuning.max_secs {
            return Walked::Lost(LostReason::Timeout);
        }
        if schedule && request_id.is_none() && !shortcut_checked {
            shortcut_checked = true;
            let target = {
                let s = state.lock().await;
                (s.passability_floor() == to.floor(&s) && !s.schedule_combat_active())
                    .then(|| to.position(&s))
                    .flatten()
            };
            if let Some(target) = target {
                if doors_opened < tuning.max_doors
                    && open_shortcut_door(
                        state,
                        (target.x, target.z),
                        background,
                        sprint,
                        owned_request,
                    )
                    .await
                {
                    doors_opened += 1;
                }
                continue;
            }
        }
        let mut s = state.lock().await;
        if s.relocations != relocations {
            return Walked::Lost(LostReason::Desynced);
        }
        if schedule && s.schedule_combat_active() {
            if request_id == Some(s.move_request_id)
                && s.send_flagged_command(
                    ClientMessage::PlayerMoveStop { request_id: 0 },
                    background,
                )
                .await
                .is_err()
            {
                return Walked::Error;
            }
            request_id = None;
            *owned_request = None;
            last_goal = None;
            drop(s);
            tokio::time::sleep(Duration::from_millis(50)).await;
            continue;
        }
        let Some(target) = to.position(&s) else {
            return Walked::Lost(LostReason::TargetGone);
        };
        let Some(me) = s.self_player.as_ref().filter(|p| p.health > 0) else {
            return Walked::Lost(LostReason::PlayerDied);
        };
        let delta = PlanarDelta::between(&me.position, &target);
        let target_floor = to.floor(&s);
        let already_stopped = request_id.is_none()
            && !matches!(
                s.move_status,
                Some(MoveStatus::Moving | MoveStatus::Searching)
            );
        if (!schedule || already_stopped)
            && delta.dist <= tuning.arrive_range
            && s.passability_floor() == target_floor
            && !(tuning.needs_clear_line && s.attack_line_blocked(target.x, target.z))
        {
            return Walked::Arrived;
        }
        if delta.dist > tuning.max_distance {
            return Walked::Lost(LostReason::TooFar(delta.dist));
        }
        let status = (request_id == Some(s.move_request_id))
            .then_some(s.move_status)
            .flatten();
        if request_id.is_some() && request_id != Some(s.move_request_id) {
            return Walked::Lost(LostReason::Desynced);
        }
        let terminal = status
            .is_some_and(|status| !matches!(status, MoveStatus::Moving | MoveStatus::Searching));
        // A leg of a long walk can stop beside the target itself.
        if schedule
            && terminal
            && delta.dist <= SCHEDULE_ARRIVAL_RADIUS
            && s.passability_floor() == target_floor
            && !house_wall_between(&s, &me.position, &target)
            && matches!(
                status,
                Some(MoveStatus::Arrived | MoveStatus::Partial | MoveStatus::Blocked)
            )
        {
            if status != Some(MoveStatus::Arrived) {
                tracing::info!(
                    npc = me.name,
                    player_id = s.self_player_id.map(PlayerId::get),
                    status = status.map(tracing::field::debug),
                    requested_x = target.x,
                    requested_z = target.z,
                    requested_floor = target_floor,
                    x = me.position.x,
                    y = me.position.y,
                    z = me.position.z,
                    floor = s.self_floor_level,
                    "Schedule move completed near the target"
                );
            }
            return Walked::Arrived;
        }
        let stuck = status != Some(MoveStatus::Arrived)
            && request_from.is_some_and(|(x, z)| {
                PlanarDelta::to_xz(&me.position, x, z).dist <= REROUTE_THRESHOLD
            });
        let schedule_failed = schedule && terminal && (request_is_final || stuck);
        if !fixed || request_id.is_none() || terminal {
            let mut goal = (target.x, target.z);
            let mut final_goal = true;
            if !schedule_failed && s.passability_floor() != target_floor {
                let route = s.find_path_to(target.x, target.z, target_floor);
                if let Some(point) = route
                    .waypoints
                    .iter()
                    .find(|p| p.floor != s.passability_floor())
                {
                    goal = (point.x, point.z);
                    final_goal = false;
                }
            }
            let stalled = terminal && status != Some(MoveStatus::Arrived);
            if let Some(leg) = last_goal.filter(|_| stalled && request_is_planned) {
                long_route.leg_failed(s.world_cache.read().unwrap().passability_cache(), leg);
            }
            let here = (me.position.x, me.position.z);
            let mut planned = None;
            if PlanarDelta::to_xz(&me.position, goal.0, goal.1).dist > MAX_LEG {
                if fixed && target_floor == 0 && s.passability_floor() == 0 {
                    let world = s.world_cache.read().unwrap();
                    planned = long_route.leg(world.passability_cache(), here, goal);
                }
                goal = planned.unwrap_or_else(|| toward(here, goal));
                final_goal = false;
            }
            let changed = last_goal.is_none_or(|(x, z)| {
                PlanarDelta::xz(x, z, goal.0, goal.1).dist > REROUTE_THRESHOLD
            });
            if schedule_failed || (stalled && !changed) {
                drop(s);
                if doors_opened < tuning.max_doors
                    && open_blocking_door(state, background, sprint, owned_request).await
                {
                    doors_opened += 1;
                    shortcut_checked = false;
                    long_route = LongRoute::default();
                    request_id = None;
                    last_goal = None;
                    continue;
                }
                let s = state.lock().await;
                return Walked::Lost(if locked_door_without_key(&s) {
                    LostReason::LockedDoor
                } else {
                    LostReason::NoPath
                });
            }
            if request_id.is_none()
                || (changed && sent_at.elapsed() >= Duration::from_millis(200))
                || terminal
            {
                match s.request_move(goal.0, goal.1, background, sprint).await {
                    Ok(id) => {
                        request_id = Some(id);
                        *owned_request = Some(id);
                        request_is_final = final_goal;
                        request_from = Some(here);
                        request_is_planned = planned.is_some();
                    }
                    Err(_) => return Walked::Error,
                }
                last_goal = Some(goal);
                sent_at = Instant::now();
            }
        }
        if sent_at.elapsed() > Duration::from_secs(60) {
            return Walked::Lost(LostReason::Timeout);
        }
        drop(s);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// A spot within arrival radius can still be the wrong side of a house wall.
fn house_wall_between(s: &SharedState, from: &Position, to: &Position) -> bool {
    if s.self_floor_level < 0 {
        return false;
    }
    let floor = s.self_floor_level as u8;
    let Some(viewer) = s.self_player_id else {
        return false;
    };
    s.world_cache
        .read()
        .unwrap()
        .houses_for(viewer)
        .any(|house| {
            let inside = |p: &Position| {
                house.rooms.iter().any(|room| {
                    room.floor_level == floor && room.contains_xz(&house.origin, p.x, p.z)
                })
            };
            inside(from) != inside(to)
        })
}

struct DoorCandidate {
    toggle: ClientMessage,
    sides: [(f32, f32); 2],
}

async fn open_blocking_door(
    state: &Arc<Mutex<SharedState>>,
    background: bool,
    sprint: Option<bool>,
    owned_request: &mut Option<u32>,
) -> bool {
    let mut candidates = {
        let s = state.lock().await;
        let Some(player) = s.self_player.as_ref() else {
            return false;
        };
        let mut doors: Vec<_> = closed_doors_on_our_floor(&s)
            .into_iter()
            .map(|door| {
                let distance = door
                    .sides
                    .iter()
                    .map(|side| PlanarDelta::to_xz(&player.position, side.0, side.1).dist)
                    .fold(f32::INFINITY, f32::min);
                (distance, door)
            })
            .filter(|(distance, _)| *distance <= MAX_DOOR_SEARCH_DIST)
            .collect();
        doors.sort_by(|a, b| a.0.total_cmp(&b.0));
        doors
    };
    let mut tried = Vec::new();
    for (_, door) in candidates.drain(..).take(MAX_DOOR_PROBES) {
        match approach_and_toggle(state, door, background, sprint, owned_request, &mut tried).await
        {
            Probe::Toggled => return true,
            Probe::Aborted => return false,
            Probe::Unreached => {}
        }
    }
    if !tried.is_empty() {
        let s = state.lock().await;
        tracing::info!(
            npc = s.self_player.as_ref().map(|p| p.name.as_str()),
            failed = ?tried,
            "No door in the way could be reached"
        );
    }
    false
}

enum Probe {
    Toggled,
    Unreached,
    Aborted,
}

async fn approach_and_toggle(
    state: &Arc<Mutex<SharedState>>,
    door: DoorCandidate,
    background: bool,
    sprint: Option<bool>,
    owned_request: &mut Option<u32>,
    tried: &mut Vec<String>,
) -> Probe {
    let ClientMessage::ToggleDoor { door: door_id } = &door.toggle else {
        return Probe::Unreached;
    };
    let door_id = door_id.clone();
    // The straight-line nearer side may lie beyond the wall the door is in.
    let sides = {
        let s = state.lock().await;
        let Some(player) = s.self_player.as_ref() else {
            return Probe::Aborted;
        };
        let floor = s.passability_floor();
        let from = (player.position.x, player.position.z);
        let world = s.world_cache.read().unwrap();
        let mut sides = door.sides.map(|side| {
            let (length, gap) = route_length(world.passability_cache(), from, side, floor);
            (gap > 0.5, length, side)
        });
        sides.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
        sides
    };
    for (_, _, side) in sides {
        let id = {
            let mut s = state.lock().await;
            let Ok(id) = s.request_move(side.0, side.1, background, sprint).await else {
                return Probe::Aborted;
            };
            *owned_request = Some(id);
            id
        };
        let mut outcome = None;
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_millis(50)).await;
            let mut s = state.lock().await;
            if s.move_request_id != id {
                return Probe::Aborted;
            }
            match s.move_status {
                Some(MoveStatus::Arrived) => {
                    if s.send_flagged_command(door.toggle, background)
                        .await
                        .is_err()
                    {
                        return Probe::Aborted;
                    }
                    tracing::info!(
                        npc = s.self_player.as_ref().map(|p| p.name.as_str()),
                        door = door_id,
                        x = side.0,
                        z = side.1,
                        failed = ?tried,
                        "Toggled a door in the way"
                    );
                    drop(s);
                    tokio::time::sleep(DOOR_TOGGLE_WAIT).await;
                    return Probe::Toggled;
                }
                Some(MoveStatus::Moving | MoveStatus::Searching) | None => {}
                status => {
                    outcome = status;
                    break;
                }
            }
        }
        tried.push(format!(
            "{door_id}@({:.1},{:.1}):{outcome:?}",
            side.0, side.1
        ));
    }
    Probe::Unreached
}

/// Walked length of the local route and how far short of `to` it ends.
fn route_length(
    cache: &pathfinding::PassabilityCache,
    from: (f32, f32),
    to: (f32, f32),
    floor: u8,
) -> (f32, f32) {
    let route = pathfinding::find_and_smooth_path(
        from.0,
        from.1,
        floor,
        to.0,
        to.1,
        floor,
        cache,
        onlinerpg_shared::dungeon::path_max_nodes(floor, floor),
    );
    let mut at = from;
    let mut length = 0.0;
    for point in &route.waypoints {
        length += PlanarDelta::xz(at.0, at.1, point.x, point.z).dist;
        at = (point.x, point.z);
    }
    (length, PlanarDelta::xz(at.0, at.1, to.0, to.1).dist)
}

/// The server only routes through open doors, so a walker with an open way
/// round never meets a shut door that would save most of the walk. Open it.
async fn open_shortcut_door(
    state: &Arc<Mutex<SharedState>>,
    target: (f32, f32),
    background: bool,
    sprint: Option<bool>,
    owned_request: &mut Option<u32>,
) -> bool {
    let door = {
        let s = state.lock().await;
        let Some(me) = s.self_player.as_ref().map(|p| p.position) else {
            return false;
        };
        if s.self_floor_level < 0 {
            return false;
        }
        let floor = s.passability_floor();
        let from = (me.x, me.z);
        let (length, gap) = route_length(
            s.world_cache.read().unwrap().passability_cache(),
            from,
            target,
            floor,
        );
        let straight = PlanarDelta::to_xz(&me, target.0, target.1).dist;
        if length < straight + SHORTCUT_MIN_SAVING {
            return false;
        }
        let mut doors: Vec<_> = closed_doors_on_our_floor(&s)
            .into_iter()
            .filter_map(|door| {
                let [a, b] = door.sides;
                let mid = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
                let via = PlanarDelta::to_xz(&me, mid.0, mid.1).dist
                    + PlanarDelta::xz(mid.0, mid.1, target.0, target.1).dist;
                (via < length * SHORTCUT_RATIO).then_some((via, door))
            })
            .collect();
        doors.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut world = s.world_cache.write().unwrap();
        doors
            .into_iter()
            .take(MAX_SHORTCUT_DOORS)
            .filter_map(|(_, door)| {
                let ClientMessage::ToggleDoor { door: id } = &door.toggle else {
                    return None;
                };
                let (through, short) =
                    world.with_door_open(id, |cache| route_length(cache, from, target, floor));
                (short <= gap + 1.0
                    && through < length * SHORTCUT_RATIO
                    && through + SHORTCUT_MIN_SAVING < length)
                    .then_some((through, door))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, door)| door)
    };
    let Some(door) = door else {
        return false;
    };
    let mut tried = Vec::new();
    let toggled = matches!(
        approach_and_toggle(state, door, background, sprint, owned_request, &mut tried).await,
        Probe::Toggled
    );
    if !toggled {
        let s = state.lock().await;
        tracing::info!(
            npc = s.self_player.as_ref().map(|p| p.name.as_str()),
            failed = ?tried,
            "A shortcut door could not be reached"
        );
    }
    toggled
}

fn dungeon_doors_here(s: &SharedState) -> Option<(Arc<Dungeon>, u8, Vec<DoorApproach>, bool)> {
    let dungeon = s.dungeon_here()?;
    let depth = s.self_floor_level.unsigned_abs();
    let open = s
        .world_cache
        .read()
        .unwrap()
        .open_dungeon_doors(&dungeon.id, depth);
    let doors = dungeon.closed_doors(depth, &open);
    let has_key = s.holds_item(&dungeon.key_item_id(depth));
    Some((dungeon, depth, doors, has_key))
}

fn locked_door_without_key(s: &SharedState) -> bool {
    dungeon_doors_here(s)
        .is_some_and(|(_, _, doors, has_key)| !has_key && doors.iter().any(|d| d.locked))
}

fn closed_doors_on_our_floor(s: &SharedState) -> Vec<DoorCandidate> {
    if s.self_floor_level < 0 {
        let Some((dungeon, depth, doors, has_key)) = dungeon_doors_here(s) else {
            return Vec::new();
        };
        return doors
            .into_iter()
            .filter(|d| !d.locked || has_key)
            .map(|d| DoorCandidate {
                toggle: DoorId::dungeon(&dungeon.id, depth, d.door_id).toggle(),
                sides: d.sides,
            })
            .collect();
    }

    let floor = s.self_floor_level as u8;
    let world = s.world_cache.read().unwrap();
    let mut out = Vec::new();
    for house in world.houses_for(
        s.self_player_id
            .unwrap_or_else(|| onlinerpg_shared::PlayerId::from(0)),
    ) {
        // Cells are indexed from the house origin; the floor grid's own origin
        // cancels out (see `pathfinding::update_door_edge`).
        let ox = house.origin.x.floor() as i32;
        let oz = house.origin.z.floor() as i32;
        for (room_index, room) in house.rooms.iter().enumerate() {
            if room.floor_level != floor {
                continue;
            }
            for dir in [
                WallDirection::North,
                WallDirection::South,
                WallDirection::East,
                WallDirection::West,
            ] {
                for (seg, wall) in room.wall(dir).iter().enumerate() {
                    // Windows are openable too, but they are not a way through.
                    if !wall.variant.is_door() || wall.is_open {
                        continue;
                    }
                    let ((dx, dz, _), (adx, adz, _)) = pathfinding::door_cells(room, dir, seg);
                    let (rx, rz) = (ox + room.local_x, oz + room.local_z);
                    out.push(DoorCandidate {
                        toggle: DoorId::house(&house.id, room_index as u32, dir, seg as u32)
                            .toggle(),
                        sides: [
                            ((rx + dx) as f32 + 0.5, (rz + dz) as f32 + 0.5),
                            ((rx + adx) as f32 + 0.5, (rz + adz) as f32 + 0.5),
                        ],
                    });
                }
            }
        }
    }
    for (door, [ax, az, bx, bz]) in world.closed_object_doors(floor) {
        let (mx, mz) = ((ax + bx) * 0.5, (az + bz) * 0.5);
        let len = (bx - ax).hypot(bz - az).max(1e-3);
        let (nx, nz) = ((bz - az) / len * 0.8, (ax - bx) / len * 0.8);
        out.push(DoorCandidate {
            toggle: door.toggle(),
            sides: [(mx + nx, mz + nz), (mx - nx, mz - nz)],
        });
    }
    out
}
