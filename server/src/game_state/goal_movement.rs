use super::passability_snapshot::GeometryRead;
use super::{passability, GameState};
use crate::types::{MonsterState, Player, PlayerId, Position, ServerMessage};
use onlinerpg_shared::messages::{MoveStatus, MoveWaypoint};
use onlinerpg_shared::pathfinding::{self, PassabilityCache, PathTermination, PathWaypoint};
use onlinerpg_shared::{
    closing_speed_xz, dungeon, ray_circle_entry, shortest_world_delta_x, wrap_world_x,
    MAX_MOVE_TARGET_DISTANCE, PLAYER_MOVE_SPEED,
};
use std::collections::HashMap;
use std::fmt::Write;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

const SEARCH_INTERVAL: Duration = Duration::from_millis(100);
const MAX_ROUTE_SAMPLES: usize = 1024;
const MAX_STALE_SEARCHES: u8 = 2;

#[derive(Clone, Default)]
pub(crate) struct MoveGoal {
    pub(crate) request_id: u32,
    pub(crate) x: f32,
    pub(crate) z: f32,
    pub(crate) y: Option<f32>,
    pub(crate) sprinting: bool,
    pub(crate) stop_at_entrance: bool,
    pub(crate) chase_monster_id: Option<String>,
    pub(crate) stop_range: Option<f32>,
}

#[cfg_attr(test, derive(Clone))]
pub(super) struct GoalMovement {
    last_id: u32,
    generation: u64,
    owned: bool,
    pending: Option<MoveGoal>,
    running: bool,
    #[cfg(test)]
    running_tx: Arc<tokio::sync::watch::Sender<bool>>,
    next_search: Instant,
    plan: Option<Plan>,
    direction: Option<direction::Direction>,
    last_diagnostic: Option<Instant>,
    invalid_requests: u32,
}

#[cfg_attr(test, derive(Clone))]
struct Plan {
    goal: MoveGoal,
    waypoints: Vec<MoveWaypoint>,
    next: usize,
    termination: PathTermination,
    advanced_at: Instant,
    height_revision: u64,
    sidesteps: u8,
}

impl GoalMovement {
    fn new(request_id: u32) -> Self {
        Self {
            last_id: request_id.wrapping_sub(1),
            generation: 0,
            owned: false,
            pending: None,
            running: false,
            #[cfg(test)]
            running_tx: Arc::new(tokio::sync::watch::channel(false).0),
            next_search: Instant::now(),
            plan: None,
            direction: None,
            last_diagnostic: None,
            invalid_requests: 0,
        }
    }

    fn set_running(&mut self, running: bool) {
        self.running = running;
        #[cfg(test)]
        self.running_tx.send_replace(running);
    }

    fn newer(&self, id: u32) -> bool {
        let delta = id.wrapping_sub(self.last_id);
        delta != 0 && delta < 1 << 31
    }

    fn accept(&mut self, id: u32) -> bool {
        if !self.newer(id) {
            return false;
        }
        self.last_id = id;
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
        self.plan = None;
        self.direction = None;
        self.owned = true;
        true
    }
}

fn progress(
    player: &Player,
    request_id: u32,
    next: usize,
    speed: f32,
    status: MoveStatus,
) -> ServerMessage {
    ServerMessage::PlayerMoveProgress {
        request_id,
        server_time_ms: GameState::now_ms(),
        position: player.position,
        rotation: player.rotation,
        floor_level: player.floor_level,
        next_waypoint: next as u32,
        speed,
        status,
    }
}

fn eligible(player: &Player) -> bool {
    player.health > 0 && player.object_type.is_none() && !player.petrified
}

fn move_speed(mult: f32, sprinting: bool) -> f32 {
    PLAYER_MOVE_SPEED * mult * onlinerpg_shared::hunger::sprint_move_mult(sprinting)
}

impl GameState {
    async fn movement_profiles_for(&self, ids: &[PlayerId]) -> HashMap<PlayerId, (f32, bool)> {
        let mut profiles = self.hunger_movement_profiles_for(ids).await;
        let players = self.players.read().await;
        for id in ids {
            let Some(player) = players
                .get(id)
                .filter(|player| player.is_official_npc && player.mount.is_none())
            else {
                continue;
            };
            if let Some(speed) = crate::npc_defs::npc_defs()
                .get_by_npc_name(&player.name)
                .and_then(|def| def.walk_speed)
            {
                profiles.entry(*id).or_insert((1.0, true)).0 *= speed / PLAYER_MOVE_SPEED;
            }
        }
        profiles
    }

    async fn prepare_move_start(&self, id: PlayerId, request_id: u32) {
        let (posed, trapped_at) = {
            let players = self.players.read().await;
            let Some(player) = players.get(&id) else {
                return;
            };
            if player.object_type.is_some() {
                (true, None)
            } else if eligible(player) && player.floor_level >= 0 && player.mount.is_none() {
                (false, Some((player.position, player.floor_level)))
            } else {
                return;
            }
        };
        if !posed {
            let Some((pos, floor_level)) = trapped_at else {
                return;
            };
            if !pathfinding::is_cell_under_furniture(
                &self.passability_read(),
                wrap_world_x(pos.x),
                pos.z,
                floor_level as u8,
                Some(pos.y),
            ) {
                return;
            }
        }
        let fresh = self
            .goal_moves
            .lock(id)
            .await
            .as_ref()
            .is_none_or(|state| state.newer(request_id));
        if !fresh {
            return;
        }
        if posed {
            self.clear_player_pose(&id, "move").await;
        }
        self.escape_furniture_for_move(id).await;
    }

