use std::sync::Arc;

use tokio::sync::Mutex;
use tracing::{error, info, warn};

use crate::dungeon::ChestKind;
use crate::state::{MoveTarget, MoveTargetError, SharedState};

use super::super::action::{resolve_move_goal, AgentAction, GoalError, MoveBasis};
use super::super::combat::{follow_player, no_ammo_note, walk_chase, walk_to_point, ChaseResult};
use super::super::movement::{execute_move_with, MoveResult};
use super::super::skill_dodge::AutoPotion;
use super::super::walk::{LostReason, StopAfter, WalkOpts, WalkTo};
use super::combat::unreachable_note;
use super::items::{approach_beside, pick_chest, Approach};
use super::{send_or_log, wait_for_answer, TurnCtx};

const FOLLOW_RECHECK: std::time::Duration = std::time::Duration::from_millis(1200);
const FOLLOW_PROGRESS_M: f32 = 1.0;
const SIT_ARRIVE_M: f32 = 1.5;

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    match action {
        AgentAction::Follow { target, sprint } => {
            let name = target.trim();
            let mut s = state.lock().await;
            let Some((target_id, _)) = s.resolve_nearby_player(name) else {
                warn!("follow: no nearby character named '{name}'");
                s.push_agent_event(format!(
                    "[MoveFailed] No character named '{name}' is nearby to follow."
                ));
                return true;
            };
            let name = name.to_string();
            let task_state = Arc::clone(state);
            let task_name = name.clone();
            let sprint = *sprint;
            let handle = tokio::spawn(async move {
                loop {
                    let before = target_pos(&task_state, &target_id).await;
                    let ended = match follow_player(&task_state, &target_id, sprint).await {
                        ChaseResult::InRange => {
                            tokio::time::sleep(FOLLOW_RECHECK).await;
                            None
                        }
                        ChaseResult::Lost(LostReason::Timeout | LostReason::Desynced)
                            if target_moved(&task_state, &target_id, before).await =>
                        {
                            None
                        }
                        ChaseResult::Lost(loss) => Some(format!(
                            "[FollowEnded] You are no longer following {task_name} — {}.",
                            loss.clause()
                        )),
                        ChaseResult::Error => Some(format!(
                            "[FollowEnded] Something went wrong while following {task_name}."
                        )),
                    };
                    if let Some(note) = ended {
                        task_state.lock().await.push_ambient_event(note);
                        break;
                    }
                }
            });
            s.follow_task = Some((name.clone(), handle));
            s.push_agent_event(format!(
                "[Following] You are now following {name}. Any other action that \
                 takes your body over — a move, attack, pickup, chest, trade or \
                 fishing — stops the follow."
            ));
        }
        AgentAction::Sit { chair_id, sprint } => {
            sit_on_chair(state, *chair_id, *sprint).await;
        }
        AgentAction::Stand => {
            let event = if stand_up(state).await {
                "[Stood] You get up."
            } else {
                "[StandFailed] You are not sitting or lying down."
            };
            state.lock().await.push_agent_event(event.to_string());
        }
        AgentAction::Move { .. } => {
            handle_move(state, action, ctx).await;
        }
        AgentAction::Respawn { at } if at.as_deref() == Some("nearby") => {
            let need_fetch = {
                let mut s = state.lock().await;
                if s.respawn_options.is_none() {
                    let seen = s.respawn_options_replies;
                    let should_send =
                        !s.respawn_options_requested || s.take_respawn_options_request();
                    if should_send {
                        s.respawn_options_requested = true;
                        let cmd = onlinerpg_shared::ClientMessage::RequestRespawnOptions;
                        send_or_log(&mut s, cmd, "respawn options request")
                            .await
                            .then_some(seen)
                    } else {
                        Some(seen)
                    }
                } else {
                    None
                }
            };
            if let Some(seen) = need_fetch {
                wait_for_answer(state, seen, |s| s.respawn_options_replies).await;
            }
            let mut s = state.lock().await;
            let estate_id = s
                .respawn_options
                .as_ref()
                .and_then(|o| o.nearby.as_ref())
                .map(|n| n.estate_id);
            match estate_id {
                Some(estate_id) => {
                    let cmd = onlinerpg_shared::ClientMessage::RequestRespawn {
                        place: onlinerpg_shared::respawn::RespawnPlace::Nearby { estate_id },
                    };
                    send_or_log(&mut s, cmd, "nearby respawn").await;
                }
                None => {
                    s.push_agent_event(
                        "[RespawnFailed] No nearby public shelter is open where you fell."
                            .to_string(),
                    );
                }
            }
        }
        _ => return false,
    }
    true
}

