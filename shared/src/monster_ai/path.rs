//! Pathfinding against the server's passability cache or a test provider.

use crate::pathfinding::{self, PathResult};

pub trait PathProvider {
    fn turn_clear(&self, _x: f32, _z: f32, _tx: f32, _tz: f32, _pad: f32) -> bool {
        false
    }

    fn find_path(
        &self,
        start_x: f32,
        start_z: f32,
        start_floor: u8,
        goal_x: f32,
        goal_z: f32,
        goal_floor: u8,
    ) -> PathResult;

    /// Whether the attack line crosses a wall or closed door.
    fn attack_line_blocked(
        &self,
        from_x: f32,
        from_z: f32,
        to_x: f32,
        to_z: f32,
        floor: u8,
    ) -> bool;

    /// Like [`Self::attack_line_blocked`], letting through what arrows clear.
    fn ranged_line_blocked(
        &self,
        from_x: f32,
        from_z: f32,
        to_x: f32,
        to_z: f32,
        floor: u8,
    ) -> bool {
        self.attack_line_blocked(from_x, from_z, to_x, to_z, floor)
    }

    /// Reject sealed standing cells before searching for a route.
    fn cell_passable(&self, _x: f32, _z: f32, _floor: u8) -> bool {
        true
    }

    /// `find_path` keeping out of `blocked` cells (standing monsters) within
    /// `max_nodes`. Default: the plain path, refused if it crosses one.
    #[allow(clippy::too_many_arguments)]
    fn find_path_avoiding(
        &self,
        start_x: f32,
        start_z: f32,
        start_floor: u8,
        goal_x: f32,
        goal_z: f32,
        goal_floor: u8,
        blocked: &[(i32, i32)],
        _max_nodes: usize,
    ) -> PathResult {
        let result = self.find_path(start_x, start_z, start_floor, goal_x, goal_z, goal_floor);
        if super::leg_crosses_occupied(start_x, start_z, &result.waypoints, blocked) {
            return PathResult {
                waypoints: vec![],
                found: false,
                termination: crate::pathfinding::PathTermination::Unreachable,
            };
        }
        result
    }
}

/// PathProvider backed by a reference to PassabilityCache (for native Rust).
pub struct CachePathProvider<'a> {
    pub cache: &'a pathfinding::PassabilityCache,
}

impl<'a> PathProvider for CachePathProvider<'a> {
    fn turn_clear(&self, x: f32, z: f32, tx: f32, tz: f32, pad: f32) -> bool {
        let min_z = z.min(tz);
        let max_z = z.max(tz);
        self.cache.values().all(|obstacle| {
            if obstacle.max_z + pad < min_z || obstacle.min_z - pad > max_z {
                return true;
            }
            let near = x + crate::world::shortest_world_delta_x(x, obstacle.min_x);
            !pathfinding::segment_touches_box(
                (near - pad, near + (obstacle.max_x - obstacle.min_x) + pad),
                (obstacle.min_z - pad, obstacle.max_z + pad),
                (x, z),
                (tx, tz),
            )
        })
    }

    fn find_path(
        &self,
        start_x: f32,
        start_z: f32,
        start_floor: u8,
        goal_x: f32,
        goal_z: f32,
        goal_floor: u8,
    ) -> PathResult {
        pathfinding::find_and_smooth_path(
            start_x,
            start_z,
            start_floor,
            goal_x,
            goal_z,
            goal_floor,
            self.cache,
            crate::dungeon::path_max_nodes(start_floor, goal_floor),
        )
    }

    fn attack_line_blocked(
        &self,
        from_x: f32,
        from_z: f32,
        to_x: f32,
        to_z: f32,
        floor: u8,
    ) -> bool {
        pathfinding::attack_line_blocked(self.cache, from_x, from_z, to_x, to_z, floor)
    }

    fn ranged_line_blocked(
        &self,
        from_x: f32,
        from_z: f32,
        to_x: f32,
        to_z: f32,
        floor: u8,
    ) -> bool {
        pathfinding::ranged_attack_line_blocked(self.cache, from_x, from_z, to_x, to_z, floor)
    }

    fn cell_passable(&self, x: f32, z: f32, floor: u8) -> bool {
        !pathfinding::is_cell_sealed(self.cache, x, z, floor, None)
    }

    fn find_path_avoiding(
        &self,
        start_x: f32,
        start_z: f32,
        start_floor: u8,
        goal_x: f32,
        goal_z: f32,
        goal_floor: u8,
        blocked: &[(i32, i32)],
        max_nodes: usize,
    ) -> PathResult {
        pathfinding::find_and_smooth_path_avoiding(
            start_x,
            start_z,
            start_floor,
            goal_x,
            goal_z,
            goal_floor,
            self.cache,
            max_nodes,
            blocked,
        )
    }
}