    async fn escape_furniture_for_move(&self, id: PlayerId) {
        let snapshot = {
            let players = self.players.read().await;
            players
                .get(&id)
                .filter(|p| eligible(p) && p.floor_level >= 0 && p.mount.is_none())
                .map(|p| (p.position, p.floor_level))
        };
        let Some((from, floor_level)) = snapshot else {
            return;
        };
        let Some(escaped) = self.escape_furniture_position(from, floor_level).await else {
            return;
        };
        let Some(movement) = self
            .lock_player_movement(id, &[escaped], 0.0, false, None)
            .await
        else {
            return;
        };
        if !eligible(&movement.player)
            || movement.player.position != from
            || movement.player.floor_level != floor_level
            || movement.player.mount.is_some()
        {
            return;
        }
        let updated = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(&id) else {
                return;
            };
            player.position = escaped;
            player.clone()
        };
        drop(movement.regions);
        tracing::info!(
            player = %updated.name,
            player_id = %id,
            from_x = from.x,
            from_z = from.z,
            to_x = escaped.x,
            to_z = escaped.z,
            floor = floor_level,
            "Nudged move start out of impassable furniture cell"
        );
        let message = ServerMessage::PlayerMoved {
            player_id: id,
            position: updated.position,
            rotation: updated.rotation,
            floor_level: updated.floor_level,
            sprinting: false,
        };
        self.finish_position_update(&id, from, floor_level, updated, message)
            .await;
        drop(movement.state);
    }

    #[cfg(test)]
    pub(crate) async fn request_move_goal(
        &self,
        id: PlayerId,
        request_id: u32,
        x: f32,
        z: f32,
        sprinting: bool,
    ) {
        let goal = MoveGoal {
            request_id,
            x,
            z,
            sprinting,
            ..MoveGoal::default()
        };
        self.request_move_goal_to(id, goal, None).await;
    }

    pub(crate) async fn request_move_goal_to(
        &self,
        id: PlayerId,
        goal: MoveGoal,
        client_position: Option<[f32; 2]>,
    ) {
        let MoveGoal {
            request_id, x, z, ..
        } = goal;
        if !x.is_finite() || !z.is_finite() {
            self.reject_move_input(id, request_id, "coordinates", None)
                .await;
            return;
        }
        self.settle_goal_players(&[id]).await;
        let x = wrap_world_x(x);
        let invalid = match self.players.read().await.get(&id) {
            None => Some("no player".to_string()),
            Some(player) => {
                let distance_to = |tx: f32, tz: f32| {
                    shortest_world_delta_x(player.position.x, tx).hypot(tz - player.position.z)
                };
                let distance = distance_to(x, z);
                (player.health == 0 || distance > MAX_MOVE_TARGET_DISTANCE).then(|| {
                    let mut detail = format!(
                        "goal=({x:.1},{z:.1}) player=({:.1},{:.1}) floor={} distance={distance:.1} health={}",
                        player.position.x, player.position.z, player.floor_level, player.health
                    );
                    if let Some([cx, cz]) = client_position {
                        let _ = write!(
                            detail,
                            " client=({cx:.1},{cz:.1}) drift={:.1}",
                            distance_to(cx, cz)
                        );
                    }
                    detail
                })
            }
        };
        if let Some(detail) = invalid {
            self.reject_move_input(id, request_id, "state_or_distance", Some(detail))
                .await;
            return;
        }
        self.prepare_move_start(id, request_id).await;
        let mut goals = self.goal_moves.lock(id).await;
        let Some(player) = self.players.read().await.get(&id).cloned() else {
            return;
        };
        if !eligible(&player)
            || shortest_world_delta_x(player.position.x, x).hypot(z - player.position.z)
                > MAX_MOVE_TARGET_DISTANCE
        {
            self.send_direct_message(
                &id,
                progress(&player, request_id, 0, 0.0, MoveStatus::Rejected),
            )
            .await;
            return;
        }
        let state = goals.get_or_insert_with(|| GoalMovement::new(request_id));
        if !state.accept(request_id) {
            return;
        }
        self.clear_player_velocity(&id);
        self.bump_action_version(&id).await;
        state.pending = Some(MoveGoal {
            x,
            y: goal.y.filter(|y| y.is_finite()),
            ..goal
        });
        self.send_direct_message(
            &id,
            progress(&player, request_id, 0, 0.0, MoveStatus::Searching),
        )
        .await;
        if !state.running {
            state.set_running(true);
            let game = self.clone();
            tokio::spawn(async move {
                game.run_goal_search(id).await;
            });
        }
    }

    pub(crate) async fn stop_move_goal(&self, id: PlayerId, request_id: u32) {
        self.settle_goal_players(&[id]).await;
        let mut goals = self.goal_moves.lock(id).await;
        let Some(player) = self.players.read().await.get(&id).cloned() else {
            return;
        };
        let state = goals.get_or_insert_with(|| GoalMovement::new(request_id));
        if !state.accept(request_id) {
            return;
        }
        self.clear_player_velocity(&id);
        self.bump_action_version(&id).await;
        self.send_direct_message(
            &id,
            progress(&player, request_id, 0, 0.0, MoveStatus::Stopped),
        )
        .await;
    }

    /// Invalidate delayed attacks and wake the affected auto-attack.
    pub(super) async fn bump_action_version(&self, id: &PlayerId) {
        let mut versions = self.player_action_versions.write().await;
        let version = versions.entry(*id).or_default();
        *version = version.wrapping_add(1);
        drop(versions);
        self.wake_player_attack(id).await;
    }

    pub(super) async fn action_version(&self, id: &PlayerId) -> u64 {
        self.player_action_versions
            .read()
            .await
            .get(id)
            .copied()
            .unwrap_or(0)
    }

    pub(super) async fn cancel_goal_movement(&self, id: &PlayerId) {
        let mut goals = self.goal_moves.lock(*id).await;
        self.cancel_goal_movement_locked(id, &mut goals).await;
    }

    /// Cancel and drop the state with the connection that numbered its move
    /// requests; the next one counts from 1 again.
    pub(super) async fn forget_goal_movement(&self, id: &PlayerId) {
        let mut goals = self.goal_moves.lock(*id).await;
        self.cancel_goal_movement_locked(id, &mut goals).await;
        *goals = None;
    }

    pub(super) async fn cancel_goal_movement_locked(
        &self,
        id: &PlayerId,
        goals: &mut Option<GoalMovement>,
    ) {
        self.clear_player_velocity(id);
        self.bump_action_version(id).await;
        if let Some(state) = goals.as_mut() {
            state.generation = state.generation.wrapping_add(1);
            state.pending = None;
            state.plan = None;
            state.direction = None;
            if state.owned {
                state.owned = false;
                if let Some(player) = self.players.read().await.get(id) {
                    self.send_direct_message(
                        id,
                        progress(player, state.last_id, 0, 0.0, MoveStatus::Stopped),
                    )
                    .await;
                }
            }
        }
    }

    async fn run_goal_search(&self, id: PlayerId) {
        let entry = self.goal_moves.entry(id);
        let mut stale = (0, 0);
        loop {
            let deadline = {
                let mut goals = entry.clone().lock_owned().await;
                let Some(state) = goals.as_mut() else {
                    return;
                };
                if state.pending.is_none() {
                    state.set_running(false);
                    return;
                }
                state.next_search
            };
            tokio::time::sleep_until(deadline).await;
            let (goal, generation, player) = {
                let mut goals = entry.clone().lock_owned().await;
                let Some(state) = goals.as_mut() else {
                    return;
                };
                let Some(goal) = state.pending.take() else {
                    state.set_running(false);
                    return;
                };
                let Some(player) = self.players.read().await.get(&id).cloned() else {
                    *goals = None;
                    return;
                };
                state.next_search = Instant::now() + SEARCH_INTERVAL;
                if stale.0 != goal.request_id {
                    stale = (goal.request_id, 0);
                }
                (goal, state.generation, player)
            };
            let height_revision = self.height_sampler.revision().await;
            let route = self.find_goal_route(&player, &goal).await;
            let profile = self.movement_profiles_for(&[id]).await;
            let (mult, sprint_allowed) = profile.get(&id).copied().unwrap_or((1.0, true));
            let mut goals = entry.clone().lock_owned().await;
            let Some(state) = goals.as_mut() else {
                return;
            };
            if state.generation != generation {
                continue;
            }
            let geometry_current = route.as_ref().is_ok_and(|(_, _, snapshot, read)| {
                self.passability.is_current(snapshot)
                    || read
                        .as_ref()
                        .is_some_and(|read| read.unchanged_in(&self.passability.read()))
            });
            let current = {
                let players = self.players.read().await;
                let Some(current) = players.get(&id) else {
                    *goals = None;
                    return;
                };
                current.clone()
            };
            if !eligible(&current)
                || current.position != player.position
                || current.floor_level != player.floor_level
            {
                self.send_direct_message(
                    &id,
                    progress(&current, goal.request_id, 0, 0.0, MoveStatus::Stopped),
                )
                .await;
                continue;
            }
            if let Some(stop) = self.chase_stop_target(&current, &goal).await {
                let already_in_range =
                    current.position.dist_xz_sq(&stop.target) <= stop.range * stop.range && {
                        let cache = self.passability_read();
                        let floor = pathfinding::start_floor_at(
                            &cache,
                            current.position.x,
                            current.position.z,
                            current.position.y,
                        );
                        stop.line_clear(&cache, current.position.x, current.position.z, floor)
                    };
                if already_in_range {
                    self.send_direct_message(
                        &id,
                        progress(&current, goal.request_id, 0, 0.0, MoveStatus::Arrived),
                    )
                    .await;
                    continue;
                }
            }
            match route {
                Ok((waypoints, termination, ..))
                    if geometry_current
                        && height_revision == self.height_sampler.revision().await =>
                {
                    let speed = move_speed(mult, goal.sprinting && sprint_allowed)
                        * current.mount.map_or(1.0, |mount| mount.speed_mult());
                    self.send_direct_message(
                        &id,
                        ServerMessage::PlayerMovePath {
                            request_id: goal.request_id,
                            server_time_ms: Self::now_ms(),
                            position: current.position,
                            rotation: current.rotation,
                            floor_level: current.floor_level,
                            waypoints: display_waypoints(&waypoints, &current, speed),
                            speed,
                            termination,
                        },
                    )
                    .await;
                    if let Some(first) = waypoints.first() {
                        let dx = shortest_world_delta_x(current.position.x, first.position.x);
                        let dz = first.position.z - current.position.z;
                        let len = dx.hypot(dz);
                        if len > 1e-4 {
                            self.set_player_velocity(id, dx / len * speed, dz / len * speed);
                        }
                    }
                    state.plan = Some(Plan {
                        goal,
                        waypoints,
                        next: 0,
                        termination,
                        advanced_at: Instant::now(),
                        height_revision,
                        sidesteps: 0,
                    });
                }
                Ok(_) if state.pending.is_none() && stale.1 < MAX_STALE_SEARCHES => {
                    stale.1 += 1;
                    state.pending = Some(goal);
                }
                result => {
                    let status = result.err().unwrap_or(MoveStatus::MapChanged);
                    self.send_direct_message(
                        &id,
                        progress(&current, goal.request_id, 0, 0.0, status),
                    )
                    .await;
                }
            }
        }
    }

    async fn goal_ground_y(&self, floor: u8, position: Position) -> Option<f32> {
        if dungeon::floor_level_for_passability(floor) < 0 {
            let entrance = self.dungeon_defs.entrance_at(position.x, position.z)?;
            let dungeons = self.dungeons.read().await;
            let runtime = dungeons.get(&entrance.id)?;
            dungeon::ground_y_for_floor(
                &entrance.position(),
                &runtime.layouts,
                floor,
                position.x,
                position.z,
            )
        } else {
            Some(
                self.surface_ground_y(floor, &position, position.y, None)
                    .await,
            )
        }
    }

    /// Ground under a dash's landing; `None` when it would change floors.
    pub(super) async fn dash_landing_y(&self, floor_level: i8, to: Position) -> Option<f32> {
        if floor_level <= 0 {
            if let Some(entrance) = self.dungeon_defs.entrance_at(to.x, to.z) {
                let dungeons = self.dungeons.read().await;
                if let Some(runtime) = dungeons.get(&entrance.id) {
                    let floor = dungeon_floor_after_step(
                        floor_level,
                        &entrance.position(),
                        &runtime.layouts,
                        to,
                    );
                    if floor != floor_level {
                        return None;
                    }
                }
            }
        }
        self.goal_ground_y(dungeon::passability_floor_for_level(floor_level), to)
            .await
    }

    pub(super) fn set_player_velocity(&self, id: PlayerId, vx: f32, vz: f32) {
        self.player_velocities
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                id,
                super::LiveVelocity {
                    vx,
                    vz,
                    updated_at: std::time::Instant::now(),
                },
            );
    }

    pub(super) fn clear_player_velocity(&self, id: &PlayerId) {
        if !self
            .player_velocities
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(id)
        {
            return;
        }
        self.player_velocities
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
    }

    pub(super) fn flush_player_velocities(&self, updates: &[(PlayerId, Option<(f32, f32)>)]) {
        if updates.is_empty() {
            return;
        }
        let now = std::time::Instant::now();
        let mut map = self
            .player_velocities
            .write()
            .unwrap_or_else(|e| e.into_inner());
        for &(id, vel) in updates {
            match vel {
                Some((vx, vz)) => {
                    map.insert(
                        id,
                        super::LiveVelocity {
                            vx,
                            vz,
                            updated_at: now,
                        },
                    );
                }
                None => {
                    map.remove(&id);
                }
            }
        }
    }

    pub(super) fn live_monster_pose(&self, monster_id: &str) -> Option<(Position, f32, f32, f32)> {
        let live = *self
            .chase_poses
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(monster_id)?;
        Some((
            live.extrapolated(std::time::Instant::now()),
            live.rotation,
            live.vx,
            live.vz,
        ))
    }

    async fn chase_stop_target(&self, player: &Player, goal: &MoveGoal) -> Option<ChaseStop> {
        let monster_id = goal.chase_monster_id.as_deref()?;
        let stop_range = goal
            .stop_range
            .filter(|r| r.is_finite() && *r > 0.0)?
            .clamp(0.2, 30.0);
        let (mut monster_pos, mut monster_rot, body, radius) = {
            let monsters = self.monsters.read().await;
            let m = monsters.get(monster_id)?;
            if m.state == MonsterState::Dead || m.floor_level != player.floor_level {
                return None;
            }
            let def = self.monster_defs.get(&m.monster_type);
            (
                m.position,
                m.rotation,
                def.and_then(|d| d.body),
                def.map_or(0.0, |d| d.body_radius),
            )
        };
        let mut closing_lead = 0.0f32;
        if let Some((live_pos, live_rot, vx, vz)) = self.live_monster_pose(monster_id) {
            monster_pos = live_pos;
            monster_rot = live_rot;
            let closing = closing_speed_xz(&monster_pos, vx, vz, &player.position);
            closing_lead = (closing * 0.12).min(0.35);
        }
        let target = onlinerpg_shared::monster_body::reach_point(
            body,
            monster_pos,
            monster_rot,
            &player.position,
        );
        let ranged = stop_range > onlinerpg_shared::reach::PLAYER_MELEE_REACH_METERS;
        Some(ChaseStop {
            target,
            range: stop_range + radius + closing_lead,
            ranged,
        })
    }

    async fn find_goal_route(
        &self,
        player: &Player,
        goal: &MoveGoal,
    ) -> Result<
        (
            Vec<MoveWaypoint>,
            PathTermination,
            std::sync::Weak<PassabilityCache>,
            Option<GeometryRead>,
        ),
        MoveStatus,
    > {
        if let Some(entrance) = self
            .dungeon_defs
            .entrance_at(player.position.x, player.position.z)
        {
            self.ensure_dungeon_runtime(&entrance.id).await;
        }
        if let Some(entrance) = self.dungeon_defs.entrance_at(goal.x, goal.z) {
            self.ensure_dungeon_runtime(&entrance.id).await;
        }
        let floor = dungeon::passability_floor_for_level(player.floor_level);
        let mut target = Position {
            x: goal.x,
            y: player.position.y,
            z: goal.z,
        };
        target.y = self
            .goal_ground_y(floor, target)
            .await
            .ok_or(MoveStatus::Rejected)?;
        let snapshot = self.passability.snapshot();
        let token = Arc::downgrade(&snapshot);
        let start_floor = pathfinding::start_floor_at(
            &snapshot,
            player.position.x,
            player.position.z,
            player.position.y,
        );
        let goal_floor =
            pathfinding::goal_floor_at(&snapshot, target.x, target.z, target.y, goal.y, floor);
        let goal_x = player.position.x + shortest_world_delta_x(player.position.x, target.x);
        let shifted = (goal_x - target.x).abs() > 1.0;
        let snapshot = if shifted {
            let mut shifted = (*snapshot).clone();
            for entry in shifted.values_mut() {
                let center = (entry.min_x + entry.max_x) * 0.5;
                let offset =
                    player.position.x + shortest_world_delta_x(player.position.x, center) - center;
                entry.house_origin_x += offset;
                entry.min_x += offset;
                entry.max_x += offset;
            }
            Arc::new(shifted)
        } else {
            snapshot
        };
        let (mut path, read) = self
            .path_search
            .search(
                snapshot,
                PathWaypoint {
                    x: player.position.x,
                    z: player.position.z,
                    floor: start_floor,
                },
                PathWaypoint {
                    x: goal_x,
                    z: target.z,
                    floor: goal_floor,
                },
                dungeon::path_max_nodes(start_floor, goal_floor),
            )
            .await
            .map_err(|_| MoveStatus::Busy)?;
        let read = (!shifted).then_some(read);
        if goal.stop_at_entrance {
            self.stop_route_at_entrance(player, &target, &mut path.waypoints)
                .await;
        }
        if let Some(mount) = player.mount {
            let (waypoints, termination) = self.mount_route(player, &path.waypoints, mount).await;
            return Ok((
                waypoints,
                termination.unwrap_or(path.termination),
                token,
                read,
            ));
        }
        let mut waypoints = Vec::new();
        let mut previous = player.position;
        for point in &path.waypoints {
            let dx = shortest_world_delta_x(previous.x, point.x);
            let dz = point.z - previous.z;
            let samples = route::line_points(previous, dx, dz);
            if waypoints.len() + samples.len() > MAX_ROUTE_SAMPLES {
                return Err(MoveStatus::NodeLimit);
            }
            for mut position in samples {
                position.y = self
                    .goal_ground_y(point.floor, position)
                    .await
                    .ok_or(MoveStatus::Rejected)?;
                waypoints.push(MoveWaypoint {
                    position,
                    floor_level: dungeon::floor_level_for_passability(point.floor),
                    rotation: None,
                    travel_seconds: None,
                });
                previous = position;
            }
        }
        Ok((waypoints, path.termination, token, read))
    }

    pub(super) async fn tick_goal_movement(&self) {
        self.advance_goal_players(&self.goal_moves.ids()).await;
    }

    pub(crate) async fn advance_goal_players(&self, ids: &[PlayerId]) {
        let predictions = self.settle_goal_players(ids).await;
        self.send_direction_predictions(predictions).await;
    }

    async fn settle_goal_players(&self, ids: &[PlayerId]) -> Vec<direction::DirectionPrediction> {
        let predictions = self.advance_direction_players(ids).await;
        let profiles = self.movement_profiles_for(ids).await;
        let mut activities = Vec::new();
        let mut steps = Vec::new();
        let mut velocities = Vec::new();
        for &id in ids {
            if self
                .goal_moves
                .lock(id)
                .await
                .as_ref()
                .is_none_or(|s| s.plan.is_none())
            {
                continue;
            }
            let (mult, allowed) = profiles.get(&id).copied().unwrap_or((1.0, true));
            let Some(synchronization::LockedMovement {
                mut state,
                regions,
                mut player,
                at,
            }) = self
                .lock_player_movement(id, &[], 0.0, false, Some(mult))
                .await
            else {
                continue;
            };
            let Some(state) = state.as_mut() else {
                continue;
            };
            let Some(plan) = state.plan.as_mut() else {
                continue;
            };
            let sprinting = plan.goal.sprinting && allowed;
            let speed =
                move_speed(mult, sprinting) * player.mount.map_or(1.0, |mount| mount.speed_mult());
            let old_position = player.position;
            let old_floor = player.floor_level;
            let height_revision = self.height_sampler.revision().await;
            if plan.height_revision != height_revision {
                if player.floor_level >= 0 {
                    player.position.y = self
                        .surface_ground_y(
                            player.floor_level as u8,
                            &player.position,
                            player.position.y,
                            player.mount,
                        )
                        .await;
                }
                for point in plan.waypoints.iter_mut().skip(plan.next) {
                    if point.floor_level >= 0 {
                        point.position.y = self
                            .surface_ground_y(
                                point.floor_level as u8,
                                &point.position,
                                point.position.y,
                                player.mount,
                            )
                            .await;
                    }
                }
                plan.height_revision = height_revision;
                plan.waypoints.drain(..plan.next);
                plan.next = 0;
                self.send_direct_message(
                    &id,
                    ServerMessage::PlayerMovePath {
                        request_id: plan.goal.request_id,
                        server_time_ms: Self::now_ms(),
                        position: player.position,
                        rotation: player.rotation,
                        floor_level: player.floor_level,
                        waypoints: display_waypoints(&plan.waypoints, &player, speed),
                        speed,
                        termination: plan.termination,
                    },
                )
                .await;
            }

            let chase_stop = if eligible(&player) && plan.goal.chase_monster_id.is_some() {
                self.chase_stop_target(&player, &plan.goal).await
            } else {
                None
            };
            let dungeons = self.dungeons.read().await;
            let now = at;
            let dt = now
                .saturating_duration_since(plan.advanced_at)
                .as_secs_f32();
            plan.advanced_at = now;
            let (mut status, travelled) = if !eligible(&player) {
                (MoveStatus::Stopped, 0.0)
            } else {
                let cache = self.passability_read();
                advance_plan(
                    &mut player,
                    plan,
                    &cache,
                    &self.bridge_decks,
                    speed * dt,
                    chase_stop,
                    |player| {
                        if let Some(entrance) = self
                            .dungeon_defs
                            .entrance_at(player.position.x, player.position.z)
                        {
                            if let Some(runtime) = dungeons.get(&entrance.id) {
                                let floor =
                                    dungeon::passability_floor_for_level(player.floor_level);
                                if let Some(y) = dungeon::ground_y_for_floor(
                                    &entrance.position(),
                                    &runtime.layouts,
                                    floor,
                                    player.position.x,
                                    player.position.z,
                                ) {
                                    player.position.y = y;
                                }
                                player.floor_level = dungeon_floor_after_step(
                                    player.floor_level,
                                    &entrance.position(),
                                    &runtime.layouts,
                                    player.position,
                                );
                            }
                        }
                    },
                )
            };
            {
                let mut players = self.players.write().await;
                let Some(current) = players.get_mut(&id) else {
                    continue;
                };
                if eligible(current) {
                    current.position = player.position;
                    current.rotation = player.rotation;
                    current.floor_level = player.floor_level;
                } else {
                    status = MoveStatus::Stopped;
                }
                player = current.clone();
            }
            drop(dungeons);
            drop(regions);
            let mut retargeted = false;
            if matches!(
                status,
                MoveStatus::Arrived | MoveStatus::Partial | MoveStatus::NodeLimit
            ) && plan.sidesteps < sidestep::MAX_SIDESTEPS
                && player.mount.is_none()
            {
                if let Some(waypoints) = self.sidestep_waypoints(&player).await {
                    plan.waypoints = waypoints;
                    plan.next = 0;
                    plan.sidesteps += 1;
                    status = MoveStatus::Moving;
                    retargeted = true;
                }
            }
            let update = if retargeted || (player.mount.is_some() && status == MoveStatus::Moving) {
                ServerMessage::PlayerMovePath {
                    request_id: plan.goal.request_id,
                    server_time_ms: Self::now_ms(),
                    position: player.position,
                    rotation: player.rotation,
                    floor_level: player.floor_level,
                    waypoints: display_waypoints(&plan.waypoints[plan.next..], &player, speed),
                    speed,
                    termination: plan.termination,
                }
            } else {
                progress(
                    &player,
                    plan.goal.request_id,
                    plan.next,
                    if status == MoveStatus::Moving {
                        speed
                    } else {
                        0.0
                    },
                    status,
                )
            };
            let new_position = player.position;
            self.send_direct_message(&id, update).await;
            if new_position != old_position || player.floor_level != old_floor {
                activities.push((id, travelled / speed.max(f32::EPSILON), sprinting));
                steps.push(super::ambient_spawn::MoveStep {
                    player_id: id,
                    from: old_position,
                    to: new_position,
                    floor_level: player.floor_level,
                    is_official_npc: player.is_official_npc,
                    mount: player.mount,
                });
                let message = ServerMessage::PlayerMoved {
                    player_id: id,
                    position: new_position,
                    rotation: player.rotation,
                    floor_level: player.floor_level,
                    sprinting,
                };
                self.finish_position_update(&id, old_position, old_floor, player, message)
                    .await;
            }
            if status == MoveStatus::Moving {
                if let Some(vel) = step_velocity(old_position, new_position, dt, travelled) {
                    velocities.push((id, Some(vel)));
                }
            } else {
                velocities.push((id, None));
                state.plan = None;
            }
        }

        self.flush_player_velocities(&velocities);
        self.record_movement_activity(&activities).await;
        self.spawn_along_movement(&steps).await;
        self.soak_movers(&steps).await;
        predictions
    }
}

