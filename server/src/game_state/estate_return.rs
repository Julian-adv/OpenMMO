use super::{auth_db, inventory::consume_one, GameState};
use crate::{
    auth::AuthService,
    item_defs::AuthenticatedUseAction,
    types::{PlayerId, Position},
};
use onlinerpg_shared::estate_storage::estate_storage_def;
use onlinerpg_shared::housing::FLOOR_THICKNESS;
use onlinerpg_shared::pathfinding::{get_floor_y_base, is_cell_sealed, is_circle_blocked_on_floor};
use onlinerpg_terrain::{
    defaults::TILE_DIM,
    land::{plot_addr, PLOT_SIZE},
};
use std::sync::LazyLock;

static ARRIVAL_OFFSETS: LazyLock<Vec<(i32, i32)>> = LazyLock::new(|| {
    let mut offsets: Vec<_> = (0..PLOT_SIZE)
        .flat_map(|z| (0..PLOT_SIZE).map(move |x| (x, z)))
        .collect();
    offsets
        .sort_by_key(|(x, z)| (2 * x - (PLOT_SIZE - 1)).pow(2) + (2 * z - (PLOT_SIZE - 1)).pow(2));
    offsets
});

impl GameState {
    pub async fn use_estate_return_scroll(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) {
        if !self.try_estate_return(player_id, instance_id, auth).await {
            self.cancel_teleport_effect(player_id).await;
        }
    }

    async fn try_estate_return(
        &self,
        player_id: &PlayerId,
        instance_id: u64,
        auth: &AuthService,
    ) -> bool {
        let action = self.authenticated_use_action(player_id, instance_id).await;
        if !AuthenticatedUseAction::returns_to_estate(action)
            || self
                .reject_if_trade_reserved(player_id, instance_id, "use")
                .await
            || self
                .reject_if_defeated(player_id, "You can't read while defeated")
                .await
        {
            return false;
        }
        let Some(character_id) = self.character_id_of(player_id).await else {
            return false;
        };
        let auth = auth.clone();
        let destination = auth_db(move || match action {
            Some(AuthenticatedUseAction::FamilyReturn) => {
                auth.family_return_destination(character_id)
            }
            Some(AuthenticatedUseAction::MaidReturn) => auth.maid_return_destination(character_id),
            _ => Ok(Ok(auth.homestead_destination(character_id)?)),
        })
        .await;
        let (plots, rugs) = match destination {
            Ok(Ok(destination)) => destination,
            Ok(Err(reason)) => {
                self.send_system_message(player_id, reason).await;
                return false;
            }
            Err(error) => {
                tracing::warn!(%error, "Failed to load estate return destination");
                self.send_system_message(player_id, "Estate return is temporarily unavailable.")
                    .await;
                return false;
            }
        };
        if plots.is_empty() {
            self.send_system_message(player_id, "You don't own an estate to return to.")
                .await;
            return false;
        }
        let Some((position, rotation, floor_level)) =
            self.estate_arrival_destination(&plots, &rugs).await
        else {
            self.send_system_message(
                player_id,
                "No safe outdoor arrival spot was found on the estate.",
            )
            .await;
            return false;
        };
        if self
            .reject_if_trade_reserved(player_id, instance_id, "use")
            .await
            || self
                .reject_if_defeated(player_id, "You can't read while defeated")
                .await
        {
            return false;
        }
        let (def_id, snapshot) = {
            let mut inventories = self.inventories.write().await;
            let Some(inv) = inventories.get_mut(player_id) else {
                return false;
            };
            if !inv.bag.iter().any(|item| {
                item.instance_id == instance_id
                    && item.quantity > 0
                    && self
                        .item_defs
                        .get(&item.item_def_id)
                        .is_some_and(|def| def.authenticated_use_action == action)
            }) {
                return false;
            }
            (consume_one(inv, instance_id), inv.clone())
        };
        if let Some(def_id) = def_id {
            self.log_consumed(player_id, [def_id.as_str()]).await;
        }
        self.mark_inventory_dirty(player_id).await;
        self.send_inventory_snapshot(player_id, snapshot).await;
        self.teleport_player_with_effects(player_id, position, rotation, floor_level)
            .await;
        true
    }

