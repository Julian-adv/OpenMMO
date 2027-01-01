use super::{AiCommand, AiState, MonsterBrain, NearbyPlayer, PathProvider};
use crate::world::{shortest_world_delta_x, wrap_world_x};
use crate::{PlayerId, Position};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GroupOrder {
    Lead,
    Follow { goal: Position, running: bool },
    Hunt { target: PlayerId, angle: f32 },
    Wait,
}

impl MonsterBrain {
    pub fn follow_order(&self, leader: &Self) -> GroupOrder {
        if leader.in_combat() || leader.state == AiState::Flee {
            return GroupOrder::Wait;
        }
        let mut goal = match leader.state {
            AiState::Walk | AiState::Run | AiState::Return => {
                leader.target_position.unwrap_or(leader.position)
            }
            _ => leader.position,
        };
        goal.x = wrap_world_x(
            goal.x + shortest_world_delta_x(leader.spawn_position.x, self.spawn_position.x),
        );
        goal.z += self.spawn_position.z - leader.spawn_position.z;
        GroupOrder::Follow {
            goal,
            running: leader.state == AiState::Run
                || self.position.dist_xz_sq(&leader.position) > 7.0 * 7.0,
        }
    }

    pub fn sight_range(&self) -> f32 {
        self.chase_range
    }

    pub fn alert_herd(&mut self, attacker: PlayerId) {
        if let Some(stag) = &mut self.stag {
            stag.protect();
        }
        if self.state == AiState::Flee {
            self.state_timer_ms = 0.0;
        }
        self.resume_chase(attacker);
        self.install_path(Vec::new());
        self.target_position = None;
        self.chase_goal_cell = None;
    }

    pub fn set_group_order(&mut self, order: Option<GroupOrder>) {
        if let Some(GroupOrder::Hunt { target, .. }) = order {
            if self.group_order != order || self.target_player_id != Some(target) {
                self.resume_chase(target);
                self.install_path(Vec::new());
                self.chase_goal_cell = None;
                self.detour_goal = None;
                self.reslotting = true;
            }
        } else if matches!(self.group_order, Some(GroupOrder::Hunt { .. }))
            || (order == Some(GroupOrder::Lead)
                && self.grazing.is_none()
                && self.target_player_id.is_some())
        {
            self.target_player_id = None;
            self.chase_goal_cell = None;
            self.reslotting = false;
            self.retry_chase();
        }
        self.group_order = order;
    }

    pub(super) fn follow_group(
        &mut self,
        delta_ms: f32,
        players: &[NearbyPlayer],
        commands: &mut Vec<AiCommand>,
        paths: &dyn PathProvider,
    ) -> bool {
        let destination = match self.group_order {
            Some(GroupOrder::Follow { goal, running }) => Some((goal, running)),
            Some(GroupOrder::Wait) => None,
            _ => return false,
        };
        if self.grazing.is_some()
            && (self.current_target(players).is_some()
                || players.iter().any(|p| {
                    p.health > 0
                        && self.position.dist_xz_sq(&p.position) <= self.chase_range.powi(2)
                }))
        {
            return false;
        }
        self.target_player_id = None;
        let moving =
            matches!(self.state, AiState::Walk | AiState::Run) && !self.follow_path(delta_ms);
        if let Some((goal, running)) =
            destination.filter(|(goal, _)| self.position.dist_xz_sq(goal) > 0.55 * 0.55)
        {
            if moving
                && self
                    .target_position
                    .is_some_and(|old| old.dist_xz_sq(&goal) < 1.0)
            {
                if running != (self.state == AiState::Run) {
                    self.set_patrol_gait(running);
                }
                if self.sync_due_before_step() {
                    commands.push(self.make_move_cmd());
                }
                return true;
            }
            if self.return_retry_left_ms <= 0.0 {
                if self.start_patrol(goal.x, goal.z, running, commands, paths) {
                    return true;
                }
                self.return_retry_left_ms = 1000.0;
            }
        }
        if self.state != AiState::Idle || self.last_synced_state != AiState::Idle {
            self.transition_to_idle(commands);
        }
        true
    }

    pub(super) fn path_to_flank(
        &mut self,
        target: &Position,
        angle: f32,
        paths: &dyn PathProvider,
    ) -> bool {
        let bearing = target.bearing_xz_to(&self.position).unwrap_or(angle);
        let turn = crate::mount_movement::angle_delta(bearing, angle);
        let (yaw, radius) = if turn.abs() > 1.25 {
            (bearing + turn.signum() * 1.15, self.attack_range + 0.65)
        } else {
            (angle, self.attack_range - 0.3)
        };
        let (dx, dz) = yaw.sin_cos();
        let x = wrap_world_x(target.x + radius * dx);
        let z = target.z + radius * dz;
        if self.occupancy.blocks_walk(super::cell_of(x, z))
            || self.occupancy.overlaps(x, z)
            || !self.can_attack_from((x, z), target, paths)
            || !self.try_chase_path((x, z), paths)
        {
            return false;
        }
        self.chase_goal_cell = None;
        self.reslotting = true;
        true
    }
}
