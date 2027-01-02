//! Behavior tree execution for [`MonsterBrain`]: node traversal plus the
//! condition and action handlers (`bt_*`) that drive the brain's state.

use super::brain::BlockedChase;
use super::tree::BehaviorStatus;
use super::{
    cell_center, cell_of, leg_crosses_occupied, param, path_len, AiCommand, AiState, BehaviorNode,
    MonsterBrain, NearbyPlayer, PathProvider, SwingReach, ATTACK_RELEASE_MARGIN_METERS,
    CHASE_CELL_RANGE_MARGIN, DEFAULT_FLEE_HEALTH_RATIO, DEFAULT_FLEE_MAX_DURATION_MS,
    DEFAULT_IDLE_CHECK_MS, DEFAULT_LEASH_RANGE, DEFAULT_MAX_MOVE_DIST, DEFAULT_MIN_MOVE_DIST,
    DEFAULT_PATH_RECALC_MS, DEFAULT_RETURN_ARRIVE_DIST, DEFAULT_TARGET_MOVE_THRESHOLD,
    DETOUR_MAX_NODES, DETOUR_MAX_PATH_METERS, ENGAGE_FRACTION, ENGAGE_INSET_METERS,
    FLEE_SAFE_DIST_MARGIN, MAX_SLOT_PATH_TRIES, MIN_PARTIAL_PROGRESS_METERS,
    NETWORK_SYNC_INTERVAL_MS, SIDESTEP_MAX_PATH_METERS,
};
use crate::occupancy::{ranked_cells, BODY_RADIUS_M, OVERLAP_M};
use crate::world::{closing_speed_xz, shortest_world_delta_x, wrap_world_x};
use rand::Rng;
use std::collections::HashMap;

/// How often an attacking monster looks for a player standing in it, and the
/// longer wait after finding no free slot to step to.
const OVERLAP_CHECK_MS: f32 = 1000.0;
const OVERLAP_RETRY_MS: f32 = 4000.0;
const BLOCKED_TARGET_MOVE_METERS: f32 = 10.0;
const HEAD_ON_CLOSING_MIN_MPS: f32 = 0.1;

fn engage_limit(range: f32) -> f32 {
    range * ENGAGE_FRACTION
}

fn head_on_engage_lead(closing_speed: f32) -> f32 {
    if closing_speed <= HEAD_ON_CLOSING_MIN_MPS {
        0.0
    } else {
        closing_speed * 0.30
    }
}

impl MonsterBrain {
    pub(super) fn eval_behavior_node(
        &mut self,
        node: &BehaviorNode,
        delta_ms: f32,
        nearby_players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        match node {
            BehaviorNode::Selector { children } => {
                for child in children {
                    match self.eval_behavior_node(
                        child,
                        delta_ms,
                        nearby_players,
                        commands,
                        path_provider,
                        rng,
                    ) {
                        BehaviorStatus::Failure => {}
                        status => return status,
                    }
                }
                BehaviorStatus::Failure
            }
            BehaviorNode::Sequence { children } => {
                for child in children {
                    match self.eval_behavior_node(
                        child,
                        delta_ms,
                        nearby_players,
                        commands,
                        path_provider,
                        rng,
                    ) {
                        BehaviorStatus::Success => {}
                        status => return status,
                    }
                }
                BehaviorStatus::Success
            }
            BehaviorNode::Condition { name, params } => {
                self.eval_condition(name, params, nearby_players, rng)
            }
            BehaviorNode::Action { name, params } => self.eval_action(
                name,
                params,
                delta_ms,
                nearby_players,
                commands,
                path_provider,
                rng,
            ),
        }
    }