enum MovePlan {
    Dungeon {
        id: Option<String>,
        depth: Option<i32>,
    },
    Character {
        id: onlinerpg_shared::PlayerId,
        name: String,
    },
    Monster {
        id: String,
    },
    GroundItem {
        instance_id: u64,
        name: String,
    },
    Sighting {
        approach: Option<Approach>,
        what: String,
    },
    Walk {
        name: Option<String>,
        goal: (f32, f32),
        floor: u8,
    },
    Aborted,
}

async fn handle_move(state: &Arc<Mutex<SharedState>>, action: &AgentAction, ctx: &mut TurnCtx) {
    let AgentAction::Move {
        target,
        x,
        y: _,
        z,
        direction,
        distance,
        depth,
        floor,
        sprint,
        stop_on_attack,
        stop_on_aggro,
        then_attack_nearest,
        potion_hp_percent,
        potion,
    } = action
    else {
        return;
    };
    let sprint = *sprint;
    let stop_on_attack = *stop_on_attack;
    let stop_on_aggro = *stop_on_aggro;
    let then_attack_nearest = *then_attack_nearest;
    let auto_potion = AutoPotion::new(*potion_hp_percent, potion.as_deref());
    let named = target.as_deref().map(str::trim).filter(|s| !s.is_empty());

    let (start_floor, stop_after, plan) = {
        let mut s = state.lock().await;
        let start_floor = then_attack_nearest.then_some(s.self_floor_level);
        let stop_after = StopAfter::snapshot(&s, stop_on_attack, stop_on_aggro);
        let resolved = match named {
            Some(name) => match s.resolve_move_target(name) {
                Ok(t) => Some(t),
                Err(e) => {
                    warn!("move: could not resolve target '{name}' ({e:?})");
                    s.push_agent_event(move_target_failure(&e));
                    return;
                }
            },
            None => None,
        };
        let plan = match (resolved, *depth) {
            (Some(MoveTarget::Dungeon { id, .. }), depth) => MovePlan::Dungeon {
                id: Some(id),
                depth,
            },
            (None, Some(d)) => MovePlan::Dungeon {
                id: None,
                depth: Some(d),
            },
            (Some(other), Some(d)) => {
                s.push_agent_event(format!(
                    "[MoveFailed] \"depth\": {d} only goes with a dungeon name, but \
                     '{}' is {}. Move to it without a depth, or name a dungeon.",
                    named.unwrap_or_default(),
                    describe_target(&other)
                ));
                return;
            }
            (Some(MoveTarget::Character { id, name }), None) => MovePlan::Character { id, name },
            (Some(MoveTarget::Monster { id }), None) => MovePlan::Monster { id },
            (Some(MoveTarget::GroundItem { instance_id, name }), None) => {
                MovePlan::GroundItem { instance_id, name }
            }
            (Some(MoveTarget::Prop { prop_id }), None) => MovePlan::Sighting {
                approach: prop_approach(&s, prop_id),
                what: format!("prop {prop_id}"),
            },
            (Some(MoveTarget::Chest { selector }), None) => match chest_approach(&s, &selector) {
                Some((approach, label)) => MovePlan::Sighting {
                    approach: Some(approach),
                    what: label.to_string(),
                },
                None => MovePlan::Sighting {
                    approach: None,
                    what: "the selected chest".to_string(),
                },
            },
            (Some(MoveTarget::Place { name, x, z, floor }), None) => {
                if s.self_floor_level < 0 {
                    s.push_agent_event(format!(
                        "[MoveFailed] {name} is above ground — come back up with \
                         {{\"type\": \"move\", \"depth\": 0}} first."
                    ));
                    MovePlan::Aborted
                } else {
                    let goal = s.walkable_near(x, z, floor);
                    MovePlan::Walk {
                        name: Some(name),
                        goal,
                        floor,
                    }
                }
            }
            (None, None) => {
                let pp = s.self_player.as_ref().map(|p| &p.position);
                let basis = s.self_player.as_ref().map(|p| MoveBasis {
                    heading: p.rotation,
                    camera_yaw: s.watch_camera_yaw,
                });
                match resolve_move_goal(x, z, direction, distance, pp, basis) {
                    Ok((gx, gz)) => match s.resolve_goal(gx, gz, *floor) {
                        Ok((cx, cz, path_floor)) => MovePlan::Walk {
                            name: None,
                            goal: (cx, cz),
                            floor: path_floor,
                        },
                        Err(why) => {
                            warn!("move: refused ({gx:.1}, {gz:.1}) floor {floor:?}: {why}");
                            s.push_agent_event(format!(
                                "[MoveFailed] You cannot go to ({gx:.1}, {gz:.1}): {why}."
                            ));
                            MovePlan::Aborted
                        }
                    },
                    Err(GoalError::BadDirection(dir)) => {
                        warn!("move: '{dir}' is not a direction");
                        s.push_agent_event(format!(
                            "[MoveFailed] '{dir}' is not a direction, so you stayed put. \
                             Use 16-point compass words (north, nne, ne, ...), screen \
                             directions (up, down, left, right, up-right, ..., 1oclock..12oclock), \
                             or facing directions (forward, back)."
                        ));
                        MovePlan::Aborted
                    }
                    Err(GoalError::NoGoal) => {
                        warn!("move: no usable goal (x={x:?} z={z:?} dir={direction:?} dist={distance:?})");
                        s.push_agent_event(
                            "[MoveFailed] That move had no usable goal — give a target, \
                             both x and z, or a direction with a distance."
                                .to_string(),
                        );
                        MovePlan::Aborted
                    }
                }
            }
        };
        (start_floor, stop_after, plan)
    };

    let reached_for_combat = match plan {
        MovePlan::Dungeon { id, depth } => {
            move_to_dungeon_floor(
                state,
                DungeonMove {
                    depth,
                    goal_xz: x.zip(*z),
                    named: id.as_deref(),
                    sprint,
                    stop_on_attack,
                    stop_on_aggro,
                    emit_events: true,
                    auto_potion: auto_potion.as_ref(),
                },
            )
            .await
        }
        MovePlan::Character { id, name } => {
            match walk_chase(
                state,
                &WalkTo::Character(&id),
                sprint,
                stop_after,
                auto_potion.as_ref(),
            )
            .await
            {
                ChaseResult::InRange => {
                    info!("Agent walked up to {name}");
                    let mut s = state.lock().await;
                    if let Some(face_cmd) = s.face_player_command(&id) {
                        send_or_log(&mut s, face_cmd, "face-character move").await;
                    }
                    s.push_agent_event(format!(
                        "[Arrived] You walked up to character {} ({name}) and now stand \
                         right next to them. No further movement is needed to interact.",
                        id.get()
                    ));
                    true
                }
                ChaseResult::Lost(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
                    let mut s = state.lock().await;
                    push_combat_stop(&mut s, &format!("on the way to {name}"), reason);
                    true
                }
                ChaseResult::Lost(loss) => {
                    warn!("move: could not reach '{name}' ({loss:?})");
                    let why = match loss {
                        LostReason::TargetGone => "they moved out of sight".to_string(),
                        LostReason::TooFar(d) => {
                            format!("they are {d:.0}m away, too far to follow")
                        }
                        other => other.clause(),
                    };
                    state.lock().await.push_agent_event(format!(
                        "[MoveFailed] You could not reach {name} — {why}."
                    ));
                    false
                }
                ChaseResult::Error => {
                    error!("move: error while approaching '{name}'");
                    state.lock().await.push_agent_event(format!(
                        "[MoveFailed] Something went wrong walking to {name}."
                    ));
                    false
                }
            }
        }
        MovePlan::Monster { id } => {
            match walk_chase(
                state,
                &WalkTo::Monster(&id),
                sprint,
                stop_after,
                auto_potion.as_ref(),
            )
            .await
            {
                ChaseResult::InRange => {
                    info!("Agent walked up to monster {id}");
                    let mut s = state.lock().await;
                    if let Some(face_cmd) = s.face_monster_command(&id) {
                        send_or_log(&mut s, face_cmd, "face-monster move").await;
                    }
                    s.push_agent_event(format!(
                        "[Arrived] You stand within striking distance of {id}. \
                         Attack it with {{\"type\": \"attack\", \"target\": \"{id}\"}}."
                    ));
                    true
                }
                ChaseResult::Lost(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
                    let mut s = state.lock().await;
                    push_combat_stop(&mut s, &format!("on the way to {id}"), reason);
                    true
                }
                ChaseResult::Lost(loss) => {
                    warn!("move: could not reach monster {id} ({loss:?})");
                    state
                        .lock()
                        .await
                        .push_agent_event(unreachable_note(&id, &loss));
                    false
                }
                ChaseResult::Error => {
                    error!("move: error while chasing monster {id}");
                    state.lock().await.push_agent_event(format!(
                        "[MoveFailed] Something went wrong walking to {id}."
                    ));
                    false
                }
            }
        }
        MovePlan::GroundItem { instance_id, name } => {
            match walk_chase(
                state,
                &WalkTo::GroundItem(instance_id),
                sprint,
                stop_after,
                auto_potion.as_ref(),
            )
            .await
            {
                ChaseResult::InRange => {
                    info!("Agent walked to ground item {name} [{instance_id}]");
                    state.lock().await.push_agent_event(format!(
                        "[Arrived] You stand over ground item {instance_id} ({name}). \
                         Take it with {{\"type\": \"pickup\", \"target\": \
                         {instance_id}}}."
                    ));
                    true
                }
                ChaseResult::Lost(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
                    let mut s = state.lock().await;
                    push_combat_stop(&mut s, &format!("on the way to {name}"), reason);
                    true
                }
                ChaseResult::Lost(loss) => {
                    state.lock().await.push_agent_event(format!(
                        "[MoveFailed] You did not reach {name} [id {instance_id}] — {}.",
                        loss.clause()
                    ));
                    false
                }
                ChaseResult::Error => {
                    state.lock().await.push_agent_event(format!(
                        "[MoveFailed] Something went wrong walking to {name}."
                    ));
                    false
                }
            }
        }
        MovePlan::Sighting { approach, what } => {
            walk_to_sighting(
                state,
                approach,
                &what,
                sprint,
                stop_after,
                auto_potion.as_ref(),
            )
            .await
        }
        MovePlan::Walk { name, goal, floor } => {
            execute_move_and_report(
                state,
                name.as_deref(),
                goal,
                floor,
                WalkOpts {
                    sprint,
                    stop_after,
                    auto_potion: auto_potion.as_ref(),
                    ..Default::default()
                },
            )
            .await
        }
        MovePlan::Aborted => false,
    };

    if let Some(start_floor) = start_floor.filter(|_| reached_for_combat) {
        if let Some(monster_id) = pick_nearest_after_move(state, start_floor).await {
            ctx.last_attack_target = Some((monster_id, sprint));
        }
    }
}

