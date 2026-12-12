use super::SharedState;
use onlinerpg_shared::fishing::{
    is_stern_cast, MAX_CAST_DISTANCE_METERS as RANGE, MIN_FISHABLE_DEPTH_M,
};
use onlinerpg_shared::mount::MountKind;
use onlinerpg_shared::{shortest_world_delta_x, Position};
use std::sync::LazyLock;
use std::time::Duration;
use tokio::sync::Mutex;

const RANGE_SQ: f32 = RANGE * RANGE;
const WATER_UNAVAILABLE: &str = "Could not check water depth. Try again.";

static CAST_OFFSETS: LazyLock<Vec<(i32, i32)>> = LazyLock::new(|| offsets(0, RANGE as i32, 1));
static DISTANT_OFFSETS: LazyLock<Vec<(i32, i32)>> =
    LazyLock::new(|| offsets(RANGE as i32, RANGE as i32 * 3, 4));

fn offsets(inner: i32, outer: i32, step: usize) -> Vec<(i32, i32)> {
    let mut offsets = Vec::new();
    for x in (-outer..=outer).step_by(step) {
        for z in (-outer..=outer).step_by(step) {
            let d = x * x + z * z;
            if d > inner * inner && d <= outer * outer {
                offsets.push((x, z));
            }
        }
    }
    // Prefer a four-metre cast over the shallow edge at our feet.
    offsets.sort_by_key(|&(x, z)| {
        let d = x * x + z * z;
        (d < 16, d)
    });
    offsets
}

impl SharedState {
    pub(super) fn has_equipped_fishing_rod(&self) -> bool {
        self.main_hand_def()
            .is_some_and(|item| item.category.as_deref() == Some("fishing_rod"))
    }

    fn cast_origin(&self) -> Option<(Position, Option<f32>)> {
        let p = self.self_player.as_ref()?;
        let stern = (p.mount == Some(MountKind::Rowboat)).then_some(p.rotation);
        Some((p.position, stern))
    }

    async fn nearby_water(
        state: &Mutex<Self>,
        hint: bool,
    ) -> Result<(Position, f32), &'static str> {
        let (origin, stern, heights, water) = {
            let s = state.lock().await;
            if s.self_floor_level != 0 {
                return Err("You can only fish outdoors.");
            }
            if s.self_fishing {
                return Err("You are already fishing.");
            }
            if hint && !s.holds_item("fishing_rod") {
                return Err("You need a fishing rod.");
            }
            if !hint && !s.has_equipped_fishing_rod() {
                return Err("You need a fishing rod in your main hand.");
            }
            let (origin, stern) = s.cast_origin().ok_or("No player position available.")?;
            (
                origin,
                stern,
                s.height_sampler.clone(),
                s.water_sampler.clone(),
            )
        };

