use onlinerpg_shared::mount::{MountBlockReason, MountKind};
use onlinerpg_shared::pathfinding::RuntimePassability;

use super::GameState;
use crate::types::{Player, PlayerId, Position, ServerMessage};

#[derive(Clone, Copy)]
struct MountCheck {
    health: u32,
    floor_level: i8,
    busy_pose: bool,
    last_combat_at: u64,
    position: Position,
}

impl MountCheck {
    fn from_player(player: &Player) -> Self {
        Self {
            health: player.health,
            floor_level: player.floor_level,
            busy_pose: player.object_type.is_some(),
            last_combat_at: player.last_combat_at,
            position: player.position,
        }
    }

    fn immediate_block(self, kind: MountKind, now_ms: u64) -> Option<MountBlockReason> {
        if self.health == 0 {
            return Some(MountBlockReason::Defeated);
        }
        if self.floor_level < 0 {
            return Some(MountBlockReason::Underground);
        }
        if self.floor_level > 0 {
            return Some(MountBlockReason::Indoors);
        }
        if self.busy_pose {
            return Some(MountBlockReason::BusyPose);
        }
        if kind.dismounts_in_combat()
            && now_ms.saturating_sub(self.last_combat_at) < super::OUT_OF_COMBAT_MS
        {
            return Some(MountBlockReason::InCombat);
        }
        None
    }

    fn inside_ground_building(
        self,
        passability: &std::collections::HashMap<String, RuntimePassability>,
    ) -> bool {
        passability.values().any(|entry| {
            entry.is_ground
                && self.position.x >= entry.min_x
                && self.position.x <= entry.max_x
                && self.position.z >= entry.min_z
                && self.position.z <= entry.max_z
        })
    }
}

impl GameState {
    async fn mount_block_reason(
        &self,
        check: MountCheck,
        kind: MountKind,
    ) -> Option<MountBlockReason> {
        if let Some(reason) = check.immediate_block(kind, Self::now_ms()) {
            return Some(reason);
        }
        if check.inside_ground_building(&self.passability_read()) {
            return Some(MountBlockReason::Indoors);
        }
        let (min_depth, max_depth) = kind.water_depth_band();
        let at = check.position;
        let wx = onlinerpg_shared::wrap_world_x(at.x);
        let Some(depth) = self.water_depth_at(wx, at.z).await else {
            return Some(MountBlockReason::Unavailable);
        };
        if depth < min_depth {
            return Some(MountBlockReason::TooShallow);
        }
        if depth > max_depth {
            // A horse on a deck is over the water, not in it.
            let on_bridge = !kind.floats()
                && super::passability::bridge_deck_y(&self.bridge_decks_read(), wx, at.z, at.y)
                    .is_some();
            if !on_bridge {
                return Some(MountBlockReason::TooDeep);
            }
        }
        None
    }

    pub(super) async fn toggle_mount(&self, player_id: &PlayerId, kind: MountKind) {
        let Some((is_mounted, check)) = self
            .players
            .read()
            .await
            .get(player_id)
            .map(|p| (p.is_mounted(), MountCheck::from_player(p)))
        else {
            return;
        };
        if is_mounted {
            self.set_mount(player_id, None).await;
            return;
        }
        if let Some(reason) = self.mount_block_reason(check, kind).await {
            self.send_system_message(player_id, kind.block_message(reason))
                .await;
            return;
        }
        if !self.holds_item(player_id, kind.item_id()).await {
            return;
        }
        self.set_mount(player_id, Some(kind)).await;
    }

    pub(super) async fn set_mount(&self, player_id: &PlayerId, mount: Option<MountKind>) {
        let Some(mut movement) = self
            .lock_player_movement(*player_id, &[], 0.0, false, None)
            .await
        else {
            return;
        };
        self.cancel_goal_movement_locked(player_id, &mut movement.state)
            .await;
        let (was, at, floor) = (
            movement.player.mount,
            movement.player.position,
            movement.player.floor_level,
        );
        if was == mount {
            return;
        }
        // Boarding changes height immediately, but never lifts a dungeon player.
        let ground_y = if floor == 0 {
            self.surface_ground_y(0, &at, at.y, mount).await
        } else {
            at.y
        };
        let (position, rotation) = {
            let mut players = self.players.write().await;
            let Some(player) = players.get_mut(player_id) else {
                return;
            };
            if player.mount != was || player.position != at || player.floor_level != floor {
                return;
            }
            player.mount = mount;
            player.position.y = ground_y;
            (player.position, player.rotation)
        };
        drop(movement.regions);
        if (position.y - at.y).abs() > 1e-3 {
            self.publish_nearby(
                &position,
                floor,
                ServerMessage::PlayerMoved {
                    player_id: *player_id,
                    position,
                    rotation,
                    floor_level: floor,
                    sprinting: false,
                },
                None,
            )
            .await;
        }
        self.publish_nearby(
            &position,
            floor,
            ServerMessage::PlayerMountChanged {
                player_id: *player_id,
                mount,
            },
            None,
        )
        .await;
    }

    pub(super) async fn validate_mounts(&self) {
        let now_ms = Self::now_ms();
        let mut dismount = Vec::new();
        let mut check_riders = Vec::new();
        {
            let players = self.players.read().await;
            for player in players.values() {
                let Some(kind) = player.mount else {
                    continue;
                };
                let check = MountCheck::from_player(player);
                if check.immediate_block(kind, now_ms).is_some() {
                    dismount.push(player.id);
                } else {
                    check_riders.push((player.id, kind, check));
                }
            }
        }
        if !check_riders.is_empty() {
            {
                let passability = self.passability_read();
                check_riders.retain(|(id, _, check)| {
                    if check.inside_ground_building(&passability) {
                        dismount.push(*id);
                        false
                    } else {
                        true
                    }
                });
            }
            if !check_riders.is_empty() {
                let inventories = self.inventories.read().await;
                check_riders.retain(|(id, kind, _)| {
                    if inventories
                        .get(id)
                        .is_some_and(|inv| inv.has_item(kind.item_id()))
                    {
                        true
                    } else {
                        dismount.push(*id);
                        false
                    }
                });
            }
            let mut bridge_checks = Vec::new();
            for (id, kind, check) in check_riders {
                let (min_depth, max_depth) = kind.water_depth_band();
                let at = check.position;
                let wx = onlinerpg_shared::wrap_world_x(at.x);
                match self.water_depth_at(wx, at.z).await {
                    Some(depth) if depth >= min_depth && depth <= max_depth => {}
                    Some(depth) if depth > max_depth && !kind.floats() => {
                        bridge_checks.push((id, wx, at.z, at.y));
                    }
                    _ => dismount.push(id),
                }
            }
            if !bridge_checks.is_empty() {
                let decks = self.bridge_decks_read();
                for (id, wx, z, y) in bridge_checks {
                    if super::passability::bridge_deck_y(&decks, wx, z, y).is_none() {
                        dismount.push(id);
                    }
                }
            }
        }
        for id in dismount {
            self.set_mount(&id, None).await;
        }
    }
}