fn dungeon_floor_after_step(
    current: i8,
    entrance: &Position,
    layouts: &[dungeon::FloorLayout],
    position: Position,
) -> i8 {
    if current > 0 {
        return current;
    }
    let depth = current.unsigned_abs();
    let switch = dungeon::SHAFT_LEN as f32 * 0.2;
    if depth == 0 {
        return if layouts
            .first()
            .and_then(|l| dungeon::shaft_run_pos(entrance, &l.up_shaft, position.x, position.z))
            .is_some_and(|t| t > switch + 0.3)
        {
            -1
        } else {
            0
        };
    }
    if let Some(layout) = layouts.get(depth as usize - 1) {
        if dungeon::shaft_run_pos(entrance, &layout.up_shaft, position.x, position.z)
            .is_some_and(|t| t < switch - 0.3)
        {
            return current + 1;
        }
        if layout
            .down_shaft
            .as_ref()
            .and_then(|s| dungeon::shaft_run_pos(entrance, s, position.x, position.z))
            .is_some_and(|t| t > switch + 0.3)
        {
            return current - 1;
        }
    }
    current
}

fn display_waypoints(waypoints: &[MoveWaypoint], player: &Player, speed: f32) -> Vec<MoveWaypoint> {
    let base = PLAYER_MOVE_SPEED * player.mount.map_or(1.0, |m| m.speed_mult());
    waypoints
        .iter()
        .take(if player.mount.is_some() {
            128
        } else {
            usize::MAX
        })
        .cloned()
        .map(|mut point| {
            if let Some(seconds) = &mut point.travel_seconds {
                *seconds *= base / speed.max(0.01);
            }
            point
        })
        .collect()
}

