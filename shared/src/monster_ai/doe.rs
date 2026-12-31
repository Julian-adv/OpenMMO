use super::PathProvider;
use crate::mount_movement::angle_delta;
use crate::pathfinding::PathWaypoint;
use crate::world::shortest_world_delta_x;
use crate::Position;
use std::f32::consts::TAU;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DoeTurn {
    pub radius: f32,
    pub exit: f32,
}

impl DoeTurn {
    // Follow a circle until its tangent points at the waypoint.
    pub fn plan(dx: f32, dz: f32, yaw: f32, running: bool) -> Option<Self> {
        let delta = angle_delta(yaw, dx.atan2(dz));
        if delta.abs() < 0.005 {
            return None;
        }
        let radius = if running { 1.55 } else { 0.46 };
        let distance = dx.hypot(dz);
        let (sin, cos) = delta.abs().sin_cos();
        let side = distance * sin;
        let tangent_sq = distance * distance - 2.0 * radius * side;
        if tangent_sq < 0.25 {
            return None;
        }
        let sweep = ((side - radius).atan2(distance * cos) + radius.atan2(tangent_sq.sqrt()))
            .rem_euclid(TAU);
        if sweep > 3.9 {
            return None;
        }
        Some(Self {
            radius: radius.copysign(delta),
            exit: yaw + sweep.copysign(delta),
        })
    }

    pub fn advance(self, yaw: f32, step: f32) -> (f32, f32, f32, f32) {
        let arc = ((self.exit - yaw) * self.radius.signum()).rem_euclid(TAU) * self.radius.abs();
        let next = if step < arc {
            yaw + step / self.radius
        } else {
            self.exit
        };
        let straight = (step - arc).max(0.0);
        let (sin, cos) = next.sin_cos();
        (
            self.radius * (yaw.cos() - cos),
            self.radius * (sin - yaw.sin()),
            next,
            straight,
        )
    }
}

pub(super) fn plan_route(
    turns: &mut Vec<Option<DoeTurn>>,
    start: Position,
    mut yaw: f32,
    running: bool,
    waypoints: &[PathWaypoint],
    paths: &dyn PathProvider,
) {
    let (mut x, mut z) = (start.x, start.z);
    for wp in waypoints {
        let dx = shortest_world_delta_x(x, wp.x);
        let dz = wp.z - z;
        let turn = DoeTurn::plan(dx, dz, yaw, running)
            .filter(|turn| paths.turn_clear(x, z, x + dx, wp.z, 2.0 * turn.radius.abs() + 0.3));
        yaw = turn.map_or_else(|| dx.atan2(dz), |turn| angle_delta(0.0, turn.exit));
        turns.push(turn);
        (x, z) = (wp.x, wp.z);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    #[test]
    fn turn_leaves_on_the_tangent_and_can_resume_mid_arc() {
        for yaw in [0.0, PI - 0.1, -PI + 0.1] {
            for a in [FRAC_PI_2, -FRAC_PI_2, 0.3, PI] {
                let (dx, dz) = (10.0 * (yaw + a).sin(), 10.0 * (yaw + a).cos());
                let turn = DoeTurn::plan(dx, dz, yaw, true).unwrap();
                let (x, z, next, _) = turn.advance(yaw, 0.15);
                let resume = DoeTurn::plan(dx - x, dz - z, next, true).unwrap();
                assert!((resume.exit - turn.exit).abs() < 1e-5);
                let (tx, tz, exit, rest) = turn.advance(yaw, 20.0);
                assert!(rest > 0.0);
                assert!(angle_delta(exit, (dx - tx).atan2(dz - tz)).abs() < 1e-5);
                assert!((rest + (exit - yaw) * turn.radius - 20.0).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn short_legs_do_not_orbit_the_target() {
        assert!(DoeTurn::plan(0.6, 0.0, 0.0, true).is_none());
        assert!(DoeTurn::plan(0.0, -0.6, 0.0, true).is_none());
        assert!(DoeTurn::plan(0.0, 4.0, 0.0, true).is_none());
    }
}
