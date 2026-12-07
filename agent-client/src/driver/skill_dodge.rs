use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use std::sync::Arc;
use std::time::Duration;

use onlinerpg_shared::monster_ai::{skill_by_id, MonsterSkillId, SkillArea, REACH_SLACK};
use onlinerpg_shared::monster_body::reach_point;
use onlinerpg_shared::occupancy::{cell_center, cell_of, Cell};
use onlinerpg_shared::{pathfinding, ClientMessage, Position, MAX_MOVE_TARGET_DISTANCE};
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::combat::walk_to_point;
use crate::state::{ActiveMonsterSkill, SharedState};

const DODGE_ARRIVE_RANGE: f32 = 0.75;
const DODGE_PATH_MAX_NODES: usize = 256;
const MAX_AWAY_STEP: f32 = MAX_MOVE_TARGET_DISTANCE - 1.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SkillReaction {
    /// Step behind the caster (opposite its facing).
    Behind,
    /// Step in front of the caster (its facing direction).
    Front,
    /// Step 90 degrees to the caster's closer flank.
    Side,
    /// Move straight away from the caster past the skill's range.
    Away,
    /// Step off all marked ground circles.
    OffSpots,
    /// Duck behind the nearest wall or pillar blocking sight of the caster.
    Cover,
    /// Stop attacking and turn to face the caster (e.g. mirror shield reflect).
    Face,
    /// Stop attacking and return immediately so you can decide the next move.
    Stop,
}

impl SkillReaction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Behind => "behind",
            Self::Front => "front",
            Self::Side => "side",
            Self::Away => "away",
            Self::OffSpots => "off_spots",
            Self::Cover => "cover",
            Self::Face => "face",
            Self::Stop => "stop",
        }
    }
}

pub type SkillReactions = HashMap<MonsterSkillId, SkillReaction>;

pub fn parse_skill_reactions(
    raw: &HashMap<String, SkillReaction>,
) -> Result<SkillReactions, String> {
    let mut parsed = HashMap::with_capacity(raw.len());
    for (name, &reaction) in raw {
        let Some(skill) = MonsterSkillId::parse(name) else {
            let valid: Vec<_> = MonsterSkillId::ALL.iter().map(|id| id.as_str()).collect();
            return Err(format!(
                "unknown boss skill '{name}' in on_skill (wildcards are not supported); \
                 name a skill from [MonsterSkill]: {}",
                valid.join(", ")
            ));
        };
        parsed.insert(skill, reaction);
    }
    Ok(parsed)
}

fn caster_facing(cast: &ActiveMonsterSkill) -> f32 {
    if skill_by_id(cast.skill).rear {
        cast.rotation + PI
    } else {
        cast.rotation
    }
}

pub fn skill_threatens_player(s: &SharedState, cast: &ActiveMonsterSkill) -> bool {
    let Some(me) = s.self_player.as_ref().filter(|p| p.health > 0) else {
        return false;
    };
    if cast.floor_level != s.self_floor_level {
        return false;
    }
    let def = skill_by_id(cast.skill);

    match def.area {
        SkillArea::Spots => !cast.spots.is_empty() && def.spots_contain(&cast.spots, &me.position),
        SkillArea::Zone { radius } => {
            let body = crate::monster_defs::body_footprint(&cast.monster_type);
            let reach_origin = reach_point(body, cast.origin, caster_facing(cast), &me.position);
            reach_origin.dist_xz_sq(&me.position) <= (radius + 0.5).powi(2)
        }
        SkillArea::Fan { .. } => {
            if !cast.spots.is_empty() && def.spots_contain(&cast.spots, &me.position) {
                return true;
            }
            if !def.fan_contains(&cast.origin, cast.rotation, &me.position) {
                return false;
            }
            let body = crate::monster_defs::body_footprint(&cast.monster_type);
            let reach_origin = reach_point(body, cast.origin, caster_facing(cast), &me.position);
            let floor = s.passability_floor();
            let world = s.world_cache.read().unwrap();
            !pathfinding::attack_line_blocked(
                world.passability_cache(),
                reach_origin.x,
                reach_origin.z,
                me.position.x,
                me.position.z,
                floor,
            )
        }
    }
}