async fn pick_nearest_after_move(
    state: &Arc<Mutex<SharedState>>,
    start_floor: i8,
) -> Option<String> {
    let mut deadline = None;
    loop {
        {
            let mut s = state.lock().await;
            if let Some(id) = s.nearest_combat_target() {
                if let Some(kind) = s.missing_ammo() {
                    info!("Agent has no {kind}, skipping post-move attack on {id}");
                    s.push_agent_event(no_ammo_note(&id, kind));
                    return None;
                }
                return Some(id);
            }
            let wait_until = match deadline {
                Some(d) => Some(d),
                None if s.self_floor_level != start_floor => {
                    let d = tokio::time::Instant::now() + std::time::Duration::from_millis(250);
                    deadline = Some(d);
                    Some(d)
                }
                None => None,
            };
            if wait_until.is_none_or(|d| tokio::time::Instant::now() >= d) {
                s.push_agent_event("[Combat] No living monster in sight on arrival.".to_string());
                return None;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

async fn target_pos(
    state: &Arc<Mutex<SharedState>>,
    id: &onlinerpg_shared::PlayerId,
) -> Option<onlinerpg_shared::Position> {
    state
        .lock()
        .await
        .nearby_players
        .get(id)
        .map(|p| p.position)
}

async fn target_moved(
    state: &Arc<Mutex<SharedState>>,
    id: &onlinerpg_shared::PlayerId,
    before: Option<onlinerpg_shared::Position>,
) -> bool {
    let (Some(was), Some(now)) = (before, target_pos(state, id).await) else {
        return false;
    };
    was.dist_xz_sq(&now) > FOLLOW_PROGRESS_M * FOLLOW_PROGRESS_M
}

fn push_combat_stop(s: &mut SharedState, place: &str, reason: LostReason) {
    s.push_agent_event(format!(
        "[MoveStopped] Stopped {place} because {}.",
        reason.clause_for(s)
    ));
}

async fn execute_move_and_report(
    state: &Arc<Mutex<SharedState>>,
    name: Option<&str>,
    (gx, gz): (f32, f32),
    floor: u8,
    opts: WalkOpts<'_>,
) -> bool {
    let coords = format!("({gx:.1}, {gz:.1})");
    let dest = name.unwrap_or(&coords);
    let arrived_dest = match name {
        Some(n) => std::borrow::Cow::Owned(format!("{n} {coords}")),
        None => std::borrow::Cow::Borrowed(coords.as_str()),
    };
    match execute_move_with(state, gx, gz, floor, opts).await {
        MoveResult::Arrived => {
            info!("Agent arrived at {arrived_dest}");
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[Arrived] You reached {arrived_dest}. Look around and decide your next move."
            ));
            true
        }
        MoveResult::Blocked(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
            let mut s = state.lock().await;
            push_combat_stop(&mut s, &format!("on the way to {dest}"), reason);
            true
        }
        MoveResult::Blocked(reason) => {
            warn!("Path blocked to {arrived_dest}");
            let mut s = state.lock().await;
            let at = s.self_player.as_ref().map(|p| p.position);
            s.push_agent_event(stopped_short_note((gx, gz), at, &reason));
            false
        }
        MoveResult::Died => {
            warn!("Died on the way to {dest}");
            false
        }
        MoveResult::Error => {
            error!("Move error to {arrived_dest}");
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[MoveFailed] Something went wrong on the way to {dest}."
            ));
            false
        }
    }
}

