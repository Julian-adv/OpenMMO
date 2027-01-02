//! Server-approved walking and door handling for fixed and moving targets.
//! [`WalkTo`] and [`Tuning`] define arrival and retry behavior.

use std::sync::Arc;
use std::time::Duration;

use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::dungeon::{LiftGate, LiftState};
use onlinerpg_shared::housing::WallDirection;
use onlinerpg_shared::messages::MoveStatus;
use onlinerpg_shared::pathfinding;
use onlinerpg_shared::{ClientMessage, PlayerId, Position, MAX_MOVE_TARGET_DISTANCE};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::long_route::{toward, LongRoute, MAX_LEG};
use super::skill_dodge::{try_auto_drink_potion, AutoPotion};
use crate::dungeon::{CrystalStop, DoorApproach, Dungeon, LiftStop};
use crate::geom::PlanarDelta;
use crate::state::{SharedState, WorldCache};

const APPROACH_RANGE: f32 = 1.0;

const LAST_SEEN_ARRIVE_RANGE: f32 = 2.0;

const PICKUP_ARRIVE_RANGE: f32 = 2.0;
/// The server stands bodies on a 1 m grid, so a walk to an exact point can
/// end up to half a cell diagonal away from it.
const PLACE_ARRIVE_RANGE: f32 = 0.75;

const SCHEDULE_ARRIVAL_RADIUS: f32 = 2.0;

const REROUTE_THRESHOLD: f32 = 1.5;

const MAX_CHASE_SECS: f32 = 30.0;

const MAX_APPROACH_SECS: f32 = 30.0;

const MAX_PICKUP_WALK_SECS: f32 = 20.0;

const MAX_POINT_WALK_SECS: f32 = 15.0;

pub const MAX_DOORS_PER_WALK: usize = 6;

const MAX_CHASE_DOORS: usize = 4;

const DOOR_TOGGLE_WAIT: Duration = Duration::from_millis(400);

const MAX_DOOR_PROBES: usize = 6;

const MAX_DOOR_APPROACH_WAIT: Duration = Duration::from_secs(60);

const SURFACE_DOOR_MARGIN: f32 = 20.0;

const DOOR_EDGE_MATCH_RADIUS: f32 = 3.0;

/// A shut door is opened as a shortcut when the walk through it is this
/// fraction of the open route or less, and shorter by `SHORTCUT_MIN_SAVING`.
const SHORTCUT_RATIO: f32 = 0.6;

const SHORTCUT_MIN_SAVING: f32 = 15.0;

const MAX_SHORTCUT_DOORS: usize = 3;