    fn eval_condition(
        &mut self,
        name: &str,
        params: &HashMap<String, f32>,
        nearby_players: &[NearbyPlayer],
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        match name {
            "has_target" => self.current_target(nearby_players).is_some().into(),
            "countering" => self.countering(nearby_players),
            "target_in_range" => {
                let range = param(params, "range", self.chase_range);
                self.select_target_in_range(nearby_players, range).into()
            }
            "is_beyond_leash" => {
                let range = param(params, "range", DEFAULT_LEASH_RANGE);
                (self.state == AiState::Return
                    || self.position.dist_xz_sq(&self.spawn_position) > range * range)
                    .into()
            }
            "outside_spawn_range" => {
                let range = param(params, "range", DEFAULT_LEASH_RANGE);
                (self.position.dist_xz_sq(&self.spawn_position) > range * range).into()
            }
            "health_below_ratio" => {
                let ratio = param(params, "ratio", DEFAULT_FLEE_HEALTH_RATIO);
                let health_ratio = if self.max_health == 0 {
                    0.0
                } else {
                    self.health as f32 / self.max_health as f32
                };
                (self.state == AiState::Flee || health_ratio <= ratio).into()
            }
            "chance" => {
                let probability = param(params, "probability", 0.0).clamp(0.0, 1.0);
                (matches!(self.state, AiState::Flee | AiState::Return)
                    || rng.gen::<f32>() < probability)
                    .into()
            }
            _ => BehaviorStatus::Failure,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_action(
        &mut self,
        name: &str,
        params: &HashMap<String, f32>,
        delta_ms: f32,
        nearby_players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        match name {
            "idle" => {
                if self.state != AiState::Idle {
                    self.transition_to_idle(commands);
                }
                BehaviorStatus::Success
            }
            "wander" => self.bt_wander(params, commands, path_provider, rng),
            "return_to_spawn" => self.bt_return_to_spawn(params, delta_ms, commands, path_provider),
            "flee_from_target" => self.bt_flee_from_target(
                params,
                delta_ms,
                nearby_players,
                commands,
                path_provider,
                rng,
            ),
            "attack_target" => {
                self.bt_attack_target(params, nearby_players, commands, path_provider, rng)
            }
            "chase_target" => {
                self.bt_chase_target(params, delta_ms, nearby_players, commands, path_provider)
            }
            "attack_home" => self.bt_attack_home(params, commands),
            _ => BehaviorStatus::Failure,
        }
    }

    fn bt_wander(
        &mut self,
        params: &HashMap<String, f32>,
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        // Taking in a player it just spotted: stand and watch, never stroll off.
        if self.noticing.is_some() {
            return BehaviorStatus::Failure;
        }
        if let Some(mut grazing) = self.grazing {
            match self.state {
                AiState::Idle => {
                    grazing.walk_when_ready(self, commands, path_provider, rng);
                    self.grazing = Some(grazing);
                }
                AiState::Walk | AiState::Run => self.update_grazing_gait(commands),
                _ => return BehaviorStatus::Failure,
            }
            return BehaviorStatus::Running;
        }
        let check_ms = param(params, "checkMs", DEFAULT_IDLE_CHECK_MS);
        if self.state_timer_ms < check_ms {
            return BehaviorStatus::Failure;
        }

        let min_move_dist = param(params, "minMoveDist", DEFAULT_MIN_MOVE_DIST);
        let max_move_dist = param(params, "maxMoveDist", DEFAULT_MAX_MOVE_DIST);

        self.state_timer_ms = 0.0;
        self.transition_to_move(commands, min_move_dist, max_move_dist, path_provider, rng);
        if matches!(self.state, AiState::Walk | AiState::Run) {
            BehaviorStatus::Running
        } else {
            BehaviorStatus::Failure
        }
    }

    /// Swing at its home on the attack cooldown while standing by it.
    fn bt_attack_home(
        &mut self,
        params: &HashMap<String, f32>,
        commands: &mut Vec<AiCommand>,
    ) -> BehaviorStatus {
        let range = param(params, "range", self.attack_range);
        if self.position.dist_xz_sq(&self.spawn_position) > range * range {
            return BehaviorStatus::Failure;
        }
        self.set_facing(self.position.bearing_xz_to(&self.spawn_position));
        if self.state != AiState::Attack {
            self.state = AiState::Attack;
            self.state_timer_ms = 0.0;
            self.target_position = None;
            self.waypoints.clear();
            commands.push(self.make_move_cmd());
        }
        if self.attack_cooldown_left_ms <= 0.0 {
            self.attack_cooldown_left_ms = self.attack_cooldown_ms;
            commands.push(self.make_move_cmd());
            commands.push(AiCommand::StrikeHome);
        }
        BehaviorStatus::Running
    }

    fn bt_return_to_spawn(
        &mut self,
        params: &HashMap<String, f32>,
        delta_ms: f32,
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
    ) -> BehaviorStatus {
        let arrive_dist = param(params, "arriveDist", DEFAULT_RETURN_ARRIVE_DIST);
        if self.position.dist_xz_sq(&self.spawn_position) <= arrive_dist * arrive_dist {
            self.transition_to_idle(commands);
            return BehaviorStatus::Success;
        }

        if self.return_retry_left_ms > 0.0 {
            return BehaviorStatus::Failure;
        }

        let path_recalc_ms = param(params, "pathRecalcMs", DEFAULT_PATH_RECALC_MS);
        if self.state != AiState::Return
            || self.current_waypoint_idx >= self.waypoints.len()
            || self.path_elapsed_ms >= path_recalc_ms
        {
            let result =
                self.query_path(self.spawn_position.x, self.spawn_position.z, path_provider);
            if !result.found || result.waypoints.is_empty() {
                self.return_retry_left_ms = path_recalc_ms;
                if self.state == AiState::Return {
                    self.transition_to_idle(commands);
                }
                return BehaviorStatus::Failure;
            }

            if self.state != AiState::Return {
                self.state = AiState::Return;
                self.state_timer_ms = 0.0;
                self.move_speed = self.walk_speed;
                self.target_position = Some(self.spawn_position);
            }
            self.install_path(result.waypoints);
            self.face_first_waypoint();
        }

        let pre_synced = self.sync_due_before_step();
        if pre_synced {
            commands.push(self.make_move_cmd());
        }
        self.follow_path(delta_ms);
        if !pre_synced && self.should_sync_move() {
            commands.push(self.make_move_cmd());
        }
        BehaviorStatus::Running
    }

    fn countering(&mut self, players: &[NearbyPlayer]) -> BehaviorStatus {
        let Some(stag) = &self.stag else {
            return BehaviorStatus::Failure;
        };
        if !stag.countering() && !self.state.is_engaged() {
            return BehaviorStatus::Failure;
        }
        if let Some(target) = self.current_target(players) {
            if stag.turning() {
                return BehaviorStatus::Running;
            }
            if (self.state == AiState::Attack && self.swing_left_ms > 0.0)
                || stag.protecting()
                || (stag.countering()
                    && self.position.dist_xz_sq(&target.position) <= self.chase_range.powi(2))
            {
                return BehaviorStatus::Success;
            }
        } else {
            self.target_player_id = None;
        }
        self.finish_counter();
        BehaviorStatus::Failure
    }

    fn finish_counter(&mut self) {
        if let Some(stag) = self.stag.as_deref_mut() {
            *stag = super::deer::StagDefense::Calm;
        }
    }

    fn bt_flee_from_target(
        &mut self,
        params: &HashMap<String, f32>,
        delta_ms: f32,
        nearby_players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        if self.target_player_id.is_none() && self.state != AiState::Flee {
            return BehaviorStatus::Failure;
        }

        let safe_dist = param(params, "safeDist", self.chase_range + FLEE_SAFE_DIST_MARGIN);
        let max_duration_ms = param(params, "maxDurationMs", DEFAULT_FLEE_MAX_DURATION_MS);

        // Finish the step clients predicted before stopping or turning.
        let reached = self.state == AiState::Flee && self.follow_path(delta_ms);
        let target = self.current_target(nearby_players);
        if let Some(target) = target {
            self.last_known_target_pos = Some(target.position);
        }
        let scattering = self.grazing.is_some()
            && self.group_order.is_some()
            && (self.state != AiState::Flee || self.state_timer_ms < 1200.0);
        if !scattering && self.beyond_safe_dist(safe_dist) {
            self.finish_flee(commands);
            return BehaviorStatus::Success;
        }

        if let (Some(stag), Some(target)) = (&mut self.stag, target) {
            if stag.turn_on_pursuer(self.position, target, rng) {
                self.retry_chase();
                self.set_facing(self.position.bearing_xz_to(&target.position));
                self.transition_to_idle(commands);
                return BehaviorStatus::Running;
            }
        }

        if self.state != AiState::Flee {
            self.transition_to_flee(safe_dist, commands, path_provider);
            if self.state != AiState::Flee {
                return BehaviorStatus::Failure;
            }
            return BehaviorStatus::Running;
        }

        if self.state_timer_ms >= max_duration_ms
            || (reached && self.last_known_target_pos.is_none())
        {
            self.finish_flee(commands);
            return BehaviorStatus::Success;
        }

        if reached {
            // Path ran out while the threat can still see us — start a new leg.
            self.start_flee_path(safe_dist, path_provider);
            if self.waypoints.is_empty() {
                self.finish_flee(commands);
                return BehaviorStatus::Success;
            }
        }

        if self.should_sync_move() {
            commands.push(self.make_move_cmd());
        }
        BehaviorStatus::Running
    }

    fn beyond_safe_dist(&self, safe_dist: f32) -> bool {
        self.last_known_target_pos
            .is_some_and(|threat| self.position.dist_xz_sq(&threat) >= safe_dist * safe_dist)
    }

    fn finish_flee(&mut self, commands: &mut Vec<AiCommand>) {
        self.target_player_id = None;
        self.last_known_target_pos = None;
        self.transition_to_idle(commands);
    }

    fn bt_attack_target(
        &mut self,
        params: &HashMap<String, f32>,
        nearby_players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
        rng: &mut impl Rng,
    ) -> BehaviorStatus {
        let target = match self.current_target(nearby_players) {
            Some(target) => target,
            None => return BehaviorStatus::Failure,
        };

        // A committed swing lands first, as with the range release below.
        if self.swing_left_ms <= 0.0
            && self.leave_overlap(&target.position, nearby_players, path_provider)
        {
            return BehaviorStatus::Failure;
        }

        let range = param(params, "range", self.attack_range);
        // A swing already under way finishes; see `swing_left_ms`.
        let mut reach = SwingReach::Melee;
        if self.swing_left_ms <= 0.0 {
            let ground = self.ground_reach(self.aggro.as_ref().is_some_and(|a| a.far));
            match self.swing_reach(range, target, ground, path_provider) {
                Some(r) => reach = r,
                None => return BehaviorStatus::Failure,
            }
        }

        let target_id = target.id;
        let target_position = target.position;
        self.set_facing(self.position.bearing_xz_to(&target.position));
        if self.state != AiState::Attack {
            self.blocked_chase = None;
            self.state = AiState::Attack;
            self.state_timer_ms = 0.0;
            self.target_position = None;
            self.waypoints.clear();
            commands.push(self.make_move_cmd());
        }

        if self.attack_cooldown_left_ms <= 0.0
            || (self.swing_left_ms <= 0.0 && self.last_stand_due())
        {
            self.attack_cooldown_left_ms = self.attack_cooldown_ms;
            if self.try_cast(
                &target_position,
                nearby_players,
                path_provider,
                rng,
                commands,
            ) {
                return BehaviorStatus::Running;
            }
            self.swing_left_ms = self.swing_commit_ms;
            self.finish_counter();
            commands.push(self.make_move_cmd());
            commands.push(AiCommand::Attack {
                target_player_id: target_id,
                reach,
            });
            if let Some(aggro) = &mut self.aggro {
                aggro.roll_due = true;
                aggro.far = false;
            }
        }

        BehaviorStatus::Running
    }

    fn player_clearance(&self) -> f32 {
        (self.radius + BODY_RADIUS_M).max(OVERLAP_M)
    }

    fn min_engage_range(&self, range: f32) -> f32 {
        engage_limit(range).max((self.player_clearance() + 0.1).min(range - 0.1))
    }

    fn target_closing_speed(&self, target: &NearbyPlayer) -> f32 {
        closing_speed_xz(&target.position, target.vx, target.vz, &self.position)
    }

    fn leave_overlap(
        &mut self,
        target_pos: &crate::Position,
        nearby_players: &[NearbyPlayer],
        path_provider: &dyn PathProvider,
    ) -> bool {
        if self.run_speed <= 0.0 {
            return false;
        }
        let attacking = self.state == AiState::Attack;
        if self.cell_yield || (!attacking && self.reslotting) {
            self.reslotting = true;
            return true;
        }
        if (!attacking && self.state != AiState::Chase) || self.overlap_check_left_ms > 0.0 {
            return false;
        }
        if attacking {
            self.overlap_check_left_ms = OVERLAP_CHECK_MS;
        }
        let clearance = self.player_clearance();
        let crowded = (attacking && self.body_yield)
            || nearby_players.iter().any(|p| {
                p.health > 0 && p.position.dist_xz_sq(&self.position) < clearance * clearance
            });
        if !crowded {
            return false;
        }
        if !self.path_to_chase_slot(target_pos, nearby_players, path_provider) {
            self.overlap_check_left_ms = OVERLAP_RETRY_MS;
            return false;
        }
        self.reslotting = true;
        true
    }

    pub(super) fn swing_reach(
        &self,
        range: f32,
        target: &NearbyPlayer,
        ground_reach: f32,
        path_provider: &dyn PathProvider,
    ) -> Option<SwingReach> {
        let to = &target.position;
        let attacking = self.state == AiState::Attack;
        let limit = if attacking {
            range + ATTACK_RELEASE_MARGIN_METERS
        } else if self.as_close_as_we_get() {
            range
        } else {
            (self.min_engage_range(range) + head_on_engage_lead(self.target_closing_speed(target)))
                .min(range - 0.1)
        };
        let origin = self.strike_origin(to);
        let dist_sq = origin.dist_xz_sq(to);
        let melee = dist_sq <= limit * limit
            && !path_provider.attack_line_blocked(origin.x, origin.z, to.x, to.z, self.path_floor);
        if melee {
            return Some(SwingReach::Melee);
        }
        let reach = if attacking {
            ground_reach + ATTACK_RELEASE_MARGIN_METERS
        } else {
            ground_reach
        };
        (ground_reach > 0.0
            && dist_sq <= reach * reach
            && !path_provider.ranged_line_blocked(origin.x, origin.z, to.x, to.z, self.path_floor))
        .then_some(SwingReach::Ground(ground_reach))
    }

    fn bt_chase_target(
        &mut self,
        params: &HashMap<String, f32>,
        delta_ms: f32,
        nearby_players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        path_provider: &dyn PathProvider,
    ) -> BehaviorStatus {
        let target = match self.current_target(nearby_players) {
            Some(target) => target,
            None => return BehaviorStatus::Failure,
        };

        let target_pos = target.position;
        let closing_speed = self.target_closing_speed(target);
        let path_recalc_ms = param(params, "pathRecalcMs", DEFAULT_PATH_RECALC_MS);
        let target_move_threshold =
            param(params, "targetMoveThreshold", DEFAULT_TARGET_MOVE_THRESHOLD);

        self.move_speed = self.run_speed;
        if self.state != AiState::Hold {
            self.state = AiState::Chase;
        }

        let exhausted = self.current_waypoint_idx >= self.waypoints.len();
        if let Some(wall) = self.blocked_chase {
            if wall.target != target.id
                || self.path_floor != 0
                || wall.goal.dist_xz_sq(&target_pos) >= BLOCKED_TARGET_MOVE_METERS.powi(2)
                || !self.attack_line_blocked_to(&target_pos, path_provider)
            {
                self.retry_chase();
            } else if exhausted {
                self.enter_hold(commands);
                return BehaviorStatus::Running;
            }
        }
        let target_moved = self.target_moved_significantly_by(&target_pos, target_move_threshold);
        let close_reach = self.attack_range + self.step_speed() * 0.25;
        let slot_behind_target = !self.reslotting
            && self.detour_goal.is_none()
            && self
                .last_known_target_pos
                .is_some_and(|last| last.dist_xz_sq(&target_pos) > 0.25)
            && self.position.dist_xz_sq(&target_pos) <= close_reach * close_reach
            && self.chase_goal_cell.is_some_and(|cell| {
                let (cx, cz) = cell_center(cell);
                let gdx = shortest_world_delta_x(target_pos.x, cx);
                let gdz = cz - target_pos.z;
                let mdx = shortest_world_delta_x(target_pos.x, self.position.x);
                let mdz = self.position.z - target_pos.z;
                gdx * mdx + gdz * mdz < 0.0
            });
        if target_moved || slot_behind_target {
            self.clear_chase_backoff();
        }
        let needs_repath = self.blocked_chase.is_none()
            && self.chase_retry_left_ms <= 0.0
            && ((exhausted && self.state != AiState::Hold)
                || self.path_elapsed_ms > path_recalc_ms
                || target_moved
                || slot_behind_target);

        if !self.cell_yield && closing_speed > HEAD_ON_CLOSING_MIN_MPS {
            if needs_repath && target_moved {
                self.detour_goal = None;
            }
            if self
                .chase_stop_range_with_closing(closing_speed)
                .is_some_and(|r| self.position.dist_xz_sq(&target_pos) <= r * r)
                && !self.attack_line_blocked_to(&target_pos, path_provider)
            {
                self.set_facing(self.position.bearing_xz_to(&target_pos));
                self.clear_chase_backoff();
                self.clear_chase_path();
                self.enter_hold(commands);
                return BehaviorStatus::Running;
            }
        }

        if needs_repath {
            if target_moved {
                self.detour_goal = None;
            }
            if slot_behind_target {
                self.chase_goal_cell = None;
            }
            self.last_known_target_pos = Some(target_pos);
            if !self.continue_detour(path_provider)
                && (self.can_chase_directly(target, nearby_players)
                    || !self.path_to_chase_slot(&target_pos, nearby_players, path_provider))
            {
                self.chase_goal_cell = None;
                let result = self.query_path(target_pos.x, target_pos.z, path_provider);
                if self.path_floor == 0
                    && result.termination == crate::pathfinding::PathTermination::NodeLimit
                    && self.attack_line_blocked_to(&target_pos, path_provider)
                {
                    self.blocked_chase = Some(BlockedChase {
                        target: target.id,
                        goal: target_pos,
                    });
                }
                let keep = result.found
                    || path_len(self.position.x, self.position.z, &result.waypoints)
                        > MIN_PARTIAL_PROGRESS_METERS;
                self.install_path(if keep { result.waypoints } else { Vec::new() });
            }
            if self.waypoints.is_empty() {
                // Wait without wandering; overlapping standers may spread.
                if self.blocked_chase.is_some()
                    || !(self.cell_yield && self.try_sidestep(&target_pos, path_provider, false))
                {
                    self.defer_chase(path_recalc_ms);
                    self.enter_hold(commands);
                    return BehaviorStatus::Running;
                }
            }
        }

        if self.state == AiState::Hold && self.current_waypoint_idx >= self.waypoints.len() {
            return BehaviorStatus::Running;
        }

        let stop_range = self.chase_stop_range_with_closing(closing_speed);
        let wait_for_head_on = closing_speed > HEAD_ON_CLOSING_MIN_MPS
            && stop_range.is_some_and(|r| self.position.dist_xz_sq(&target_pos) <= r * r)
            && !self.attack_line_blocked_to(&target_pos, path_provider);
        if wait_for_head_on {
            self.set_facing(self.position.bearing_xz_to(&target_pos));
            self.clear_chase_backoff();
            self.clear_chase_path();
            self.enter_hold(commands);
            return BehaviorStatus::Running;
        }
        let pre_synced = self.state == AiState::Chase && self.sync_due_before_step();
        if pre_synced {
            self.sync_chase(target_pos, stop_range, commands);
        }
        let (reached, held, clamped) = self.follow_path_engaging(delta_ms, target_pos, stop_range);
        if held {
            // Flow around the blocker, or back out and round the queue, when
            // possible; retry at repath cadence, not every tick.
            if self.blocked_chase.is_none()
                && (self.state != AiState::Hold || needs_repath)
                && (self.try_sidestep(&target_pos, path_provider, true)
                    || self.try_detour(&target_pos, path_provider))
            {
                self.state = AiState::Chase;
                self.clear_chase_backoff();
                if !pre_synced {
                    self.sync_chase(
                        target_pos,
                        self.chase_stop_range_with_closing(closing_speed),
                        commands,
                    );
                }
                return BehaviorStatus::Running;
            }
            if needs_repath || self.state != AiState::Hold {
                self.defer_chase(path_recalc_ms);
            }
            self.set_facing(self.position.bearing_xz_to(&target_pos));
            self.enter_hold(commands);
            return BehaviorStatus::Running;
        }
        self.state = AiState::Chase;
        self.clear_chase_backoff();
        if reached {
            self.reslotting = false;
            self.detour_goal = None;
        }
        if clamped || reached {
            self.set_facing(self.position.bearing_xz_to(&target_pos));
        }
        if !pre_synced {
            self.sync_chase(target_pos, stop_range, commands);
        }
        BehaviorStatus::Running
    }

    fn can_chase_directly(&self, target: &NearbyPlayer, players: &[NearbyPlayer]) -> bool {
        if self.reslotting
            || self.cell_yield
            || matches!(self.group_order, Some(super::GroupOrder::Hunt { .. }))
        {
            return false;
        }
        let goal = &target.position;
        let room_sq = (self.attack_range + self.player_clearance() + 1.0).powi(2);
        !players
            .iter()
            .any(|p| p.id != target.id && p.health > 0 && p.position.dist_xz_sq(goal) <= room_sq)
            && !self.occupancy.standers().iter().any(|&cell| {
                let (x, z) = cell_center(cell);
                goal.dist_xz_sq(&crate::Position { x, y: 0.0, z }) <= room_sq
            })
    }

    pub(super) fn chase_stop_range(&self) -> Option<f32> {
        (!self.reslotting && self.detour_goal.is_none()).then(|| self.engage_stop_range())
    }

    fn chase_stop_range_with_closing(&self, closing_speed: f32) -> Option<f32> {
        let base = self.chase_stop_range()?;
        if closing_speed <= HEAD_ON_CLOSING_MIN_MPS {
            return Some(base);
        }
        let lead = (closing_speed * 0.40).min(self.attack_range);
        Some(base + lead)
    }

    pub(super) fn engage_stop_range(&self) -> f32 {
        self.min_engage_range(self.attack_range) - ENGAGE_INSET_METERS
    }

    fn as_close_as_we_get(&self) -> bool {
        matches!(self.state, AiState::Hold | AiState::Walk | AiState::Run)
            || (self.current_waypoint_idx >= self.waypoints.len()
                && (self.chase_goal_cell.is_none()
                    || self.chase_goal_cell == Some(cell_of(self.position.x, self.position.z))))
    }

    fn sync_chase(
        &mut self,
        target_pos: crate::Position,
        stop_range: Option<f32>,
        commands: &mut Vec<AiCommand>,
    ) {
        if self.should_sync_move() {
            commands.push(self.make_chase_move_cmd(target_pos, stop_range));
        }
    }

    /// Enter (or stay in) the chase hold — queued behind a stander, or
    /// waiting on an unreachable target. `AiState::Hold` reports as Idle so
    /// remote clients stop the model.
    pub(super) fn enter_hold(&mut self, commands: &mut Vec<AiCommand>) {
        self.reslotting = false;
        if self.state == AiState::Hold {
            return;
        }
        self.state = AiState::Hold;
        self.state_timer_ms = 0.0;
        self.target_position = None;
        commands.push(self.make_move_cmd());
    }

    fn defer_chase(&mut self, base_ms: f32) {
        self.chase_failures = self.chase_failures.saturating_add(1);
        self.chase_retry_left_ms =
            (base_ms * 2.0_f32.powi(i32::from(self.chase_failures.min(4)) - 1)).min(4000.0);
    }

    fn make_chase_move_cmd(
        &mut self,
        target_pos: crate::Position,
        stop_range: Option<f32>,
    ) -> AiCommand {
        let lookahead = self.step_speed() * NETWORK_SYNC_INTERVAL_MS / 1000.0 * 2.0;
        let engage = stop_range.map(|r| (target_pos, r));
        let aim = self.path_lookahead(lookahead, engage);
        if aim.dist_xz_sq(&self.position) <= 1e-6 {
            self.set_facing(self.position.bearing_xz_to(&target_pos));
        }
        self.move_cmd_to(aim)
    }

    /// A held chaser flows around the blocker NetHack-style: step into an
    /// adjacent free cell strictly closer to its goal. Cardinal only — a
    /// diagonal's swept line clips the very cell that blocked us. Replaces the
    /// current leg; the next repath rebuilds the full path from the new cell.
    fn try_sidestep(
        &mut self,
        target_pos: &crate::Position,
        path_provider: &dyn PathProvider,
        require_closer: bool,
    ) -> bool {
        let (goal_x, goal_z) = match self.chase_goal_cell {
            Some(cell) => cell_center(cell),
            None => (target_pos.x, target_pos.z),
        };
        let here = cell_of(self.position.x, self.position.z);
        let target_cell = cell_of(target_pos.x, target_pos.z);
        let cur_dx = shortest_world_delta_x(self.position.x, goal_x);
        let cur_dz = goal_z - self.position.z;
        let cur_d = cur_dx * cur_dx + cur_dz * cur_dz;

        // A shorter straight line can still lead into a dead end.
        let cur_route = path_len(self.position.x, self.position.z, self.remaining_waypoints());
        if require_closer && cur_route <= 0.0 {
            // No candidate route can be strictly shorter than nothing.
            return false;
        }

        // Score the cardinals by cheap checks first; A* runs below, in order,
        // only until one succeeds.
        let mut candidates: Vec<((f32, f32), f32)> = Vec::new();
        for &(ox, oz) in crate::pathfinding::DIRS.iter() {
            let cell = (here.0 + ox, here.1 + oz);
            let (cx, cz) = cell_center(cell);
            // Keep forward progress when stepping into the next lane.
            let cx = if ox == 0 { self.position.x } else { cx };
            let cz = if oz == 0 { self.position.z } else { cz };
            if cell == target_cell
                || self.occupancy.blocks_walk(cell)
                || !path_provider.cell_passable(cx, cz, self.path_floor)
            {
                continue;
            }
            let dx = shortest_world_delta_x(cx, goal_x);
            let dz = goal_z - cz;
            let d = dx * dx + dz * dz;
            if require_closer && d >= cur_d {
                continue;
            }
            candidates.push(((cx, cz), d));
        }
        candidates.sort_by(|a, b| a.1.total_cmp(&b.1));

        for ((cx, cz), _) in candidates {
            let result = self.query_path(cx, cz, path_provider);
            // The leg must not cross an occupied cell either: a wall can make
            // A* route to a free neighbor *through* someone else's cell, and
            // the advance gate would stop that leg on its first crossing —
            // then the next tick re-picks the exact same sidestep, forever
            // (the stair-wall in-place jog).
            if !result.found
                || result.waypoints.is_empty()
                || path_len(self.position.x, self.position.z, &result.waypoints)
                    > SIDESTEP_MAX_PATH_METERS
                || leg_crosses_occupied(
                    self.position.x,
                    self.position.z,
                    &result.waypoints,
                    self.occupancy.standers(),
                )
            {
                continue;
            }
            if require_closer {
                let cand_route =
                    self.query_path_from(cx, cz, goal_x, goal_z, path_provider, usize::MAX);
                if !cand_route.found || path_len(cx, cz, &cand_route.waypoints) >= cur_route {
                    continue;
                }
            }
            // Deliberately not `compute_path`: the repath timer keeps running
            // so the interrupted goal is re-tried on its normal cadence.
            let turned_mid_leg = self.current_waypoint_idx < self.waypoints.len();
            self.waypoints = result.waypoints;
            self.current_waypoint_idx = 0;
            if turned_mid_leg {
                self.mark_path_bend();
            }
            self.face_first_waypoint();
            return true;
        }
        false
    }

    /// Back out and re-route around the standers; the goal sticks in
    /// `detour_goal` so repaths keep avoiding instead of rejoining the queue.
    fn try_detour(
        &mut self,
        target_pos: &crate::Position,
        path_provider: &dyn PathProvider,
    ) -> bool {
        let goal = match self.chase_goal_cell {
            Some(cell) => cell_center(cell),
            None => (target_pos.x, target_pos.z),
        };
        self.detour_goal = Some(goal);
        self.continue_detour(path_provider)
    }

    /// Re-route toward `detour_goal` around the standers. Drops the detour
    /// (false) when no local one remains — the caller re-slots as usual.
    fn continue_detour(&mut self, path_provider: &dyn PathProvider) -> bool {
        let Some((goal_x, goal_z)) = self.detour_goal else {
            return false;
        };
        let local_goal_x = self.position.x + shortest_world_delta_x(self.position.x, goal_x);
        let mut result = path_provider.find_path_avoiding(
            self.position.x,
            self.position.z,
            self.path_floor,
            local_goal_x,
            goal_z,
            self.path_floor,
            self.occupancy.standers(),
            DETOUR_MAX_NODES,
        );
        for wp in &mut result.waypoints {
            wp.x = wrap_world_x(wp.x);
        }
        if !result.found
            || result.waypoints.is_empty()
            || path_len(self.position.x, self.position.z, &result.waypoints)
                > DETOUR_MAX_PATH_METERS
        {
            self.detour_goal = None;
            return false;
        }
        self.install_path(result.waypoints);
        self.face_first_waypoint();
        true
    }

    fn attack_line_blocked_to(&self, to: &crate::Position, paths: &dyn PathProvider) -> bool {
        paths.attack_line_blocked(
            self.position.x,
            self.position.z,
            to.x,
            to.z,
            self.path_floor,
        )
    }

    /// Keep a reachable attack slot or try the next free cell.
    fn path_to_chase_slot(
        &mut self,
        target_pos: &crate::Position,
        nearby_players: &[NearbyPlayer],
        path_provider: &dyn PathProvider,
    ) -> bool {
        let max_d = self.attack_range - CHASE_CELL_RANGE_MARGIN;
        // Route around ground obstacles once before choosing an attack slot.
        if max_d <= 0.0
            || (self.path_floor == 0 && self.attack_line_blocked_to(target_pos, path_provider))
        {
            self.chase_goal_cell = None;
            return false;
        }
        let clearance = self.player_clearance();
        let reach_sq = (max_d + 1.0 + clearance) * (max_d + 1.0 + clearance);
        self.occupancy.set_others(
            nearby_players
                .iter()
                .filter(|p| p.health > 0 && p.position.dist_xz_sq(target_pos) <= reach_sq)
                .map(|p| (p.position.x, p.position.z, clearance)),
        );

        if let Some(super::GroupOrder::Hunt { angle, .. }) = self.group_order {
            if self.path_to_flank(target_pos, angle, path_provider) {
                return true;
            }
        }

        if let Some(cell) = self.chase_goal_cell {
            if self.chase_cell_valid(cell, target_pos, max_d, path_provider)
                && self.try_goal_cell(cell, path_provider)
            {
                return true;
            }
        }

        let target_cell = cell_of(target_pos.x, target_pos.z);
        let engage = self.min_engage_range(self.attack_range);
        let approach_x = shortest_world_delta_x(target_pos.x, self.position.x);
        let approach_z = self.position.z - target_pos.z;
        let approach_len = approach_x.hypot(approach_z);
        let candidates = ranked_cells(target_cell, max_d.ceil() as i32, |cell| {
            let target_d_sq = self.chase_cell_open(cell, target_cell, target_pos, max_d)?;
            let (cx, cz) = cell_center(cell);
            let tdx = shortest_world_delta_x(target_pos.x, cx);
            let tdz = cz - target_pos.z;
            let dot = tdx * approach_x + tdz * approach_z;
            Some(if dot >= 0.0 {
                let target_d = target_d_sq.sqrt();
                let align = if approach_len > 1e-4 && target_d > 1e-4 {
                    (dot / (approach_len * target_d)).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                (0, (target_d - engage).abs() + 0.1 * (1.0 - align))
            } else {
                let dx = shortest_world_delta_x(self.position.x, cx);
                let dz = cz - self.position.z;
                (1, dx * dx + dz * dz)
            })
        });

        // Raycast only the best candidates. Invalid cells cost no path tries.
        let mut tries = 0;
        for cell in candidates {
            if tries >= MAX_SLOT_PATH_TRIES {
                break;
            }
            if !self.can_attack_from(cell_center(cell), target_pos, path_provider) {
                continue;
            }
            tries += 1;
            if self.try_goal_cell(cell, path_provider) {
                return true;
            }
        }
        self.chase_goal_cell = None;
        false
    }

    /// Slots require a complete route; reserve nodes for the raw-target fallback.
    fn try_goal_cell(&mut self, cell: (i32, i32), path_provider: &dyn PathProvider) -> bool {
        if !self.try_chase_path(cell_center(cell), path_provider) {
            return false;
        }
        self.chase_goal_cell = Some(cell);
        true
    }

    pub(super) fn try_chase_path(
        &mut self,
        (gx, gz): (f32, f32),
        path_provider: &dyn PathProvider,
    ) -> bool {
        let result = self.query_path_from(
            self.position.x,
            self.position.z,
            gx,
            gz,
            path_provider,
            crate::pathfinding::DEFAULT_MAX_NODES,
        );
        if !result.found || result.waypoints.is_empty() {
            return false;
        }
        self.install_path(result.waypoints);
        true
    }

    /// Squared distance for ranking open cells in reach.
    fn chase_cell_open(
        &self,
        cell: (i32, i32),
        target_cell: (i32, i32),
        target_pos: &crate::Position,
        max_d: f32,
    ) -> Option<f32> {
        let (cx, cz) = cell_center(cell);
        let dx = shortest_world_delta_x(cx, target_pos.x);
        let dz = target_pos.z - cz;
        let d_sq = dx * dx + dz * dz;
        (d_sq <= max_d * max_d && cell != target_cell && !self.occupancy.blocks_slot(cell))
            .then_some(d_sq)
    }

    pub(super) fn can_attack_from(
        &self,
        (cx, cz): (f32, f32),
        target_pos: &crate::Position,
        path_provider: &dyn PathProvider,
    ) -> bool {
        path_provider.cell_passable(cx, cz, self.path_floor)
            && !path_provider.attack_line_blocked(
                cx,
                cz,
                target_pos.x,
                target_pos.z,
                self.path_floor,
            )
    }

    fn chase_cell_valid(
        &self,
        cell: (i32, i32),
        target_pos: &crate::Position,
        max_d: f32,
        path_provider: &dyn PathProvider,
    ) -> bool {
        self.chase_cell_open(cell, cell_of(target_pos.x, target_pos.z), target_pos, max_d)
            .is_some()
            && self.can_attack_from(cell_center(cell), target_pos, path_provider)
    }

    fn select_target_in_range(&mut self, nearby_players: &[NearbyPlayer], range: f32) -> bool {
        if let Some(super::GroupOrder::Hunt { target, .. }) = self.group_order {
            return self
                .current_target(nearby_players)
                .is_some_and(|p| p.id == target);
        }
        let range_sq = range * range;

        if let Some(target_id) = &self.target_player_id {
            return nearby_players.iter().any(|p| {
                p.id == *target_id
                    && p.health > 0
                    && self.position.dist_xz_sq(&p.position) <= range_sq
            });
        }

        let Some((_, player)) = nearby_players
            .iter()
            .filter_map(|p| {
                let dist_sq = self.position.dist_xz_sq(&p.position);
                let picked = self.targets.as_ref().is_none_or(|t| t.contains(&p.id));
                (picked && p.health > 0 && dist_sq <= range_sq).then_some((dist_sq, p))
            })
            .min_by(|a, b| a.0.total_cmp(&b.0))
        else {
            self.noticing = None;
            return false;
        };
        let id = player.id;
        if self.reaction_ms > 0.0 {
            self.set_facing(self.position.bearing_xz_to(&player.position));
            match self.noticing {
                Some((seen, left)) if seen == id => {
                    if left > 0.0 {
                        return false;
                    }
                }
                _ => {
                    self.noticing = Some((id, self.reaction_ms));
                    return false;
                }
            }
        }
        self.noticing = None;
        self.target_player_id = Some(id);
        true
    }

    pub(super) fn current_target<'a>(
        &self,
        nearby_players: &'a [NearbyPlayer],
    ) -> Option<&'a NearbyPlayer> {
        let target_id = self.target_player_id.as_ref()?;
        nearby_players
            .iter()
            .find(|p| p.id == *target_id && p.health > 0)
    }
}