pub fn next_threatening_skill(
    s: &SharedState,
    target: &str,
    on_skill: &SkillReactions,
    handled_casts: &HashSet<u64>,
) -> Option<(ActiveMonsterSkill, SkillReaction)> {
    if on_skill.is_empty() {
        return None;
    }
    let check = |cast: &ActiveMonsterSkill| -> Option<(ActiveMonsterSkill, SkillReaction)> {
        if handled_casts.contains(&cast.cast_id) {
            return None;
        }
        let &reaction = on_skill.get(&cast.skill)?;
        skill_threatens_player(s, cast).then(|| (cast.clone(), reaction))
    };
    s.active_monster_skill_for(target)
        .and_then(check)
        .or_else(|| {
            s.active_monster_skills_on_floor()
                .filter(|cast| cast.monster_id != target)
                .find_map(check)
        })
}

fn cell_reachable(
    cache: &pathfinding::PassabilityCache,
    from: Position,
    cx: f32,
    cz: f32,
    floor: u8,
) -> bool {
    if pathfinding::is_cell_sealed(cache, cx, cz, floor, None) {
        return false;
    }
    if !pathfinding::is_movement_blocked(cache, from.x, from.z, cx, cz, floor, None) {
        return true;
    }
    pathfinding::find_path(
        from.x,
        from.z,
        floor,
        cx,
        cz,
        floor,
        cache,
        DODGE_PATH_MAX_NODES,
    )
    .found
}

fn spot_safe(cast: &ActiveMonsterSkill, pt: Position) -> bool {
    if cast.spots.is_empty() {
        return true;
    }
    let def = skill_by_id(cast.skill);
    let safe_r = def.spot_reach().max(cast.spot_radius + REACH_SLACK) + 0.6;
    let safe_sq = safe_r * safe_r;
    cast.spots.iter().all(|spot| spot.dist_xz_sq(&pt) > safe_sq)
}

struct DodgeCtx<'a> {
    cache: &'a pathfinding::PassabilityCache,
    me: Position,
    floor: u8,
}

impl<'a> DodgeCtx<'a> {
    fn consider(
        &self,
        seen: &mut HashSet<Cell>,
        best: &mut Option<(f32, Position)>,
        x: f32,
        z: f32,
        check: &impl Fn(Position) -> bool,
    ) {
        if !x.is_finite() || !z.is_finite() {
            return;
        }
        let cell = cell_of(x, z);
        if !seen.insert(cell) {
            return;
        }
        let (cx, cz) = cell_center(cell);
        let pt = Position {
            x: cx,
            y: self.me.y,
            z: cz,
        };
        let travel = self.me.dist_xz_sq(&pt);
        if best.as_ref().is_some_and(|(d, _)| travel >= *d) {
            return;
        }
        if !check(pt) || !cell_reachable(self.cache, self.me, cx, cz, self.floor) {
            return;
        }
        *best = Some((travel, pt));
    }

    fn pick_directional(
        &self,
        origin: Position,
        base_dir: f32,
        distances: &[f32],
        angle_offsets_deg: &[f32],
        check: impl Fn(Position) -> bool,
    ) -> Option<Position> {
        let mut seen = HashSet::new();
        let mut best = None;
        for &deg in angle_offsets_deg {
            let (sin, cos) = (base_dir + deg.to_radians()).sin_cos();
            for &dist in distances {
                self.consider(
                    &mut seen,
                    &mut best,
                    origin.x + sin * dist,
                    origin.z + cos * dist,
                    &check,
                );
            }
            if best.is_some() {
                break;
            }
        }
        best.map(|(_, pos)| pos)
    }

