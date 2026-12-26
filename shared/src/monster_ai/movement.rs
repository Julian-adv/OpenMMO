//! State-transition and path-following helpers for [`MonsterBrain`]: entering
//! idle/move/flee states, computing and following waypoint paths, and facing
//! the next waypoint.

use super::{AiCommand, AiState, MonsterBrain, PathProvider, ENGAGE_CLAMP_INSET};
use crate::pathfinding::PathWaypoint;
use crate::world::{bearing_xz, ray_circle_entry, shortest_world_delta_x, wrap_world_x};
use crate::Position;
use rand::Rng;

impl MonsterBrain {
    pub(super) fn remaining_waypoints(&self) -> &[PathWaypoint] {
        self.waypoints
            .get(self.current_waypoint_idx..)
            .unwrap_or_default()
    }

    /// Include movement since the last confirmed position.
    pub fn path_touches_shaft(
        &self,
        confirmed: &Position,
        entrance: &Position,
        shaft: &crate::dungeon::StairShaft,
    ) -> bool {
        let mut from = (confirmed.x, confirmed.z);
        let remaining = self.remaining_waypoints().iter().map(|wp| (wp.x, wp.z));
        for to in std::iter::once((self.position.x, self.position.z)).chain(remaining) {
            if crate::dungeon::leg_touches_shaft(entrance, shaft, 0, from, to) {
                return true;
            }
            from = to;
        }
        false
    }

    // =========================================================================
    // Transition helpers
    // =========================================================================

    pub(super) fn transition_to_idle(&mut self, commands: &mut Vec<AiCommand>) {
        self.state = AiState::Idle;
        self.state_timer_ms = 0.0;
        self.target_position = None;
        self.waypoints.clear();
        self.current_waypoint_idx = 0;
        commands.push(self.make_move_cmd());
    }

    pub(super) fn transition_to_move(
        &mut self,
        commands: &mut Vec<AiCommand>,
        min_move_dist: f32,
        max_move_dist: f32,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) {
        let angle: f32 = rng.gen_range(0.0..std::f32::consts::TAU);
        let dist: f32 = rng.gen_range(min_move_dist..max_move_dist);

        let target_x = wrap_world_x(self.position.x + angle.cos() * dist);
        let target_z = self.position.z + angle.sin() * dist;

        // Walk vs run probability based on distance
        let walk_prob = (-0.075 * dist + 0.95).clamp(0.0, 1.0);
        let is_walk = rng.gen::<f32>() < walk_prob;

        if is_walk {
            self.state = AiState::Walk;
            self.move_speed = self.walk_speed;
        } else {
            self.state = AiState::Run;
            self.move_speed = self.run_speed;
        }

        self.state_timer_ms = 0.0;
        self.target_position = Some(Position {
            x: target_x,
            y: self.position.y,
            z: target_z,
        });

        self.compute_path(target_x, target_z, path_provider);

        if self.waypoints.is_empty() {
            self.state = AiState::Idle;
            self.target_position = None;
            return;
        }

        self.face_first_waypoint();

        commands.push(self.make_move_cmd());
    }

    pub(super) fn transition_to_flee(
        &mut self,
        safe_dist: f32,
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
    ) {
        self.state = AiState::Flee;
        self.state_timer_ms = 0.0;
        self.move_speed = self.run_speed;

        self.start_flee_path(safe_dist, path_provider);

        if self.waypoints.is_empty() {
            self.state = AiState::Idle;
            self.state_timer_ms = 0.0;
            self.target_position = None;
            return;
        }

        commands.push(self.make_move_cmd());
    }