fn move_target_failure(e: &MoveTargetError) -> String {
    match e {
        MoveTargetError::SpeciesNotId {
            species,
            candidates,
        } => {
            let list: Vec<String> = candidates
                .iter()
                .take(5)
                .map(|(id, d)| format!("{id} ({d:.0}m)"))
                .collect();
            format!(
                "[MoveFailed] '{species}' names a kind of monster, not one monster. \
                 Nearby {species}s: {}. Use the id.",
                list.join(", ")
            )
        }
        MoveTargetError::MonsterGone { id } => format!(
            "[MoveFailed] Monster {id} is not in sight — it died, or it wandered off. \
             Pick an id from the current world state."
        ),
        MoveTargetError::Unknown { asked, addressable } => {
            if addressable.is_empty() {
                format!("[MoveFailed] Nothing here is called '{asked}'.")
            } else {
                format!(
                    "[MoveFailed] Nothing here is called '{asked}'. You can move to: {}.",
                    addressable.join(", ")
                )
            }
        }
    }
}

fn describe_target(t: &MoveTarget) -> &'static str {
    match t {
        MoveTarget::Character { .. } => "a character",
        MoveTarget::Monster { .. } => "a monster",
        MoveTarget::GroundItem { .. } => "an item on the ground",
        MoveTarget::Prop { .. } => "a prop",
        MoveTarget::Chest { .. } => "a chest",
        MoveTarget::Dungeon { .. } => "a dungeon",
        MoveTarget::Place { .. } => "a place",
    }
}