    fn pick_ring(&self, max_ring: u32, check: impl Fn(Position) -> bool) -> Option<Position> {
        let mut seen = HashSet::new();
        let mut best = None;
        for ring in 1..=max_ring {
            let r = ring as f32;
            for step in 0..16 {
                let (sin, cos) = (step as f32 * TAU / 16.0).sin_cos();
                self.consider(
                    &mut seen,
                    &mut best,
                    self.me.x + sin * r,
                    self.me.z + cos * r,
                    &check,
                );
            }
            if best.is_some() {
                break;
            }
        }
        best.map(|(_, pos)| pos)
    }
}

fn plan_dodge_destination(
    me: Position,
    floor: u8,
    cache: &pathfinding::PassabilityCache,
    cast: &ActiveMonsterSkill,
    reaction: SkillReaction,
) -> Option<Position> {
    let ctx = DodgeCtx { cache, me, floor };
    let def = skill_by_id(cast.skill);
    let body = crate::monster_defs::body_footprint(&cast.monster_type);
    let body_r = body.map_or(0.0, |b| b.reach_radius());
    let facing = caster_facing(cast);

    match reaction {
        SkillReaction::Behind | SkillReaction::Front => {
            let dir = if reaction == SkillReaction::Behind {
                facing + PI
            } else {
                facing
            };
            let distances = [body_r + 1.8, body_r + 2.5, body_r + 3.4, body_r + 4.2];
            let offsets = [0.0, 20.0, -20.0, 38.0, -38.0];
            ctx.pick_directional(cast.origin, dir, &distances, &offsets, |pt| {
                spot_safe(cast, pt)
            })
            .or_else(|| {
                (!cast.spots.is_empty()).then(|| {
                    ctx.pick_directional(cast.origin, dir, &distances, &offsets, |_| true)
                })?
            })
        }
        SkillReaction::Side => {
            let left = facing - FRAC_PI_2;
            let right = facing + FRAC_PI_2;
            let sides = match cast.origin.bearing_xz_to(&me) {
                Some(b)
                    if onlinerpg_shared::mount_movement::angle_delta(b, left).abs()
                        <= onlinerpg_shared::mount_movement::angle_delta(b, right).abs() =>
                {
                    [left, right]
                }
                _ => [right, left],
            };
            let distances = [body_r + 2.2, body_r + 3.0, body_r + 4.0];
            let offsets = [0.0, 15.0, -15.0, 30.0, -30.0];
            let pick = |avoid_spots: bool| {
                sides.into_iter().find_map(|side| {
                    ctx.pick_directional(cast.origin, side, &distances, &offsets, |pt| {
                        !avoid_spots || spot_safe(cast, pt)
                    })
                })
            };
            pick(true).or_else(|| (!cast.spots.is_empty()).then(|| pick(false))?)
        }
        SkillReaction::Away => {
            let dir = cast.origin.bearing_xz_to(&me).unwrap_or(facing + PI);
            let target_r =
                (cast.range + body_r + 1.5).min(me.dist_xz_sq(&cast.origin).sqrt() + MAX_AWAY_STEP);
            let distances = [target_r, target_r + 1.0, (target_r - 0.8).max(body_r + 1.5)];
            let offsets = [0.0, 20.0, -20.0, 40.0, -40.0, 60.0, -60.0];
            let max_step_sq = MAX_AWAY_STEP.powi(2);
            let within_step = |pt: Position| me.dist_xz_sq(&pt) <= max_step_sq;
            ctx.pick_directional(cast.origin, dir, &distances, &offsets, |pt| {
                within_step(pt) && spot_safe(cast, pt)
            })
            .or_else(|| {
                (!cast.spots.is_empty()).then(|| {
                    ctx.pick_directional(cast.origin, dir, &distances, &offsets, within_step)
                })?
            })
        }
        SkillReaction::OffSpots => {
            if cast.spots.is_empty() {
                return None;
            }
            let search = |avoid_fan: bool| {
                ctx.pick_ring(8, |pt| {
                    spot_safe(cast, pt)
                        && (!avoid_fan || !def.fan_contains(&cast.origin, cast.rotation, &pt))
                })
            };
            let avoid_fan = matches!(def.area, SkillArea::Fan { .. });
            search(avoid_fan).or_else(|| avoid_fan.then(|| search(false))?)
        }
        SkillReaction::Cover => ctx.pick_ring(10, |pt| {
            let reach_origin = reach_point(body, cast.origin, facing, &pt);
            pathfinding::attack_line_blocked(
                cache,
                reach_origin.x,
                reach_origin.z,
                pt.x,
                pt.z,
                floor,
            )
        }),
        SkillReaction::Face | SkillReaction::Stop => None,
    }
}

