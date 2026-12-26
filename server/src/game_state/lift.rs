//! Mine lifts: a lever pull sends the car to the other floor with everyone
//! standing on it.

use std::time::Duration;

use onlinerpg_shared::dungeon::{
    cell_center, floor_world_y, world_to_cell, LiftState, StairShaft, GRID, LIFT_BOARDING_MS,
    LIFT_SIZE, LIFT_TRAVEL_MS,
};
use onlinerpg_shared::messages::ServerMessage;
use onlinerpg_shared::{MonsterState, PlayerId, Position};

use super::dungeon::{DungeonRuntime, PROP_INTERACT_RANGE};
use super::monster_ai::stationary_monster_moved;
use super::GameState;

/// One ride under way.
#[derive(Clone)]
struct Ride {
    entrance_id: String,
    origin: Position,
    depth: u8,
    shaft: StairShaft,
    generation: u64,
}

impl Ride {
    fn aboard(&self, at: &Position) -> bool {
        let (x, z) = world_to_cell(&self.origin, at.x, at.z);
        self.shaft.contains(x, z)
    }

    fn take_nearest_exit(&self, depth: u8, at: &Position, spots: &mut Vec<Position>) -> Position {
        if spots.is_empty() {
            spots.extend(
                self.shaft
                    .lift_ends()
                    .map(|cell| cell_center(&self.origin, depth, cell)),
            );
        }
        let distance = |i: usize| at.dist_xz_sq(&spots[i]);
        let nearest = (0..spots.len())
            .min_by(|&a, &b| distance(a).total_cmp(&distance(b)))
            .expect("a lift has two open ends");
        spots.swap_remove(nearest)
    }

    fn center(&self) -> Position {
        let corner = cell_center(&self.origin, self.depth, (self.shaft.x, self.shaft.z));
        let half = (LIFT_SIZE - 1) as f32 * 0.5;
        Position {
            x: corner.x + half,
            z: corner.z + half,
            ..corner
        }
    }

    fn floor_level(&self, upper: bool) -> i8 {
        let upper_floor = -(self.depth as i8);
        if upper {
            upper_floor
        } else {
            upper_floor - 1
        }
    }
}

impl DungeonRuntime {
    fn pull_lift(
        &mut self,
        origin: &Position,
        depth: u8,
        puller: &Position,
        floor: i8,
    ) -> Result<(StairShaft, LiftState), &'static str> {
        let (shaft, lever) = self
            .layouts
            .get(depth as usize - 1)
            .and_then(|l| l.down_shaft)
            .and_then(|s| Some((s, s.lift_lever_cell()?)))
            .ok_or("There is no lift here")?;
        let own_depth = floor.unsigned_abs();
        if floor >= 0 || (own_depth != depth && own_depth != depth + 1) {
            return Err("You must be on one of the lift's floors");
        }
        let at = cell_center(origin, own_depth, lever);
        if at.dist_xz_sq(puller) > PROP_INTERACT_RANGE * PROP_INTERACT_RANGE {
            return Err("Too far from the lever");
        }
        let state = self
            .lift(depth)
            .pulled()
            .ok_or("The lift is already moving")?;
        self.lifts.insert(depth, state);
        Ok((shaft, state))
    }
}

impl GameState {
    pub async fn pull_dungeon_lift(&self, player_id: &PlayerId, entrance_id: &str, depth: u8) {
        let Some(entrance) = self.dungeon_defs.get(entrance_id) else {
            return;
        };
        if depth == 0 {
            return;
        }
        let origin = entrance.position();
        self.advance_goal_players(&[*player_id]).await;
        self.ensure_dungeon_runtime(entrance_id).await;
        let Some((position, floor)) = self
            .players
            .read()
            .await
            .get(player_id)
            .filter(|p| p.health > 0 && !p.petrified)
            .map(|p| (p.position, p.floor_level))
        else {
            return;
        };
        let ride = {
            let mut dungeons = self.dungeons.write().await;
            let Some(rt) = dungeons.get_mut(entrance_id) else {
                return;
            };
            rt.pull_lift(&origin, depth, &position, floor)
                .map(|(shaft, state)| {
                    self.interest_lock().publish_lift(entrance_id, depth, state);
                    Ride {
                        entrance_id: entrance_id.to_string(),
                        origin,
                        depth,
                        shaft,
                        generation: rt.lift_generation,
                    }
                })
        };
        match ride {
            Ok(ride) => {
                let game_state = self.clone();
                tokio::spawn(async move { game_state.run_lift(ride).await });
            }
            Err(reason) => {
                self.send_direct_message(
                    player_id,
                    ServerMessage::InteractionRejected {
                        reason: reason.to_string(),
                    },
                )
                .await;
            }
        }
    }