fn prop_approach(s: &SharedState, prop_id: u32) -> Option<Approach> {
    let prop = s
        .breakables_in_sight()
        .into_iter()
        .find(|b| b.prop_id == prop_id)?;
    Some(approach_beside(
        &prop.position,
        prop.approach,
        s.self_floor_level,
    ))
}

fn chest_approach(s: &SharedState, selector: &str) -> Option<(Approach, &'static str)> {
    let sighted = s.chests_in_sight();
    let chest = pick_chest(&sighted, Some(selector))?;
    let label = match chest.kind {
        ChestKind::Treasure => "the great chest",
        ChestKind::Prop(_) => "a small chest",
    };
    Some((
        approach_beside(&chest.position, chest.approach, s.self_floor_level),
        label,
    ))
}

async fn walk_to_sighting(
    state: &Arc<Mutex<SharedState>>,
    approach: Option<Approach>,
    what: &str,
    sprint: Option<bool>,
    stop_after: StopAfter,
    auto_potion: Option<&AutoPotion>,
) -> bool {
    let Some((pos, floor, range)) = approach else {
        let mut s = state.lock().await;
        s.push_agent_event(format!(
            "[MoveFailed] {what} is no longer in this room to walk to."
        ));
        return false;
    };
    match walk_chase(
        state,
        &WalkTo::Point {
            pos,
            floor_level: floor,
            arrive_range: range,
        },
        sprint,
        stop_after,
        auto_potion,
    )
    .await
    {
        ChaseResult::InRange => {
            state
                .lock()
                .await
                .push_agent_event(format!("[Arrived] You stand next to {what}."));
            true
        }
        ChaseResult::Lost(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
            let mut s = state.lock().await;
            push_combat_stop(&mut s, &format!("on the way to {what}"), reason);
            true
        }
        ChaseResult::Lost(loss) => {
            state.lock().await.push_agent_event(format!(
                "[MoveFailed] You did not reach {what} — {}.",
                loss.clause()
            ));
            false
        }
        ChaseResult::Error => {
            state.lock().await.push_agent_event(format!(
                "[MoveFailed] Something went wrong walking to {what}."
            ));
            false
        }
    }
}

pub(super) fn stopped_short_note(
    goal: (f32, f32),
    at: Option<onlinerpg_shared::Position>,
    reason: &LostReason,
) -> String {
    let (gx, gz) = goal;
    let stopped = at.map_or(String::new(), |p| {
        format!(" You stopped at ({:.1}, {:.1}).", p.x, p.z)
    });
    format!(
        "[MoveFailed] You did not reach ({gx:.1}, {gz:.1}): {}.{stopped} Pick another goal.",
        reason.clause()
    )
}