pub enum SkillReactionOutcome {
    Handled,
    Stop(String),
}

pub fn combat_stop_reason(s: &SharedState, retreat_hp_percent: u32) -> Option<&'static str> {
    match &s.self_player {
        None => Some("You are no longer in the world."),
        Some(me) if me.health == 0 => Some("You are defeated."),
        Some(me) if me.petrified => Some("You are turned to stone; the attack stopped."),
        Some(me) if me.health * 100 < me.max_health * retreat_hp_percent => {
            Some("Your health is below the retreat threshold; the attack stopped.")
        }
        Some(_) => None,
    }
}

async fn wait_out_cast(
    state: &Arc<Mutex<SharedState>>,
    cast_id: u64,
    settle_at: Instant,
    retreat_hp_percent: u32,
    deadline: Instant,
) -> SkillReactionOutcome {
    let combat_notify = state.lock().await.combat_notify.clone();
    loop {
        let now = Instant::now();
        {
            let mut s = state.lock().await;
            if let Some(reason) = combat_stop_reason(&s, retreat_hp_percent) {
                let _ = s.stop_auto_attack().await;
                return SkillReactionOutcome::Stop(reason.to_string());
            }
            if s.active_monster_skill(cast_id).is_none() || now >= settle_at {
                return SkillReactionOutcome::Handled;
            }
        }
        if now >= deadline {
            return SkillReactionOutcome::Handled;
        }
        let wait = settle_at
            .min(deadline)
            .saturating_duration_since(now)
            .min(Duration::from_millis(250));
        tokio::select! {
            _ = combat_notify.notified() => {},
            _ = tokio::time::sleep(wait) => {},
        }
    }
}