    pub(super) async fn estate_arrival_destination(
        &self,
        plots: &[(i32, i32, u8)],
        rugs: &[(Position, f32, i8)],
    ) -> Option<(Position, f32, i8)> {
        match self.estate_rug_destination(plots, rugs).await {
            Some(destination) => Some(destination),
            None => self
                .estate_return_position(plots)
                .await
                .map(|position| (position, 0.0, 0)),
        }
    }

    async fn estate_rug_destination(
        &self,
        plots: &[(i32, i32, u8)],
        rugs: &[(Position, f32, i8)],
    ) -> Option<(Position, f32, i8)> {
        if rugs.is_empty() {
            return None;
        }
        let max_height_offset =
            estate_storage_def(crate::auth::ESTATE_RETURN_RUG)?.max_height_offset;
        for &(mut position, rotation_deg, floor_level) in rugs {
            if !rotation_deg.is_finite() {
                continue;
            }
            let floor = floor_level as u8;
            let Some((y, indoor)) = self.estate_floor_y(plots, &position, floor_level).await else {
                continue;
            };
            let top = if indoor { FLOOR_THICKNESS / 2.0 } else { 0.0 } + max_height_offset;
            if !(y - 0.15..=y + top + 0.15).contains(&position.y) {
                continue;
            }
            position.y = y;
            let cache = self.passability_read();
            if is_cell_sealed(&cache, position.x, position.z, floor, Some(position.y))
                || is_circle_blocked_on_floor(
                    &cache,
                    position.x,
                    position.z,
                    0.3,
                    floor,
                    Some(position.y),
                )
            {
                continue;
            }
            return Some((position, rotation_deg.to_radians(), floor_level));
        }
        None
    }

    /// The walking height under furniture on the estate's plots, and whether
    /// it is a house floor: that storey's floor indoors, dry ground outside.
    pub(super) async fn estate_floor_y(
        &self,
        plots: &[(i32, i32, u8)],
        position: &Position,
        floor_level: i8,
    ) -> Option<(f32, bool)> {
        if !position.is_finite()
            || !(0..=3).contains(&floor_level)
            || !plots.contains(&super::land::plot_key(plot_addr(position.x, position.z)))
        {
            return None;
        }
        let floor = floor_level as u8;
        let house_floor = {
            let cache = self.passability_read();
            (floor > 0 || get_floor_y_base(&cache, position.x, position.z, 0).is_some())
                .then(|| get_floor_y_base(&cache, position.x, position.z, floor))
        };
        match house_floor {
            Some(y) => y.filter(|y| y.is_finite()).map(|y| (y, true)),
            None => self
                .ground_and_depth_at(position.x, position.z)
                .await
                .filter(|(y, depth)| y.is_finite() && *depth <= 0.1)
                .map(|(y, _)| (y, false)),
        }
    }

    pub(super) async fn estate_return_position(
        &self,
        plots: &[(i32, i32, u8)],
    ) -> Option<Position> {
        'plots: for &(tx, tz, quadrant) in plots {
            let origin_x = tx * TILE_DIM as i32 - PLOT_SIZE + i32::from(quadrant % 2) * PLOT_SIZE;
            let origin_z = tz * TILE_DIM as i32 - PLOT_SIZE + i32::from(quadrant / 2) * PLOT_SIZE;
            for &(dx, dz) in ARRIVAL_OFFSETS.iter() {
                let x = (origin_x + dx) as f32 + 0.5;
                let z = (origin_z + dz) as f32 + 0.5;
                {
                    let cache = self.passability_read();
                    if get_floor_y_base(&cache, x, z, 0).is_some()
                        || is_circle_blocked_on_floor(&cache, x, z, 0.3, 0, None)
                    {
                        continue;
                    }
                }
                let Some((y, depth)) = self.ground_and_depth_at(x, z).await else {
                    continue 'plots;
                };
                if y.is_finite() && depth <= 0.1 {
                    let y = self.open_ground_y(x, z, y).await;
                    if y.is_finite() {
                        return Some(Position { x, y, z });
                    }
                }
            }
        }
        None
    }
}