struct DungeonMove<'a> {
    depth: Option<i32>,
    goal_xz: Option<(f32, f32)>,
    named: Option<&'a str>,
    sprint: Option<bool>,
    stop_on_attack: bool,
    stop_on_aggro: bool,
    emit_events: bool,
    auto_potion: Option<&'a AutoPotion>,
}

pub(in crate::driver) async fn escort_to_dungeon_floor(
    state: &Arc<Mutex<SharedState>>,
    depth: i32,
    goal_xz: Option<(f32, f32)>,
    named: Option<&str>,
    sprint: Option<bool>,
) -> (MoveResult, Option<String>) {
    move_to_dungeon_floor_inner(
        state,
        DungeonMove {
            depth: Some(depth),
            goal_xz,
            named,
            sprint,
            stop_on_attack: false,
            stop_on_aggro: false,
            emit_events: false,
            auto_potion: None,
        },
    )
    .await
}

async fn move_to_dungeon_floor(state: &Arc<Mutex<SharedState>>, req: DungeonMove<'_>) -> bool {
    matches!(
        move_to_dungeon_floor_inner(state, req).await.0,
        MoveResult::Arrived | MoveResult::Blocked(LostReason::Attacked | LostReason::Aggroed)
    )
}

async fn move_to_dungeon_floor_inner(
    state: &Arc<Mutex<SharedState>>,
    req: DungeonMove<'_>,
) -> (MoveResult, Option<String>) {
    let DungeonMove {
        depth,
        goal_xz,
        named,
        sprint,
        stop_on_attack,
        stop_on_aggro,
        emit_events,
        auto_potion,
    } = req;
    let mut warned_no_potion = false;
    let depth = depth.map(|d| d.unsigned_abs().min(u8::MAX as u32) as u8);

    let (dungeon, outside, floor_level, stop_after) = {
        let mut s = state.lock().await;
        let Some(position) = s.self_player.as_ref().map(|p| p.position) else {
            return (MoveResult::Error, None);
        };
        if depth == Some(0) && s.self_floor_level >= 0 {
            if emit_events {
                s.push_agent_event(
                    "[Arrived] You are already above ground — there is no dungeon to leave."
                        .to_string(),
                );
            }
            return (MoveResult::Arrived, None);
        }
        let dungeon = {
            let world = s.world_cache.read().unwrap();
            match named {
                Some(id) => world.dungeon_by_id(id),
                None => world
                    .dungeon_at(position.x, position.z)
                    .or_else(|| world.nearest_dungeon(position.x, position.z)),
            }
        };
        let Some(dungeon) = dungeon else {
            if emit_events {
                s.push_agent_event("[MoveFailed] There is no dungeon here to go into.".to_string());
            }
            return (MoveResult::Blocked(LostReason::NoPath), None);
        };
        if depth.is_some_and(|d| d > dungeon.max_depth()) {
            if emit_events {
                s.push_agent_event(format!(
                    "[MoveFailed] {} only goes down to floor {}.",
                    dungeon.name,
                    dungeon.max_depth()
                ));
            }
            return (
                MoveResult::Blocked(LostReason::NoPath),
                (!emit_events).then(|| dungeon.name.clone()),
            );
        }
        let outside = !dungeon.footprint_contains(position.x, position.z);
        let floor_level = s.self_floor_level;
        if depth.is_none() && floor_level < 0 {
            s.request_dungeon_doors_here();
            if emit_events {
                let event = if outside {
                    format!(
                        "[MoveFailed] You are on floor {} of another dungeon. Come back up with \
                         {{\"type\": \"move\", \"depth\": 0}} before heading for {}.",
                        floor_level.abs(),
                        dungeon.name
                    )
                } else {
                    format!(
                        "[Arrived] You are already inside {}, on floor {}. Name a \"depth\" to change \
                         floor, or 0 to leave.",
                        dungeon.name,
                        floor_level.abs()
                    )
                };
                s.push_agent_event(event);
            }
            return (
                if outside {
                    MoveResult::Blocked(LostReason::NoPath)
                } else {
                    MoveResult::Arrived
                },
                (!emit_events).then(|| dungeon.name.clone()),
            );
        }
        s.request_dungeon_doors_here();
        let stop_after = StopAfter::snapshot(&s, stop_on_attack, stop_on_aggro);
        (dungeon, outside, floor_level, stop_after)
    };
    let dungeon_name = (!emit_events).then(|| dungeon.name.clone());

    let start_depth = if outside || depth.is_none_or(|d| d == 0) {
        let mut legs = Vec::new();
        if !outside && floor_level < 0 {
            let mut cur = floor_level.unsigned_abs();
            while cur > 1 {
                let Some((next, pos, floor)) = dungeon.step_towards(cur, 1) else {
                    break;
                };
                legs.push((pos.x, pos.z, floor));
                cur = next;
            }
        }
        legs.push((dungeon.entrance.x, dungeon.entrance.z, 0));
        for (x, z, floor) in legs {
            match execute_move_with(
                state,
                x,
                z,
                floor,
                WalkOpts {
                    floor_only: floor != 0,
                    sprint,
                    stop_after,
                    auto_potion,
                    warned_no_potion: Some(&mut warned_no_potion),
                    ..Default::default()
                },
            )
            .await
            {
                MoveResult::Blocked(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
                    if emit_events {
                        push_dungeon_combat_stop(state, &dungeon.name, reason).await;
                    }
                    return (MoveResult::Blocked(reason), dungeon_name);
                }
                MoveResult::Blocked(reason) => {
                    if emit_events || reason != LostReason::LockedDoor {
                        warn!("Could not reach the {} entrance", dungeon.name);
                    }
                    if emit_events {
                        state.lock().await.push_agent_event(format!(
                            "[MoveFailed] You could not reach the entrance of {} because {}.",
                            dungeon.name,
                            reason.clause()
                        ));
                    }
                    return (MoveResult::Blocked(reason), dungeon_name);
                }
                MoveResult::Died => return (MoveResult::Died, dungeon_name),
                MoveResult::Arrived | MoveResult::Error => {}
            }
        }
        let mut s = state.lock().await;
        s.request_dungeon_doors_here();
        match depth {
            Some(0) => {
                info!("Agent left {}", dungeon.name);
                if emit_events {
                    s.push_agent_event(format!("[Arrived] You are back outside {}.", dungeon.name));
                }
                return (MoveResult::Arrived, dungeon_name);
            }
            None => {
                info!("Agent reached the {} entrance", dungeon.name);
                if emit_events {
                    s.push_agent_event(format!(
                        "[Arrived] You stand at the entrance of {} ({} floors deep). Go in with \
                         {{\"type\": \"move\", \"target\": \"{}\", \"depth\": 1}}.",
                        dungeon.name,
                        dungeon.max_depth(),
                        dungeon.name
                    ));
                }
                return (MoveResult::Arrived, dungeon_name);
            }
            Some(_) => {
                if s.self_floor_level < 0 {
                    s.self_floor_level.unsigned_abs()
                } else {
                    0
                }
            }
        }
    } else if floor_level < 0 {
        floor_level.unsigned_abs()
    } else {
        0
    };
    let depth = depth.unwrap_or(1);

    let mut cur_depth = start_depth;
    let mut final_result = MoveResult::Arrived;
    while cur_depth != depth {
        let Some((next, pos, floor)) = dungeon.step_towards(cur_depth, depth) else {
            return (MoveResult::Blocked(LostReason::NoPath), dungeon_name);
        };
        final_result = execute_move_with(
            state,
            pos.x,
            pos.z,
            floor,
            WalkOpts {
                floor_only: true,
                sprint,
                stop_after,
                auto_potion,
                warned_no_potion: Some(&mut warned_no_potion),
                ..Default::default()
            },
        )
        .await;
        match final_result {
            MoveResult::Arrived => cur_depth = next,
            _ => break,
        }
    }
    if matches!(final_result, MoveResult::Arrived) {
        let final_xz = if let Some(xz) = goal_xz {
            Some(xz)
        } else if start_depth == depth {
            let Some(landing) = dungeon.arrival_position(depth) else {
                return (MoveResult::Blocked(LostReason::NoPath), dungeon_name);
            };
            Some((landing.x, landing.z))
        } else {
            None
        };
        if let Some((gx, gz)) = final_xz {
            final_result = execute_move_with(
                state,
                gx,
                gz,
                dungeon.passability_floor(depth),
                WalkOpts {
                    sprint,
                    stop_after,
                    auto_potion,
                    warned_no_potion: Some(&mut warned_no_potion),
                    ..Default::default()
                },
            )
            .await;
        }
    }
    let event = match final_result {
        MoveResult::Arrived => {
            info!("Agent reached {} floor {depth}", dungeon.name);
            emit_events.then(|| format!("[Arrived] You are on floor {depth} of {}.", dungeon.name))
        }
        MoveResult::Blocked(reason @ (LostReason::Attacked | LostReason::Aggroed)) => {
            if emit_events {
                push_dungeon_combat_stop(state, &dungeon.name, reason).await;
            }
            None
        }
        MoveResult::Blocked(reason) => {
            if emit_events || reason != LostReason::LockedDoor {
                warn!(?reason, "Move to {} floor {depth} blocked", dungeon.name);
            }
            emit_events.then(|| {
                format!(
                    "[MoveFailed] You could not reach floor {depth} of {} because {}.",
                    dungeon.name,
                    reason.clause()
                )
            })
        }
        MoveResult::Died => None,
        MoveResult::Error => {
            error!("Move to {} floor {depth} errored", dungeon.name);
            emit_events.then(|| {
                format!(
                    "[MoveFailed] Something went wrong on the way to floor {depth} of {}.",
                    dungeon.name
                )
            })
        }
    };
    if let Some(event) = event {
        state.lock().await.push_agent_event(event);
    }
    (final_result, dungeon_name)
}

