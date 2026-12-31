use super::{GameState, EVENT_DELIVERY_RADIUS};
use crate::types::{MonsterLifecycle, Position};
use onlinerpg_shared::{
    pathfinding,
    worldgen::{
        tile_bake::{PAL_GROUND, PAL_RIVER_BED, PAL_SAND},
        vegetation::{tile_seed_grass, Rng},
    },
    wrap_world_x,
};
use onlinerpg_terrain::splat::GroundCover;

const CELL: f32 = 16.0;
const STEP: f32 = 4.0;
// Leave room for a player anywhere in the 4m discovery square.
const RADIUS: f32 = EVENT_DELIVERY_RADIUS - 3.0;

fn center(p: &Position) -> Position {
    Position {
        x: (p.x / STEP).round() * STEP,
        z: (p.z / STEP).round() * STEP,
        y: 0.0,
    }
}

struct Site {
    cell: (i32, i32),
    point: Position,
    roll: f64,
    yaw: f32,
}

fn site(i: i32, j: i32) -> Option<Site> {
    let x = wrap_world_x(i as f32 * CELL);
    let cell = ((x / CELL) as i32, j);
    let mut rng = Rng::new(tile_seed_grass(cell.0, cell.1));
    if rng.next_f64() > 0.46 {
        return None;
    }
    let point = Position {
        x: x + 4.0 + rng.next_f64() as f32 * 8.0,
        z: j as f32 * CELL + 4.0 + rng.next_f64() as f32 * 8.0,
        y: 0.0,
    };
    Some(Site {
        cell,
        point,
        roll: rng.next_f64(),
        yaw: rng.next_f64() as f32 * std::f32::consts::TAU,
    })
}

fn suitable_ground(slot: u8, allow_bank: bool) -> bool {
    slot == PAL_GROUND || (allow_bank && matches!(slot, PAL_SAND | PAL_RIVER_BED))
}

fn species(
    roll: f64,
    cover: GroundCover,
    forest_or_hill: bool,
    crocodile_site: bool,
) -> Option<&'static str> {
    if crocodile_site {
        return Some("crocodile");
    }
    if cover.slot != PAL_GROUND {
        return None;
    }
    let animal = if roll >= 0.9 {
        if forest_or_hill {
            "rabbit"
        } else {
            "wolf"
        }
    } else if roll >= 0.82 {
        "stag"
    } else if roll >= 0.7 {
        "doe"
    } else if forest_or_hill {
        if roll < 0.15 {
            "bear"
        } else if roll < 0.3 {
            "boar"
        } else if roll < 0.5 {
            "wolf"
        } else {
            "fox"
        }
    } else if roll < 0.4 {
        "rabbit"
    } else {
        "fox"
    };
    Some(if cover.tall_grass && animal == "rabbit" {
        "fox"
    } else {
        animal
    })
}

impl GameState {
    pub(super) async fn spawn_wildlife(&self, to: &Position, from: Option<&Position>) {
        #[cfg(test)]
        if !self.wildlife_enabled {
            return;
        }
        let here = center(to);
        let previous = from.map(center);
        if previous == Some(here) {
            return;
        }
        for i in
            ((here.x - RADIUS) / CELL).floor() as i32..=((here.x + RADIUS) / CELL).floor() as i32
        {
            for j in ((here.z - RADIUS) / CELL).floor() as i32
                ..=((here.z + RADIUS) / CELL).floor() as i32
            {
                let Some(candidate) = site(i, j) else {
                    continue;
                };
                let p = candidate.point;
                if p.dist_xz_sq(&here) > RADIUS * RADIUS
                    || previous.is_some_and(|prev| p.dist_xz_sq(&prev) <= RADIUS * RADIUS)
                    || crate::land_grades::near_settlement(p.x, p.z, 100.0)
                    || self.in_no_spawn_zone(&p)
                {
                    continue;
                }
                {
                    let monsters = self.monsters.read().await;
                    if monsters.wildlife_cells.contains(&candidate.cell) {
                        continue;
                    }
                    if monsters.at_spawn_cap(to, 0) {
                        return;
                    }
                }
                let Some((kind, position)) = self.wildlife_at(&candidate).await else {
                    continue;
                };
                self.spawn_monster(
                    kind.into(),
                    position,
                    candidate.yaw,
                    0,
                    MonsterLifecycle::Wildlife {
                        cell: candidate.cell,
                    },
                    None,
                    false,
                )
                .await;
            }
        }
    }