pub async fn execute_skill_reaction(
    state: &Arc<Mutex<SharedState>>,
    cast: &ActiveMonsterSkill,
    reaction: SkillReaction,
    sprint: Option<bool>,
    retreat_hp_percent: u32,
    deadline: Instant,
) -> SkillReactionOutcome {
    if reaction == SkillReaction::Stop {
        let mut s = state.lock().await;
        let _ = s.stop_auto_attack().await;
        let rem = cast
            .strike_at
            .saturating_duration_since(Instant::now())
            .as_secs_f32();
        return SkillReactionOutcome::Stop(format!(
            "Stopped: {} is winding up {:?} ({rem:.1}s); act now.",
            cast.monster_id, cast.skill
        ));
    }

    if reaction == SkillReaction::Face {
        {
            let mut s = state.lock().await;
            let _ = s.stop_auto_attack().await;
            if let Some(bearing) = s
                .self_player
                .as_ref()
                .and_then(|me| me.position.bearing_xz_to(&cast.origin))
            {
                let _ = s
                    .send_command(ClientMessage::PlayerFace { rotation: bearing })
                    .await;
            }
            let rem = cast
                .strike_at
                .saturating_duration_since(Instant::now())
                .as_secs_f32();
            s.push_agent_event(format!(
                "[SkillDodge] Facing {}'s {:?} ({rem:.1}s).",
                cast.monster_id, cast.skill
            ));
        }
        return wait_out_cast(
            state,
            cast.cast_id,
            cast.settle_at(),
            retreat_hp_percent,
            deadline,
        )
        .await;
    }

    let (me, floor, world_cache) = {
        let mut s = state.lock().await;
        let _ = s.stop_auto_attack().await;
        let Some(me) = s.self_player.as_ref().map(|p| p.position) else {
            return SkillReactionOutcome::Stop("You are no longer in the world.".to_string());
        };
        (me, s.passability_floor(), Arc::clone(&s.world_cache))
    };

    let dest = {
        let world = world_cache.read().unwrap();
        plan_dodge_destination(me, floor, world.passability_cache(), cast, reaction)
    };
    let Some(dest) = dest else {
        return SkillReactionOutcome::Stop(format!(
            "Stopped: could not find a {} spot to dodge {}'s {:?}; act now.",
            reaction.label(),
            cast.monster_id,
            cast.skill
        ));
    };

    state.lock().await.push_agent_event(format!(
        "[SkillDodge] Dodging {}'s {:?} ({}) -> ({:.1}, {:.1}).",
        cast.monster_id,
        cast.skill,
        reaction.label(),
        dest.x,
        dest.z
    ));

    let limit = cast
        .settle_at()
        .min(deadline)
        .saturating_duration_since(Instant::now());
    if !limit.is_zero() {
        let _ = tokio::time::timeout(
            limit,
            walk_to_point(state, dest, cast.floor_level, DODGE_ARRIVE_RANGE, sprint),
        )
        .await;
    }

    wait_out_cast(
        state,
        cast.cast_id,
        cast.settle_at(),
        retreat_hp_percent,
        deadline,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{monster, test_player, test_state as base_test_state};
    use onlinerpg_shared::entity::Monster;
    use onlinerpg_shared::messages::ServerMessage;

    fn test_state(player_pos: Position, m: Monster) -> SharedState {
        let (mut s, _rx) = base_test_state();
        let mut player = test_player(player_pos.x, player_pos.z);
        player.floor_level = m.floor_level;
        player.health = 500;
        player.max_health = 500;
        s.push_event(ServerMessage::JoinSuccess {
            player,
            is_admin: false,
        });
        s.push_event(ServerMessage::MonsterSpawned { monster: m });
        s
    }

    fn boss(id: &str, kind: &str, x: f32, z: f32) -> Monster {
        let mut m = monster(id);
        m.monster_type = kind.into();
        m.position = Position { x, y: 0.0, z };
        m.health = 600;
        m.max_health = 600;
        m.aggressive = true;
        m
    }

    fn plan_for_state(
        s: &SharedState,
        cast: &ActiveMonsterSkill,
        reaction: SkillReaction,
    ) -> Option<Position> {
        let me = s.self_player.as_ref()?.position;
        let world = s.world_cache.read().unwrap();
        plan_dodge_destination(
            me,
            s.passability_floor(),
            world.passability_cache(),
            cast,
            reaction,
        )
    }

    #[test]
    fn parse_skill_reactions_accepts_snake_and_pascal_and_rejects_wildcards() {
        let ok = parse_skill_reactions(&HashMap::from([
            ("rune_slash".into(), SkillReaction::Behind),
            ("StoneGaze".into(), SkillReaction::Face),
        ]))
        .unwrap();
        assert_eq!(
            ok.get(&MonsterSkillId::RuneSlash),
            Some(&SkillReaction::Behind)
        );
        assert_eq!(
            ok.get(&MonsterSkillId::StoneGaze),
            Some(&SkillReaction::Face)
        );

        for bad in ["*", "any", "all"] {
            let err = parse_skill_reactions(&HashMap::from([(bad.into(), SkillReaction::Behind)]))
                .unwrap_err();
            assert!(err.contains("rune_slash"), "{err}");
        }
    }

    #[test]
    fn behind_dodges_rune_slash_while_front_stays_inside_fan() {
        let mut s = test_state(
            Position {
                x: 0.5,
                y: 0.0,
                z: 2.5,
            },
            boss("m1", "barkan", 0.5, 0.5),
        );
        s.push_event(ServerMessage::MonsterSkillStarted {
            monster_id: "m1".into(),
            skill: MonsterSkillId::RuneSlash,
            rotation: 0.0,
            range: 4.0,
            half_angle: std::f32::consts::FRAC_PI_4,
            spots: vec![],
            spot_radius: 0.0,
        });
        let cast = s.active_monster_skills_on_floor().next().unwrap().clone();
        assert!(skill_threatens_player(&s, &cast));

        let behind = plan_for_state(&s, &cast, SkillReaction::Behind).unwrap();
        assert!(behind.z < cast.origin.z, "behind should be -z: {behind:?}");
        assert!(!skill_by_id(cast.skill).fan_contains(&cast.origin, cast.rotation, &behind));

        let front = plan_for_state(&s, &cast, SkillReaction::Front).unwrap();
        assert!(front.z > cast.origin.z, "front should be +z: {front:?}");
        assert!(skill_by_id(cast.skill).fan_contains(&cast.origin, cast.rotation, &front));
    }

    #[test]
    fn front_dodges_rear_tail_sweep_while_behind_walks_into_it() {
        let mut s = test_state(
            Position {
                x: 0.5,
                y: 0.0,
                z: -2.5,
            },
            boss("m2", "medusa", 0.5, 0.5),
        );
        s.push_event(ServerMessage::MonsterSkillStarted {
            monster_id: "m2".into(),
            skill: MonsterSkillId::TailSweep,
            rotation: PI,
            range: 5.0,
            half_angle: std::f32::consts::FRAC_PI_3,
            spots: vec![],
            spot_radius: 0.0,
        });
        let cast = s.active_monster_skills_on_floor().next().unwrap().clone();
        assert!(skill_threatens_player(&s, &cast));

        let front = plan_for_state(&s, &cast, SkillReaction::Front).unwrap();
        assert!(front.z > cast.origin.z, "front of medusa is +z: {front:?}");
        assert!(!skill_by_id(cast.skill).fan_contains(&cast.origin, cast.rotation, &front));

        let behind = plan_for_state(&s, &cast, SkillReaction::Behind).unwrap();
        assert!(behind.z < cast.origin.z, "behind medusa is -z: {behind:?}");
        assert!(skill_by_id(cast.skill).fan_contains(&cast.origin, cast.rotation, &behind));
    }

    #[test]
    fn off_spots_steps_outside_crystal_eruption_marks() {
        let mut s = test_state(
            Position {
                x: 5.5,
                y: 0.0,
                z: 5.5,
            },
            boss("m3", "mine_foreman", 2.5, 5.5),
        );
        s.push_event(ServerMessage::MonsterSkillStarted {
            monster_id: "m3".into(),
            skill: MonsterSkillId::CrystalEruption,
            rotation: 0.0,
            range: 14.0,
            half_angle: PI,
            spots: vec![Position {
                x: 5.5,
                y: 0.0,
                z: 5.5,
            }],
            spot_radius: 2.0,
        });
        let cast = s.active_monster_skills_on_floor().next().unwrap().clone();
        assert!(skill_threatens_player(&s, &cast));

        let safe = plan_for_state(&s, &cast, SkillReaction::OffSpots).unwrap();
        assert!(!skill_by_id(cast.skill).spots_contain(&cast.spots, &safe));
    }

    #[test]
    fn away_leaves_earth_roar_zone() {
        let mut s = test_state(
            Position {
                x: 0.5,
                y: 0.0,
                z: 5.5,
            },
            boss("m4", "terraclash", 0.5, 0.5),
        );
        s.push_event(ServerMessage::MonsterSkillStarted {
            monster_id: "m4".into(),
            skill: MonsterSkillId::EarthRoar,
            rotation: 0.0,
            range: 11.0,
            half_angle: PI,
            spots: vec![],
            spot_radius: 0.0,
        });
        let cast = s.active_monster_skills_on_floor().next().unwrap().clone();
        assert!(skill_threatens_player(&s, &cast));

        let safe = plan_for_state(&s, &cast, SkillReaction::Away).unwrap();
        let body = crate::monster_defs::body_footprint("terraclash");
        let origin = reach_point(body, cast.origin, 0.0, &safe);
        assert!(origin.dist_xz_sq(&safe) > 11.0_f32.powi(2));
    }
}