async fn push_dungeon_combat_stop(
    state: &Arc<Mutex<SharedState>>,
    dungeon_name: &str,
    reason: LostReason,
) {
    let mut s = state.lock().await;
    let place = if s.self_floor_level < 0 {
        format!("on floor {} of {dungeon_name}", s.self_floor_level.abs())
    } else {
        format!("on the way to {dungeon_name}")
    };
    push_combat_stop(&mut s, &place, reason);
}

async fn stand_up(state: &Arc<Mutex<SharedState>>) -> bool {
    let mut s = state.lock().await;
    if s.own_furniture().is_none() {
        return false;
    }
    let seen = s.self_pose_echoes;
    if !send_or_log(
        &mut s,
        onlinerpg_shared::ClientMessage::StopInteraction,
        "stand",
    )
    .await
    {
        return false;
    }
    drop(s);
    wait_for_answer(state, seen, |s| s.self_pose_echoes).await;
    true
}

async fn sit_on_chair(
    state: &Arc<Mutex<SharedState>>,
    chair_id: Option<u32>,
    sprint: Option<bool>,
) {
    let (chair, need_stand) = {
        let mut s = state.lock().await;
        if let Some(own) = s
            .own_chair()
            .filter(|own| chair_id.is_none_or(|id| id == *own))
        {
            s.push_agent_event(format!("[Seated] You are already sitting on chair {own}."));
            return;
        }
        let found = s
            .free_chairs_in_sight()
            .into_iter()
            .find(|c| chair_id.is_none_or(|id| c.id == id));
        let Some(chair) = found else {
            s.push_agent_event(match chair_id {
                None => "[SitFailed] There is no free chair near you.".to_string(),
                Some(id) => format!(
                    "[SitFailed] Chair {id} is not a free chair near you — pick one the \
                     world state lists."
                ),
            });
            return;
        };
        (chair, s.own_furniture().is_some())
    };
    if need_stand {
        stand_up(state).await;
    }
    let pos = onlinerpg_shared::Position {
        x: chair.x,
        y: chair.y,
        z: chair.z,
    };
    let shortfall = walk_to_point(state, pos, chair.floor_level as i8, SIT_ARRIVE_M, sprint)
        .await
        .shortfall();
    let mut s = state.lock().await;
    if let Some(why) = shortfall {
        s.push_agent_event(format!(
            "[SitFailed] You could not get to chair {}{why}.",
            chair.id
        ));
        return;
    }
    let seen = s.self_pose_echoes;
    let cmd = onlinerpg_shared::ClientMessage::InteractObject {
        object_type: chair.type_id,
        object_id: chair.id,
    };
    if !send_or_log(&mut s, cmd, "sit").await {
        return;
    }
    drop(s);
    wait_for_answer(state, seen, |s| s.self_pose_echoes).await;
    let mut s = state.lock().await;
    let event = if s.self_pose_echoes != seen && s.own_chair() == Some(chair.id) {
        let inn_guest = chair.floor_level == 0
            && s.self_player.as_ref().is_some_and(|p| !p.is_official_npc)
            && s.world_cache.read().unwrap().house_at(chair.x, chair.z, 0)
                == Some(onlinerpg_shared::meal::ALDERMARK_INN);
        if inn_guest {
            format!(
                "[Seated] You sit on chair {} at the inn. Tell a maid which special you want \
                 — {}. Each costs 0.5 gold, paid to Brigid after eating, and lasts one hour.",
                chair.id,
                crate::item_defs::specials_menu()
            )
        } else {
            format!("[Seated] You sit on chair {}.", chair.id)
        }
    } else {
        format!("[SitFailed] You could not sit on chair {}.", chair.id)
    };
    s.push_agent_event(event);
}