    async fn wildlife_at(&self, site: &Site) -> Option<(&'static str, Position)> {
        let Position { x, z, .. } = site.point;
        let cover = self.splat_sampler.ground_cover_at(x, z).await.ok()?;
        let can_be_crocodile = site.roll < 0.8 && z.abs() <= 9000.0;
        if !suitable_ground(cover.slot, can_be_crocodile) {
            return None;
        }
        let (y, depth) = self.ground_and_depth_at(x, z).await?;
        let lowland = can_be_crocodile && y <= 75.0;
        if depth > -0.08 || (cover.slot != PAL_GROUND && !lowland) {
            return None;
        }
        let tree_sq = self
            .tree_sampler
            .nearest_sq(&self.terrain_io, x, z)
            .await
            .ok()?;
        if tree_sq < 2.4_f32.powi(2) {
            return None;
        }
        let p = Position { x, y, z };
        let bank = lowland && self.near_water(&p).await;
        let kind = species(site.roll, cover, tree_sq < 81.0 || y > 90.0, bank)?;
        if kind == "wolf" && tree_sq < 3.55_f32.powi(2) {
            return None;
        }
        let radius = match kind {
            "crocodile" => 2.0,
            "bear" => 1.4,
            "doe" | "stag" | "boar" => 1.1,
            _ => 0.85,
        };
        let slope = if kind == "wolf" { 0.25 } else { 0.18 };
        let (dx, dz) = site.yaw.sin_cos();
        let mut samples = [(p, radius); 5];
        for (probe, step) in samples[1..].iter_mut().zip([-2.0, -1.0, 1.0, 2.0]) {
            let u = wrap_world_x(x + step * dx);
            let v = z + step * dz;
            let (ground, depth) = self.ground_and_depth_at(u, v).await?;
            if depth > -0.08 || (ground - y).abs() > slope {
                return None;
            }
            let slot = self.splat_sampler.dominant_at(u, v).await.ok()?;
            if !suitable_ground(slot, kind == "crocodile") {
                return None;
            }
            *probe = (
                Position {
                    x: u,
                    y: ground,
                    z: v,
                },
                0.65,
            );
        }
        let cache = self.passability_read();
        for entry in cache.values() {
            if entry.max_x < x - 3.0
                || entry.min_x > x + 3.0
                || entry.max_z < z - 3.0
                || entry.min_z > z + 3.0
            {
                continue;
            }
            if samples.iter().any(|(at, r)| {
                entry.contains_building_floor(at.x, at.z, 0)
                    || pathfinding::is_circle_blocked_by_passability(
                        [entry],
                        at.x,
                        at.z,
                        *r,
                        0,
                        Some(at.y),
                    )
            }) {
                return None;
            }
        }
        Some((kind, p))
    }