    /// Pick a flee leg pointing directly away from the last known threat
    /// position, long enough to end up outside `safe_dist`. Falls back to the
    /// spawn point when the threat position is unknown or the away path is
    /// blocked. Leaves `waypoints` empty when no path is available.
    pub(super) fn start_flee_path(&mut self, safe_dist: f32, path_provider: &dyn PathProvider) {
        if let Some(threat) = self.last_known_target_pos {
            // Away from the threat, so the delta runs threat -> self.
            let dx = shortest_world_delta_x(threat.x, self.position.x);
            let dz = self.position.z - threat.z;
            let dist = (dx * dx + dz * dz).sqrt();
            if dist > f32::EPSILON {
                let dest_x = wrap_world_x(self.position.x + dx / dist * safe_dist);
                let dest_z = self.position.z + dz / dist * safe_dist;
                if self.try_path_to(dest_x, dest_z, path_provider) {
                    return;
                }
            }
        }

        if !self.try_path_to(self.spawn_position.x, self.spawn_position.z, path_provider) {
            self.target_position = None;
        }
    }

    /// Set `target_position`, path to it, and face the first waypoint.
    /// Returns false (leaving `waypoints` empty) when no path is available.
    fn try_path_to(&mut self, x: f32, z: f32, path_provider: &dyn PathProvider) -> bool {
        self.target_position = Some(Position {
            x,
            y: self.position.y,
            z,
        });
        self.compute_path(x, z, path_provider);
        if self.waypoints.is_empty() {
            return false;
        }
        self.face_first_waypoint();
        true
    }

    // =========================================================================
    // Movement helpers
    // =========================================================================

    /// Waypoints are canonical like `position`, so facing one takes the
    /// periodic delta. `PathWaypoint` isn't a `Position`, hence not
    /// `Position::bearing_xz_to`.
    fn face_toward(&mut self, x: f32, z: f32) {
        self.set_facing(bearing_xz(
            shortest_world_delta_x(self.position.x, x),
            z - self.position.z,
        ));
    }

    pub(super) fn face_first_waypoint(&mut self) {
        if let Some(wp) = self.waypoints.first() {
            let (x, z) = (wp.x, wp.z);
            self.face_toward(x, z);
        }
    }

    /// Path query in the periodic frame nearest the monster: a canonical goal
    /// on the far side of the seam would otherwise ask for a path a whole
    /// world width long, and the waypoints come back re-wrapped. A house
    /// straddling the seam is invisible to the query — the gap
    /// `passability::wrapped_block_info` covers on the server.
    pub(super) fn query_path(
        &self,
        goal_x: f32,
        goal_z: f32,
        path_provider: &dyn PathProvider,
    ) -> crate::pathfinding::PathResult {
        self.query_path_from(
            self.position.x,
            self.position.z,
            goal_x,
            goal_z,
            path_provider,
            usize::MAX,
        )
    }

    /// The same seam-aware query from an arbitrary start on our floor (used
    /// to measure a route from a sidestep candidate).
    pub(super) fn query_path_from(
        &self,
        start_x: f32,
        start_z: f32,
        goal_x: f32,
        goal_z: f32,
        path_provider: &dyn PathProvider,
        max_nodes: usize,
    ) -> crate::pathfinding::PathResult {
        let local_goal_x = start_x + shortest_world_delta_x(start_x, goal_x);
        let mut result = path_provider.find_path_avoiding(
            start_x,
            start_z,
            self.path_floor,
            local_goal_x,
            goal_z,
            self.path_floor,
            &[],
            max_nodes.min(crate::dungeon::path_max_nodes(
                self.path_floor,
                self.path_floor,
            )),
        );
        for wp in &mut result.waypoints {
            wp.x = wrap_world_x(wp.x);
        }
        result
    }

    /// Path toward the goal, accepting a partial leg: A* answers an
    /// unreachable goal with the path to the closest reachable cell
    /// (`found: false`). Callers that must not settle for that check
    /// `query_path().found` themselves.
    pub(super) fn compute_path(
        &mut self,
        goal_x: f32,
        goal_z: f32,
        path_provider: &dyn PathProvider,
    ) {
        let waypoints = self.query_path(goal_x, goal_z, path_provider).waypoints;
        self.install_path(waypoints);
    }

