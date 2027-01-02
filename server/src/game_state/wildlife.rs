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
use rand::seq::SliceRandom;
use std::f32::consts::{FRAC_PI_4, TAU};

pub(super) const MAX_GROUP_SIZE: usize = 5;
const SOLO_CHANCE: f64 = 0.15;
const SITE_RADIUS: f32 = 8.0;
const FOLLOW_DISTANCE: f32 = 2.4;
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

struct SpawnPlan {
    leader: &'static str,
    follower: &'static str,
    minimum: usize,
    count: usize,
    slots: [u8; 8],
}

fn spawn_plan(kind: &'static str, rng: &mut impl rand::Rng) -> SpawnPlan {
    let (leader, follower, minimum) = match kind {
        "wolf" => ("wolf", "wolf", 3),
        "stag" | "doe" => ("stag", "doe", 2),
        _ => (kind, kind, 1),
    };
    let mut slots = [0, 1, 2, 3, 4, 5, 6, 7];
    if minimum == 1 || rng.gen_bool(SOLO_CHANCE) {
        return SpawnPlan {
            leader: kind,
            follower: kind,
            minimum: 1,
            count: 1,
            slots,
        };
    }
    slots.shuffle(rng);
    SpawnPlan {
        leader,
        follower,
        minimum,
        count: rng.gen_range(minimum..=minimum + 2),
        slots,
    }
}

#[derive(Clone, Copy)]
struct Site {
    cell: (i32, i32),
    point: Position,
    roll: f64,
    yaw: f32,
}

impl Site {
    fn offset(&self, angle: f32, distance: f32) -> Position {
        let (dx, dz) = angle.sin_cos();
        Position {
            x: wrap_world_x(self.point.x + dx * distance),
            z: self.point.z + dz * distance,
            ..self.point
        }
    }
}