    async fn near_water(&self, p: &Position) -> bool {
        for i in 0..8 {
            let (dx, dz) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let sample = self
                .ground_and_depth_at(wrap_world_x(p.x + 6.0 * dx), p.z + 6.0 * dz)
                .await;
            if sample.is_some_and(|(bed, depth)| depth > 0.05 && (p.y - bed - depth).abs() < 1.5) {
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_state::tests::{make_flat_world_game_state, make_player, pid};
    use crate::types::MonsterState;

    #[test]
    fn habitats_keep_the_field_distribution() {
        let grass = GroundCover {
            slot: PAL_GROUND,
            tall_grass: false,
        };
        let tall = GroundCover {
            tall_grass: true,
            ..grass
        };
        let sand = GroundCover {
            slot: PAL_SAND,
            ..grass
        };
        assert_eq!(species(0.1, grass, false, false), Some("rabbit"));
        assert_eq!(species(0.1, tall, false, false), Some("fox"));
        assert_eq!(species(0.92, grass, false, false), Some("wolf"));
        assert_eq!(species(0.1, grass, true, false), Some("bear"));
        assert_eq!(species(0.45, grass, true, false), Some("wolf"));
        assert_eq!(species(0.6, grass, true, false), Some("fox"));
        assert_eq!(species(0.2, grass, true, false), Some("boar"));
        for forest in [false, true] {
            assert_eq!(species(0.75, grass, forest, false), Some("doe"));
            assert_eq!(species(0.86, tall, forest, false), Some("stag"));
            assert_eq!(species(0.75, grass, forest, true), Some("crocodile"));
        }
        assert_eq!(species(0.7, sand, false, true), Some("crocodile"));
        assert_eq!(species(0.7, sand, false, false), None);
        let first = site(0, 0).unwrap();
        let wrapped = site(2048, 0).unwrap();
        assert_eq!(first.point, wrapped.point);
        assert_eq!(first.cell, wrapped.cell);
    }

    #[tokio::test]
    async fn players_share_sites_until_the_last_viewer_leaves() {
        let mut game = make_flat_world_game_state("wildlife_sites");
        game.wildlife_enabled = true;
        game.add_player(make_player("alice", 0.0, 0.0)).await;
        game.add_player(make_player("bob", 0.0, 0.0)).await;
        let alice = pid("alice");
        let bob = pid("bob");
        let (_first, _second) = tokio::join!(
            game.register_connection_channel(&alice),
            game.register_connection_channel(&bob)
        );
        let count = {
            let monsters = game.monsters.read().await;
            assert!(!monsters.is_empty());
            assert_eq!(monsters.len(), monsters.wildlife_cells.len());
            let interest = game.interest_lock();
            for monster in monsters.values() {
                let key = format!("monster:{}", monster.id);
                assert!(interest.watches_subject(alice, &key));
                assert!(interest.watches_subject(bob, &key));
            }
            assert!(
                monsters.len() <= crate::world_config::world_config().max_nearby_monsters as usize
            );
            assert!(monsters.values().all(|m| matches!(
                m.monster_type.as_str(),
                "rabbit" | "fox" | "wolf" | "doe" | "stag"
            )));
            monsters.len()
        };
        game.remove_player(&alice).await;
        assert_eq!(game.monsters.read().await.len(), count);
        game.remove_player(&bob).await;
        assert!(game.monsters.read().await.wildlife_cells.is_empty());
    }

    #[tokio::test]
    async fn tree_and_grass_edits_change_the_habitat() {
        use onlinerpg_shared::tree_format::TREE_V1_MAGIC;
        let game = make_flat_world_game_state("wildlife_cover");
        let site = Site {
            cell: (0, 0),
            point: Position {
                x: 0.0,
                y: 5.0,
                z: 0.0,
            },
            roll: 0.1,
            yaw: 0.0,
        };
        assert_eq!(game.wildlife_at(&site).await.unwrap().0, "rabbit");
        let mut trees = TREE_V1_MAGIC.to_le_bytes().to_vec();
        trees.extend(1u32.to_le_bytes());
        trees.extend(0u32.to_le_bytes());
        trees.extend(38_000u16.to_le_bytes());
        trees.extend(32_768u16.to_le_bytes());
        trees.extend([0, 0]);
        game.terrain_io.write_trees(0, 0, &trees).await.unwrap();
        game.tree_sampler.invalidate_tile(0, 0).await;
        assert_eq!(game.wildlife_at(&site).await.unwrap().0, "bear");
        trees[12..14].copy_from_slice(&32_768u16.to_le_bytes());
        game.terrain_io.write_trees(0, 0, &trees).await.unwrap();
        game.tree_sampler.invalidate_tile(0, 0).await;
        assert!(game.wildlife_at(&site).await.is_none());
        let open = Site {
            point: Position {
                x: 15.0,
                ..site.point
            },
            ..site
        };
        game.splat_sampler
            .update_tile(0, 0, &[0, 0, 0, 245].repeat(64 * 64))
            .await;
        assert_eq!(game.wildlife_at(&open).await.unwrap().0, "fox");
    }

    #[tokio::test]
    async fn a_stag_flees_until_hit_then_strikes_and_retreats() {
        let game = make_flat_world_game_state("stag_counter");
        let player = make_player("hunter", 0.0, 0.0);
        let id = player.id;
        game.add_player(player).await;
        let stag = game
            .spawn_monster(
                "stag".into(),
                Position {
                    x: 3.0,
                    y: 5.0,
                    z: 0.0,
                },
                std::f32::consts::FRAC_PI_2,
                0,
                MonsterLifecycle::Wildlife { cell: (0, 0) },
                None,
                false,
            )
            .await
            .unwrap();
        game.tick_monster_ai_by(200.0).await;
        assert_eq!(
            game.brain_state(&stag.id).await,
            Some(onlinerpg_shared::monster_ai::AiState::Flee)
        );
        game.brain_hit(&stag.id, &id, true, 1).await;
        for _ in 0..24 {
            game.tick_monster_ai_by(200.0).await;
        }
        let monsters = game.monsters.read().await;
        let end = &monsters[&stag.id];
        assert!(end.last_attack_at > 0);
        assert!(end.position.x >= 9.0);
    }

    #[tokio::test]
    async fn server_drives_prey_and_predators() {
        for kind in [
            "rabbit",
            "doe",
            "stag",
            "boar",
            "fox",
            "wolf",
            "bear",
            "crocodile",
        ] {
            let game = make_flat_world_game_state(kind);
            game.add_player(make_player("player", 0.0, 0.0)).await;
            let monster = game
                .spawn_monster(
                    kind.into(),
                    Position {
                        x: 3.0,
                        y: 5.0,
                        z: 0.0,
                    },
                    0.0,
                    0,
                    MonsterLifecycle::Wildlife { cell: (0, 0) },
                    None,
                    false,
                )
                .await
                .unwrap();
            let mut attacked = false;
            for _ in 0..15 {
                game.tick_monster_ai_by(200.0).await;
                if game.monsters.read().await[&monster.id].state == MonsterState::Attack {
                    attacked = true;
                    break;
                }
            }
            if matches!(kind, "rabbit" | "doe" | "stag") {
                assert!(!attacked);
                assert!(game.monsters.read().await[&monster.id].position.x > 3.0);
            } else {
                assert!(attacked, "{kind} did not attack");
            }
        }
    }
}