    /// Adopt a freshly queried leg: reset progress and the repath timer, and
    /// mark a bend when this cuts a leg short.
    pub(super) fn install_path(&mut self, waypoints: Vec<PathWaypoint>) {
        let turned_mid_leg = self.current_waypoint_idx < self.waypoints.len();
        self.waypoints = waypoints;
        self.current_waypoint_idx = 0;
        self.path_elapsed_ms = 0.0;
        // Only a repath that cuts a leg short is a bend. Replacing a finished
        // path starts where the last report already left off — and combat
        // repaths every tick while flapping in and out of attack range.
        if turned_mid_leg {
            self.mark_path_bend();
        }
    }

    /// Where the path puts us `meters` further on — the goal itself when the
    /// path is shorter, or the point where the path first comes within
    /// `engage` (radius) of a target, since the chase turns into an attack
    /// there and never reaches the rest. What remote clients walk toward
    /// Where a remote view should head between syncs on a non-chase leg: the
    /// end of the leg being walked, never the destination past the next corner
    /// — the wire carries one point and a viewer beelines to it, so aiming it
    /// at the destination walks the drawn monster through the walls the path
    /// goes around. Chase needs its own ([`Self::path_lookahead`]): it syncs on
    /// an interval, so it must aim past the leg end, and clamp to the engage
    /// circle. This one may aim exactly at the leg end because every waypoint
    /// arrival marks a path bend, and a bend always syncs.
    pub(super) fn current_leg_target(&self) -> Position {
        // Standing (idle, hold) — a leftover waypoint would walk the model on.
        if self.target_position.is_none() {
            return self.position;
        }
        match self.waypoints.get(self.current_waypoint_idx) {
            Some(wp) => Position {
                x: wp.x,
                y: self.position.y,
                z: wp.z,
            },
            // Path spent: the leg is over and the destination beyond it may not
            // even be reachable (`compute_path` accepts partials).
            None => self.position,
        }
    }

    /// between syncs: a point the brain will actually pass.
    pub(super) fn path_lookahead(&self, meters: f32, engage: Option<(Position, f32)>) -> Position {
        let (mut x, mut z, mut left) = (self.position.x, self.position.z, meters);
        let at = |x, z| Position {
            x,
            y: self.position.y,
            z,
        };
        if let Some((t, r)) = engage {
            if at(x, z).dist_xz_sq(&t) <= r * r {
                return at(x, z);
            }
        }
        for wp in self.remaining_waypoints() {
            let dx = shortest_world_delta_x(x, wp.x);
            let dz = wp.z - z;
            let dist = (dx * dx + dz * dz).sqrt();
            let mut len = dist.min(left);
            if let Some((t, r)) = engage {
                if let Some(d) = ray_circle_entry(x, z, dx, dz, dist, &t, r) {
                    len = len.min(d);
                }
            }
            if len < dist || left <= dist {
                if dist > 0.0 {
                    x = wrap_world_x(x + dx / dist * len);
                    z += dz / dist * len;
                }
                return at(x, z);
            }
            left -= dist;
            (x, z) = (wp.x, wp.z);
        }
        at(x, z)
    }

    /// Follow waypoints. Returns true if path is exhausted.
    pub(super) fn follow_path(&mut self, delta_ms: f32) -> bool {
        self.follow_path_gated(delta_ms, false).0
    }

