//! Crystals that carry whoever touches them to the floor above or below.

use std::time::{Duration, Instant};

use onlinerpg_shared::dungeon::{cell_center, CRYSTAL_SIZE};
use onlinerpg_shared::messages::ServerMessage;
use onlinerpg_shared::{PlayerId, Position};

use super::dungeon::PROP_INTERACT_RANGE;
use super::GameState;

/// A hop empties one floor and fills another, so it is rate limited.
const CRYSTAL_COOLDOWN: Duration = Duration::from_secs(2);

impl GameState {
    /// Use the crystal joining `depth` and the floor below it.
    pub async fn use_dungeon_crystal(&self, player_id: &PlayerId, entrance_id: &str, depth: u8) {
        self.advance_goal_players(&[*player_id]).await;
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
        let destination = self
            .crystal_destination(entrance_id, depth, &position, floor)
            .await
            .and_then(|to| {
                self.crystal_cooldowns
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .try_start(*player_id, CRYSTAL_COOLDOWN, Instant::now())
                    .then_some(to)
                    .ok_or("The crystal needs a moment")
            });
        match destination {
            Ok((landing, to)) => {
                self.stop_player_attack(player_id).await;
                self.teleport_player_with_effects(player_id, landing, 0.0, to)
                    .await;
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

    async fn crystal_destination(
        &self,
        entrance_id: &str,
        depth: u8,
        at: &Position,
        floor: i8,
    ) -> Result<(Position, i8), &'static str> {
        const NONE: &str = "There is no crystal here";
        let origin = self.dungeon_defs.get(entrance_id).ok_or(NONE)?.position();
        self.ensure_dungeon_runtime(entrance_id).await;
        let shaft = self
            .dungeons
            .read()
            .await
            .get(entrance_id)
            .and_then(|rt| rt.layouts.get(usize::from(depth.checked_sub(1)?)))
            .and_then(|layout| layout.down_shaft)
            .filter(|shaft| shaft.crystal)
            .ok_or(NONE)?;
        let here = floor.unsigned_abs();
        if floor >= 0 || (here != depth && here != depth + 1) {
            return Err("You must be on one of the crystal's floors");
        }
        let corner = cell_center(&origin, here, (shaft.x, shaft.z));
        let half = (CRYSTAL_SIZE - 1) as f32 * 0.5;
        let middle = Position {
            x: corner.x + half,
            z: corner.z + half,
            ..corner
        };
        if middle.dist_xz_sq(at) > PROP_INTERACT_RANGE * PROP_INTERACT_RANGE {
            return Err("Too far from the crystal");
        }
        let there = if here == depth { depth + 1 } else { depth };
        Ok((
            cell_center(&origin, there, shaft.crystal_landing_cell()),
            -(there as i8),
        ))
    }
}