enum Probe {
    Habitat,
    SameSpecies(&'static str),
    Follower(&'static str),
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
        yaw: rng.next_f64() as f32 * TAU,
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
                    || !self.wildlife_allowed(&p)
                {
                    continue;
                }
                {
                    let monsters = self.monsters.read().await;
                    if monsters.wildlife_cells.contains_key(&candidate.cell) {
                        continue;
                    }
                    if monsters.at_spawn_cap(to, 0) {
                        return;
                    }
                }
                let Some((kind, point)) = self.wildlife_at(&candidate, Probe::Habitat).await else {
                    continue;
                };
                let plan = spawn_plan(kind, &mut rand::thread_rng());
                let anchor = Site { point, ..candidate };
                let placement = self
                    .wildlife_placement(to, anchor, kind, plan.count, Rng::new(rand::random()))
                    .await;
                self.spawn_wildlife_site(to, &placement, &plan).await;
            }
        }
    }

    fn wildlife_allowed(&self, point: &Position) -> bool {
        !crate::land_grades::near_settlement(point.x, point.z, 100.0)
            && !self.in_no_spawn_zone(point)
    }

    async fn wildlife_placement(
        &self,
        viewer: &Position,
        anchor: Site,
        kind: &'static str,
        count: usize,
        mut rng: Rng,
    ) -> Site {
        let radius = if count == 1 {
            SITE_RADIUS
        } else {
            SITE_RADIUS - FOLLOW_DISTANCE
        };
        let min_distance_sq = anchor.point.dist_xz_sq(viewer).min((RADIUS - STEP).powi(2));
        let range = min_distance_sq..=EVENT_DELIVERY_RADIUS.powi(2);
        let angle = rng.next_f64() as f32 * TAU;
        for i in 0..3 {
            let distance = radius * (rng.next_f64() as f32).sqrt();
            let point = anchor.offset(angle + i as f32 * TAU / 3.0, distance);
            if !range.contains(&point.dist_xz_sq(viewer)) || !self.wildlife_allowed(&point) {
                continue;
            }
            let probe = Site {
                point,
                yaw: rng.next_f64() as f32 * TAU,
                ..anchor
            };
            if let Some((_, point)) = self.wildlife_at(&probe, Probe::SameSpecies(kind)).await {
                return Site { point, ..probe };
            }
        }
        anchor
    }

    async fn spawn_wildlife_site(&self, viewer: &Position, site: &Site, plan: &SpawnPlan) {
        let position = site.point;
        let mut positions = [position; MAX_GROUP_SIZE];
        let mut count = 1;
        for slot in plan.slots {
            if count == plan.count {
                break;
            }
            let point = site.offset(site.yaw + slot as f32 * FRAC_PI_4, FOLLOW_DISTANCE);
            if point.dist_xz_sq(viewer) > EVENT_DELIVERY_RADIUS.powi(2)
                || !self.wildlife_allowed(&point)
            {
                continue;
            }
            let probe = Site { point, ..*site };
            if let Some((_, at)) = self
                .wildlife_at(&probe, Probe::Follower(plan.follower))
                .await
            {
                positions[count] = at;
                count += 1;
            }
        }
        if count < plan.minimum {
            return;
        }
        let positions = &positions[..count];
        let mut monsters = self.monsters.write().await;
        if monsters.wildlife_cells.contains_key(&site.cell)
            || !monsters.can_spawn(viewer, 0, count)
            || positions.iter().any(|at| {
                !monsters.can_spawn(at, 0, count)
                    || monsters.alive_within(at, 0, 1.5).next().is_some()
            })
        {
            return;
        }
        let lifecycle = MonsterLifecycle::Wildlife { cell: site.cell };
        for (index, &at) in positions.iter().enumerate() {
            let animal = if index == 0 {
                plan.leader
            } else {
                plan.follower
            };
            let mut monster = self.new_monster(
                monsters.next_id(),
                animal.into(),
                at,
                site.yaw,
                lifecycle,
                None,
            );
            if index == 0 && count > 1 && animal == "wolf" {
                monster.scale = Some(1.15);
            }
            monsters.insert(monster.id.clone(), monster.clone());
            self.publish_spawn(monster, monsters.len());
        }
    }

    async fn wildlife_at(&self, site: &Site, probe: Probe) -> Option<(&'static str, Position)> {
        let Position { x, z, .. } = site.point;
        let cover = self.splat_sampler.ground_cover_at(x, z).await.ok()?;
        let can_be_crocodile =
            !matches!(probe, Probe::Follower(_)) && site.roll < 0.8 && z.abs() <= 9000.0;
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
        let kind = match probe {
            Probe::Follower(kind) => kind,
            _ => species(site.roll, cover, tree_sq < 81.0 || y > 90.0, bank)?,
        };
        if matches!(probe, Probe::SameSpecies(expected) if expected != kind) {
            return None;
        }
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
            let (dx, dz) = (i as f32 * FRAC_PI_4).sin_cos();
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
    use crate::game_state::tests::RegisterDirectChannel;
    use crate::game_state::tests::{drain, make_flat_world_game_state, make_player, pid};
    use crate::types::{MonsterState, ServerMessage};
    use onlinerpg_shared::monster_ai::AiState;
    use rand::{rngs::StdRng, SeedableRng};
    use std::collections::HashSet;

    fn group_site(kind: &'static str, size: usize) -> (Site, SpawnPlan) {
        let mut rng = StdRng::seed_from_u64(42);
        let mut plan = (0..100)
            .map(|_| spawn_plan(kind, &mut rng))
            .find(|plan| plan.count == size)
            .unwrap();
        plan.slots = [0, 4, 2, 6, 1, 5, 3, 7];
        let site = Site {
            cell: (0, 0),
            point: Position {
                x: 0.0,
                y: 5.0,
                z: 0.0,
            },
            roll: 0.0,
            yaw: 0.0,
        };
        (site, plan)
    }

    async fn spawn_group(game: &GameState, kind: &'static str, size: usize) -> Vec<String> {
        let (site, plan) = group_site(kind, size);
        game.spawn_wildlife_site(&site.point, &site, &plan).await;
        let monsters = game.monsters.read().await;
        let ids = &monsters.wildlife_cells[&site.cell];
        assert_eq!(ids.len(), size);
        for (index, id) in ids.iter().enumerate() {
            let monster = &monsters[id];
            let expected = match (kind, size, index) {
                ("wolf", _, _) | (_, 1, _) => kind,
                (_, _, 0) => "stag",
                _ => "doe",
            };
            assert_eq!(monster.monster_type, expected);
            assert_eq!(
                monster.scale.is_some(),
                kind == "wolf" && size > 1 && index == 0
            );
            for other in &ids[..index] {
                assert!(monster.position.dist_xz_sq(&monsters[other].position) > 1.5 * 1.5);
            }
        }
        ids.clone()
    }

    #[test]
    fn group_rolls_keep_solitary_encounters_rare() {
        for kind in ["wolf", "stag", "doe"] {
            let mut counts = [0; 6];
            let mut rng = StdRng::seed_from_u64(42);
            for _ in 0..10000 {
                counts[spawn_plan(kind, &mut rng).count] += 1;
            }
            assert!((1400..1600).contains(&counts[1]), "{counts:?}");
            let low = if kind == "wolf" { 3 } else { 2 };
            assert!(counts[low..low + 3].iter().all(|n| *n > 2500));
            assert_eq!(
                counts[1] + counts[low..low + 3].iter().sum::<usize>(),
                10000
            );
        }
    }

    #[tokio::test]
    async fn returning_to_a_wolf_site_varies_the_pack_within_its_habitat() {
        let game = make_flat_world_game_state("wildlife_repeat");
        let (mut anchor, _) = group_site("wolf", 3);
        anchor.roll = 0.95;
        let (kind, point) = game.wildlife_at(&anchor, Probe::Habitat).await.unwrap();
        assert_eq!(kind, "wolf");
        anchor.point = point;
        let viewer = Position { z: 28.0, ..point };
        let mut rng = StdRng::seed_from_u64(123);
        let mut sizes = HashSet::new();
        let mut slots = HashSet::new();
        let mut locations = HashSet::new();
        let mut headings = HashSet::new();
        for seed in 0..32 {
            let plan = spawn_plan(kind, &mut rng);
            let placement = game
                .wildlife_placement(&viewer, anchor, kind, plan.count, Rng::new(seed))
                .await;
            assert_eq!(placement.cell, anchor.cell);
            assert!(placement.point.dist_xz_sq(&viewer) >= 25.0 * 25.0);
            locations.insert((placement.point.x.to_bits(), placement.point.z.to_bits()));
            headings.insert(placement.yaw.to_bits());
            game.spawn_wildlife_site(&viewer, &placement, &plan).await;
            let monsters = game.monsters.read().await;
            let ids = monsters.wildlife_cells[&anchor.cell].clone();
            sizes.insert(ids.len());
            if ids.len() > 1 {
                slots.insert(plan.slots[0]);
            }
            for id in &ids {
                let wolf = &monsters[id];
                assert_eq!(wolf.monster_type, "wolf");
                assert!(wolf.position.dist_xz_sq(&point) <= SITE_RADIUS.powi(2));
                assert!(wolf.position.dist_xz_sq(&viewer) <= EVENT_DELIVERY_RADIUS.powi(2));
            }
            drop(monsters);
            game.despawn_monsters(ids).await;
        }
        assert!(locations.len() > 20);
        assert!(headings.len() > 20);
        assert!(sizes.len() > 1);
        assert!(slots.len() > 1);
    }

    #[tokio::test]
    async fn group_registration_is_atomic_and_keeps_the_site_until_last_removal() {
        let game = make_flat_world_game_state("wildlife_groups");
        let (site, plan) = group_site("wolf", 5);
        let spawn = || game.spawn_wildlife_site(&site.point, &site, &plan);
        tokio::join!(spawn(), spawn());
        let members = game.monsters.read().await.wildlife_cells[&site.cell].clone();
        assert_eq!(members.len(), 5);
        let (mut herd, herd_plan) = group_site("doe", 4);
        herd.cell = (1, 0);
        herd.point.x = 12.0;
        game.spawn_wildlife_site(&site.point, &herd, &herd_plan)
            .await;
        assert_eq!(game.monsters.read().await.len(), 5);
        game.despawn_monsters(members[..4].to_vec()).await;
        spawn().await;
        assert_eq!(game.monsters.read().await.len(), 1);
        game.despawn_monsters(members[4..].to_vec()).await;
        spawn().await;
        assert_eq!(game.monsters.read().await.len(), 5);
    }

    #[tokio::test]
    async fn a_partial_view_keeps_the_whole_group_active() {
        let game = make_flat_world_game_state("wildlife_edge");
        game.add_player(make_player("watcher", 0.0, 33.0)).await;
        let wolves = spawn_group(&game, "wolf", 3).await;
        game.tick_monster_despawns().await;
        game.tick_monster_ai_by(200.0).await;
        for id in &wolves {
            assert_eq!(game.brain_state(id).await, Some(AiState::Idle));
        }
        game.remove_player(&pid("watcher")).await;
        assert!(game.monsters.read().await.is_empty());
    }

    #[tokio::test]
    async fn a_pack_howls_once_per_hunt_only_for_nearby_listeners() {
        let game = make_flat_world_game_state("wolf_hunt_howl");
        game.debug_set_time(12, 0);
        let mut hunter = make_player("hunter", 8.0, 0.0);
        hunter.invulnerable = true;
        game.add_player(hunter).await;
        game.add_player(make_player("distant", 80.0, 0.0)).await;
        let mut near = game.register_direct_channel(&pid("hunter")).await;
        let mut far = game.register_direct_channel(&pid("distant")).await;
        let wolves = spawn_group(&game, "wolf", 5).await;
        let leader = game.monsters.read().await[&wolves[0]].position;
        let howls = |messages: Vec<ServerMessage>| {
            messages
                .into_iter()
                .filter_map(|msg| match msg {
                    ServerMessage::WolfHowled {
                        monster_id,
                        position,
                    } => Some((monster_id, position)),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        game.tick_monster_ai_by(200.0).await;
        assert_eq!(howls(drain(&mut near)), [(wolves[0].clone(), leader)]);
        for _ in 0..12 {
            game.tick_monster_ai_by(200.0).await;
        }
        assert!(howls(drain(&mut near)).is_empty());
        game.players
            .write()
            .await
            .get_mut(&pid("hunter"))
            .unwrap()
            .invisible = true;
        game.tick_monster_ai_by(200.0).await;
        game.players
            .write()
            .await
            .get_mut(&pid("hunter"))
            .unwrap()
            .invisible = false;
        game.tick_monster_ai_by(200.0).await;
        assert_eq!(howls(drain(&mut near)).len(), 1);
        assert!(howls(drain(&mut far)).is_empty());
    }

    #[tokio::test]
    async fn wolves_pick_one_player_and_surround_them() {
        for size in 3..=5 {
            let game = make_flat_world_game_state("wildlife_pack");
            let mut hunter = make_player("hunter", 8.0, 0.0);
            hunter.max_health = 1000;
            hunter.health = hunter.max_health;
            game.add_player(hunter).await;
            game.add_player(make_player("other", 0.0, -10.6)).await;
            let wolves = spawn_group(&game, "wolf", size).await;
            game.tick_monster_ai_by(200.0).await;
            for id in &wolves {
                assert_eq!(game.brain_target(id).await, Some(pid("hunter")));
            }
            for _ in 0..28 {
                game.tick_monster_ai_by(200.0).await;
            }
            let monsters = game.monsters.read().await;
            let mut angles = Vec::new();
            for id in &wolves {
                let wolf = &monsters[id];
                assert!(wolf.last_attack_at > 0, "size {size} {wolf:?}");
                angles.push((wolf.position.x - 8.0).atan2(wolf.position.z));
            }
            angles.sort_by(f32::total_cmp);
            angles.push(angles[0] + std::f32::consts::TAU);
            assert!(
                angles
                    .windows(2)
                    .all(|a| a[1] - a[0] < std::f32::consts::PI),
                "{angles:?}"
            );
            drop(monsters);
            game.players
                .write()
                .await
                .get_mut(&pid("hunter"))
                .unwrap()
                .invisible = true;
            game.tick_monster_ai_by(200.0).await;
            for id in &wolves {
                assert_eq!(game.brain_target(id).await, Some(pid("other")));
            }
        }
    }

    #[tokio::test]
    async fn herd_defends_a_doe_even_on_a_lethal_first_hit() {
        use crate::game_state::combat::StruckMonster;
        for (distance, damage) in [(5.0, 1), (14.0, 1000)] {
            let game = make_flat_world_game_state("wildlife_herd");
            game.add_player(make_player("hunter", distance, 0.0)).await;
            let deer = spawn_group(&game, "doe", 4).await;
            let doe = game.monsters.read().await[&deer[1]].clone();
            let target = StruckMonster {
                monster_id: &doe.id,
                monster_type: &doe.monster_type,
                position: doe.position,
                floor_level: 0,
                level_override: None,
            };
            assert!(
                game.damage_monster(
                    &pid("hunter"),
                    "hunter",
                    target,
                    damage,
                    std::time::Duration::ZERO,
                    None
                )
                .await
            );
            game.tick_monster_ai_by(200.0).await;
            assert_eq!(game.brain_state(&deer[0]).await, Some(AiState::Chase));
            for id in &deer[2..] {
                assert_eq!(
                    game.brain_state(id).await,
                    Some(AiState::Flee),
                    "range {distance}"
                );
            }
            for _ in 0..18 {
                game.tick_monster_ai_by(200.0).await;
            }
            assert!(game.monsters.read().await[&deer[0]].last_attack_at > 0);
        }
    }

    #[tokio::test]
    async fn followers_keep_formation_when_the_leader_moves() {
        for kind in ["wolf", "stag"] {
            let game = make_flat_world_game_state("wildlife_walk");
            let mut observer = make_player("observer", 0.0, 0.0);
            observer.invisible = true;
            game.add_player(observer).await;
            let ids = spawn_group(&game, kind, 4).await;
            let original: Vec<_> = {
                let monsters = game.monsters.read().await;
                ids.iter().map(|id| monsters[id].position).collect()
            };
            let mut moved = false;
            for _ in 0..150 {
                game.tick_monster_ai_by(200.0).await;
                let leader = game.brain_position_now(&ids[0]).await.unwrap();
                if leader.dist_xz_sq(&original[0]) < 1.5 * 1.5 {
                    continue;
                }
                for (i, id) in ids.iter().enumerate().skip(1) {
                    let follower = game.brain_position_now(id).await.unwrap();
                    let expected = Position {
                        x: leader.x + original[i].x,
                        z: leader.z + original[i].z,
                        ..leader
                    };
                    assert!(
                        follower.dist_xz_sq(&expected) < 1.2 * 1.2,
                        "{kind} {follower:?} {expected:?}"
                    );
                }
                moved = true;
                break;
            }
            assert!(moved);
        }
    }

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
            assert_eq!(
                monsters.len(),
                monsters
                    .wildlife_cells
                    .values()
                    .map(Vec::len)
                    .sum::<usize>()
            );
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
        assert_eq!(
            game.wildlife_at(&site, Probe::Habitat).await.unwrap().0,
            "rabbit"
        );
        assert!(game
            .wildlife_at(&site, Probe::SameSpecies("bear"))
            .await
            .is_none());
        let mut trees = TREE_V1_MAGIC.to_le_bytes().to_vec();
        trees.extend(1u32.to_le_bytes());
        trees.extend(0u32.to_le_bytes());
        trees.extend(38_000u16.to_le_bytes());
        trees.extend(32_768u16.to_le_bytes());
        trees.extend([0, 0]);
        game.terrain_io.write_trees(0, 0, &trees).await.unwrap();
        game.tree_sampler.invalidate_tile(0, 0).await;
        assert_eq!(
            game.wildlife_at(&site, Probe::Habitat).await.unwrap().0,
            "bear"
        );
        trees[12..14].copy_from_slice(&32_768u16.to_le_bytes());
        game.terrain_io.write_trees(0, 0, &trees).await.unwrap();
        game.tree_sampler.invalidate_tile(0, 0).await;
        assert!(game.wildlife_at(&site, Probe::Habitat).await.is_none());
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
        assert_eq!(
            game.wildlife_at(&open, Probe::Habitat).await.unwrap().0,
            "fox"
        );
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
