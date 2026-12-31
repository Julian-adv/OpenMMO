use super::{AiCommand, AiState, MonsterBrain, PathProvider};
use crate::{world::wrap_world_x, Position};
use rand::Rng;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Grazing {
    pause_ms: f32,
    walks_left: u8,
    blocked: bool,
}

impl Grazing {
    pub(super) fn walk_when_ready(
        &mut self,
        brain: &mut MonsterBrain,
        commands: &mut Vec<AiCommand>,
        paths: &dyn PathProvider,
        rng: &mut impl Rng,
    ) {
        if self.pause_ms == 0.0 {
            self.pause_ms = rng.gen_range(3000.0..7000.0);
        }
        if brain.state_timer_ms < self.pause_ms {
            return;
        }
        self.pause_ms = 0.0;
        if self.walks_left == 0 {
            // The last walk moves the deer to a new patch.
            self.walks_left = rng.gen_range(3..=5);
        }
        let distance = if self.walks_left == 1 {
            rng.gen_range(12.0..16.0)
        } else {
            rng.gen_range(1.8..3.5)
        };
        let spread = if self.blocked {
            std::f32::consts::PI
        } else {
            0.85
        };
        let goal = brain.grazing_goal(distance, spread, rng);
        self.blocked = !brain.start_patrol(goal.x, goal.z, false, commands, paths);
        if !self.blocked {
            self.walks_left -= 1;
        }
    }
}

impl MonsterBrain {
    fn grazing_goal(&self, distance: f32, spread: f32, rng: &mut impl Rng) -> Position {
        let ahead = |yaw: f32| Position {
            x: wrap_world_x(self.position.x + yaw.sin() * distance),
            z: self.position.z + yaw.cos() * distance,
            y: self.position.y,
        };
        let goal = ahead(self.rotation + rng.gen_range(-spread..spread));
        if goal.dist_xz_sq(&self.spawn_position) <= 18.0 * 18.0 {
            return goal;
        }
        let home = self
            .position
            .bearing_xz_to(&self.spawn_position)
            .unwrap_or(self.rotation);
        let side = (self.rotation - home).sin().signum();
        ahead(home + side * rng.gen_range(0.4..1.0))
    }

    pub(super) fn update_grazing_gait(&mut self, commands: &mut Vec<AiCommand>) {
        if self.remaining_waypoints().is_empty() {
            self.transition_to_idle(commands);
            return;
        }
        let remaining_sq = self.position.dist_xz_sq(&self.current_leg_target());
        if self.state == AiState::Walk
            && self.state_timer_ms >= 2000.0
            && self.remaining_waypoints().len() == 1
            && self.current_turn().is_none()
            && remaining_sq >= 8.0 * 8.0
        {
            self.set_patrol_gait(true);
        } else if self.state == AiState::Run && remaining_sq <= 3.0 * 3.0 {
            self.set_patrol_gait(false);
        }
        if self.sync_due_before_step() {
            commands.push(self.make_move_cmd());
        }
    }
}