pub enum WalkTo<'a> {
    Monster(&'a str),
    Employer,
    Character(&'a PlayerId),
    Merchant(&'a PlayerId),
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
    fn resolve(&self, s: &SharedState) -> Result<(Position, u8, bool), LostReason> {
        let (pos, level, is_live) = match self {
            Self::Monster(id) => {
                let target = s.chase_monster_location(id);
                if s.should_abandon_chase(target) {
                    return Err(LostReason::ReturnToEmployer);
                }
                target.ok_or(LostReason::TargetGone)?
            }
            Self::Employer => {
                let (pos, floor) = s
                    .mercenary_employer_location()
                    .filter(|(_, f)| *f == s.self_floor_level)
                    .ok_or(LostReason::TargetGone)?;
                (pos, floor, true)
            }
            Self::Character(id) | Self::Merchant(id) => {
                let p = s.nearby_players.get(*id).ok_or(LostReason::TargetGone)?;
                (p.position, p.floor_level, true)
            }
            Self::GroundItem(id) => {
                let i = s.ground_item(*id).ok_or(LostReason::TargetGone)?;
                (i.position, i.floor_level, true)
            }
            Self::Point {
                pos, floor_level, ..
            } => (*pos, *floor_level, true),
            Self::Place { x, z, floor } | Self::Schedule { x, z, floor } => {
                return Ok((
                    Position {
                        x: *x,
                        y: 0.0,
                        z: *z,
                    },
                    *floor,
                    true,
                ));
            }
        };
        Ok((
            pos,
            onlinerpg_shared::dungeon::passability_floor_for_level(level),
            is_live,
        ))
    }

    fn tuning(&self, s: &SharedState) -> Tuning {
        match self {
            // Characters carry a little arrive slack over APPROACH_RANGE so
            // reaching the pulled-back path goal always counts as in range.
            Self::Character(_) | Self::Merchant(_) | Self::Employer => Tuning {
                arrive_range: if matches!(self, Self::Merchant(_)) {
                    onlinerpg_shared::world::MAX_TRADE_DISTANCE
                } else {
                    APPROACH_RANGE + 0.2
                },
                max_distance: if matches!(self, Self::Employer) {
                    f32::INFINITY
                } else {
                    MAX_MOVE_TARGET_DISTANCE
                },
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
                max_distance: f32::INFINITY,
                max_secs: MAX_CHASE_SECS,
                needs_clear_line: true,
                max_doors: MAX_CHASE_DOORS,
            },
            Self::GroundItem(_) => Tuning {
                arrive_range: PICKUP_ARRIVE_RANGE,
                max_distance: MAX_MOVE_TARGET_DISTANCE,
                max_secs: MAX_PICKUP_WALK_SECS,
                needs_clear_line: false,
                max_doors: MAX_CHASE_DOORS,
            },
            Self::Point { arrive_range, .. } => Tuning {
                arrive_range: *arrive_range,
                max_distance: MAX_MOVE_TARGET_DISTANCE,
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
            Self::Employer => f.write_str("employer"),
            Self::Character(id) | Self::Merchant(id) => write!(f, "{id}"),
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
    ReturnToEmployer,

    PlayerDied,

    TooFar(f32),

    Timeout,

    NoPath,

    LockedDoor,

    Attacked,

    Aggroed,

    Desynced,
}

impl LostReason {
    pub fn clause(&self) -> String {
        match self {
            Self::TargetGone => "your target is no longer there".to_string(),
            Self::ReturnToEmployer => "you need to return to your employer".to_string(),
            Self::PlayerDied => "you died on the way".to_string(),
            Self::TooFar(d) => format!("your target is {d:.0}m away, beyond your reach"),
            Self::Timeout => "you ran out of time before arriving".to_string(),
            Self::NoPath => "no route leads there from here".to_string(),
            Self::LockedDoor => {
                "the way on is a locked door and you hold no key for it".to_string()
            }
            Self::Attacked => "you were attacked on the way".to_string(),
            Self::Aggroed => "a monster noticed you and started chasing".to_string(),
            Self::Desynced => "the ground kept refusing your steps".to_string(),
        }
    }

    pub fn clause_for(&self, state: &SharedState) -> String {
        match self {
            Self::Attacked => state
                .last_attacker_label()
                .map_or_else(|| self.clause(), |who| format!("{who} attacked you")),
            Self::Aggroed => state.last_aggro_label().map_or_else(
                || self.clause(),
                |who| format!("{who} noticed you and started chasing"),
            ),
            _ => self.clause(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Walked {
    Arrived,

    Lost(LostReason),
    Error,
}

#[derive(Default, Clone, Copy)]
pub(crate) struct StopAfter {
    pub attack: Option<u64>,
    pub aggro: Option<u64>,
}

impl StopAfter {
    pub(crate) fn snapshot(s: &SharedState, on_attack: bool, on_aggro: bool) -> Self {
        Self {
            attack: on_attack.then_some(s.self_attacked_count()),
            aggro: on_aggro.then_some(s.self_aggroed_count()),
        }
    }

    fn reason(self, s: &SharedState) -> Option<LostReason> {
        if self.attack.is_some_and(|n| s.self_attacked_count() != n) {
            Some(LostReason::Attacked)
        } else if self.aggro.is_some_and(|n| s.self_aggroed_count() != n) {
            Some(LostReason::Aggroed)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub struct WalkConfig<'a> {
    pub background: bool,
    pub sprint: Option<bool>,
    pub stop_on_attack: bool,
    pub stop_on_aggro: bool,
    pub auto_potion: Option<&'a AutoPotion>,
}

#[derive(Default)]
pub(crate) struct WalkOpts<'a> {
    pub floor_only: bool,
    pub background: bool,
    pub sprint: Option<bool>,
    pub stop_after: StopAfter,
    pub auto_potion: Option<&'a AutoPotion>,
    pub warned_no_potion: Option<&'a mut bool>,
}

pub async fn walk(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    background: bool,
    sprint: Option<bool>,
) -> Walked {
    walk_with(
        state,
        to,
        WalkOpts {
            background,
            sprint,
            ..Default::default()
        },
    )
    .await
}

pub async fn walk_configured(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    cfg: WalkConfig<'_>,
) -> Walked {
    let stop_after = if cfg.stop_on_attack || cfg.stop_on_aggro {
        let s = state.lock().await;
        StopAfter::snapshot(&s, cfg.stop_on_attack, cfg.stop_on_aggro)
    } else {
        StopAfter::default()
    };
    walk_with(
        state,
        to,
        WalkOpts {
            background: cfg.background,
            sprint: cfg.sprint,
            stop_after,
            auto_potion: cfg.auto_potion,
            ..Default::default()
        },
    )
    .await
}

pub(crate) async fn walk_with(
    state: &Arc<Mutex<SharedState>>,
    to: &WalkTo<'_>,
    opts: WalkOpts<'_>,
) -> Walked {
    let background = opts.background;
    let mut owned_request = None;
    let result = walk_inner(state, to, opts, &mut owned_request).await;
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
    opts: WalkOpts<'_>,
    owned_request: &mut Option<u32>,
) -> Walked {
    let WalkOpts {
        floor_only,
        background,
        sprint,
        stop_after,
        auto_potion,
        warned_no_potion,
    } = opts;
    let mut local_warned = false;
    let warned_no_potion = warned_no_potion.unwrap_or(&mut local_warned);
    let tuning = to.tuning(&*state.lock().await);
    let schedule = matches!(to, WalkTo::Schedule { .. });
    let fixed = matches!(to, WalkTo::Place { .. } | WalkTo::Schedule { .. });
    let moving = matches!(
        to,
        WalkTo::Monster(_) | WalkTo::Employer | WalkTo::Character(_) | WalkTo::Merchant(_)
    );
    let started = Instant::now();
    let deadline = tuning
        .max_secs
        .is_finite()
        .then(|| started + Duration::from_secs_f32(tuning.max_secs));
    let door_opts = DoorWalkOpts {
        chase: match to {
            WalkTo::Monster(id) => Some(*id),
            _ => None,
        },
        background,
        sprint,
        deadline,
        stop_after,
        auto_potion,
    };
    let mut last_goal: Option<(f32, f32)> = None;
    let mut last_target: Option<(f32, f32, u8)> = None;
    let mut last_floor: Option<u8> = None;
    let mut request_id = None;
    let mut request_is_final = false;
    let mut request_from: Option<(f32, f32)> = None;
    let mut sent_at = Instant::now();
    let mut doors_opened = 0;
    let mut shortcut_checked = false;
    let mut proactive_door_checked = false;
    let mut long_route = LongRoute::default();
    let mut request_is_planned = false;
    let mut relocations = state.lock().await.relocations;
    loop {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Walked::Lost(LostReason::Timeout);
        }
        if schedule && request_id.is_none() && !shortcut_checked {
            shortcut_checked = true;
            let target = {
                let s = state.lock().await;
                (!s.schedule_combat_active())
                    .then(|| to.resolve(&s).ok())
                    .flatten()
                    .filter(|(_, floor, _)| s.passability_floor() == *floor)
                    .map(|(pos, _, _)| pos)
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
        try_auto_drink_potion(&mut s, auto_potion, warned_no_potion).await;
        if let Some(reason) = stop_after.reason(&s) {
            return Walked::Lost(reason);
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
        let (target, target_floor, is_live) = match to.resolve(&s) {
            Ok(target) => target,
            Err(reason) => return Walked::Lost(reason),
        };
        let Some(me) = s.self_player.as_ref().filter(|p| p.health > 0) else {
            return Walked::Lost(LostReason::PlayerDied);
        };
        let delta = PlanarDelta::between(&me.position, &target);
        let server_floor =
            onlinerpg_shared::dungeon::passability_floor_for_level(s.self_floor_level);
        let current_floor = s.passability_floor();
        let on_target_floor = current_floor == target_floor && server_floor == target_floor;
        let already_stopped = request_id.is_none()
            && !matches!(
                s.move_status,
                Some(MoveStatus::Moving | MoveStatus::Searching)
            );
        let status = (request_id == Some(s.move_request_id))
            .then_some(s.move_status)
            .flatten();
        if floor_only && on_target_floor && status == Some(MoveStatus::Arrived) {
            return Walked::Arrived;
        }
        let mut clamped_target = None;
        let mut clamped_goal = |s: &SharedState| {
            *clamped_target
                .get_or_insert_with(|| s.clamp_goal_to_floor(target.x, target.z, server_floor))
        };
        let arrive_dist = if fixed && on_target_floor && s.self_floor_level < 0 {
            let clamped = clamped_goal(&s);
            if clamped == (target.x, target.z) {
                delta.dist
            } else {
                PlanarDelta::to_xz(&me.position, clamped.0, clamped.1).dist
            }
        } else {
            delta.dist
        };
        if let (false, WalkTo::Monster(id)) = (is_live, to) {
            let arrived_at_last_seen = status == Some(MoveStatus::Arrived)
                && request_is_final
                && last_goal.is_some_and(|(x, z)| {
                    let goal = clamped_goal(&s);
                    PlanarDelta::xz(x, z, goal.0, goal.1).dist <= REROUTE_THRESHOLD
                });
            if on_target_floor && (delta.dist <= LAST_SEEN_ARRIVE_RANGE || arrived_at_last_seen) {
                s.forget_recent_monster(id);
                return Walked::Lost(LostReason::TargetGone);
            }
        } else if (!schedule || already_stopped)
            && on_target_floor
            && arrive_dist <= tuning.arrive_range
            && !(tuning.needs_clear_line && s.attack_line_blocked(target.x, target.z))
        {
            return Walked::Arrived;
        }
        if delta.dist > tuning.max_distance {
            return Walked::Lost(LostReason::TooFar(delta.dist));
        }
        if request_id.is_some() && request_id != Some(s.move_request_id) {
            return Walked::Lost(LostReason::Desynced);
        }
        let terminal = status
            .is_some_and(|status| !matches!(status, MoveStatus::Moving | MoveStatus::Searching));
        // A leg of a long walk can stop beside the target itself.
        if schedule
            && terminal
            && arrive_dist <= SCHEDULE_ARRIVAL_RADIUS
            && on_target_floor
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
        let lift = lift_ahead(&s, target_floor);
        let crystal = crystal_ahead(&s, target_floor);
        if lift.is_some() || crystal.is_some() {
            drop(s);
            let ridden = if let Some(stop) = lift {
                Box::pin(ride_lift(
                    state,
                    stop,
                    door_opts,
                    warned_no_potion,
                    owned_request,
                ))
                .await
            } else if let Some((dungeon_id, stop)) = crystal {
                let used = Box::pin(use_crystal(
                    state,
                    dungeon_id,
                    stop,
                    door_opts,
                    warned_no_potion,
                    owned_request,
                ))
                .await;
                relocations = state.lock().await.relocations;
                used
            } else {
                Walked::Arrived
            };
            if ridden != Walked::Arrived {
                return ridden;
            }
            doors_opened = 0;
            request_id = None;
            last_goal = None;
            last_target = None;
            last_floor = None;
            continue;
        }
        let target_moved = moving
            && sent_at.elapsed() >= Duration::from_millis(200)
            && (last_floor != Some(current_floor)
                || last_target.is_none_or(|(x, z, f)| {
                    f != target_floor
                        || PlanarDelta::xz(x, z, target.x, target.z).dist > REROUTE_THRESHOLD
                }));
        if request_id.is_none() || terminal || target_moved {
            last_target = Some((target.x, target.z, target_floor));
            last_floor = Some(current_floor);
            let mut goal = (target.x, target.z);
            let mut final_goal = true;
            let mut cross_floor_blocked = false;
            let mut step_dest = dungeon_step_dest(&s, target_floor);
            if !schedule_failed {
                if !on_target_floor {
                    let plan_dest = step_dest.unwrap_or((target.x, target.z, target_floor));
                    let cross = |dest| {
                        cross_floor_goal(&s, &me.position, current_floor, server_floor, dest)
                    };
                    let mut next = cross(plan_dest);
                    if next.is_none()
                        && schedule
                        && s.maid_posting.is_some()
                        && current_floor == server_floor
                        && s.self_floor_level >= 0
                        && delta.dist <= MAX_LEG
                    {
                        step_dest = house_landing(&s, &me.position, current_floor, plan_dest);
                        next = step_dest.and_then(cross);
                    }
                    if let Some(cross_goal) = next {
                        goal = cross_goal;
                        final_goal = false;
                    } else {
                        cross_floor_blocked = step_dest.is_some();
                    }
                } else {
                    goal = clamped_goal(&s);
                }
            }
            let leg_failed = terminal && status != Some(MoveStatus::Arrived);
            if let Some(leg) = last_goal.filter(|_| leg_failed && request_is_planned) {
                long_route.leg_failed(s.world_cache.read().unwrap().passability_cache(), leg);
            }
            let here = (me.position.x, me.position.z);
            let mut planned = None;
            if !cross_floor_blocked
                && PlanarDelta::to_xz(&me.position, goal.0, goal.1).dist > MAX_LEG
            {
                if fixed && target_floor == 0 && current_floor == 0 {
                    let world = s.world_cache.read().unwrap();
                    planned = long_route.leg(world.passability_cache(), here, goal);
                    goal = planned.unwrap_or_else(|| toward(here, goal));
                } else if current_floor != 0 {
                    let world = s.world_cache.read().unwrap();
                    goal = next_leg_to(world.passability_cache(), here, goal, current_floor);
                } else {
                    goal = toward(here, goal);
                }
                final_goal = false;
            }
            let changed = last_goal.is_none_or(|(x, z)| {
                PlanarDelta::xz(x, z, goal.0, goal.1).dist > REROUTE_THRESHOLD
            });
            let stalled = !changed && (leg_failed || (terminal && request_is_final));
            let door_dest = if let Some(dest) = step_dest {
                dest
            } else if server_floor != target_floor || s.self_floor_level < 0 {
                (target.x, target.z, target_floor)
            } else {
                (goal.0, goal.1, current_floor)
            };
            let must_open_door = schedule_failed || cross_floor_blocked || stalled;
            let entering_final_leg = final_goal
                && on_target_floor
                && s.self_floor_level >= 0
                && !schedule
                && !proactive_door_checked
                && (request_id.is_none() || (terminal && !request_is_final));
            let proactive_candidates =
                if !must_open_door && entering_final_leg && doors_opened < tuning.max_doors {
                    proactive_door_checked = true;
                    let line_blocked = {
                        let world = s.world_cache.read().unwrap();
                        pathfinding::is_movement_blocked(
                            world.passability_cache(),
                            here.0,
                            here.1,
                            goal.0,
                            goal.1,
                            current_floor,
                            None,
                        )
                    };
                    if line_blocked {
                        door_candidates_for(&s, here, door_dest)
                    } else {
                        Vec::new()
                    }
                } else {
                    Vec::new()
                };
            if must_open_door || !proactive_candidates.is_empty() {
                let candidates = if must_open_door {
                    door_candidates_for(&s, here, door_dest)
                } else {
                    proactive_candidates
                };
                drop(s);
                let attempt = if doors_opened < tuning.max_doors {
                    open_blocking_door_with(
                        state,
                        door_dest,
                        candidates,
                        door_opts,
                        warned_no_potion,
                        owned_request,
                    )
                    .await
                } else {
                    DoorAttempt::NoDoor
                };
                match attempt {
                    DoorAttempt::Toggled => {
                        doors_opened += 1;
                        shortcut_checked = false;
                        proactive_door_checked = false;
                        long_route = LongRoute::default();
                        request_id = None;
                        last_goal = None;
                        last_target = None;
                        last_floor = None;
                        continue;
                    }
                    DoorAttempt::NoDoor if !must_open_door => {
                        continue;
                    }
                    DoorAttempt::Aborted if !must_open_door => {
                        let s = state.lock().await;
                        return Walked::Lost(if let Some(reason) = door_opts.stop_reason(&s) {
                            reason
                        } else if door_opts.expired(Instant::now()) {
                            LostReason::Timeout
                        } else if owned_request.is_some_and(|id| id != s.move_request_id) {
                            LostReason::Desynced
                        } else {
                            LostReason::NoPath
                        });
                    }
                    DoorAttempt::NoDoor | DoorAttempt::Blocked | DoorAttempt::Aborted => {
                        let s = state.lock().await;
                        return Walked::Lost(if let Some(reason) = door_opts.stop_reason(&s) {
                            reason
                        } else if locked_door_without_key(&s) {
                            LostReason::LockedDoor
                        } else {
                            LostReason::NoPath
                        });
                    }
                }
            }
            if request_id.is_none() || changed || terminal {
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

/// Longest wait for the car, others' rides included.
const LIFT_WAIT: Duration = Duration::from_secs(45);
/// Kept inside the server's 2.5 m.
const LEVER_REACH: f32 = 2.2;
/// Between two pulls of a lever nothing answered.
const LIFT_PULL_RETRY: Duration = Duration::from_secs(2);

/// The dungeon we are in, our depth, and the depth toward `target_floor`
/// (0 for the surface).
fn dungeon_leg(s: &SharedState, target_floor: u8) -> Option<(Arc<Dungeon>, u8, u8)> {
    if s.self_floor_level >= 0 {
        return None;
    }
    let target = onlinerpg_shared::dungeon::floor_level_for_passability(target_floor);
    Some((
        s.dungeon_here()?,
        s.self_floor_level.unsigned_abs(),
        target.min(0).unsigned_abs(),
    ))
}

/// The lift that leads from our dungeon floor toward `target_floor`.
fn lift_ahead(s: &SharedState, target_floor: u8) -> Option<LiftStop> {
    let (dungeon, here, target) = dungeon_leg(s, target_floor)?;
    dungeon.lift_towards(here, target)
}

/// Where we are with a lift.
enum LiftWait {
    /// Off to the car, or to its lever while the car is away.
    Walk(Position),
    Pull(String),
    Ride,
}

fn lift_state(s: &SharedState, dungeon: &Dungeon, stop: &LiftStop) -> LiftState {
    s.world_cache
        .read()
        .unwrap()
        .dungeon_lift(&dungeon.id, stop.depth)
}

fn lift_docked(s: &SharedState, stop: &LiftStop) -> bool {
    s.dungeon_here()
        .is_none_or(|dungeon| lift_state(s, &dungeon, stop).pulled().is_some())
}

fn lift_wait(s: &SharedState, stop: &LiftStop) -> Option<LiftWait> {
    let me = s.self_player.as_ref()?;
    let dungeon = s.dungeon_here()?;
    let lift = lift_state(s, &dungeon, stop);
    let (x, z) =
        onlinerpg_shared::dungeon::world_to_cell(&dungeon.entrance, me.position.x, me.position.z);
    let aboard = stop.shaft.contains(x, z);
    let docked = lift.pulled().is_some();
    if aboard && !docked {
        return Some(LiftWait::Ride);
    }
    let open = lift.gate(stop.from_upper) == LiftGate::Open;
    let in_reach = PlanarDelta::between(&me.position, &stop.lever).dist <= LEVER_REACH;
    Some(if in_reach && (aboard || !open) {
        if docked {
            LiftWait::Pull(dungeon.id.clone())
        } else {
            LiftWait::Ride
        }
    } else {
        LiftWait::Walk(if open { stop.boarding } else { stop.landing })
    })
}

/// Walk to the lift, call its car if needed, step on and ride one floor.
async fn ride_lift(
    state: &Arc<Mutex<SharedState>>,
    stop: LiftStop,
    opts: DoorWalkOpts<'_>,
    warned_no_potion: &mut bool,
    owned_request: &mut Option<u32>,
) -> Walked {
    let mut pulled_at: Option<Instant> = None;
    let mut waiting_since: Option<Instant> = None;
    let start = state.lock().await.self_floor_level;
    loop {
        let (spot, floor) = {
            let mut s = state.lock().await;
            try_auto_drink_potion(&mut s, opts.auto_potion, warned_no_potion).await;
            if s.self_floor_level != start && lift_docked(&s, &stop) {
                return Walked::Arrived;
            }
            if let Some(reason) = opts.stop_reason(&s) {
                return Walked::Lost(reason);
            }
            if s.self_player.as_ref().is_none_or(|p| p.health == 0) {
                return Walked::Lost(LostReason::PlayerDied);
            }
            if opts.expired(Instant::now())
                || waiting_since.is_some_and(|at| at.elapsed() >= LIFT_WAIT)
            {
                return Walked::Lost(LostReason::Timeout);
            }
            let wait = if s.self_floor_level == start {
                lift_wait(&s, &stop)
            } else {
                Some(LiftWait::Ride)
            };
            let spot = match wait {
                None => return Walked::Lost(LostReason::Desynced),
                Some(LiftWait::Walk(spot)) => Some(spot),
                Some(LiftWait::Ride) => {
                    waiting_since.get_or_insert_with(Instant::now);
                    None
                }
                Some(LiftWait::Pull(entrance_id)) => {
                    waiting_since.get_or_insert_with(Instant::now);
                    if pulled_at.is_none_or(|at| at.elapsed() >= LIFT_PULL_RETRY) {
                        pulled_at = Some(Instant::now());
                        let pull = ClientMessage::PullDungeonLift {
                            entrance_id,
                            depth: stop.depth,
                        };
                        if s.send_flagged_command(pull, opts.background).await.is_err() {
                            return Walked::Error;
                        }
                    }
                    None
                }
            };
            (spot, s.passability_floor())
        };
        if let Some(spot) = spot {
            let to = WalkTo::Place {
                x: spot.x,
                z: spot.z,
                floor,
            };
            let walk_opts = WalkOpts {
                background: opts.background,
                sprint: opts.sprint,
                stop_after: opts.stop_after,
                auto_potion: opts.auto_potion,
                warned_no_potion: Some(&mut *warned_no_potion),
                ..Default::default()
            };
            let walked = walk_inner(state, &to, walk_opts, owned_request).await;
            if walked == Walked::Lost(LostReason::NoPath) {
                // The car left as we walked, or someone stands on the spot.
                let s = state.lock().await;
                let reached = waiting_since.is_some()
                    || !matches!(lift_wait(&s, &stop), Some(LiftWait::Walk(_)));
                if !reached {
                    return walked;
                }
            } else if walked != Walked::Arrived {
                return walked;
            }
            pulled_at = None;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// How long a touched crystal has to move us.
const CRYSTAL_WAIT: Duration = Duration::from_secs(10);

/// The crystal that leads from our dungeon floor toward `target_floor`.
fn crystal_ahead(s: &SharedState, target_floor: u8) -> Option<(String, CrystalStop)> {
    let (dungeon, here, target) = dungeon_leg(s, target_floor)?;
    let stop = dungeon.crystal_towards(here, target)?;
    Some((dungeon.id.clone(), stop))
}

/// Walk to the crystal, touch it and wait to stand on its other floor.
async fn use_crystal(
    state: &Arc<Mutex<SharedState>>,
    entrance_id: String,
    stop: CrystalStop,
    opts: DoorWalkOpts<'_>,
    warned_no_potion: &mut bool,
    owned_request: &mut Option<u32>,
) -> Walked {
    let (start, floor) = {
        let s = state.lock().await;
        (s.self_floor_level, s.passability_floor())
    };
    let upper = -(stop.depth as i8);
    let other = if start == upper { upper - 1 } else { upper };
    let to = WalkTo::Place {
        x: stop.landing.x,
        z: stop.landing.z,
        floor,
    };
    let walk_opts = WalkOpts {
        background: opts.background,
        sprint: opts.sprint,
        stop_after: opts.stop_after,
        auto_potion: opts.auto_potion,
        warned_no_potion: Some(&mut *warned_no_potion),
        ..Default::default()
    };
    let walked = walk_inner(state, &to, walk_opts, owned_request).await;
    if walked != Walked::Arrived {
        return walked;
    }
    let touch = ClientMessage::UseDungeonCrystal {
        entrance_id,
        depth: stop.depth,
    };
    let sent = state
        .lock()
        .await
        .send_flagged_command(touch, opts.background)
        .await;
    if sent.is_err() {
        return Walked::Error;
    }
    let touched = Instant::now();
    loop {
        {
            let mut s = state.lock().await;
            try_auto_drink_potion(&mut s, opts.auto_potion, warned_no_potion).await;
            if s.self_floor_level == other {
                return Walked::Arrived;
            }
            if s.self_floor_level != start {
                return Walked::Lost(LostReason::Desynced);
            }
            if let Some(reason) = opts.stop_reason(&s) {
                return Walked::Lost(reason);
            }
            if s.self_player.as_ref().is_none_or(|p| p.health == 0) {
                return Walked::Lost(LostReason::PlayerDied);
            }
            if opts.expired(Instant::now()) || touched.elapsed() >= CRYSTAL_WAIT {
                return Walked::Lost(LostReason::Timeout);
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Immediate next-floor stair landing when crossing dungeon floors.
fn dungeon_step_dest(s: &SharedState, target_floor: u8) -> Option<(f32, f32, u8)> {
    let (dungeon, here, target) = dungeon_leg(s, target_floor)?;
    let (_, pos, floor) = dungeon.step_towards(here, target)?;
    Some((pos.x, pos.z, floor))
}

// A closed door upstairs can hide the whole route from the floor below.
fn house_landing(
    s: &SharedState,
    pos: &Position,
    floor: u8,
    (x, z, target_floor): (f32, f32, u8),
) -> Option<(f32, f32, u8)> {
    let world = s.world_cache.read().unwrap();
    let (house, next) = if target_floor > floor {
        (world.house_at(x, z, target_floor as i8)?, floor + 1)
    } else {
        (
            world.house_at(pos.x, pos.z, floor as i8)?,
            floor.checked_sub(1)?,
        )
    };
    let grid = world.passability_cache().get(house)?;
    grid.stairwells
        .iter()
        .filter(|stair| {
            stair.lower_floor == floor.min(next) && stair.upper_floor == floor.max(next)
        })
        .flat_map(|stair| stair.landing_cells(next))
        .map(|(cx, cz)| {
            (
                grid.house_origin_x.floor() + cx as f32 + 0.5,
                grid.house_origin_z.floor() + cz as f32 + 0.5,
                next,
            )
        })
        .min_by(|a, b| {
            let dist = |p: &(f32, f32, u8)| PlanarDelta::to_xz(pos, p.0, p.1).dist;
            dist(a).total_cmp(&dist(b))
        })
}

fn cross_floor_goal(
    s: &SharedState,
    pos: &Position,
    current_floor: u8,
    server_floor: u8,
    (plan_x, plan_z, plan_floor): (f32, f32, u8),
) -> Option<(f32, f32)> {
    let world = s.world_cache.read().unwrap();
    let cache = world.passability_cache();
    let route = pathfinding::find_path(
        pos.x,
        pos.z,
        current_floor,
        plan_x,
        plan_z,
        plan_floor,
        cache,
        onlinerpg_shared::dungeon::path_max_nodes(current_floor, plan_floor),
    );
    if current_floor != server_floor {
        return pathfinding::stairwell_exit_along(cache, pos.x, pos.z, pos.y, &route.waypoints);
    }
    let idx = route
        .waypoints
        .iter()
        .position(|p| p.floor != current_floor)?;
    let point = &route.waypoints[idx];
    if PlanarDelta::to_xz(pos, point.x, point.z).dist <= MAX_LEG {
        return Some((point.x, point.z));
    }
    route.waypoints[..idx]
        .iter()
        .rev()
        .find(|p| PlanarDelta::to_xz(pos, p.x, p.z).dist <= MAX_LEG)
        .map(|p| (p.x, p.z))
        .or_else(|| Some(toward((pos.x, pos.z), (point.x, point.z))))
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
    door: DoorId,
    sides: [(f32, f32); 2],
}

impl DoorCandidate {
    fn midpoint(&self) -> (f32, f32) {
        let [a, b] = self.sides;
        ((a.0 + b.0) * 0.5, (a.1 + b.1) * 0.5)
    }
}

fn route_progress(
    from: (f32, f32),
    start_floor: u8,
    dest: (f32, f32, u8),
    route: &pathfinding::PathResult,
) -> (bool, u32, f32) {
    let end = route
        .waypoints
        .last()
        .map(|p| (p.x, p.z, p.floor))
        .unwrap_or((from.0, from.1, start_floor));
    let floor_gap = (i32::from(onlinerpg_shared::dungeon::floor_level_for_passability(
        end.2,
    )) - i32::from(onlinerpg_shared::dungeon::floor_level_for_passability(
        dest.2,
    )))
    .unsigned_abs();
    let dist = PlanarDelta::xz(end.0, end.1, dest.0, dest.1).dist;
    (route.found, floor_gap, dist)
}

fn first_cardinal_step(
    from: (f32, f32),
    start_floor: u8,
    route: &pathfinding::PathResult,
) -> Option<(i32, i32, i32, i32)> {
    let first = route.waypoints.first()?;
    if first.floor != start_floor {
        return None;
    }
    let (sx, sz) = (from.0.floor() as i32, from.1.floor() as i32);
    let (dx, dz) = (first.x.floor() as i32 - sx, first.z.floor() as i32 - sz);
    (dx.abs() + dz.abs() == 1).then_some((sx, sz, dx, dz))
}

/// First shut door in `candidates` that a path to `dest` actually needs opened,
/// plus the near-side cell center facing that door.
fn find_blocking_door(
    world_cache: &std::sync::RwLock<WorldCache>,
    from: (f32, f32),
    start_floor: u8,
    dest: (f32, f32, u8),
    candidates: &[DoorCandidate],
) -> Option<(usize, (f32, f32))> {
    if candidates.is_empty() {
        return None;
    }
    let max_nodes = onlinerpg_shared::dungeon::path_max_nodes(start_floor, dest.2);
    let plan = |cache: &pathfinding::PassabilityCache| {
        pathfinding::find_path(
            from.0,
            from.1,
            start_floor,
            dest.0,
            dest.1,
            dest.2,
            cache,
            max_nodes,
        )
    };
    let closed = {
        let world = world_cache.read().unwrap();
        let route = plan(world.passability_cache());
        if route.found {
            return None;
        }
        route_progress(from, start_floor, dest, &route)
    };
    let door_ids: Vec<&DoorId> = candidates.iter().map(|c| &c.door).collect();
    let (open_route, skip_first) = {
        let mut world = world_cache.write().unwrap();
        world.with_doors_open(&door_ids, |cache| {
            let route = plan(cache);
            let open = route_progress(from, start_floor, dest, &route);
            let improves =
                open.0 || open.1 < closed.1 || (open.1 == closed.1 && open.2 + 0.5 < closed.2);
            if !improves {
                return None;
            }
            let skip_first =
                first_cardinal_step(from, start_floor, &route).is_some_and(|(cx, cz, dx, dz)| {
                    pathfinding::is_cardinal_move_blocked(cache, cx, cz, dx, dz, start_floor)
                });
            Some((route, skip_first))
        })?
    };
    let (cx, cz, dx, dz) = {
        let world = world_cache.read().unwrap();
        let cache = world.passability_cache();
        let mut prev = (from.0.floor() as i32, from.1.floor() as i32, start_floor);
        let mut blocked = None;
        for (i, wp) in open_route.waypoints.iter().enumerate() {
            let cur = (wp.x.floor() as i32, wp.z.floor() as i32, wp.floor);
            if !(i == 0 && skip_first) && prev.2 == start_floor && cur.2 == start_floor {
                let (dx, dz) = (cur.0 - prev.0, cur.1 - prev.1);
                if dx.abs() + dz.abs() == 1
                    && pathfinding::is_cardinal_move_blocked(
                        cache,
                        prev.0,
                        prev.1,
                        dx,
                        dz,
                        start_floor,
                    )
                {
                    blocked = Some((prev.0, prev.1, dx, dz));
                    break;
                }
            }
            prev = cur;
        }
        blocked?
    };
    let (mx, mz) = (
        cx as f32 + 0.5 + dx as f32 * 0.5,
        cz as f32 + 0.5 + dz as f32 * 0.5,
    );
    let hint = (cx as f32 + 0.5, cz as f32 + 0.5);
    let mut by_dist: Vec<(f32, usize)> = candidates
        .iter()
        .enumerate()
        .map(|(idx, door)| {
            let mid = door.midpoint();
            (PlanarDelta::xz(mid.0, mid.1, mx, mz).dist, idx)
        })
        .collect();
    by_dist.sort_by(|a, b| a.0.total_cmp(&b.0));
    let near_count = by_dist
        .iter()
        .take_while(|(d, _)| *d <= DOOR_EDGE_MATCH_RADIUS)
        .count();
    if near_count == 1 {
        return Some((by_dist[0].1, hint));
    }
    let check_len = if near_count > 1 {
        near_count
    } else {
        by_dist.len()
    };
    let mut world = world_cache.write().unwrap();
    by_dist.into_iter().take(check_len).find_map(|(_, idx)| {
        world
            .with_door_open(&candidates[idx].door, |cache| {
                !pathfinding::is_cardinal_move_blocked(cache, cx, cz, dx, dz, start_floor)
            })
            .then_some((idx, hint))
    })
}

fn in_surface_corridor(from: (f32, f32), dest: (f32, f32), point: (f32, f32)) -> bool {
    let min_x = from.0.min(dest.0) - SURFACE_DOOR_MARGIN;
    let max_x = from.0.max(dest.0) + SURFACE_DOOR_MARGIN;
    let min_z = from.1.min(dest.1) - SURFACE_DOOR_MARGIN;
    let max_z = from.1.max(dest.1) + SURFACE_DOOR_MARGIN;
    point.0 >= min_x && point.0 <= max_x && point.1 >= min_z && point.1 <= max_z
}

#[derive(Clone, Copy)]
struct DoorWalkOpts<'a> {
    chase: Option<&'a str>,
    background: bool,
    sprint: Option<bool>,
    deadline: Option<Instant>,
    stop_after: StopAfter,
    auto_potion: Option<&'a AutoPotion>,
}

impl DoorWalkOpts<'_> {
    fn stop_reason(self, s: &SharedState) -> Option<LostReason> {
        if self
            .chase
            .is_some_and(|id| s.mercenary_should_break_combat(id))
        {
            return Some(LostReason::ReturnToEmployer);
        }
        self.stop_after.reason(s)
    }

    fn interrupted(self, s: &SharedState) -> bool {
        self.stop_reason(s).is_some()
    }

    fn expired(self, now: Instant) -> bool {
        self.deadline.is_some_and(|d| now >= d)
    }
}

enum DoorAttempt {
    Toggled,
    NoDoor,
    Blocked,
    Aborted,
}

fn door_candidates_for(
    s: &SharedState,
    from: (f32, f32),
    dest: (f32, f32, u8),
) -> Vec<DoorCandidate> {
    let mut doors = closed_doors_on_our_floor(s);
    if s.self_floor_level >= 0 {
        doors.retain(|door| in_surface_corridor(from, (dest.0, dest.1), door.midpoint()));
    }
    doors
}

async fn open_blocking_door_with(
    state: &Arc<Mutex<SharedState>>,
    dest: (f32, f32, u8),
    mut candidates: Vec<DoorCandidate>,
    opts: DoorWalkOpts<'_>,
    warned_no_potion: &mut bool,
    owned_request: &mut Option<u32>,
) -> DoorAttempt {
    if opts.expired(Instant::now()) {
        return DoorAttempt::Aborted;
    }
    if candidates.is_empty() {
        return DoorAttempt::NoDoor;
    }
    let mut tried = Vec::new();
    for _ in 0..MAX_DOOR_PROBES {
        if opts.expired(Instant::now()) {
            return DoorAttempt::Aborted;
        }
        let (world_cache, from, floor) = {
            let s = state.lock().await;
            if opts.interrupted(&s) {
                return DoorAttempt::Aborted;
            }
            let Some(player) = s.self_player.as_ref() else {
                return DoorAttempt::Aborted;
            };
            (
                Arc::clone(&s.world_cache),
                (player.position.x, player.position.z),
                s.passability_floor(),
            )
        };
        let Some((idx, hint)) = find_blocking_door(&world_cache, from, floor, dest, &candidates)
        else {
            break;
        };
        let door = candidates.remove(idx);
        match approach_and_toggle(
            state,
            door,
            Some(hint),
            opts,
            Some(&mut *warned_no_potion),
            owned_request,
            &mut tried,
        )
        .await
        {
            Probe::Toggled => return DoorAttempt::Toggled,
            Probe::Aborted => return DoorAttempt::Aborted,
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
        return DoorAttempt::Blocked;
    }
    DoorAttempt::NoDoor
}

enum Probe {
    Toggled,
    Unreached,
    Aborted,
}

async fn approach_and_toggle(
    state: &Arc<Mutex<SharedState>>,
    door: DoorCandidate,
    side_hint: Option<(f32, f32)>,
    opts: DoorWalkOpts<'_>,
    mut warned_no_potion: Option<&mut bool>,
    owned_request: &mut Option<u32>,
    tried: &mut Vec<String>,
) -> Probe {
    let door_id = door.door.to_string();
    let sides = match side_hint {
        Some(hint) => {
            let mut sides = door.sides;
            sides.sort_by(|a, b| {
                PlanarDelta::xz(hint.0, hint.1, a.0, a.1)
                    .dist
                    .total_cmp(&PlanarDelta::xz(hint.0, hint.1, b.0, b.1).dist)
            });
            sides
        }
        None => {
            // The straight-line nearer side may lie beyond the wall the door is in.
            let (world_cache, from, floor) = {
                let s = state.lock().await;
                let Some(player) = s.self_player.as_ref() else {
                    return Probe::Aborted;
                };
                (
                    Arc::clone(&s.world_cache),
                    (player.position.x, player.position.z),
                    s.passability_floor(),
                )
            };
            let world = world_cache.read().unwrap();
            let mut ranked = door.sides.map(|side| {
                let (length, gap) = route_length(world.passability_cache(), from, side, floor);
                (gap > 0.5, length, side)
            });
            ranked.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)));
            ranked.map(|(_, _, side)| side)
        }
    };
    for side in sides {
        let approach_deadline = {
            let max_wait = Instant::now() + MAX_DOOR_APPROACH_WAIT;
            match opts.deadline {
                Some(d) => d.min(max_wait),
                None => max_wait,
            }
        };
        let mut outcome = None;
        for _ in 0..4 {
            let now = Instant::now();
            if now >= approach_deadline {
                if opts.expired(now) {
                    return Probe::Aborted;
                }
                outcome = None;
                break;
            }
            let (world_cache, from, floor) = {
                let s = state.lock().await;
                if opts.interrupted(&s) {
                    return Probe::Aborted;
                }
                let Some(player) = s.self_player.as_ref() else {
                    return Probe::Aborted;
                };
                (
                    Arc::clone(&s.world_cache),
                    (player.position.x, player.position.z),
                    s.passability_floor(),
                )
            };
            let leg = {
                let world = world_cache.read().unwrap();
                next_leg_to(world.passability_cache(), from, side, floor)
            };
            let is_final = PlanarDelta::xz(leg.0, leg.1, side.0, side.1).dist <= 0.1;
            let id = {
                let mut s = state.lock().await;
                if opts.interrupted(&s) {
                    return Probe::Aborted;
                }
                let Ok(id) = s
                    .request_move(leg.0, leg.1, opts.background, opts.sprint)
                    .await
                else {
                    return Probe::Aborted;
                };
                *owned_request = Some(id);
                id
            };
            outcome = None;
            loop {
                let now = Instant::now();
                if now >= approach_deadline {
                    if opts.expired(now) {
                        return Probe::Aborted;
                    }
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
                let mut s = state.lock().await;
                if let Some(warned) = warned_no_potion.as_deref_mut() {
                    try_auto_drink_potion(&mut s, opts.auto_potion, warned).await;
                }
                if s.move_request_id != id || opts.interrupted(&s) {
                    return Probe::Aborted;
                }
                if s.world_cache.read().unwrap().is_door_open(&door.door) {
                    return Probe::Toggled;
                }
                match s.move_status {
                    Some(MoveStatus::Arrived) => {
                        if !is_final {
                            outcome = Some(MoveStatus::Arrived);
                            break;
                        }
                        if s.send_flagged_command(door.door.toggle(), opts.background)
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
            if outcome != Some(MoveStatus::Arrived) {
                break;
            }
            outcome = None;
        }
        tried.push(format!(
            "{door_id}@({:.1},{:.1}):{outcome:?}",
            side.0, side.1
        ));
    }
    Probe::Unreached
}

fn next_leg_to(
    cache: &pathfinding::PassabilityCache,
    from: (f32, f32),
    to: (f32, f32),
    floor: u8,
) -> (f32, f32) {
    if PlanarDelta::xz(from.0, from.1, to.0, to.1).dist <= MAX_LEG {
        return to;
    }
    let route = pathfinding::find_path(
        from.0,
        from.1,
        floor,
        to.0,
        to.1,
        floor,
        cache,
        onlinerpg_shared::dungeon::path_max_nodes(floor, floor),
    );
    route
        .waypoints
        .iter()
        .rev()
        .find(|p| PlanarDelta::xz(from.0, from.1, p.x, p.z).dist <= MAX_LEG)
        .map(|p| (p.x, p.z))
        .unwrap_or_else(|| toward(from, to))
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
                let mid = door.midpoint();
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
                let (through, short) = world
                    .with_door_open(&door.door, |cache| route_length(cache, from, target, floor));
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
    let opts = DoorWalkOpts {
        chase: None,
        background,
        sprint,
        deadline: None,
        stop_after: StopAfter::default(),
        auto_potion: None,
    };
    let toggled = matches!(
        approach_and_toggle(state, door, None, opts, None, owned_request, &mut tried).await,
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
                door: DoorId::dungeon(&dungeon.id, depth, d.door_id),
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
                        door: DoorId::house(&house.id, room_index as u32, dir, seg as u32),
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
            door,
            sides: [(mx + nx, mz + nz), (mx - nx, mz - nz)],
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{
        add_house_to_view, bag_item, dungeon_state, ground_item, house, monster, p, room,
        sealed_box, stand_at, test_player, test_state,
    };
    use onlinerpg_shared::housing::{PassabilityGrid, RoomData, RoomType, WallConfig, WallVariant};
    use onlinerpg_shared::ServerMessage;

    fn move_progress_at(
        request_id: u32,
        position: Position,
        floor_level: i8,
        status: MoveStatus,
    ) -> ServerMessage {
        ServerMessage::PlayerMoveProgress {
            request_id,
            position,
            rotation: 0.0,
            floor_level,
            server_time_ms: 0,
            next_waypoint: 0,
            speed: 5.0,
            status,
        }
    }

    fn move_progress(request_id: u32, x: f32, status: MoveStatus) -> ServerMessage {
        move_progress_at(request_id, p(x, 0.0, 0.0), 0, status)
    }

    #[tokio::test(start_paused = true)]
    async fn a_walk_to_another_hall_floor_touches_the_crystal() {
        let (mut s, _, mut rx) = dungeon_state();
        let hall = s
            .world_cache
            .read()
            .unwrap()
            .dungeon_by_id("echo_hall")
            .unwrap();
        let down = hall.crystal_towards(1, 3).unwrap();
        assert!(hall.crystal_towards(1, 0).is_none(), "stairs lead outside");
        assert!(hall.lift_towards(1, 2).is_none());
        let crystal = hall.layouts()[0].down_shaft.unwrap();
        stand_at(&mut s, &hall, 1, crystal.crystal_landing_cell());
        let state = Arc::new(Mutex::new(s));
        let driver = state.clone();
        let below = hall.arrival_position(2).unwrap();
        let task = tokio::spawn(async move {
            let Some(ClientMessage::UseDungeonCrystal {
                entrance_id,
                depth: 1,
            }) = rx.recv().await
            else {
                panic!("expected a touch of the crystal");
            };
            assert_eq!(entrance_id, "echo_hall");
            let mut s = driver.lock().await;
            let player_id = s.self_player_id.unwrap();
            s.push_event(ServerMessage::PlayerTeleported {
                player_id,
                position: below,
                rotation: 0.0,
                floor_level: -2,
            });
        });
        let walked = walk(
            &state,
            &WalkTo::Place {
                x: below.x,
                z: below.z,
                floor: hall.passability_floor(2),
            },
            false,
            None,
        )
        .await;
        task.await.unwrap();
        assert_eq!(walked, Walked::Arrived);
        assert_eq!(down.depth, 1);
        assert_eq!(state.lock().await.self_floor_level, -2);
    }

    #[tokio::test(start_paused = true)]
    async fn a_walk_to_another_mine_floor_calls_the_lift_and_rides_it() {
        let (mut s, _, mut rx) = dungeon_state();
        let mine = s
            .world_cache
            .read()
            .unwrap()
            .dungeon_by_id("blackvein_mine")
            .unwrap();
        let stop = mine.lift_towards(2, 1).unwrap();
        assert!(mine.lift_towards(1, 0).is_none(), "stairs lead outside");
        stand_at(&mut s, &mine, 2, stop.shaft.lift_landing_cell());
        let state = Arc::new(Mutex::new(s));
        let driver = state.clone();
        let above = Position {
            y: mine.arrival_position(1).unwrap().y,
            ..stop.landing
        };
        let task = tokio::spawn(async move {
            let id = "blackvein_mine".to_string();
            let lift = |state| ServerMessage::DungeonLift {
                entrance_id: id.clone(),
                depth: 1,
                state,
                active: true,
            };
            let Some(ClientMessage::PullDungeonLift { depth: 1, .. }) = rx.recv().await else {
                panic!("expected a call for the lift");
            };
            driver.lock().await.push_event(lift(LiftState::Lower));
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected a step onto the car");
            };
            driver.lock().await.push_event(move_progress_at(
                request_id,
                stop.boarding,
                -2,
                MoveStatus::Arrived,
            ));
            let Some(ClientMessage::PullDungeonLift { depth: 1, .. }) = rx.recv().await else {
                panic!("expected a pull from aboard");
            };
            let on_car = Position {
                y: above.y,
                ..stop.boarding
            };
            {
                let mut s = driver.lock().await;
                s.push_event(lift(LiftState::AscendingLower));
                s.push_event(lift(LiftState::AscendingUpper));
                s.push_event(ServerMessage::DungeonLiftFloor {
                    position: on_car,
                    floor_level: -1,
                });
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            assert!(rx.try_recv().is_err(), "must not walk before the car stops");
            driver.lock().await.push_event(lift(LiftState::Upper));
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected a step off the car");
            };
            driver.lock().await.push_event(move_progress_at(
                request_id,
                above,
                -1,
                MoveStatus::Arrived,
            ));
        });
        let walked = walk(
            &state,
            &WalkTo::Place {
                x: above.x,
                z: above.z,
                floor: mine.passability_floor(1),
            },
            false,
            None,
        )
        .await;
        task.await.unwrap();
        assert_eq!(walked, Walked::Arrived);
    }

    #[tokio::test(start_paused = true)]
    async fn bastion_ascent_accepts_a_sidestep_on_the_upper_landing() {
        let (s, _, mut rx) = dungeon_state();
        let dungeon = s
            .world_cache
            .read()
            .unwrap()
            .dungeon_by_id("sundered_bastion")
            .unwrap();
        let state = Arc::new(Mutex::new(s));
        for (depth, exact) in [(24u8, false), (20, false), (24, true)] {
            let shaft = dungeon.layouts()[depth as usize].up_shaft;
            stand_at(
                &mut *state.lock().await,
                &dungeon,
                depth + 1,
                shaft.exit_cell(),
            );
            let beside = onlinerpg_shared::dungeon::cell_center(
                &dungeon.entrance,
                depth,
                shaft.step_cell(0, 1),
            );
            let landing = dungeon.ascent_position(depth).unwrap();
            let mut action = serde_json::json!({"type": "move", "depth": depth});
            if exact {
                action["x"] = landing.x.into();
                action["z"] = landing.z.into();
            }
            let request = serde_json::json!({"actions": [action]}).to_string();
            let simulate = async {
                for position in std::iter::once(beside).chain(exact.then_some(landing)) {
                    let Some(ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    }) = rx.recv().await
                    else {
                        panic!("expected stair goal")
                    };
                    assert_eq!((x, z), (landing.x, landing.z));
                    state.lock().await.push_event(move_progress_at(
                        request_id,
                        position,
                        -(depth as i8),
                        MoveStatus::Arrived,
                    ));
                }
            };
            tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(
                    crate::driver::handle_response(&state, &request, &None, &None, false),
                    simulate
                );
            })
            .await
            .expect("ascent stalled");
            assert!(rx.try_recv().is_err());
            let events = state.lock().await.drain_agent_events().join("\n");
            assert!(
                events.contains(&format!("[Arrived] You are on floor {depth}")),
                "{events}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn blocking_door_ignores_closer_unrelated_door_behind_player() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.5, 0.5);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        add_house_to_view(
            &s,
            sealed_box("behind", -2.0, 0.0, Some(WallDirection::East)),
        );
        add_house_to_view(&s, sealed_box("sealed_target", 6.0, 0.0, None));
        let mut target = monster("sealed");
        target.position = p(6.5, 0.0, 0.5);
        s.nearby_monsters.insert("sealed".into(), target);
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, x, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            assert!((x - 6.5).abs() < 0.01);
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 5.5, MoveStatus::Partial));
            tokio::time::sleep(Duration::from_millis(200)).await;
            let extra = rx.try_recv().ok();
            assert!(
                !matches!(extra, Some(ClientMessage::PlayerMoveGoal { .. })),
                "must not walk backward to an unrelated closed door, got {extra:?}"
            );
        });

        assert_eq!(
            walk(&state, &WalkTo::Monster("sealed"), false, None).await,
            Walked::Lost(LostReason::NoPath)
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_solid_body_is_attacked_from_beside_it() {
        use onlinerpg_shared::furniture::FurniturePlacement;
        use std::f32::consts::FRAC_PI_2;

        let center = p(0.5, 0.0, 0.5);
        let body = crate::monster_defs::body_footprint("terraclash").unwrap();
        for (side, rotation, (dx, dz)) in [
            ("front", 0.0, (0.0, 20.0)),
            ("back", 0.0, (0.0, -20.0)),
            ("flank", 0.0, (20.0, 0.0)),
            ("front, turned", -FRAC_PI_2, (-20.0, 0.0)),
            ("back, turned", -FRAC_PI_2, (20.0, 0.0)),
            ("corner, turned", 0.6, (15.0, 12.0)),
        ] {
            let (mut s, mut rx) = test_state();
            let player = test_player(center.x + dx, center.z + dz);
            s.self_player_id = Some(player.id);
            s.self_player = Some(player);
            let mut boss = monster("boss");
            boss.monster_type = "terraclash".into();
            boss.position = center;
            boss.rotation = rotation;
            s.nearby_monsters.insert("boss".into(), boss);
            // Agents keep the sleeping boss's rock solid while it is awake.
            s.world_cache.write().unwrap().sync_furniture(
                0,
                0,
                vec![FurniturePlacement {
                    id: 1,
                    type_id: "terraclash_dormant".into(),
                    x: center.x,
                    y: center.y,
                    z: center.z,
                    rotation_deg: rotation.to_degrees(),
                    floor_level: 0,
                    open_doors: 0,
                }],
            );
            assert!(!s.within_attack_reach("boss"), "{side}");
            let state = Arc::new(Mutex::new(s));

            let sealed = body.cells(center.x, center.z, rotation);
            let simulate = async {
                let Ok(Some(ClientMessage::PlayerMoveGoal {
                    request_id, x, z, ..
                })) = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await
                else {
                    panic!("{side}: expected a goal")
                };
                assert!(
                    !sealed.contains(&(x.floor() as i32, z.floor() as i32)),
                    "{side}: goal ({x}, {z}) is inside the body"
                );
                state.lock().await.push_event(move_progress_at(
                    request_id,
                    p(x, 0.0, z),
                    0,
                    MoveStatus::Arrived,
                ));
            };
            let target = WalkTo::Monster("boss");
            let (walked, ()) = tokio::join!(walk(&state, &target, false, None), simulate);
            assert_eq!(walked, Walked::Arrived, "{side}");
            assert!(rx.try_recv().is_err(), "{side}");
            assert!(state.lock().await.within_attack_reach("boss"), "{side}");
        }
    }

    #[test]
    fn blocking_door_picks_farther_door_on_route_over_closer_opposite_door() {
        let (mut s, _rx) = test_state();
        let player = test_player(0.5, 0.5);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        add_house_to_view(
            &s,
            sealed_box("behind", -3.0, 0.0, Some(WallDirection::East)),
        );
        add_house_to_view(&s, sealed_box("ahead", 8.0, 0.0, Some(WallDirection::West)));
        let candidates = closed_doors_on_our_floor(&s);
        let (picked, _) =
            find_blocking_door(&s.world_cache, (0.5, 0.5), 0, (8.5, 0.5, 0), &candidates)
                .expect("must pick the door blocking the target");
        assert_eq!(candidates[picked].door.to_string(), "house:ahead:0:west:0");
    }

    #[test]
    fn blocking_door_picks_first_door_in_two_door_chain() {
        let (mut s, _rx) = test_state();
        let player = test_player(0.5, 0.5);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        add_house_to_view(
            &s,
            sealed_box("behind", -2.0, 0.0, Some(WallDirection::East)),
        );
        let wall = |variant| WallConfig {
            variant,
            texture: 0,
            is_open: false,
        };
        let room_a = RoomData {
            local_x: 0,
            local_z: 0,
            size_x: 1,
            size_z: 1,
            wall_north: vec![wall(WallVariant::Solid)],
            wall_south: vec![wall(WallVariant::Solid)],
            wall_east: vec![wall(WallVariant::WithDoor)],
            wall_west: vec![wall(WallVariant::WithDoor)],
            ..room(0, 0, RoomType::default())
        };
        let room_b = RoomData {
            local_x: 1,
            local_z: 0,
            size_x: 1,
            size_z: 1,
            wall_north: vec![wall(WallVariant::Solid)],
            wall_south: vec![wall(WallVariant::Solid)],
            wall_east: vec![wall(WallVariant::Solid)],
            wall_west: vec![wall(WallVariant::WithDoor)],
            ..room(1, 0, RoomType::default())
        };
        let mut chain = house("chain", p(5.0, 0.0, 0.0), vec![room_a, room_b]);
        chain.passability = vec![PassabilityGrid {
            floor_level: 0,
            origin_x: 0,
            origin_z: 0,
            width: 2,
            depth: 1,
            cells: vec![1 | 2 | 4 | 8, 1 | 2 | 4 | 8],
        }];
        add_house_to_view(&s, chain);

        let candidates = closed_doors_on_our_floor(&s);
        let (picked, _) =
            find_blocking_door(&s.world_cache, (0.5, 0.5), 0, (6.5, 0.5, 0), &candidates)
                .expect("must pick the first door of the chain");
        assert_eq!(candidates[picked].door.to_string(), "house:chain:0:west:0");
    }

    #[test]
    fn blocking_door_picks_dungeon_door_and_restores_passability() {
        let (mut s, dungeon, _rx) = dungeon_state();
        let (depth, door) = (1..=dungeon.max_depth())
            .find_map(|d| {
                dungeon
                    .closed_doors(d, &std::collections::HashSet::new())
                    .into_iter()
                    .find(|door| !door.locked)
                    .map(|door| (d, door))
            })
            .expect("old_crypt has an unlocked interior door");
        let floor = dungeon.passability_floor(depth);
        let mut player = test_player(door.sides[0].0, door.sides[0].1);
        player.floor_level = -(depth as i8);
        s.self_player = Some(player);
        s.self_floor_level = -(depth as i8);

        let candidates = closed_doors_on_our_floor(&s);
        let expected = DoorId::dungeon(&dungeon.id, depth, door.door_id);
        let (picked, _) = find_blocking_door(
            &s.world_cache,
            door.sides[0],
            floor,
            (door.sides[1].0, door.sides[1].1, floor),
            &candidates,
        )
        .expect("must pick the dungeon door separating the two sides");
        assert_eq!(candidates[picked].door, expected);
        assert!(
            s.world_cache
                .read()
                .unwrap()
                .open_dungeon_doors(&dungeon.id, depth)
                .is_empty(),
            "temporary door opening must restore dungeon door state"
        );
    }

    #[test]
    fn blocking_door_finds_path_to_stairs_across_entire_dungeon_floor() {
        let (mut s, dungeon, _rx) = dungeon_state();
        for depth in 1..dungeon.max_depth() {
            let start = dungeon.arrival_position(depth).unwrap();
            let below = dungeon.arrival_position(depth + 1).unwrap();
            let start_floor = dungeon.passability_floor(depth);
            let below_floor = dungeon.passability_floor(depth + 1);
            let mut player = test_player(start.x, start.z);
            player.floor_level = -(depth as i8);
            s.self_player = Some(player);
            s.self_floor_level = -(depth as i8);

            let closed = pathfinding::find_path(
                start.x,
                start.z,
                start_floor,
                below.x,
                below.z,
                below_floor,
                s.world_cache.read().unwrap().passability_cache(),
                onlinerpg_shared::dungeon::path_max_nodes(start_floor, below_floor),
            );
            if closed.found {
                continue;
            }
            let candidates = closed_doors_on_our_floor(&s);
            let picked = find_blocking_door(
                &s.world_cache,
                (start.x, start.z),
                start_floor,
                (below.x, below.z, below_floor),
                &candidates,
            );
            assert!(
                picked.is_some(),
                "depth {depth}->{}: must find a blocking door from ({:.1},{:.1}) to ({:.1},{:.1}) among {} candidates",
                depth + 1,
                start.x,
                start.z,
                below.x,
                below.z,
                candidates.len()
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn monster_chase_reaches_target_past_20m_and_through_detour() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.0, 0.0);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        let mut target = monster("far");
        target.position.x = 28.0;
        s.nearby_monsters.insert("far".into(), target);
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, x, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            assert!((x - 28.0).abs() < 0.01);
            // Detour pushes straight-line distance past MAX_LEG (53m) without rerouting.
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, -25.0, MoveStatus::Moving));
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(
                rx.try_recv().is_err(),
                "detour around a stationary monster must not re-issue PlayerMoveGoal"
            );
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 26.5, MoveStatus::Arrived));
        });

        assert_eq!(
            walk(&state, &WalkTo::Monster("far"), false, None).await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn ground_item_walk_covers_full_sight_radius() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.0, 0.0);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        s.push_event(ServerMessage::GroundItemSpawned {
            item: ground_item(42, "iron_sword", 31.0, 0.0, 0),
        });
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected PlayerMoveGoal");
            };
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 30.0, MoveStatus::Arrived));
        });

        assert_eq!(
            walk(&state, &WalkTo::GroundItem(42), false, None).await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    fn mid_shaft_state(
        depth: u8,
    ) -> (
        SharedState,
        Arc<Dungeon>,
        tokio::sync::mpsc::Receiver<ClientMessage>,
    ) {
        let (mut s, dungeon, rx) = dungeon_state();
        let layout = &dungeon.layouts()[depth as usize - 1];
        let step = onlinerpg_shared::dungeon::cell_center(
            &dungeon.entrance,
            depth,
            layout
                .up_shaft
                .step_cell(onlinerpg_shared::dungeon::SHAFT_LEN - 2, 0),
        );
        let step_y = onlinerpg_shared::dungeon::floor_height_at(
            &dungeon.entrance,
            dungeon.layouts(),
            depth,
            step.x,
            step.z,
        )
        .unwrap();
        let mut player = test_player(step.x, step.z);
        player.position.y = step_y;
        player.floor_level = -(depth as i8);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        s.self_floor_level = -(depth as i8);
        assert_eq!(s.passability_floor(), dungeon.passability_floor(depth - 1));
        (s, dungeon, rx)
    }

    async fn assert_two_leg_walk(
        s: SharedState,
        mut rx: tokio::sync::mpsc::Receiver<ClientMessage>,
        landing: Position,
        dest: Position,
        arrive_floor_level: i8,
        target_floor: u8,
    ) {
        let state = Arc::new(Mutex::new(s));
        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            for (expected, label) in [(landing, "landing"), (dest, "destination")] {
                let Some(ClientMessage::PlayerMoveGoal {
                    request_id, x, z, ..
                }) = rx.recv().await
                else {
                    panic!("expected {label} PlayerMoveGoal");
                };
                assert!(
                    PlanarDelta::xz(x, z, expected.x, expected.z).dist < 1.1,
                    "{label}: expected ({:.1},{:.1}), got ({x:.1},{z:.1})",
                    expected.x,
                    expected.z
                );
                driver.lock().await.push_event(move_progress_at(
                    request_id,
                    expected,
                    arrive_floor_level,
                    MoveStatus::Arrived,
                ));
            }
        });
        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: dest.x,
                    z: dest.z,
                    floor: target_floor,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[test]
    fn estate_landing_uses_the_destination_house_up_and_current_house_down() {
        let (s, _rx) = test_state();
        let stairs = RoomData {
            stair_reversed: true,
            size_z: 1,
            ..room(0, 0, RoomType::Stairwell)
        };
        let h = house(
            "home",
            p(-10.0, 1.0, 3.0),
            vec![stairs, room(4, 1, RoomType::default())],
        );
        s.world_cache.write().unwrap().add_house(h);
        let outside = p(-1.5, 1.0, 5.5);
        let inside = p(-3.5, 4.1, 5.5);
        assert_eq!(
            house_landing(&s, &outside, 0, (inside.x, inside.z, 1)),
            Some((-9.5, 3.5, 1))
        );
        assert_eq!(
            house_landing(&s, &inside, 1, (outside.x, outside.z, 0)),
            Some((-6.5, 3.5, 0))
        );
        assert_eq!(
            house_landing(&s, &outside, 0, (outside.x, outside.z, 1)),
            None
        );
    }

    #[tokio::test(start_paused = true)]
    async fn mid_shaft_ascent_targets_stair_landing_before_upper_floor() {
        let depth = 3u8;
        let (s, dungeon, rx) = mid_shaft_state(depth);
        let entry = dungeon.ascent_position(depth - 1).unwrap();
        let dest = dungeon.arrival_position(depth - 1).unwrap();
        let target_floor = dungeon.passability_floor(depth - 1);
        assert_two_leg_walk(s, rx, entry, dest, -((depth - 1) as i8), target_floor).await;
    }

    #[tokio::test(start_paused = true)]
    async fn cross_floor_move_with_closed_door_approaches_door_and_skips_toggle_if_already_open() {
        let (mut s, dungeon, mut rx) = dungeon_state();
        let start = dungeon.arrival_position(1).unwrap();
        let dest = dungeon.arrival_position(3).unwrap();
        let target_floor = dungeon.passability_floor(3);
        let mut player = test_player(start.x, start.z);
        player.position.y = start.y;
        player.floor_level = -1;
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        s.self_floor_level = -1;
        let candidates = closed_doors_on_our_floor(&s);
        let step_dest = dungeon_step_dest(&s, target_floor).unwrap();
        assert!(
            find_blocking_door(
                &s.world_cache,
                (start.x, start.z),
                dungeon.passability_floor(1),
                step_dest,
                &candidates,
            )
            .is_some(),
            "old_crypt floor 1 has a blocking door to floor 2"
        );
        let all_floor1_doors: Vec<String> = candidates.iter().map(|c| c.door.to_string()).collect();
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal {
                request_id, x, z, ..
            }) = rx.recv().await
            else {
                panic!("expected approach PlayerMoveGoal to blocking door");
            };
            assert!(
                PlanarDelta::xz(x, z, dest.x, dest.z).dist > 2.0,
                "must not send floor 3 coordinates ({:.1},{:.1}) on floor 1",
                dest.x,
                dest.z
            );
            // Doors become known open mid-approach (entering interest radius).
            {
                let s = driver.lock().await;
                let mut world = s.world_cache.write().unwrap();
                for door_id in &all_floor1_doors {
                    world.set_door(door_id, Some(true));
                }
            }
            let Some(next) = rx.recv().await else {
                panic!("expected next move after doors opened");
            };
            let ClientMessage::PlayerMoveGoal {
                request_id: next_id,
                ..
            } = next
            else {
                panic!("must not toggle an already-open door, got {next:?}");
            };
            assert_ne!(next_id, request_id);
            driver.lock().await.push_event(move_progress_at(
                next_id,
                dest,
                -3,
                MoveStatus::Arrived,
            ));
        });

        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: dest.x,
                    z: dest.z,
                    floor: target_floor,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn mid_shaft_same_floor_walk_stays_on_current_dungeon_floor() {
        let depth = 3u8;
        let (s, dungeon, rx) = mid_shaft_state(depth);
        let exit = dungeon.arrival_position(depth).unwrap();
        let dest = onlinerpg_shared::dungeon::cell_center(
            &dungeon.entrance,
            depth,
            dungeon.layouts()[depth as usize - 1].rooms[0].center(),
        );
        let target_floor = s.resolve_goal_floor(dest.x, dest.z, None).unwrap();
        assert_eq!(
            target_floor,
            dungeon.passability_floor(depth),
            "omitting floor must keep the player's own dungeon floor"
        );
        assert_two_leg_walk(s, rx, exit, dest, -(depth as i8), target_floor).await;
    }

    #[test]
    fn clamp_goal_to_floor_snaps_shaft_steps_to_own_floor_landings() {
        let (mut s, dungeon, _rx) = dungeon_state();
        let depth = 3u8;
        let layout = &dungeon.layouts()[depth as usize - 1];
        let floor = dungeon.passability_floor(depth);
        let exit = dungeon.arrival_position(depth).unwrap();
        let mut player = test_player(exit.x, exit.z);
        player.position.y = exit.y;
        player.floor_level = -(depth as i8);
        s.self_player = Some(player);
        s.self_floor_level = -(depth as i8);

        let up_top = onlinerpg_shared::dungeon::cell_center(
            &dungeon.entrance,
            depth,
            layout.up_shaft.entry_cell(),
        );
        assert_eq!(
            s.clamp_goal_to_floor(up_top.x, up_top.z, floor),
            (exit.x, exit.z)
        );
        assert_eq!(
            s.clamp_goal_to_floor(exit.x, exit.z, floor),
            (exit.x, exit.z)
        );

        let down = layout.down_shaft.as_ref().unwrap();
        let down_entry =
            onlinerpg_shared::dungeon::cell_center(&dungeon.entrance, depth, down.entry_cell());
        let down_bottom =
            onlinerpg_shared::dungeon::cell_center(&dungeon.entrance, depth, down.exit_cell());
        assert_eq!(
            s.clamp_goal_to_floor(down_bottom.x, down_bottom.z, floor),
            (down_entry.x, down_entry.z)
        );
        assert_eq!(
            s.clamp_goal_to_floor(down_entry.x, down_entry.z, floor),
            (down_entry.x, down_entry.z)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn place_walk_to_shaft_step_arrives_at_clamped_landing() {
        let (mut s, dungeon, mut rx) = dungeon_state();
        let depth = 3u8;
        let layout = &dungeon.layouts()[depth as usize - 1];
        let floor = dungeon.passability_floor(depth);
        stand_at(&mut s, &dungeon, depth, layout.rooms[0].center());

        let up_top = onlinerpg_shared::dungeon::cell_center(
            &dungeon.entrance,
            depth,
            layout.up_shaft.entry_cell(),
        );
        let landing = dungeon.arrival_position(depth).unwrap();
        assert!(
            PlanarDelta::between(&up_top, &landing).dist > PLACE_ARRIVE_RANGE,
            "shaft step must be farther than arrive range from its landing"
        );

        let state = Arc::new(Mutex::new(s));
        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal {
                request_id, x, z, ..
            }) = rx.recv().await
            else {
                panic!("expected clamped PlayerMoveGoal");
            };
            assert!((x - landing.x).abs() < 0.01 && (z - landing.z).abs() < 0.01);
            driver.lock().await.push_event(move_progress_at(
                request_id,
                landing,
                -(depth as i8),
                MoveStatus::Arrived,
            ));
        });

        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: up_top.x,
                    z: up_top.z,
                    floor,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn place_walk_to_shaft_step_arrives_immediately_at_landing() {
        let (mut s, dungeon, mut rx) = dungeon_state();
        let depth = 3u8;
        let layout = &dungeon.layouts()[depth as usize - 1];
        let floor = dungeon.passability_floor(depth);
        stand_at(&mut s, &dungeon, depth, layout.up_shaft.exit_cell());

        let up_top = onlinerpg_shared::dungeon::cell_center(
            &dungeon.entrance,
            depth,
            layout.up_shaft.entry_cell(),
        );
        let state = Arc::new(Mutex::new(s));
        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: up_top.x,
                    z: up_top.z,
                    floor,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        assert!(rx.try_recv().is_err(), "already at clamped landing");
    }

    fn monster_hit(monster_id: &str, player_id: PlayerId, hit: bool) -> ServerMessage {
        ServerMessage::MonsterAttackedPlayer {
            monster_id: monster_id.into(),
            player_id,
            hit,
            roll: 10,
            damage: if hit { 3 } else { 0 },
            current_health: 97,
            ranged: false,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stop_on_attack_halts_mid_walk_and_ignores_prior_attacks() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.0, 0.0);
        let player_id = player.id;
        s.self_player_id = Some(player_id);
        s.self_player = Some(player);
        let mut goblin = monster("m9");
        goblin.monster_type = "goblin".into();
        s.nearby_monsters.insert("m9".into(), goblin);
        s.push_event(monster_hit("m9", player_id, true));
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            {
                let mut s = driver.lock().await;
                s.push_event(move_progress(request_id, 5.0, MoveStatus::Moving));
                s.push_event(monster_hit("m9", player_id, false));
            }
            let stop = rx.recv().await;
            assert!(
                matches!(stop, Some(ClientMessage::PlayerMoveStop { .. })),
                "expected PlayerMoveStop after attack, got {stop:?}"
            );
        });

        assert_eq!(
            walk_configured(
                &state,
                &WalkTo::Place {
                    x: 20.0,
                    z: 0.0,
                    floor: 0,
                },
                WalkConfig {
                    stop_on_attack: true,
                    ..Default::default()
                },
            )
            .await,
            Walked::Lost(LostReason::Attacked)
        );
        task.await.unwrap();
        assert_eq!(
            state.lock().await.last_attacker_label().as_deref(),
            Some("Goblin [m9]")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn walk_without_stop_on_attack_continues_through_monster_hits() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.0, 0.0);
        let player_id = player.id;
        s.self_player_id = Some(player_id);
        s.self_player = Some(player);
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            {
                let mut s = driver.lock().await;
                s.push_event(move_progress(request_id, 5.0, MoveStatus::Moving));
                s.push_event(monster_hit("m9", player_id, true));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 20.0, MoveStatus::Arrived));
        });

        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: 20.0,
                    z: 0.0,
                    floor: 0,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn indoor_place_walk_opens_closed_door_before_detouring_to_wall() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.5, 0.5);
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        // Shop cell (6, 0) with closed east door: head straight to the east
        // door (7.5, 0.5) before sending the interior goal (6.5, 0.5).
        add_house_to_view(&s, sealed_box("shop", 6.0, 0.0, Some(WallDirection::East)));
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal {
                request_id, x, z, ..
            }) = rx.recv().await
            else {
                panic!("expected initial door-approach PlayerMoveGoal");
            };
            assert!(
                (x - 7.5).abs() < 0.01 && (z - 0.5).abs() < 0.01,
                "first move must approach the closed east door (7.5, 0.5), got ({x}, {z})"
            );
            driver.lock().await.push_event(move_progress_at(
                request_id,
                p(7.5, 0.0, 0.5),
                0,
                MoveStatus::Arrived,
            ));

            let Some(ClientMessage::ToggleDoor { door }) = rx.recv().await else {
                panic!("expected ToggleDoor on the closed shop door");
            };
            driver
                .lock()
                .await
                .world_cache
                .write()
                .unwrap()
                .set_door(&door.to_string(), Some(true));

            let Some(ClientMessage::PlayerMoveGoal {
                request_id: enter_id,
                x: ex,
                z: ez,
                ..
            }) = rx.recv().await
            else {
                panic!("expected PlayerMoveGoal into the open shop");
            };
            assert!((ex - 6.5).abs() < 0.01 && (ez - 0.5).abs() < 0.01);
            driver.lock().await.push_event(move_progress_at(
                enter_id,
                p(6.5, 0.0, 0.5),
                0,
                MoveStatus::Arrived,
            ));
        });

        assert_eq!(
            walk(
                &state,
                &WalkTo::Place {
                    x: 6.5,
                    z: 0.5,
                    floor: 0,
                },
                false,
                None,
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn walk_drinks_auto_potion_mid_walk_without_stopping_movement() {
        let (mut s, mut rx) = test_state();
        let mut player = test_player(0.0, 0.0);
        player.health = 100;
        player.max_health = 100;
        let player_id = player.id;
        s.self_player_id = Some(player_id);
        s.self_player = Some(player);
        s.self_bag.push(bag_item(42, "healing_potion", 2));
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            {
                let mut s = driver.lock().await;
                s.push_event(move_progress(request_id, 5.0, MoveStatus::Moving));
                s.self_player.as_mut().unwrap().health = 45;
            }
            let mut drank = 0usize;
            let mut saw_stop = false;
            let deadline = Instant::now() + Duration::from_secs(1);
            while Instant::now() < deadline && drank == 0 {
                match tokio::time::timeout(Duration::from_millis(100), rx.recv()).await {
                    Ok(Some(ClientMessage::UseItem { instance_id: 42 })) => {
                        drank += 1;
                        let mut s = driver.lock().await;
                        s.self_player.as_mut().unwrap().health = 90;
                    }
                    Ok(Some(ClientMessage::PlayerMoveStop { .. })) => saw_stop = true,
                    Ok(Some(_)) | Err(_) => {}
                    Ok(None) => break,
                }
            }
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 20.0, MoveStatus::Arrived));
            (drank, saw_stop)
        });

        let potion = AutoPotion::new(Some(60), None);
        assert_eq!(
            walk_with(
                &state,
                &WalkTo::Place {
                    x: 20.0,
                    z: 0.0,
                    floor: 0,
                },
                WalkOpts {
                    auto_potion: potion.as_ref(),
                    ..Default::default()
                },
            )
            .await,
            Walked::Arrived
        );
        let (drank, saw_stop) = task.await.unwrap();
        assert_eq!(drank, 1);
        assert!(!saw_stop, "drinking a potion must not stop movement");
    }

    #[tokio::test(start_paused = true)]
    async fn walk_auto_potion_warns_once_when_bag_empty() {
        let (mut s, mut rx) = test_state();
        let mut player = test_player(0.0, 0.0);
        player.health = 40;
        player.max_health = 100;
        s.self_player_id = Some(player.id);
        s.self_player = Some(player);
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            tokio::time::sleep(Duration::from_millis(200)).await;
            driver
                .lock()
                .await
                .push_event(move_progress(request_id, 10.0, MoveStatus::Arrived));
        });

        let potion = AutoPotion::new(Some(60), None);
        assert_eq!(
            walk_with(
                &state,
                &WalkTo::Place {
                    x: 10.0,
                    z: 0.0,
                    floor: 0,
                },
                WalkOpts {
                    auto_potion: potion.as_ref(),
                    ..Default::default()
                },
            )
            .await,
            Walked::Arrived
        );
        task.await.unwrap();
        let warnings = state
            .lock()
            .await
            .drain_agent_events()
            .into_iter()
            .filter(|msg| msg.starts_with("[AutoPotion]"))
            .count();
        assert_eq!(warnings, 1, "expected a single empty-potion warning");
    }

    #[tokio::test(start_paused = true)]
    async fn walk_with_stop_on_aggro_stops_when_monster_starts_chasing_before_hitting() {
        let (mut s, mut rx) = test_state();
        let player = test_player(0.0, 0.0);
        let player_id = player.id;
        s.self_player_id = Some(player_id);
        s.self_player = Some(player);
        let mut gob = monster("m9");
        gob.monster_type = "goblin".into();
        gob.position = p(12.0, 0.0, 0.0);
        s.nearby_monsters.insert("m9".into(), gob);
        let state = Arc::new(Mutex::new(s));

        let driver = Arc::clone(&state);
        let task = tokio::spawn(async move {
            let Some(ClientMessage::PlayerMoveGoal { request_id, .. }) = rx.recv().await else {
                panic!("expected initial PlayerMoveGoal");
            };
            {
                let mut s = driver.lock().await;
                s.push_event(move_progress(request_id, 5.0, MoveStatus::Moving));
                s.push_event(ServerMessage::MonsterMoved {
                    monster_id: "m9".into(),
                    position: p(11.0, 0.0, 0.0),
                    rotation: 0.0,
                    state: onlinerpg_shared::MonsterState::Run,
                    target_position: p(5.0, 0.0, 0.0),
                    chasing: Some(onlinerpg_shared::monster_ai::ChaseAim {
                        player_id,
                        stop_range: 1.5,
                    }),
                });
            }
            let stop = rx.recv().await;
            assert!(
                matches!(stop, Some(ClientMessage::PlayerMoveStop { .. })),
                "expected PlayerMoveStop after aggro, got {stop:?}"
            );
        });

        assert_eq!(
            walk_configured(
                &state,
                &WalkTo::Place {
                    x: 20.0,
                    z: 0.0,
                    floor: 0,
                },
                WalkConfig {
                    stop_on_aggro: true,
                    ..Default::default()
                },
            )
            .await,
            Walked::Lost(LostReason::Aggroed)
        );
        task.await.unwrap();
        let mut s = state.lock().await;
        assert_eq!(s.last_aggro_label().as_deref(), Some("Goblin [m9]"));
        let aggro_events: Vec<_> = s
            .drain_agent_events()
            .into_iter()
            .filter(|e| e.starts_with("[MonsterAggro]"))
            .collect();
        assert_eq!(aggro_events.len(), 1, "{aggro_events:?}");
        assert!(aggro_events[0].contains("Goblin [m9]"), "{aggro_events:?}");
        assert!(aggro_events[0].contains("6m away"), "{aggro_events:?}");
    }
}