    async fn run_lift(&self, ride: Ride) {
        let half = Duration::from_millis(u64::from(LIFT_TRAVEL_MS / 2));
        tokio::time::sleep(Duration::from_millis(u64::from(LIFT_BOARDING_MS))).await;
        let Some(from_upper) = self.advance_lift(&ride).await.map(LiftState::on_upper) else {
            return;
        };
        self.reset_lift_paths(&ride, from_upper).await;
        tokio::time::sleep(half).await;
        if self.advance_lift(&ride).await.is_none() {
            return;
        }
        let from = ride.floor_level(from_upper);
        // Whoever is near but not aboard is left out under their movement lock.
        for id in self
            .player_ids_within_position(&ride.center(), from, LIFT_SIZE as f32)
            .await
        {
            self.carry_lift_rider(id, &ride, from_upper).await;
        }
        tokio::time::sleep(half).await;
        self.advance_lift(&ride).await;
    }

    /// Move the ride's lift to its next stage; `None` once a sunset redraw
    /// replaced it.
    async fn advance_lift(&self, ride: &Ride) -> Option<LiftState> {
        let (old, state) = {
            let mut dungeons = self.dungeons.write().await;
            let rt = dungeons.get_mut(&ride.entrance_id)?;
            if rt.lift_generation != ride.generation {
                return None;
            }
            let old = rt.lift(ride.depth);
            let state = old.advanced()?;
            rt.lifts.insert(ride.depth, state);
            self.interest_lock()
                .publish_lift(&ride.entrance_id, ride.depth, state);
            (old, state)
        };
        for depth in old.changed_floors(state, ride.depth) {
            self.rebuild_dungeon_floor_passability(&ride.entrance_id, depth)
                .await;
        }
        Some(state)
    }

    /// Put a rider on the other floor as the car passes halfway.
    async fn carry_lift_rider(&self, id: PlayerId, ride: &Ride, from_upper: bool) {
        let from = ride.floor_level(from_upper);
        let to = ride.floor_level(!from_upper);
        let Some(mut movement) = self.lock_player_movement(id, &[], 0.0, false, None).await else {
            return;
        };
        if movement.player.floor_level != from || !ride.aboard(&movement.player.position) {
            return;
        }
        self.cancel_goal_movement_locked(&id, &mut movement.state)
            .await;
        let (old_position, rider) = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(&id) else {
                return;
            };
            let old_position = player.position;
            player.position.y = floor_world_y(ride.origin.y, to.unsigned_abs());
            player.floor_level = to;
            (old_position, player.clone())
        };
        drop(movement.regions);
        let (position, rotation) = (rider.position, rider.rotation);
        self.send_direct_message(
            &id,
            ServerMessage::DungeonLiftFloor {
                position,
                floor_level: to,
            },
        )
        .await;
        self.finish_position_update(
            &id,
            old_position,
            from,
            rider,
            ServerMessage::PlayerMoved {
                player_id: id,
                position,
                rotation,
                floor_level: to,
                sprinting: false,
            },
        )
        .await;
        drop(movement.state);
    }

    /// Move riders off the car and cancel approaches through the closing gates.
    async fn reset_lift_paths(&self, ride: &Ride, upper: bool) {
        let floor = ride.floor_level(upper);
        let mut spots = Vec::new();
        let mut brains = self.monster_brains.lock().await;
        let mut monsters = self.monsters.write().await;
        let mut updates = Vec::new();
        for m in monsters.near_within(&ride.origin, GRID as f32 / 2.0) {
            if m.floor_level != floor || m.state == MonsterState::Dead {
                continue;
            }
            let brain = brains.brain_mut(&m.id);
            let to = if ride.aboard(&m.position) {
                ride.take_nearest_exit(floor.unsigned_abs(), &m.position, &mut spots)
            } else if brain
                .as_ref()
                .is_some_and(|b| b.path_touches_shaft(&m.position, &ride.origin, &ride.shaft))
            {
                m.position
            } else {
                continue;
            };
            if let Some(brain) = brain {
                brain.apply_authoritative_position(to);
            }
            updates.push((m.id.clone(), to));
        }
        if updates.is_empty() {
            return;
        }
        {
            let mut poses = self.chase_poses.write().unwrap_or_else(|e| e.into_inner());
            for (id, _) in &updates {
                poses.remove(id);
            }
        }
        let mut interest = self.interest_lock();
        for (id, to) in updates {
            if let Some(m) = monsters.set_position(&id, to) {
                interest.publish_monster_movement(m, stationary_monster_moved(m));
            }
        }
    }
}