    pub(super) fn follow_path_engaging(
        &mut self,
        delta_ms: f32,
        target: Position,
        range: Option<f32>,
    ) -> (bool, bool, bool) {
        let Some(range) = range.filter(|&r| r > ENGAGE_CLAMP_INSET) else {
            let (reached, held) = self.follow_path_gated(delta_ms, true);
            return (reached, held, false);
        };
        let before = self.position;
        let waypoint_idx = self.current_waypoint_idx;
        let pending_bend_sync = self.pending_bend_sync;
        let outside = before.dist_xz_sq(&target) > range * range;
        let mut result = self.follow_path_gated(delta_ms, true);
        let mut clamped = false;
        if outside && !result.1 {
            let dx = shortest_world_delta_x(before.x, self.position.x);
            let dz = self.position.z - before.z;
            let dist = (dx * dx + dz * dz).sqrt();
            let entry_range = range - ENGAGE_CLAMP_INSET;
            if let Some(d) =
                ray_circle_entry(before.x, before.z, dx, dz, dist, &target, entry_range)
            {
                let cx = wrap_world_x(before.x + dx / dist * d);
                let cz = before.z + dz / dist * d;
                let clamp_cell = super::cell_of(cx, cz);
                if clamp_cell == super::cell_of(before.x, before.z)
                    || !self.occupancy.blocks_walk(clamp_cell)
                {
                    self.position.x = cx;
                    self.position.z = cz;
                    clamped = true;
                    if d < dist && self.current_waypoint_idx != waypoint_idx {
                        self.current_waypoint_idx = waypoint_idx;
                        self.pending_bend_sync = pending_bend_sync;
                        result.0 = false;
                    }
                }
            }
        }
        (result.0, result.1, clamped)
    }

    /// Like `follow_path`, but when `gated` refuses to step into a cell in
    /// a standing monster's cell — the mover holds in place instead (NetHack-style
    /// queueing, doc/MONSTER_SEPARATION.md). Returns (reached, held).
    pub(super) fn follow_path_gated(&mut self, delta_ms: f32, gated: bool) -> (bool, bool) {
        if self.current_waypoint_idx >= self.waypoints.len() {
            return (true, false);
        }

        let wp = &self.waypoints[self.current_waypoint_idx];
        let (wp_x, wp_z) = (wp.x, wp.z);
        let dx = shortest_world_delta_x(self.position.x, wp_x);
        let dz = wp_z - self.position.z;
        let dist = (dx * dx + dz * dz).sqrt();
        let step = self.step_speed() * delta_ms / 1000.0;
        let snap = dist <= step;
        let (nx, nz) = if snap {
            (wp_x, wp_z)
        } else {
            (
                wrap_world_x(self.position.x + dx / dist * step),
                self.position.z + dz / dist * step,
            )
        };

        if gated {
            let to = super::cell_of(nx, nz);
            if to != super::cell_of(self.position.x, self.position.z)
                && self.occupancy.blocks_walk(to)
            {
                return (false, true);
            }
        }

        self.position.x = nx;
        self.position.z = nz;
        if snap {
            self.current_waypoint_idx += 1;
            self.mark_path_bend();

            if self.current_waypoint_idx >= self.waypoints.len() {
                return (true, false);
            }

            let next = &self.waypoints[self.current_waypoint_idx];
            let (x, z) = (next.x, next.z);
            self.face_toward(x, z);
        } else {
            self.set_facing(bearing_xz(dx, dz));
        }

        (false, false)
    }

    /// Let `elapsed_ms` pass outside a tick — timers and the current leg, no
    /// decisions — so a pose read or emitted between ticks is where the
    /// monster is now, not where the last tick left it. Waits at a pose the
    /// next step must not precede, like a tick does.
    pub fn catch_up(&mut self, elapsed_ms: f32) {
        self.advance_timers(elapsed_ms);
        if !self.state.is_on_the_move() || self.sync_due_before_step() {
            return;
        }
        if self.state == AiState::Chase {
            if let Some(target) = self.last_known_target_pos {
                self.follow_path_engaging(elapsed_ms, target, self.chase_stop_range());
            }
        } else {
            self.follow_path(elapsed_ms);
        }
    }

    pub(super) fn target_moved_significantly_by(
        &self,
        target_pos: &Position,
        threshold: f32,
    ) -> bool {
        match &self.last_known_target_pos {
            None => true,
            Some(last) => last.dist_xz_sq(target_pos) > threshold * threshold,
        }
    }
}