        let search = async {
            let x = (origin.x * 10.0).round() / 10.0;
            let z = (origin.z * 10.0).round() / 10.0;
            let distant = if hint {
                DISTANT_OFFSETS.as_slice()
            } else {
                &[]
            };
            for &(dx, dz) in CAST_OFFSETS.iter().chain(distant) {
                let pos = Position {
                    x: x + dx as f32,
                    y: 0.,
                    z: z + dz as f32,
                }
                .wrapped_x();
                let dist = origin.dist_xz_sq(&pos);
                if dist > RANGE_SQ && dx * dx + dz * dz <= RANGE_SQ as i32 {
                    continue;
                }
                if stern.is_some_and(|yaw| {
                    !is_stern_cast(
                        shortest_world_delta_x(origin.x, pos.x),
                        pos.z - origin.z,
                        yaw,
                    )
                }) {
                    continue;
                }
                let (bed, surface) = tokio::try_join!(
                    heights.sample_height(pos.x, pos.z),
                    water.sample_surface(pos.x, pos.z)
                )
                .map_err(|_| WATER_UNAVAILABLE)?;
                if surface - bed > MIN_FISHABLE_DEPTH_M {
                    return Ok((pos, dist.sqrt()));
                }
            }
            Err("No fishable water in range. Move closer to shore and try again.")
        };
        let found = tokio::time::timeout(Duration::from_secs(3), search)
            .await
            .map_err(|_| WATER_UNAVAILABLE)??;
        let s = state.lock().await;
        if s.self_floor_level != 0 || s.cast_origin() != Some((origin, stern)) {
            return Err("You moved while checking the water. Try again.");
        }
        Ok(found)
    }

    pub async fn fishing_hint(state: &Mutex<Self>) -> Option<String> {
        let (p, distance) = Self::nearby_water(state, true).await.ok()?;
        let advice = if distance <= RANGE {
            "use fish with a rod equipped"
        } else {
            "out of range. Move closer on dry land"
        };
        Some(format!(
            "Water: ({:.1}, {:.1}) {distance:.1}m away — {advice}.",
            p.x, p.z
        ))
    }

    pub(crate) async fn auto_cast_target(state: &Mutex<Self>) -> Result<Position, &'static str> {
        Self::nearby_water(state, false).await.map(|(pos, _)| pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{bag_item, test_player, test_state};
    use onlinerpg_shared::inventory::EquipSlot;
    use onlinerpg_terrain::{
        defaults::{default_heightmap, TILE_DIM, VERTS_PER_SIDE},
        height::encode_height,
    };

    async fn angler(bed: &[(i32, i32, f32)]) -> Mutex<SharedState> {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0., 0.));
        s.self_equipped
            .insert(EquipSlot::MainHand, bag_item(1, "fishing_rod", 1));
        let mut tile = default_heightmap();
        for &(x, z, y) in bed {
            let center = TILE_DIM as i32 / 2;
            let i = ((center + z) as usize * VERTS_PER_SIDE + (center + x) as usize) * 2;
            tile[i..i + 2].copy_from_slice(&encode_height(y).to_le_bytes());
        }
        s.height_sampler.update_tile(0, 0, &tile).await.unwrap();
        Mutex::new(s)
    }

    #[tokio::test]
    async fn cast_matches_water_hint_and_skips_shallows() {
        let state = angler(&[(0, 4, -0.05), (-8, 0, -0.5)]).await;
        let p = SharedState::auto_cast_target(&state).await.unwrap();
        assert_eq!((p.x, p.z), (-8., 0.));
        assert!(SharedState::fishing_hint(&state)
            .await
            .unwrap()
            .contains("(-8.0, 0.0)"));
    }

    #[tokio::test]
    async fn bag_rod_allows_hints_but_not_casts() {
        let state = angler(&[(4, 0, -1.)]).await;
        {
            let mut s = state.lock().await;
            let rod = s.self_equipped.remove(&EquipSlot::MainHand).unwrap();
            s.self_bag.push(rod);
        }
        assert!(SharedState::fishing_hint(&state).await.is_some());
        assert!(SharedState::auto_cast_target(&state)
            .await
            .unwrap_err()
            .contains("main hand"));
    }

    #[tokio::test]
    async fn distant_water_is_only_a_hint() {
        let state = angler(&[(12, 0, -1.)]).await;
        assert!(SharedState::auto_cast_target(&state).await.is_err());
        assert!(SharedState::fishing_hint(&state)
            .await
            .unwrap()
            .contains("out of range"));
        state.lock().await.self_floor_level = -1;
        assert!(SharedState::fishing_hint(&state).await.is_none());
    }

    #[tokio::test]
    async fn rowboat_casts_astern_only() {
        let state = angler(&[(0, 4, -1.), (0, -6, -1.)]).await;
        state.lock().await.self_player.as_mut().unwrap().mount = Some(MountKind::Rowboat);
        let p = SharedState::auto_cast_target(&state).await.unwrap();
        assert_eq!((p.x, p.z), (0., -6.));
    }
}