pub(super) fn step_velocity(
    from: Position,
    to: Position,
    dt: f32,
    travelled: f32,
) -> Option<(f32, f32)> {
    (dt > 1e-3 && travelled > 0.0).then(|| {
        (
            shortest_world_delta_x(from.x, to.x) / dt,
            (to.z - from.z) / dt,
        )
    })
}

#[derive(Clone, Copy)]
struct ChaseStop {
    target: Position,
    range: f32,
    ranged: bool,
}

impl ChaseStop {
    fn line_clear(&self, cache: &PassabilityCache, x: f32, z: f32, floor: u8) -> bool {
        if self.ranged {
            !pathfinding::ranged_attack_line_blocked(
                cache,
                x,
                z,
                self.target.x,
                self.target.z,
                floor,
            )
        } else {
            !pathfinding::attack_line_blocked(cache, x, z, self.target.x, self.target.z, floor)
        }
    }

    fn face(&self, player: &mut Player) {
        if let Some(rot) = player.position.bearing_xz_to(&self.target) {
            player.rotation = rot;
        }
    }
}

fn advance_plan(
    player: &mut Player,
    plan: &mut Plan,
    cache: &PassabilityCache,
    decks: &std::sync::RwLock<passability::BridgeDeckIndex>,
    mut distance: f32,
    chase_stop: Option<ChaseStop>,
    mut settle: impl FnMut(&mut Player),
) -> (MoveStatus, f32) {
    let mut travelled = 0.0;
    while let Some(waypoint) = plan.waypoints.get_mut(plan.next) {
        let from = player.position;
        let mut floor_cache = None;
        let mut floor_at = || {
            *floor_cache
                .get_or_insert_with(|| pathfinding::start_floor_at(cache, from.x, from.z, from.y))
        };
        if let Some(stop) = chase_stop {
            if from.dist_xz_sq(&stop.target) <= stop.range * stop.range
                && stop.line_clear(cache, from.x, from.z, floor_at())
            {
                stop.face(player);
                return (MoveStatus::Arrived, travelled);
            }
        }
        let dx = shortest_world_delta_x(from.x, waypoint.position.x);
        let dz = waypoint.position.z - from.z;
        let length = dx.hypot(dz);
        let cost = waypoint.travel_seconds.map_or(length, |seconds| {
            seconds * PLAYER_MOVE_SPEED * player.mount.map_or(1.0, |m| m.speed_mult())
        });
        if distance <= 0.0 && cost > 1e-5 {
            return (MoveStatus::Moving, travelled);
        }
        let fraction = if cost < 1e-5 {
            1.0
        } else {
            (distance / cost).min(1.0)
        };
        let floor = floor_at();
        if floor == 0 && passability::too_steep(cache, decks, floor, &from, &waypoint.position) {
            return (MoveStatus::Blocked, travelled);
        }
        let blocked = |t: f32| swept_blocked(cache, from, dx * t, dz * t, floor);
        let obstruction = blocked(fraction);
        let safe = if obstruction {
            let (mut lo, mut hi) = (0.0, fraction);
            for _ in 0..12 {
                let mid = (lo + hi) * 0.5;
                if blocked(mid) {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            lo
        } else {
            fraction
        };
        if let Some(stop) = chase_stop {
            let seg_len = length * safe;
            if let Some(d) = ray_circle_entry(
                from.x,
                from.z,
                dx * safe,
                dz * safe,
                seg_len,
                &stop.target,
                stop.range,
            ) {
                let stop_t = d / length;
                let stop_x = wrap_world_x(from.x + dx * stop_t);
                let stop_z = from.z + dz * stop_t;
                if stop.line_clear(cache, stop_x, stop_z, floor) {
                    player.position = Position {
                        x: stop_x,
                        y: from.y + (waypoint.position.y - from.y) * stop_t,
                        z: stop_z,
                    };
                    stop.face(player);
                    if player.floor_level >= 0 && waypoint.floor_level >= 0 {
                        player.floor_level = passability::storey_at(cache, &player.position);
                    }
                    settle(player);
                    return (MoveStatus::Arrived, travelled + d);
                }
            }
        }
        player.position = Position {
            x: wrap_world_x(from.x + dx * safe),
            y: from.y + (waypoint.position.y - from.y) * safe,
            z: from.z + dz * safe,
        };
        if let Some(rotation) = waypoint.rotation {
            player.rotation +=
                onlinerpg_shared::mount_movement::angle_delta(player.rotation, rotation) * safe;
        } else if length > 1e-5 {
            player.rotation = dx.atan2(dz);
        }
        if player.floor_level >= 0 && waypoint.floor_level >= 0 {
            player.floor_level = passability::storey_at(cache, &player.position);
        }
        travelled += length * safe;
        settle(player);
        if obstruction {
            return (MoveStatus::Blocked, travelled);
        }
        distance -= cost * fraction;
        if let Some(seconds) = &mut waypoint.travel_seconds {
            *seconds *= 1.0 - fraction;
        }
        if fraction < 1.0 {
            return (MoveStatus::Moving, travelled);
        }
        plan.next += 1;
    }
    let status = match plan.termination {
        PathTermination::Reached => MoveStatus::Arrived,
        PathTermination::Unreachable => MoveStatus::Partial,
        PathTermination::NodeLimit => MoveStatus::NodeLimit,
    };
    (status, travelled)
}

pub(super) fn swept_blocked(
    cache: &PassabilityCache,
    from: Position,
    dx: f32,
    dz: f32,
    floor: u8,
) -> bool {
    if passability::wrapped_block_info(
        cache,
        from.x,
        from.z,
        from.x + dx,
        from.z + dz,
        floor,
        from.y,
    )
    .is_some()
    {
        return true;
    }
    let radius = 0.3;
    if pathfinding::is_circle_blocked_on_floor(cache, from.x, from.z, radius, floor, Some(from.y)) {
        return false;
    }
    let to_x = wrap_world_x(from.x + dx);
    let to_z = from.z + dz;
    match pathfinding::circle_block_on_floor(cache, to_x, to_z, radius, floor, Some(from.y)) {
        pathfinding::CircleBlock::Solid => return true,
        pathfinding::CircleBlock::YieldingOnly => {
            return !pathfinding::is_cell_sealed(cache, from.x, from.z, floor, Some(from.y));
        }
        pathfinding::CircleBlock::Clear => {}
    }
    let length = dx.hypot(dz);
    if length < 1e-5 {
        return false;
    }
    let (ox, oz) = (-dz / length * radius, dx / length * radius);
    [-1.0, 1.0].into_iter().any(|side| {
        passability::wrapped_block_info(
            cache,
            from.x + ox * side,
            from.z + oz * side,
            from.x + dx + ox * side,
            from.z + dz + oz * side,
            floor,
            from.y,
        )
        .is_some()
    })
}

mod direction;
pub(super) mod doors;
mod route;
mod sidestep;
pub(super) mod synchronization;

#[cfg(test)]
pub(super) use lock_measurement::MovementMutex;
#[cfg(not(test))]
pub(super) use tokio::sync::Mutex as MovementMutex;

#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod lock_measurement;
#[cfg(test)]
mod tests;
