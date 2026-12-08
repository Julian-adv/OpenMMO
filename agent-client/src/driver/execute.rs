//! Decode an LLM response and run each action against the game server.
//! Returns the monster_id of the last attack action so `llm_driver` can
//! enter its combat loop. Also persists `memory_update` snippets to the
//! NPC's per-instance memory file when configured.

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

use crate::dungeon::ChestKind;
use crate::state::{
    Carried, CarriedBagCopies, MoveTarget, MoveTargetError, PlayerTradePrice, PlayerTradeTerms,
    SharedState,
};
use onlinerpg_shared::messages::BagLineItem;
use onlinerpg_shared::notice_board::NoticeBoardRef;

use super::action::{
    action_to_command, asks_for_great_chest, attack_command, parse_turn_tolerant,
    resolve_move_goal, AgentAbility, AgentAction, BookmarkRef, GoalError, MoveBasis, ParsedTurn,
    PickupRef, Qty,
};
use super::combat::{
    approach_player, chase_monster, chest_arrive_range, follow_player, no_ammo_note,
    walk_to_ground_item, walk_to_point, ChaseResult,
};
use super::movement::{execute_move, MoveResult};
#[cfg(test)]
use super::outcome::reports_failure;
use super::outcome::{settle_action, ActionOutcome};
use super::walk::LostReason;
use super::MEMORY_LINES;

/// Pause between the crouch broadcast and the actual pickup, approximating
/// the web client's grab moment partway into its pickup animation.
const PICKUP_GRAB_DELAY_MS: u64 = 700;

/// Matches the web client's `PROP_SWING_RETURN_MS` so a prop break finishes its
/// swing and impact drop before moving on.
const PROP_SWING_WAIT_MS: u64 = 1000;

/// How long a follow rests once it has caught up before checking again.
const FOLLOW_RECHECK: std::time::Duration = std::time::Duration::from_millis(1200);

/// How far the followed character must have travelled during a timed-out
/// chase for that chase to count as "they are still walking" rather than
/// "we are stuck".
const FOLLOW_PROGRESS_M: f32 = 1.0;

/// Where a character stands right now, if we can still see them.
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

/// Whether the character moved appreciably since `before`.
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

/// Feedback for a `move` target string that resolved to nothing. Each case
/// hands back the ids or names that would have worked, so the LLM can fix the
/// target next turn instead of reissuing the same string.
async fn execute_move_and_report(
    state: &Arc<Mutex<SharedState>>,
    name: Option<&str>,
    (gx, gz): (f32, f32),
    floor: u8,
    sprint: Option<bool>,
    stop_after: Option<u64>,
) -> bool {
    let coords = format!("({gx:.1}, {gz:.1})");
    let dest = name.unwrap_or(&coords);
    let arrived_dest = match name {
        Some(n) => std::borrow::Cow::Owned(format!("{n} {coords}")),
        None => std::borrow::Cow::Borrowed(coords.as_str()),
    };
    match execute_move(state, gx, gz, floor, sprint, stop_after).await {
        MoveResult::Arrived => {
            info!("Agent arrived at {arrived_dest}");
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[Arrived] You reached {arrived_dest}. Look around and decide your next move."
            ));
            true
        }
        MoveResult::Blocked(LostReason::Attacked) => {
            let mut s = state.lock().await;
            let note = match s.last_attacker_label() {
                Some(attacker) => format!(
                    "[MoveStopped] Stopped on the way to {dest} because {attacker} attacked you."
                ),
                None => {
                    format!("[MoveStopped] Stopped on the way to {dest} because you were attacked.")
                }
            };
            s.push_agent_event(note);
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

/// What a resolved target is, for the message about a depth that does not
/// belong with it.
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

type Approach = (onlinerpg_shared::Position, i8, f32);

/// Walk goal beside a sighted prop or chest: its stand cell, floor, and
/// arrive range. The server measures interact range from the thing itself,
/// so the metre between it and the cell we stand on comes out of ours.
fn approach_beside(
    position: &onlinerpg_shared::Position,
    approach: onlinerpg_shared::Position,
    floor: i8,
) -> Approach {
    let gap = crate::geom::PlanarDelta::between(&approach, position).dist;
    (approach, floor, chest_arrive_range(gap))
}

/// The chest a selector picks from the sighted list: the great chest when
/// asked for (falling back to the nearest), else the nearest.
fn pick_chest<'a>(
    sighted: &'a [crate::dungeon::ChestSighting],
    want: Option<&str>,
) -> Option<&'a crate::dungeon::ChestSighting> {
    if asks_for_great_chest(want) {
        sighted
            .iter()
            .find(|c| c.kind == ChestKind::Treasure)
            .or(sighted.first())
    } else {
        sighted.first()
    }
}

async fn prop_approach(state: &Arc<Mutex<SharedState>>, prop_id: u32) -> Option<Approach> {
    let s = state.lock().await;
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

async fn chest_approach(
    state: &Arc<Mutex<SharedState>>,
    selector: &str,
) -> Option<(Approach, &'static str)> {
    let s = state.lock().await;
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

/// Walk to a resolved dungeon sighting, reporting either way.
async fn walk_to_sighting(
    state: &Arc<Mutex<SharedState>>,
    approach: Option<Approach>,
    what: &str,
    sprint: Option<bool>,
) -> bool {
    let Some((pos, floor, range)) = approach else {
        let mut s = state.lock().await;
        s.push_agent_event(format!(
            "[MoveFailed] {what} is no longer in this room to walk to."
        ));
        return false;
    };
    let (reached, outcome) = match walk_to_point(state, pos, floor, range, sprint).await {
        ChaseResult::InRange => (true, format!("[Arrived] You stand next to {what}.")),
        ChaseResult::Lost(loss) => (
            false,
            format!("[MoveFailed] You did not reach {what} — {}.", loss.clause()),
        ),
        ChaseResult::Error => (
            false,
            format!("[MoveFailed] Something went wrong walking to {what}."),
        ),
    };
    state.lock().await.push_agent_event(outcome);
    reached
}

/// Where a walk to a place ended, and why: it may have changed floors on
/// the way, so "this floor" would mislead.
fn stopped_short_note(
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

/// Feedback for an attack whose chase never reached the monster, so the agent
/// stops re-issuing it. The reason comes from the chase itself, not a guess.
fn unreachable_note(monster_id: &str, loss: &LostReason) -> String {
    match loss {
        LostReason::TargetGone => {
            format!("[Unreachable] Monster {monster_id} is gone. Pick a different target.")
        }
        LostReason::PlayerDied => {
            format!("[Unreachable] You died before reaching monster {monster_id}.")
        }
        LostReason::TooFar(d) => format!(
            "[Unreachable] Monster {monster_id} is {d:.0}m away, beyond your chase range. \
             Move closer first, or pick a nearer monster."
        ),
        LostReason::Timeout => format!(
            "[Unreachable] The chase for monster {monster_id} ran out of time — the way \
             may be blocked. Move first, or pick a different target."
        ),
        LostReason::NoPath => format!(
            "[Unreachable] No route leads to monster {monster_id} from here — it is \
             behind walls or on another floor. Pick a reachable monster."
        ),
        LostReason::LockedDoor | LostReason::Attacked | LostReason::Desynced => format!(
            "[Unreachable] You could not reach monster {monster_id} — {}. Move first, or \
             pick a different target.",
            loss.clause()
        ),
    }
}

/// Resolves a sell/drop qty request against the item's available bag
/// copies (`None` means the default of 1) into concrete
/// `(instance_id, qty)` lines, greedily filled across however many separate
/// copies that takes. `Err` carries a user-facing reason (bad qty value, or
/// not enough units) with no unit word — callers already know whether this
/// is a sell or a drop.
pub(super) fn resolve_qty_lines(
    copies: &[(u64, u32)],
    qty: Option<&Qty>,
) -> Result<Vec<BagLineItem>, String> {
    let available: u32 = copies.iter().map(|(_, q)| q).sum();
    let requested = match qty {
        None => 1,
        Some(q) => q
            .resolve(available)
            .ok_or_else(|| "qty must be a positive number or \"all\"".to_string())?,
    };
    if requested > available {
        return Err(format!("only {available} left, not {requested}"));
    }
    let mut need = requested;
    let mut lines = Vec::new();
    for (instance_id, remaining) in copies {
        if need == 0 {
            break;
        }
        let take = need.min(*remaining);
        lines.push(BagLineItem {
            instance_id: *instance_id,
            qty: take,
        });
        need -= take;
    }
    Ok(lines)
}

/// Parse and execute the agent's response.
/// Returns the monster_id if the last action was an attack (for combat loop).
/// If `memory_file` is set and the response contains `memory_update`, appends to file.
/// Pick a pending entry by (case-insensitive) name, or the oldest when bare.
fn pick_pending<T>(items: &[T], name: Option<&str>, name_of: impl Fn(&T) -> &str) -> Option<usize> {
    match name {
        Some(name) => items
            .iter()
            .position(|item| name_of(item).eq_ignore_ascii_case(name)),
        None => (!items.is_empty()).then_some(0),
    }
}

/// Append a memory update, dropping lines already in the file (and repeats
/// within the update itself), then rewrite the file keeping only the newest
/// `MEMORY_LINES` lines.
pub(super) fn append_memory(path: &str, update: &str) {
    let existing = std::fs::read_to_string(path).unwrap_or_default();
    let mut lines: Vec<&str> = existing
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let before = lines.len();
    for line in update.lines().map(str::trim) {
        if !line.is_empty() && !lines.contains(&line) {
            lines.push(line);
        }
    }
    if lines.len() == before {
        debug!("Memory update skipped, all lines duplicate: {path}");
        return;
    }
    let added = lines.len() - before;
    let start = lines.len().saturating_sub(MEMORY_LINES);
    match std::fs::write(path, lines[start..].join("\n") + "\n") {
        Ok(()) => info!(
            "Memory updated: {path} (+{added} lines, {} kept)",
            lines.len() - start
        ),
        Err(e) => warn!("Failed to write memory file {path}: {e}"),
    }
}

async fn wait_for_teleport(
    state: &Arc<Mutex<SharedState>>,
    s: tokio::sync::MutexGuard<'_, SharedState>,
) {
    let requested_at = s.relocations;
    drop(s);
    loop {
        let mut s = state.lock().await;
        if !s.teleport_pending() {
            if s.relocations == requested_at {
                s.push_agent_event(
                    "[TeleportFailed] Teleport was cancelled or did not complete in time. Recheck your position before moving.".to_string(),
                );
            }
            return;
        }
        drop(s);
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

pub(super) async fn handle_response(
    state: &Arc<Mutex<SharedState>>,
    response: &str,
    memory_file: &Option<String>,
    favor_file: &Option<String>,
    skip_movement: bool,
) -> Option<(String, Option<bool>)> {
    let agent_resp = match parse_turn_tolerant(response) {
        Ok(r) => r,
        Err(e) => {
            warn!("Failed to parse agent response: {e}");
            warn!("Raw response: {response}");
            // The response itself stays out of the prompt: a model fed its
            // own malformed output continues in that shape.
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[BadResponse] Your last reply was not the required JSON object ({e}), so \
                 nothing ran. Reply with only the JSON object — no prose, no code fences."
            ));
            return None;
        }
    };
    run_turn(state, agent_resp, memory_file, favor_file, skip_movement).await
}

pub(super) async fn run_turn(
    state: &Arc<Mutex<SharedState>>,
    agent_resp: ParsedTurn,
    memory_file: &Option<String>,
    favor_file: &Option<String>,
    skip_movement: bool,
) -> Option<(String, Option<bool>)> {
    // Report any actions that failed to parse, naming the offending field, so
    // the agent fixes that action instead of thinking the whole class of action
    // is broken. The valid actions below still run.
    if !agent_resp.errors.is_empty() {
        let mut s = state.lock().await;
        for err in &agent_resp.errors {
            s.push_agent_event(format!("[BadAction] {err}."));
        }
    }

    if let (Some(ref update), Some(ref path)) = (&agent_resp.memory_update, memory_file) {
        append_memory(path, update);
    }

    // Favor deltas: fold into the per-player map (state clamps and drops
    // NPCs/strangers) and persist the whole map when anything moved. The
    // write happens after the lock is released — disk must not stall the
    // event ingest sharing this mutex.
    let deltas = agent_resp.favor_deltas();
    if !deltas.is_empty() {
        let mut s = state.lock().await;
        let mut changed = false;
        for (name, delta) in &deltas {
            changed |= s.apply_favor(name, *delta);
        }
        if changed {
            if let Some(path) = favor_file {
                let json = serde_json::to_string_pretty(&s.favor).expect("favor map serializes");
                drop(s);
                if let Err(e) = std::fs::write(path, json) {
                    warn!("Failed to write favor file {path}: {e}");
                } else {
                    info!("Favor updated: {path}");
                }
            }
        }
    }

    let mut last_attack_target = None;
    // Units of each bag instance already given away this turn: the bag
    // snapshot only refreshes on InventoryUpdated, so without this a second
    // sell would resend an instance the server has already emptied.
    let mut spent_units: HashMap<u64, u32> = HashMap::new();

    // Holding position means holding it: a follow started before the trade
    // window opened would keep walking us away from the customer.
    if skip_movement {
        let mut s = state.lock().await;
        if let Some(name) = s.cancel_follow() {
            info!("Follow of {name} cancelled — NPC is holding position");
        }
    }

    let mut pending: Option<(&AgentAction, crate::state::ActionProgress)> = None;
    let mut lost_position: Option<&str> = None;
    let mut skipped: Vec<&str> = Vec::new();

    for action in &agent_resp.actions {
        if let Some((prev, mark)) = pending.take() {
            if settle_action(state, prev, mark).await == ActionOutcome::Failed
                && prev.takes_over_movement()
            {
                let s = state.lock().await;
                warn!(
                    npc = s.self_player.as_ref().map(|p| p.name.as_str()),
                    player_id = s.self_player_id.map(onlinerpg_shared::PlayerId::get),
                    action = prev.label(),
                    "Position lost by a failed action"
                );
                lost_position = lost_position.or(Some(prev.label()));
            }
        }

        if lost_position.is_some() && action.needs_position() {
            skipped.push(action.label());
            continue;
        }

        // Skip movement/attack when the NPC must stay put — resting on a
        // scheduled object, or serving a customer with an open trade window.
        let trading = state.lock().await.player_trade_in_progress();
        if (skip_movement && action.blocked_while_holding_position())
            || (trading
                && action.takes_over_movement()
                && !matches!(action, AgentAction::Respawn { .. }))
        {
            debug!("Skipping {:?} action — NPC is holding position", action);
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[ActionFailed] You are holding position right now, so your {} did not \
                 run. Finish what you are doing first.",
                action.label()
            ));
            continue;
        }

        pending = Some((action, state.lock().await.action_progress()));

        // A running follow yields, or the two tasks fight over the same body.
        if action.takes_over_movement() {
            let mut s = state.lock().await;
            if let Some(name) = s.cancel_follow() {
                info!("Follow of {name} cancelled by a new movement action");
            }
        }

        // Keep following a character until something else takes over.
        if let AgentAction::Follow { target, sprint } = action {
            let name = target.trim();
            let target_id = {
                let mut s = state.lock().await;
                match s.resolve_nearby_player(name) {
                    Some((id, _)) => id,
                    None => {
                        warn!("follow: no nearby character named '{name}'");
                        s.push_agent_event(format!(
                            "[MoveFailed] No character named '{name}' is nearby to follow."
                        ));
                        continue;
                    }
                }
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
                        // A chase that runs out of time while the target keeps
                        // walking is following working, not failing — only a
                        // deadline against a target that never moved is stuck.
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
                        // Ambient: this task outlives the turn, and its note
                        // must not settle whatever action is running by then.
                        task_state.lock().await.push_ambient_event(note);
                        break;
                    }
                }
            });
            let mut s = state.lock().await;
            s.follow_task = Some((name.clone(), handle));
            s.push_agent_event(format!(
                "[Following] You are now following {name}. Any other action that \
                 takes your body over — a move, attack, pickup, chest, trade or \
                 fishing — stops the follow."
            ));
            continue;
        }

        // For attack actions, chase the monster and attack
        if let AgentAction::Attack {
            monster_id,
            sprint,
            skill,
            ..
        } = action
        {
            let resolved_id = {
                let mut s = state.lock().await;
                let id = if monster_id.eq_ignore_ascii_case("nearest") {
                    let Some(id) = s.nearest_combat_target() else {
                        s.push_agent_event(
                            "[AttackFailed] No living monster in sight to attack.".to_string(),
                        );
                        continue;
                    };
                    id
                } else {
                    monster_id.clone()
                };
                if let Some(kind) = s.missing_ammo() {
                    info!("Agent has no {kind}, skipping attack on {id}");
                    s.push_agent_event(no_ammo_note(&id, kind));
                    continue;
                }
                id
            };
            info!("Agent attacking monster {resolved_id}, chasing...");
            match chase_monster(state, &resolved_id, *sprint).await {
                ChaseResult::InRange => {
                    let mut s = state.lock().await;
                    if let Some(face_cmd) = s.face_monster_command(&resolved_id) {
                        if let Err(e) = s.send_command(face_cmd).await {
                            error!("Failed to send face-monster move: {e}");
                        }
                    }
                    let cmd = attack_command(resolved_id.clone(), skill.as_ref());
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send attack command: {e}");
                    }
                }
                ChaseResult::Lost(loss) => {
                    warn!("Could not reach monster {resolved_id} ({loss:?}), skipping attack");
                    let mut s = state.lock().await;
                    s.push_agent_event(unreachable_note(&resolved_id, &loss));
                    continue;
                }
                ChaseResult::Error => {
                    warn!("Error while chasing monster {resolved_id}, skipping attack");
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[Unreachable] Could not reach monster {resolved_id}: something went \
                         wrong on the way."
                    ));
                    continue;
                }
            }
            last_attack_target = Some((resolved_id, *sprint));
            continue;
        }

        let player_trade = match action {
            AgentAction::BuyFromPlayer {
                player,
                item,
                quantity,
                max_copper,
                enchant,
            } => Some((
                player,
                PlayerTradeTerms {
                    item: item.clone(),
                    quantity: *quantity,
                    enchant: *enchant,
                    price: PlayerTradePrice::Buy {
                        max_copper: *max_copper,
                    },
                },
            )),
            AgentAction::SellToPlayer {
                player,
                item,
                quantity,
                min_copper,
                enchant,
            } => Some((
                player,
                PlayerTradeTerms {
                    item: item.clone(),
                    quantity: *quantity,
                    enchant: *enchant,
                    price: PlayerTradePrice::Sell {
                        min_copper: *min_copper,
                    },
                },
            )),
            _ => None,
        };
        if let Some((player, terms)) = player_trade {
            let mut s = state.lock().await;
            if let Err(reason) = s.start_player_trade(player, terms).await {
                s.push_agent_event(format!("[PlayerTradeFailed] {reason}"));
            }
            continue;
        }
        if matches!(action, AgentAction::CancelPlayerTrade) {
            state.lock().await.cancel_player_trade().await;
            continue;
        }

        if let AgentAction::UseAbility {
            ability: AgentAbility::HealingPrayer,
            monster_id: target,
        } = action
        {
            let cmd = {
                let mut s = state.lock().await;
                let target = target.as_deref().map(str::trim).unwrap_or_default();
                let (monster_id, target_player_id) = if target.is_empty() || s.names_self(target) {
                    (None, None)
                } else if s.nearby_monsters.contains_key(target) {
                    (Some(target.to_string()), None)
                } else if let Some((id, _)) = s.resolve_nearby_player(target) {
                    (None, Some(id))
                } else {
                    s.push_agent_event(format!(
                        "[HealingPrayerFailed] No player or monster '{target}' is nearby; nothing was sent."
                    ));
                    continue;
                };
                onlinerpg_shared::ClientMessage::UseAbility {
                    ability: onlinerpg_shared::ability::AbilityId::HealingPrayer,
                    monster_id,
                    target_player_id,
                }
            };
            send_ability_and_wait(state, cmd, "healing_prayer").await;
            continue;
        }

        // Haggling: resolve the target player's name to an id and send the
        // offer. The server clamps the modifier and enforces budgets.
        if let AgentAction::OfferDeal {
            player,
            item,
            kind,
            modifier_pct,
            reason,
        } = action
        {
            let mut s = state.lock().await;
            let Some(target_id) = resolve_trade_push_target(&mut s, player, "DealFailed") else {
                continue;
            };
            let kind = match kind.as_deref() {
                Some("sell") => onlinerpg_shared::messages::DealKind::Sell,
                _ => onlinerpg_shared::messages::DealKind::Buy,
            };
            let cmd = onlinerpg_shared::ClientMessage::OfferDeal {
                target_player_id: target_id,
                item_def_id: item.clone(),
                kind,
                modifier_pct: *modifier_pct,
                reason: reason.clone().unwrap_or_default(),
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send offer_deal: {e}");
            }
            continue;
        }

        // Trade-window push: resolve the target player's name to an id and
        // ask the server to open our shop on their client. The server
        // validates range and trading capability; failures come back as a
        // TradeError event.
        if let AgentAction::OpenTrade { player } = action {
            let mut s = state.lock().await;
            let Some(target_id) = resolve_trade_push_target(&mut s, player, "TradeFailed") else {
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::OpenTrade {
                target_player_id: target_id,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send open_trade: {e}");
            } else {
                s.push_agent_event(format!(
                    "[OpenTrade] You asked the server to open your trade window for {player} — \
                     it only appears on their screen if they are within a few meters and accept."
                ));
            }
            continue;
        }

        if let AgentAction::WardrobeStore { item } = action {
            let wardrobe = {
                let s = state.lock().await;
                s.estate_furniture_near(onlinerpg_shared::maid::UNIFORM_WARDROBE, 3.0)
            };
            let Some(chest_id) = wardrobe else {
                state.lock().await.push_agent_event(
                    "[Maid] No uniform wardrobe within reach; stand beside the estate's wardrobe."
                        .to_string(),
                );
                continue;
            };
            let need_open = {
                let s = state.lock().await;
                s.open_family_chest.as_ref().map(|p| p.state.chest_id) != Some(chest_id)
            };
            if need_open {
                let mut s = state.lock().await;
                s.last_estate_chest_kind = None;
                let seen = s.family_chest_replies;
                let cmd = onlinerpg_shared::ClientMessage::OpenEstateChest { chest_id };
                if let Err(e) = s.send_command(cmd).await {
                    error!("Failed to open uniform wardrobe: {e}");
                    continue;
                }
                drop(s);
                wait_for_answer(state, seen, |s| s.family_chest_replies).await;
            }
            let cmd = {
                let s = state.lock().await;
                estate_chest_deposit_command(
                    &s,
                    chest_id,
                    item,
                    None,
                    &spent_units,
                    || "Could not open the uniform wardrobe.".to_string(),
                    || "You may not store items in this uniform wardrobe.".to_string(),
                )
            };
            match cmd {
                Ok((lines, transfer)) => {
                    let mut s = state.lock().await;
                    s.last_estate_chest_kind = None;
                    let seen = s.family_chest_replies;
                    if let Err(e) = s.send_command(transfer).await {
                        error!("Failed to store in uniform wardrobe: {e}");
                    } else {
                        drop(s);
                        for line in lines {
                            *spent_units.entry(line.instance_id).or_default() += line.qty;
                        }
                        wait_for_answer(state, seen, |s| s.family_chest_replies).await;
                    }
                }
                Err(reason) => state
                    .lock()
                    .await
                    .push_agent_event(format!("[Maid] {reason}")),
            }
            continue;
        }

        let direct = match maid_command(state, action).await {
            Some(res) => Some(("[Maid]", res)),
            None => furniture_command(state, action, &spent_units)
                .await
                .map(|res| ("[FurnitureFailed]", res)),
        };
        if let Some((tag, cmd)) = direct {
            let mut s = state.lock().await;
            match cmd {
                Ok(cmd) => {
                    let placed_id = match &cmd {
                        onlinerpg_shared::ClientMessage::PlaceEstateChest {
                            instance_id, ..
                        } => Some(*instance_id),
                        _ => None,
                    };
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send {}: {e}", action.label());
                    } else if let Some(id) = placed_id {
                        *spent_units.entry(id).or_default() += 1;
                    }
                }
                Err(reason) => s.push_agent_event(format!("{tag} {reason}")),
            }
            continue;
        }

        if let AgentAction::OfferPledge { player }
        | AgentAction::OfferBlessing { player }
        | AgentAction::OpenImpound { player }
        | AgentAction::WatchShift { player }
        | AgentAction::MaidDesk { player } = action
        {
            let mut s = state.lock().await;
            let Some((target_player_id, _)) = s.resolve_nearby_player(player) else {
                s.push_agent_event(match action {
                    AgentAction::OfferPledge { .. } => format!(
                        "[Rite] No one named '{player}' is nearby; no pledge form was handed over."
                    ),
                    AgentAction::OfferBlessing { .. } => format!(
                        "[Rite] No one named '{player}' is nearby; no blessing window was opened."
                    ),
                    AgentAction::OpenImpound { .. } => format!(
                        "[Impound] No one named '{player}' is nearby; no reclaim window was opened."
                    ),
                    AgentAction::MaidDesk { .. } => {
                        format!("[Maid] No one named '{player}' is nearby; the roster stayed shut.")
                    }
                    _ => {
                        format!("[Watch] No one named '{player}' is nearby; your roll stayed shut.")
                    }
                });
                continue;
            };
            let cmd = match action {
                AgentAction::OfferPledge { .. } => {
                    onlinerpg_shared::ClientMessage::OfferMergerPledge { target_player_id }
                }
                AgentAction::OfferBlessing { .. } => {
                    onlinerpg_shared::ClientMessage::OfferBlessing { target_player_id }
                }
                AgentAction::OpenImpound { .. } => {
                    onlinerpg_shared::ClientMessage::OfferImpound { target_player_id }
                }
                AgentAction::MaidDesk { .. } => {
                    onlinerpg_shared::ClientMessage::OfferMaidDesk { target_player_id }
                }
                _ => onlinerpg_shared::ClientMessage::OfferWatchShift { target_player_id },
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send {}: {e}", action.label());
            }
            continue;
        }

        if matches!(action, AgentAction::WatchRack) {
            let rack = {
                let s = state.lock().await;
                s.self_player.as_ref().and_then(|p| {
                    s.world_cache
                        .read()
                        .unwrap()
                        .watch_rack_near(&p.position, BOARD_REACH_SEARCH_M)
                })
            };
            let Some((object_id, at, floor_level)) = rack else {
                state.lock().await.push_agent_event(
                    "[Watch] There is no gear rack nearby; it stands by the watch house door \
                     behind Captain Karl's post in Aldermark."
                        .to_string(),
                );
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::WatchRackUse { object_id };
            let failure = "[Watch] You could not get to the gear rack";
            walk_then_send(state, at, floor_level, None, cmd, failure).await;
            continue;
        }

        if matches!(action, AgentAction::WatchWork | AgentAction::WatchAccept) {
            let mut s = state.lock().await;
            let Some(npc_player_id) = s.nearby_guard_captain() else {
                s.push_agent_event(
                    "[Watch] Captain Karl is not in sight; go to his post in Aldermark first."
                        .to_string(),
                );
                continue;
            };
            let cmd = match (action, s.watch_offered.take()) {
                (AgentAction::WatchWork, _) => {
                    onlinerpg_shared::ClientMessage::WatchShiftVisit { npc_player_id }
                }
                (_, Some(sergeant)) => onlinerpg_shared::ClientMessage::WatchShiftAccept {
                    npc_player_id,
                    sergeant,
                },
                (_, None) => {
                    s.push_agent_event(
                        "[Watch] Captain Karl has put no terms to you; ask with watch_work first."
                            .to_string(),
                    );
                    continue;
                }
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send {}: {e}", action.label());
            }
            continue;
        }

        // Party answers need the stored invite: the inviter may be outside
        // the AOI, where name resolution finds nobody.
        if let AgentAction::PartyAccept { player } | AgentAction::PartyDecline { player } = action {
            let accept = matches!(action, AgentAction::PartyAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_party_invites();
            let idx = pick_pending(&s.pending_party_invites, player.as_deref(), |i| {
                &i.inviter_name
            });
            let Some(idx) = idx else {
                s.push_agent_event("[PartyFailed] No pending party invite to answer.".to_string());
                continue;
            };
            let invite = s.pending_party_invites.remove(idx);
            let cmd = onlinerpg_shared::ClientMessage::PartyRespond {
                inviter_id: invite.inviter_id,
                accept,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send party response: {e}");
            } else if !accept {
                s.push_agent_event(format!(
                    "[Party] You declined {}'s invite.",
                    invite.inviter_name
                ));
            }
            continue;
        }

        // Summon answers likewise need the stored request. An accept keeps
        // the entry — retryable after a mid-combat refusal; the teleport (or
        // the TTL) clears it.
        if let AgentAction::SummonAccept { player } | AgentAction::SummonDecline { player } = action
        {
            let accept = matches!(action, AgentAction::SummonAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_party_summons();
            let idx = pick_pending(&s.pending_party_summons, player.as_deref(), |i| {
                &i.caster_name
            });
            let Some(idx) = idx else {
                s.push_agent_event("[SummonFailed] No pending summons to answer.".to_string());
                continue;
            };
            let caster_id = s.pending_party_summons[idx].caster_id;
            let caster_name = s.pending_party_summons[idx].caster_name.clone();
            if !accept {
                s.pending_party_summons.remove(idx);
            }
            let cmd = onlinerpg_shared::ClientMessage::PartySummonRespond { caster_id, accept };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send summon response: {e}");
            } else if s.teleport_pending() {
                wait_for_teleport(state, s).await;
                lost_position = Some("teleport");
                last_attack_target = None;
            } else if !accept {
                s.push_agent_event(format!("[Party] You declined {caster_name}'s summons."));
            }
            continue;
        }

        // Kick and promote need the party roster: resolve the named member
        // and check we actually lead before bothering the server.
        if let AgentAction::PartyKick { player } | AgentAction::PartyPromote { player } = action {
            let kick = matches!(action, AgentAction::PartyKick { .. });
            let verb = if kick { "remove" } else { "promote" };
            let mut s = state.lock().await;
            if s.party_members.is_empty() {
                s.push_agent_event(format!(
                    "[PartyFailed] You are not in a party — nobody to {verb}."
                ));
                continue;
            }
            if s.party_leader != s.self_player_id {
                s.push_agent_event(format!(
                    "[PartyFailed] Only the party leader can {verb} members."
                ));
                continue;
            }
            let member = s
                .party_members
                .iter()
                .find(|m| m.name.eq_ignore_ascii_case(player.trim()));
            let Some(member) = member else {
                let roster = s
                    .party_members
                    .iter()
                    .map(|m| m.name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                s.push_agent_event(format!(
                    "[PartyFailed] '{player}' is not in your party. Members: {roster}."
                ));
                continue;
            };
            let (target_id, target_name) = (member.id, member.name.clone());
            if Some(target_id) == s.self_player_id {
                s.push_agent_event(format!(
                    "[PartyFailed] That names yourself — party_leave quits, and you \
                     already lead. Name another member to {verb}."
                ));
                continue;
            }
            let cmd = if kick {
                onlinerpg_shared::ClientMessage::PartyKick { target_id }
            } else {
                onlinerpg_shared::ClientMessage::PartyPromote { target_id }
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send party {verb}: {e}");
            } else if kick {
                s.push_agent_event(format!("[Party] You removed {target_name} from the party."));
            } else {
                s.push_agent_event(format!("[Party] {target_name} now leads the party."));
            }
            continue;
        }

        // Friend answers need the stored request: the requester may be
        // outside the AOI, like a party inviter.
        if let AgentAction::FriendAccept { player } | AgentAction::FriendDecline { player } = action
        {
            let accept = matches!(action, AgentAction::FriendAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_friend_requests();
            let idx = pick_pending(&s.pending_friend_requests, player.as_deref(), |r| {
                &r.requester_name
            });
            let Some(idx) = idx else {
                s.push_agent_event(
                    "[FriendFailed] No pending friend request to answer.".to_string(),
                );
                continue;
            };
            let request = s.pending_friend_requests.remove(idx);
            let cmd = onlinerpg_shared::ClientMessage::FriendRespond {
                requester_id: request.requester_id,
                accept,
            };
            // Only the decline is ours to report; an accept can still be
            // refused, so its verdict comes from the server (party_accept
            // precedent).
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send friend response: {e}");
            } else if !accept {
                s.push_agent_event(format!(
                    "[Friend] You declined {}'s friend request.",
                    request.requester_name
                ));
            }
            continue;
        }

        if let AgentAction::FamilyAccept { player } | AgentAction::FamilyDecline { player } = action
        {
            let accept = matches!(action, AgentAction::FamilyAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_family_invites();
            let idx = pick_pending(&s.pending_family_invites, player.as_deref(), |i| {
                &i.inviter_name
            });
            let Some(idx) = idx else {
                s.push_agent_event(
                    "[FamilyFailed] No pending family invite to answer.".to_string(),
                );
                continue;
            };
            let invite = s.pending_family_invites.remove(idx);
            let cmd = onlinerpg_shared::ClientMessage::RespondFamilyInvite {
                inviter_id: invite.inviter_id,
                accept,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send family invite response: {e}");
            } else if !accept {
                s.push_agent_event(format!(
                    "[Family] You declined {}'s invite to the {} family.",
                    invite.inviter_name, invite.family_name
                ));
            }
            continue;
        }

        if let AgentAction::FamilyMergeAccept { player }
        | AgentAction::FamilyMergeDecline { player } = action
        {
            let accept = matches!(action, AgentAction::FamilyMergeAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_family_merges();
            let idx = pick_pending(&s.pending_family_merges, player.as_deref(), |m| {
                &m.proposal.proposer_name
            });
            let Some(idx) = idx else {
                s.push_agent_event("[FamilyFailed] No pending merge offer to answer.".to_string());
                continue;
            };
            let merge = s.pending_family_merges.remove(idx);
            let cmd = if Some(merge.proposal.proposer_id) == s.self_player_id {
                onlinerpg_shared::ClientMessage::ConfirmFamilyMerge { accept }
            } else {
                onlinerpg_shared::ClientMessage::RespondFamilyMerge {
                    proposer_id: merge.proposal.proposer_id,
                    accept,
                }
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send family merge response: {e}");
            } else if !accept {
                s.push_agent_event(format!(
                    "[Family] You declined {}'s merge offer.",
                    merge.proposal.proposer_name
                ));
            }
            continue;
        }

        if let AgentAction::FamilyInvite { player } = action {
            let mut s = state.lock().await;
            let refusal = if s.family.is_none() {
                Some("You do not belong to a family.")
            } else if !s.family_may(onlinerpg_shared::family::permission::INVITE) {
                Some("Your family rank may not invite.")
            } else if s.names_self(player.trim()) {
                Some("That names yourself.")
            } else {
                None
            };
            if let Some(refusal) = refusal {
                s.push_agent_event(format!("[FamilyFailed] {refusal}"));
                continue;
            }
            let cmd = onlinerpg_shared::ClientMessage::InviteToFamily {
                name: player.trim().to_string(),
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send family invite: {e}");
            }
            continue;
        }

        if let AgentAction::FamilyMergePropose {
            head,
            keep_name,
            keep_emblem,
            keep_head,
        } = action
        {
            let mut s = state.lock().await;
            if !s.is_family_head() {
                s.push_agent_event(
                    "[FamilyFailed] Only the head of a family can propose a merge.".to_string(),
                );
                continue;
            }
            let cmd = onlinerpg_shared::ClientMessage::ProposeFamilyMerge {
                head_name: head.trim().to_string(),
                terms: onlinerpg_shared::family::FamilyMergeTerms {
                    keep_name: keep_name.side(),
                    keep_emblem: keep_emblem.side(),
                    keep_head: keep_head.side(),
                },
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send family merge offer: {e}");
            }
            continue;
        }

        // Dropping a friend is name-based — the friend may be offline — so
        // check the roster rather than nearby players.
        if let AgentAction::FriendRemove { player } = action {
            let mut s = state.lock().await;
            let name = s
                .friends
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case(player.trim()))
                .map(|f| f.name.clone());
            let Some(name) = name else {
                s.push_agent_event(format!(
                    "[FriendFailed] '{player}' is not on your friend list."
                ));
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::FriendRemove { name: name.clone() };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send friend removal: {e}");
            } else {
                s.push_agent_event(format!("[Friend] You dropped {name} as a friend."));
            }
            continue;
        }

        // Tip a performer's hat: resolve the named hat (or the nearest one
        // that is not ours) and let the server judge wallet and distance —
        // its system messages report the outcome either way.
        if let AgentAction::TipHat { hat, amount } = action {
            let mut s = state.lock().await;
            if *amount <= 0 {
                s.push_agent_event(
                    "[TipFailed] \"amount\" must be a positive number of copper.".to_string(),
                );
                continue;
            }
            let hat_id = match hat {
                Some(id) if s.tip_hats.contains_key(id) => Some(*id),
                Some(id) => {
                    s.push_agent_event(format!(
                        "[TipFailed] No tip hat with id {id} is around — the world state \
                         lists the hats you can see."
                    ));
                    continue;
                }
                None => {
                    let me = s.self_player_id;
                    let my_pos = s.self_player.as_ref().map(|p| p.position);
                    s.tip_hats
                        .values()
                        .filter(|h| Some(h.owner) != me)
                        .min_by(|a, b| match my_pos {
                            Some(p) => a
                                .position
                                .dist_xz_sq(&p)
                                .total_cmp(&b.position.dist_xz_sq(&p)),
                            None => std::cmp::Ordering::Equal,
                        })
                        .map(|h| h.id)
                }
            };
            let Some(hat_id) = hat_id else {
                s.push_agent_event("[TipFailed] No tip hat is laid out near you.".to_string());
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::TipHat {
                hat_id,
                amount: *amount,
                song: None,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send tip: {e}");
            }
            continue;
        }

        // An order taken: the driver walks the kitchen round trip and sets
        // the plate down, so only the guest and the dish are checked here.
        if let AgentAction::Serve { player, dish } = action {
            let mut s = state.lock().await;
            let Some(dish_id) = crate::item_defs::resolve_dish(dish) else {
                s.push_agent_event(format!(
                    "[ServeFailed] '{dish}' is not on the menu: {}.",
                    crate::item_defs::menu_line()
                ));
                continue;
            };
            // We are never in nearby_players, so a plate for ourselves resolves here.
            let seat = if s.names_self(player) {
                s.self_player_id.map(|id| {
                    let me = s.self_player.as_ref();
                    (
                        id,
                        s.own_chair(),
                        me.map_or(String::new(), |p| p.name.clone()),
                    )
                })
            } else {
                s.resolve_nearby_player(player).map(|(id, _)| {
                    let p = &s.nearby_players[&id];
                    let chair = (p.object_type.as_deref() == Some(crate::state::SIT_OBJECT_TYPE))
                        .then_some(p.object_id)
                        .flatten();
                    (id, chair, p.name.clone())
                })
            };
            let Some((guest_id, chair, guest_name)) = seat else {
                s.push_agent_event(format!(
                    "[ServeFailed] No one named '{player}' is nearby; nothing was served."
                ));
                continue;
            };
            let Some(chair_object_id) = chair else {
                s.push_agent_event(format!(
                    "[ServeFailed] {guest_name} is not sitting at a table — a seat first, then \
                     serve."
                ));
                continue;
            };
            match s
                .pending_serve
                .iter_mut()
                .find(|r| r.guest_id == guest_id && r.chair_object_id == chair_object_id)
            {
                Some(r) => r.dishes.push(dish_id.to_string()),
                None => s.pending_serve.push(crate::state::ServeRequest {
                    guest_id,
                    guest_name: guest_name.clone(),
                    chair_object_id,
                    dishes: vec![dish_id.to_string()],
                }),
            }
            s.push_agent_event_quiet(format!(
                "[Serve] You go to fetch the {dish_id} and bring it to {guest_name}'s table \
                 — no move action needed."
            ));
            continue;
        }

        // Wave off a pushed trade window. The offer is stored when ShopState
        // arrives; the server relays the decline to the merchant's agent.
        if matches!(action, AgentAction::DeclineTrade) {
            let mut s = state.lock().await;
            let Some(offer) = s.pushed_trade.take().filter(|t| t.is_live()) else {
                s.push_agent_event(
                    "[TradeFailed] No trade window is open on your screen to decline.".to_string(),
                );
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::DeclineTrade {
                merchant_player_id: offer.merchant_id,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send trade decline: {e}");
            } else {
                s.push_agent_event(format!(
                    "[Trade] You waved off {}'s trade window.",
                    offer.merchant_name
                ));
            }
            continue;
        }

        if let AgentAction::DeleteBookmark { name } = action {
            let mut s = state.lock().await;
            let id = match resolve_bookmark_ref(&s, name) {
                Ok(id) => id,
                Err(reason) => {
                    s.push_agent_event(format!("[BookmarkFailed] {reason}."));
                    continue;
                }
            };
            let cmd = onlinerpg_shared::ClientMessage::DeleteBookmark { id };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send delete_bookmark: {e}");
            }
            continue;
        }

        if let AgentAction::BlessScrolls { qty } = action {
            let blesser = onlinerpg_shared::family::MERGER_OFFICIANT;
            let Some((npc_player_id, _)) =
                reach_merchant(state, "BlessFailed", Some(blesser), None).await
            else {
                continue;
            };
            let mut s = state.lock().await;
            let quantity = qty.unwrap_or_else(|| s.plain_teleport_scrolls());
            if quantity == 0 {
                s.push_agent_event(
                    "[BlessFailed] You carry no plain Scroll of Teleportation.".to_string(),
                );
                continue;
            }
            let cmd = onlinerpg_shared::ClientMessage::BlessScrolls {
                npc_player_id,
                quantity,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send bless_scrolls: {e}");
            }
            continue;
        }

        // Worn gear comes off; other items are equipped or consumed.
        if let AgentAction::Use {
            item,
            bookmark,
            member,
        } = action
        {
            let mut s = state.lock().await;
            let Some((def_id, placed)) = s.find_carried(item) else {
                warn!("use: nothing carried matching '{item}'");
                s.push_agent_event(format!(
                    "[UseFailed] You are not carrying anything called '{item}'."
                ));
                continue;
            };
            let def = crate::item_defs::get(&def_id);
            let cmd = match placed {
                Carried::Worn(slot) => onlinerpg_shared::ClientMessage::UnequipItem { slot },
                Carried::InBag(instance_id) => {
                    if def.is_some_and(|d| d.equip_slot.is_some()) {
                        onlinerpg_shared::ClientMessage::EquipItem { instance_id }
                    } else if let Some(target) = bookmark {
                        let bookmark_id = match resolve_bookmark_ref(&s, target) {
                            Ok(id) => id,
                            Err(reason) => {
                                s.push_agent_event(format!(
                                    "[UseFailed] {reason}; {def_id} was not read."
                                ));
                                continue;
                            }
                        };
                        onlinerpg_shared::ClientMessage::TeleportToBookmark {
                            instance_id,
                            bookmark_id,
                        }
                    } else if let Some(name) = member {
                        let name = name.trim();
                        let Some(member_id) = s
                            .party_members
                            .iter()
                            .find(|m| m.name.eq_ignore_ascii_case(name))
                            .map(|m| m.id)
                        else {
                            let roster: Vec<String> =
                                s.party_members.iter().map(|m| m.name.clone()).collect();
                            s.push_agent_event(format!(
                                "[UseFailed] No party member is called '{name}' (party: {}); {def_id} was not read.",
                                roster.join(", ")
                            ));
                            continue;
                        };
                        onlinerpg_shared::ClientMessage::SummonPartyMember {
                            instance_id,
                            member_id,
                        }
                    } else if def.is_some_and(|d| d.is_consumable()) {
                        onlinerpg_shared::ClientMessage::UseItem { instance_id }
                    } else {
                        s.push_agent_event(format!("[UseFailed] {def_id} cannot be worn or used."));
                        continue;
                    }
                }
            };
            let is_use_item = matches!(cmd, onlinerpg_shared::ClientMessage::UseItem { .. });
            let mount_answered =
                |s: &SharedState| s.mount_replies.wrapping_add(s.system_message_replies);
            let mount_seen = (is_use_item
                && onlinerpg_shared::mount::MountKind::from_item_id(&def_id).is_some())
            .then(|| mount_answered(&s));
            let potion_seen =
                (mount_seen.is_none() && is_use_item && def.is_some_and(|d| d.is_healing_potion()))
                    .then(|| {
                        (
                            s.inventory_replies,
                            s.health_replies,
                            s.system_message_replies,
                        )
                    });
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send use action: {e}");
            } else if s.teleport_pending() {
                wait_for_teleport(state, s).await;
                lost_position = Some("teleport");
                last_attack_target = None;
            } else if let Some(seen) = mount_seen {
                drop(s);
                wait_for_answer(state, seen, mount_answered).await;
            } else if let Some((seen_inv, seen_hp, seen_sys)) = potion_seen {
                drop(s);
                wait_until(state, |s| {
                    (s.inventory_replies != seen_inv && s.health_replies != seen_hp)
                        || s.system_message_replies != seen_sys
                        || s.is_dead()
                })
                .await;
            }
            continue;
        }

        // Sell one or more units of a bag item: resolve the merchant, walk up
        // to them, and send the sale as one all-or-nothing batch. The server
        // owns pricing, proximity and wallet checks and answers with
        // GoldUpdate/InventoryUpdated.
        if let AgentAction::Sell {
            item,
            merchant,
            qty,
            sprint,
        } = action
        {
            let Some((merchant_id, merchant_name)) =
                reach_merchant(state, "SellFailed", merchant.as_deref(), *sprint).await
            else {
                continue;
            };
            let mut s = state.lock().await;
            let Some(copies) = s.find_carried_bag_copies(item, &spent_units) else {
                s.push_agent_event(format!(
                    "[SellFailed] Nothing called '{item}' is left in your bag."
                ));
                continue;
            };
            let CarriedBagCopies::InBag { def_id, copies } = copies else {
                let CarriedBagCopies::WornOnly { def_id } = copies else {
                    unreachable!("InBag already matched above")
                };
                s.push_agent_event(format!(
                    "[SellFailed] {def_id} is equipped — worn gear is not for sale."
                ));
                continue;
            };
            let lines = match resolve_qty_lines(&copies, qty.as_ref()) {
                Ok(lines) => lines,
                Err(reason) => {
                    s.push_agent_event(format!("[SellFailed] {def_id}: {reason}."));
                    continue;
                }
            };
            let total: u32 = lines.iter().map(|l| l.qty).sum();
            let before_gold = s.self_gold;
            let seen_inv = s.inventory_replies;
            let seen_gold = s.gold_replies;
            let seen_trade_err = s.trade_error_replies;
            let seen_sys = s.system_message_replies;
            let cmd = onlinerpg_shared::ClientMessage::SellItems {
                merchant_player_id: merchant_id,
                items: lines.clone(),
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send sell: {e}");
                continue;
            }
            s.clear_pushed_trade(&merchant_id);
            info!(
                "Agent selling {total}x {def_id} [{} instance(s)] to {merchant_name}",
                lines.len()
            );
            drop(s);
            let sold =
                |s: &SharedState| s.inventory_replies != seen_inv && s.gold_replies != seen_gold;
            wait_until(state, |s| {
                sold(s)
                    || s.trade_error_replies != seen_trade_err
                    || s.system_message_replies != seen_sys
                    || s.is_dead()
            })
            .await;
            let mut s = state.lock().await;
            if s.inventory_replies != seen_inv {
                spent_units.clear();
            }
            if sold(&s) {
                let item_label = if total > 1 {
                    format!("{def_id} x{total}")
                } else {
                    def_id
                };
                let payout = match (before_gold, s.self_gold) {
                    (Some(before), Some(after)) if after > before => format!(
                        "+{}, gold: {}",
                        crate::shop_info::format_price(after - before),
                        crate::shop_info::format_price(after)
                    ),
                    (_, Some(after)) => {
                        format!("gold: {}", crate::shop_info::format_price(after))
                    }
                    _ => String::new(),
                };
                let note = if payout.is_empty() {
                    format!("[Sold] {item_label} → {merchant_name}")
                } else {
                    format!("[Sold] {item_label} → {merchant_name} ({payout})")
                };
                s.push_agent_event(note);
            } else if s.trade_error_replies == seen_trade_err
                && s.system_message_replies == seen_sys
            {
                for line in &lines {
                    *spent_units.entry(line.instance_id).or_default() += line.qty;
                }
            }
            continue;
        }

        // Drop one or more units of a bag item where we stand, as one
        // all-or-nothing batch. Stricter than the web client: worn gear must
        // be taken off first.
        if let AgentAction::Drop { item, qty } = action {
            let mut s = state.lock().await;
            let Some(copies) = s.find_carried_bag_copies(item, &spent_units) else {
                s.push_agent_event(format!(
                    "[DropFailed] Nothing called '{item}' is left in your bag."
                ));
                continue;
            };
            let CarriedBagCopies::InBag { def_id, copies } = copies else {
                let CarriedBagCopies::WornOnly { def_id } = copies else {
                    unreachable!("InBag already matched above")
                };
                s.push_agent_event(format!(
                    "[DropFailed] {def_id} is equipped — worn gear cannot be dropped."
                ));
                continue;
            };
            let lines = match resolve_qty_lines(&copies, qty.as_ref()) {
                Ok(lines) => lines,
                Err(reason) => {
                    s.push_agent_event(format!("[DropFailed] {def_id}: {reason}."));
                    continue;
                }
            };
            let total: u32 = lines.iter().map(|l| l.qty).sum();
            let cmd = onlinerpg_shared::ClientMessage::DropItems {
                items: lines.clone(),
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send drop: {e}");
            } else {
                for line in &lines {
                    *spent_units.entry(line.instance_id).or_default() += line.qty;
                }
                info!(
                    "Agent dropped {total}x {def_id} [{} instance(s)]",
                    lines.len()
                );
            }
            continue;
        }

        // Buy a catalog item: resolve the merchant, walk up to them, and
        // send the purchase. The server owns catalog, pricing and gold
        // checks and answers with GoldUpdate/InventoryUpdated or TradeError.
        if let AgentAction::Buy {
            item,
            merchant,
            sprint,
        } = action
        {
            let Some((merchant_id, merchant_name)) =
                reach_merchant(state, "BuyFailed", merchant.as_deref(), *sprint).await
            else {
                continue;
            };
            let mut s = state.lock().await;
            // Match the LLM's spelling against this shop's shelf, so "sword"
            // cannot land on one they do not stock. A resident sells out of a
            // bag we cannot see, so there every item is the best we have.
            let shelf = crate::shop_info::merchant_shop(&merchant_name)
                .map_or_else(crate::item_defs::all_ids, |(catalog, _)| catalog);
            let def_id = crate::item_defs::resolve_named(&shelf, item)
                .unwrap_or_else(|| item.trim())
                .to_string();
            let cmd = onlinerpg_shared::ClientMessage::BuyItem {
                merchant_player_id: merchant_id,
                item_def_id: def_id,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send buy: {e}");
            } else {
                s.clear_pushed_trade(&merchant_id);
                info!("Agent buying {item} from {merchant_name}");
            }
            continue;
        }

        // Buy back a unit sold to this merchant this session, at the exact
        // payout recorded server-side. Entry list arrives via BuybackUpdated.
        if let AgentAction::Buyback {
            item,
            merchant,
            sprint,
        } = action
        {
            let Some((merchant_id, merchant_name)) =
                reach_merchant(state, "BuybackFailed", merchant.as_deref(), *sprint).await
            else {
                continue;
            };
            let mut s = state.lock().await;
            let entries = s
                .merchant_buyback
                .get(&merchant_id)
                .cloned()
                .unwrap_or_default();
            if entries.is_empty() {
                s.push_agent_event(format!(
                    "[BuybackFailed] Nothing of yours is waiting with {merchant_name} — the \
                     [Buyback] event after a sale lists what they still hold."
                ));
                continue;
            }
            // Match against what they actually hold, not every item in the
            // game — a name that resolves elsewhere is a miss here.
            let held: Vec<&str> = entries.iter().map(|e| e.item_def_id.as_str()).collect();
            let want = crate::item_defs::resolve_named(&held, item)
                .unwrap_or_else(|| item.trim())
                .to_string();
            // Same def, different enchants: take the best one back — the payout
            // was the same, so nothing else tells them apart.
            let Some(entry) = entries
                .iter()
                .filter(|e| e.item_def_id == want)
                .max_by_key(|e| e.enchant)
            else {
                s.push_agent_event(format!(
                    "[BuybackFailed] {merchant_name}'s buyback list has no '{item}' — it holds: {}.",
                    held.join(", ")
                ));
                continue;
            };
            let cmd = onlinerpg_shared::ClientMessage::BuybackItem {
                merchant_player_id: merchant_id,
                entry_id: entry.entry_id,
            };
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send buyback: {e}");
            } else {
                s.clear_pushed_trade(&merchant_id);
                info!(
                    "Agent buying back {want} [entry {}] from {merchant_name}",
                    entry.entry_id
                );
            }
            continue;
        }

        if let Some((board, sprint)) = action.notice_board() {
            let cmd = match board.and_then(|b| Ok((b, notice_board_command(action, b)?))) {
                Ok(cmd) => cmd,
                Err(reason) => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!("[BoardFailed] {reason}."));
                    continue;
                }
            };
            let (board, cmd) = cmd;
            let spot = {
                let s = state.lock().await;
                board_spot(&s, board)
            };
            let Some((pos, floor_level)) = spot else {
                let mut s = state.lock().await;
                s.push_agent_event(match board {
                    NoticeBoardRef::Village { object_id } => format!(
                        "[BoardFailed] There is no notice board {object_id} nearby — use a \
                         board_id the world state lists."
                    ),
                    NoticeBoardRef::Estate { furniture_id } => format!(
                        "[BoardFailed] There is no family notice board {furniture_id} of your \
                         family nearby — use a family_board_id the world state lists."
                    ),
                });
                continue;
            };
            let failure = match board {
                NoticeBoardRef::Village { object_id } => {
                    format!("[BoardFailed] You could not get to notice board {object_id}")
                }
                NoticeBoardRef::Estate { furniture_id } => {
                    format!("[BoardFailed] You could not get to family notice board {furniture_id}")
                }
            };
            walk_then_send(state, pos, floor_level, sprint, cmd, &failure).await;
            continue;
        }

        if let Some(sprint) = action.mail() {
            let mailbox = {
                let s = state.lock().await;
                s.self_player.as_ref().and_then(|p| {
                    s.world_cache
                        .read()
                        .unwrap()
                        .mailboxes_near(&p.position, BOARD_REACH_SEARCH_M)
                        .into_iter()
                        .next()
                        .map(|(_, m)| m)
                })
            };
            let Some(mailbox) = mailbox else {
                let mut s = state.lock().await;
                s.push_agent_event(
                    "[MailFailed] There is no mailbox nearby — go to one the world state lists."
                        .to_string(),
                );
                continue;
            };
            let cmd = match mail_command(action, mailbox.mailbox) {
                Ok(cmd) => cmd,
                Err(reason) => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!("[MailFailed] {reason}."));
                    continue;
                }
            };
            walk_then_send(
                state,
                mailbox.position,
                mailbox.floor_level,
                sprint,
                cmd,
                "[MailFailed] You could not get to the mailbox",
            )
            .await;
            continue;
        }

        if let Some((kind, asked, transfer, sprint)) = action.estate_chest() {
            let tag = kind.fail_tag();
            let noun = kind.noun();
            let chest = {
                let mut s = state.lock().await;
                let opened = s.open_family_chest.as_ref().map(|p| p.state.chest_id);
                match s.estate_chest_target(kind, asked, BOARD_REACH_SEARCH_M) {
                    None => {
                        let reason = match kind {
                            crate::state::EstateChestKind::Family => {
                                "There is no family chest of your family nearby — use a chest_id the world state lists"
                            }
                            crate::state::EstateChestKind::Storage => {
                                "There is no storage chest nearby — use a chest_id the world state lists"
                            }
                        };
                        s.push_agent_event(format!("[{tag}] {reason}."));
                        continue;
                    }
                    Some(c) if transfer && opened != Some(c.id) => {
                        s.push_agent_event(format!(
                            "[{tag}] Open {noun} {} first to see what it holds.",
                            c.id
                        ));
                        continue;
                    }
                    Some(c) => c,
                }
            };
            let reached = walk_to_point(
                state,
                chest.position,
                chest.floor_level,
                BOARD_ARRIVE_M,
                sprint,
            )
            .await
            .shortfall();
            let mut s = state.lock().await;
            if let Some(why) = reached {
                s.push_agent_event(format!(
                    "[{tag}] You could not get to {noun} {}{why}.",
                    chest.id
                ));
                continue;
            }
            let cmd = match estate_chest_command(&s, action, chest.id, &spent_units) {
                Ok(cmd) => cmd,
                Err(reason) => {
                    s.push_agent_event(format!("[{tag}] {reason}."));
                    continue;
                }
            };
            s.last_estate_chest_kind = Some(kind);
            let answered = move |s: &SharedState| {
                if transfer {
                    s.family_chest_updates
                } else {
                    s.family_chest_replies
                }
            };
            let seen = answered(&s);
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send {noun} action: {e}");
                continue;
            }
            drop(s);
            wait_for_answer(state, seen, answered).await;
            continue;
        }

        if let AgentAction::Sit { chair_id, sprint } = action {
            sit_on_chair(state, *chair_id, *sprint).await;
            continue;
        }

        if matches!(action, AgentAction::Stand) {
            let event = if stand_up(state).await {
                "[Stood] You get up."
            } else {
                "[StandFailed] You are not sitting or lying down."
            };
            state.lock().await.push_agent_event(event.to_string());
            continue;
        }

        if let AgentAction::EatMeal { meal_id } = action {
            let mut s = state.lock().await;
            let resolved = meal_id.or_else(|| {
                let sp = s.self_player.as_ref()?;
                s.meals
                    .values()
                    .filter(|m| {
                        !m.eaten
                            && m.floor_level == sp.floor_level
                            && (Some(m.for_player) == s.self_player_id
                                || (sp.object_id == Some(m.seat_object_id)
                                    && sp.object_type.as_deref() == Some(m.seat_kind.as_str())))
                    })
                    .min_by(|a, b| {
                        a.position
                            .dist_xz_sq(&sp.position)
                            .total_cmp(&b.position.dist_xz_sq(&sp.position))
                    })
                    .map(|m| m.id)
            });
            match resolved {
                Some(meal_id) => {
                    if let Err(e) = s
                        .send_command(onlinerpg_shared::ClientMessage::EatMeal { meal_id })
                        .await
                    {
                        error!("Failed to send eat_meal: {e}");
                    }
                }
                None => s.push_agent_event(
                    "[MealFailed] No uneaten plate is served at your seat or bed.".to_string(),
                ),
            }
            continue;
        }

        // Smash a breakable prop in our own room: cross to the cell beside it
        // and ask the server, which owns the floor, proximity and kind checks.
        // Only a prop we share a room with counts, the way `open_chest` only
        // reaches the chests in sight. Chest props go through that action.
        if let AgentAction::BreakProp { prop_id, sprint } = action {
            let sighted = {
                let s = state.lock().await;
                s.dungeon_here()
                    .zip(
                        s.breakables_in_sight()
                            .into_iter()
                            .find(|b| b.prop_id == *prop_id),
                    )
                    .map(|(d, prop)| (d.id.clone(), s.self_floor_level, prop))
            };
            let Some((entrance_id, floor_level, prop)) = sighted else {
                let mut s = state.lock().await;
                let depth = s.self_floor_level.unsigned_abs();
                let smashed = s
                    .dungeon_here()
                    .is_some_and(|d| s.is_prop_broken(&d.id, depth, *prop_id));
                s.push_agent_event(if smashed {
                    format!("[PropFailed] Prop {prop_id} is already smashed.")
                } else {
                    format!(
                        "[PropFailed] Prop {prop_id} is not a barrel or crate standing in this \
                         room — smash one of the props the world state lists."
                    )
                });
                continue;
            };
            let (pos, floor, range) = approach_beside(&prop.position, prop.approach, floor_level);
            match walk_to_point(state, pos, floor, range, *sprint).await {
                ChaseResult::InRange => {
                    let mut s = state.lock().await;
                    if let Some(face_cmd) = s.face_position_command(prop.position) {
                        if let Err(e) = s.send_command(face_cmd).await {
                            error!("Failed to send face-prop move: {e}");
                        }
                    }
                    let cmd = onlinerpg_shared::ClientMessage::BreakDungeonProp {
                        entrance_id,
                        depth: floor_level.unsigned_abs(),
                        prop_id: *prop_id,
                    };
                    let sent = if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send break_prop: {e}");
                        false
                    } else {
                        info!("Agent requested break on prop {prop_id}");
                        true
                    };
                    drop(s);
                    if sent {
                        tokio::time::sleep(std::time::Duration::from_millis(PROP_SWING_WAIT_MS))
                            .await;
                    }
                }
                ChaseResult::Lost(loss) => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[PropFailed] You could not get to prop {prop_id} — {}.",
                        loss.clause()
                    ));
                }
                ChaseResult::Error => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[PropFailed] You could not get to prop {prop_id}."
                    ));
                }
            }
            continue;
        }

        // Open a chest in our own room: cross to it and ask the server. Only a
        // chest we share a room with counts, so this walks what a web player's
        // click walks and never routes to one the agent has not found.
        if let AgentAction::OpenChest {
            chest: want,
            sprint,
        } = action
        {
            let target = {
                let s = state.lock().await;
                let sighted = s.chests_in_sight();
                pick_chest(&sighted, want.as_deref())
                    .copied()
                    .zip(s.dungeon_here())
                    .map(|(c, d)| (c, d.id.clone(), s.self_floor_level))
            };
            let Some((chest, entrance_id, chest_floor)) = target else {
                let mut s = state.lock().await;
                s.push_agent_event(
                    "[ChestFailed] You see no chest in this room — go and find one.".to_string(),
                );
                continue;
            };
            let (pos, floor, range) = approach_beside(&chest.position, chest.approach, chest_floor);
            match walk_to_point(state, pos, floor, range, *sprint).await {
                ChaseResult::InRange => {
                    let depth = chest_floor.unsigned_abs();
                    let mut s = state.lock().await;
                    s.chest_open_sent(&entrance_id, depth, chest.kind);
                    let cmd = match chest.kind {
                        ChestKind::Treasure => {
                            onlinerpg_shared::ClientMessage::OpenDungeonChest { entrance_id }
                        }
                        ChestKind::Prop(prop_id) => {
                            onlinerpg_shared::ClientMessage::OpenDungeonProp {
                                entrance_id,
                                depth,
                                prop_id,
                            }
                        }
                    };
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send open_chest: {e}");
                    } else {
                        info!("Agent requested chest open ({:?})", chest.kind);
                    }
                }
                ChaseResult::Lost(loss) => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[ChestFailed] You did not reach the chest — {}.",
                        loss.clause()
                    ));
                }
                ChaseResult::Error => {
                    let mut s = state.lock().await;
                    s.push_agent_event(
                        "[ChestFailed] You did not reach the chest — something went wrong \
                         on the way."
                            .to_string(),
                    );
                }
            }
            continue;
        }

        if let AgentAction::Pickup { item, sprint } = action {
            let (instance_id, def_id) = {
                let mut s = state.lock().await;
                let Some((instance_id, def_id)) = resolve_ground_item(&s, item) else {
                    warn!("pickup: nothing in sight matches '{item}'");
                    let note = match item.as_id().and_then(|id| {
                        s.self_bag
                            .iter()
                            .find(|bag_item| bag_item.instance_id == id)
                    }) {
                        Some(bag_item) => format!(
                            "[PickupFailed] Item [id {}] ({}) is already in your bag.",
                            bag_item.instance_id, bag_item.item_def_id
                        ),
                        None => format!(
                            "[PickupFailed] No item matching '{item}' is on the ground nearby."
                        ),
                    };
                    s.push_agent_event(note);
                    continue;
                };
                if let Some(owner) = s.ground_item(instance_id).and_then(|i| s.loot_claimant(i)) {
                    s.push_agent_event(format!(
                        "[PickupFailed] The {def_id} is {owner}'s loot for now."
                    ));
                    continue;
                }
                (instance_id, def_id)
            };
            match walk_to_ground_item(state, instance_id, *sprint).await {
                ChaseResult::InRange => {
                    let mut s = state.lock().await;
                    if let Err(e) = s
                        .send_command(onlinerpg_shared::ClientMessage::PickupStarted)
                        .await
                    {
                        error!("Failed to send pickup animation: {e}");
                    }
                    drop(s);
                    tokio::time::sleep(std::time::Duration::from_millis(PICKUP_GRAB_DELAY_MS))
                        .await;
                    let mut s = state.lock().await;
                    if s.is_dead() {
                        continue;
                    }
                    s.last_pickup = None;
                    let is_coin_pile = def_id == onlinerpg_shared::inventory::COIN_PILE_ITEM_ID;
                    let reward_replies = |s: &SharedState| {
                        if is_coin_pile {
                            s.gold_replies
                        } else {
                            s.inventory_replies
                        }
                    };
                    let seen_sys = s.system_message_replies;
                    let seen_reward = reward_replies(&s);
                    if let Err(e) = s
                        .send_command(onlinerpg_shared::ClientMessage::PickupItem { instance_id })
                        .await
                    {
                        error!("Failed to send pickup: {e}");
                        continue;
                    }
                    drop(s);
                    wait_until(state, |s| {
                        s.last_pickup
                            .as_ref()
                            .is_some_and(|o| o.instance_id == instance_id)
                            || (s.system_message_replies != seen_sys
                                && reward_replies(s) == seen_reward)
                            || s.is_dead()
                    })
                    .await;
                    let mut s = state.lock().await;
                    if let Some(outcome) = s
                        .last_pickup
                        .take()
                        .filter(|o| o.instance_id == instance_id)
                    {
                        info!("Agent picked up {def_id} [id {instance_id}]");
                        if !is_coin_pile {
                            use std::fmt::Write as _;
                            let mut msg = format!("[Pickup] You picked up {def_id}");
                            if outcome.taken > 1 {
                                let _ = write!(msg, " x{}", outcome.taken);
                            }
                            if outcome.remaining > 0 {
                                let _ = write!(msg, " ({} left on the ground)", outcome.remaining);
                            }
                            msg.push('.');
                            s.push_agent_event(msg);
                        }
                    } else if s.system_message_replies == seen_sys && !s.is_dead() {
                        warn!(
                            "pickup: timed out waiting for server reply for {def_id} [id {instance_id}]"
                        );
                        s.push_agent_event(format!(
                            "[PickupFailed] No response when picking up {def_id}."
                        ));
                    }
                }
                ChaseResult::Lost(loss) => {
                    warn!("pickup: could not reach {def_id} [id {instance_id}] ({loss:?})");
                    let why = match loss {
                        LostReason::TargetGone => {
                            "it was taken or despawned before you got there".to_string()
                        }
                        other => other.clause(),
                    };
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[PickupFailed] You could not reach the {def_id} — {why}."
                    ));
                }
                ChaseResult::Error => {
                    error!("pickup: error while walking to {def_id} [id {instance_id}]");
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[PickupFailed] Something went wrong on the way to the {def_id}."
                    ));
                }
            }
            continue;
        }

        // Handle move actions with pathfinding
        if let AgentAction::Move {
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
            then_attack_nearest,
        } = action
        {
            let sprint = *sprint;
            let stop_on_attack = *stop_on_attack;
            let then_attack_nearest = *then_attack_nearest;
            let start_floor = if then_attack_nearest {
                Some(state.lock().await.self_floor_level)
            } else {
                None
            };
            // A name resolves across every namespace the world state prints,
            // and that decides which mover runs.
            let named = target.as_deref().map(str::trim).filter(|s| !s.is_empty());
            let resolved = match named {
                Some(name) => {
                    let mut s = state.lock().await;
                    match s.resolve_move_target(name) {
                        Ok(t) => Some(t),
                        Err(e) => {
                            warn!("move: could not resolve target '{name}' ({e:?})");
                            s.push_agent_event(move_target_failure(&e));
                            continue;
                        }
                    }
                }
                None => None,
            };

            let reached_for_combat = match (resolved, *depth) {
                (Some(MoveTarget::Dungeon { id, .. }), depth) => {
                    move_to_dungeon_floor(
                        state,
                        depth,
                        x.zip(*z),
                        Some(&id),
                        sprint,
                        stop_on_attack,
                    )
                    .await
                }
                (None, Some(d)) => {
                    move_to_dungeon_floor(state, Some(d), x.zip(*z), None, sprint, stop_on_attack)
                        .await
                }
                (Some(other), Some(d)) => {
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[MoveFailed] \"depth\": {d} only goes with a dungeon name, but \
                         '{}' is {}. Move to it without a depth, or name a dungeon.",
                        named.unwrap_or_default(),
                        describe_target(&other)
                    ));
                    continue;
                }
                (Some(MoveTarget::Character { id, name }), None) => {
                    match approach_player(state, &id, sprint).await {
                        ChaseResult::InRange => {
                            info!("Agent walked up to {name}");
                            let mut s = state.lock().await;
                            if let Some(face_cmd) = s.face_player_command(&id) {
                                if let Err(e) = s.send_command(face_cmd).await {
                                    error!("Failed to send face-character move: {e}");
                                }
                            }
                            s.push_agent_event(format!(
                                "[Arrived] You walked up to character {} ({name}) and now stand \
                                 right next to them. No further movement is needed to interact.",
                                id.get()
                            ));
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
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] You could not reach {name} — {why}."
                            ));
                            false
                        }
                        ChaseResult::Error => {
                            error!("move: error while approaching '{name}'");
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] Something went wrong walking to {name}."
                            ));
                            false
                        }
                    }
                }
                (Some(MoveTarget::Monster { id }), None) => {
                    match chase_monster(state, &id, sprint).await {
                        ChaseResult::InRange => {
                            info!("Agent walked up to monster {id}");
                            let mut s = state.lock().await;
                            if let Some(face_cmd) = s.face_monster_command(&id) {
                                if let Err(e) = s.send_command(face_cmd).await {
                                    error!("Failed to send face-monster move: {e}");
                                }
                            }
                            s.push_agent_event(format!(
                                "[Arrived] You stand within striking distance of {id}. \
                                 Attack it with {{\"type\": \"attack\", \"target\": \"{id}\"}}."
                            ));
                            true
                        }
                        ChaseResult::Lost(loss) => {
                            warn!("move: could not reach monster {id} ({loss:?})");
                            let mut s = state.lock().await;
                            s.push_agent_event(unreachable_note(&id, &loss));
                            false
                        }
                        ChaseResult::Error => {
                            error!("move: error while chasing monster {id}");
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] Something went wrong walking to {id}."
                            ));
                            false
                        }
                    }
                }
                (Some(MoveTarget::GroundItem { instance_id, name }), None) => {
                    match walk_to_ground_item(state, instance_id, sprint).await {
                        ChaseResult::InRange => {
                            info!("Agent walked to ground item {name} [{instance_id}]");
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[Arrived] You stand over ground item {instance_id} ({name}). \
                                 Take it with {{\"type\": \"pickup\", \"target\": \
                                 {instance_id}}}."
                            ));
                            true
                        }
                        ChaseResult::Lost(loss) => {
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] You did not reach {name} [id {instance_id}] — {}.",
                                loss.clause()
                            ));
                            false
                        }
                        ChaseResult::Error => {
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] Something went wrong walking to {name}."
                            ));
                            false
                        }
                    }
                }
                (Some(MoveTarget::Prop { prop_id }), None) => {
                    walk_to_sighting(
                        state,
                        prop_approach(state, prop_id).await,
                        &format!("prop {prop_id}"),
                        sprint,
                    )
                    .await
                }
                (Some(MoveTarget::Chest { selector }), None) => {
                    match chest_approach(state, &selector).await {
                        Some((approach, label)) => {
                            walk_to_sighting(state, Some(approach), label, sprint).await
                        }
                        None => walk_to_sighting(state, None, "the selected chest", sprint).await,
                    }
                }
                (Some(MoveTarget::Place { name, x, z, floor }), None) => {
                    let resolved = {
                        let mut s = state.lock().await;
                        if s.self_floor_level < 0 {
                            s.push_agent_event(format!(
                                "[MoveFailed] {name} is above ground — come back up with \
                                 {{\"type\": \"move\", \"depth\": 0}} first."
                            ));
                            None
                        } else {
                            let (gx, gz) = s.walkable_near(x, z, floor);
                            Some((gx, gz, stop_on_attack.then_some(s.self_attacked_count())))
                        }
                    };
                    if let Some((gx, gz, stop_after)) = resolved {
                        execute_move_and_report(
                            state,
                            Some(&name),
                            (gx, gz),
                            floor,
                            sprint,
                            stop_after,
                        )
                        .await
                    } else {
                        false
                    }
                }
                (None, None) => {
                    let goal = {
                        let s = state.lock().await;
                        let pp = s.self_player.as_ref().map(|p| &p.position);
                        let basis = s.self_player.as_ref().map(|p| MoveBasis {
                            heading: p.rotation,
                            camera_yaw: s.watch_camera_yaw,
                        });
                        resolve_move_goal(x, z, direction, distance, pp, basis)
                    };
                    match goal {
                        Ok((gx, gz)) => {
                            let resolved = {
                                let mut s = state.lock().await;
                                match s.resolve_goal(gx, gz, *floor) {
                                    Ok((cx, cz, f)) => Some((
                                        cx,
                                        cz,
                                        f,
                                        stop_on_attack.then_some(s.self_attacked_count()),
                                    )),
                                    Err(why) => {
                                        warn!(
                                            "move: refused ({gx:.1}, {gz:.1}) floor {floor:?}: {why}"
                                        );
                                        s.push_agent_event(format!(
                                            "[MoveFailed] You cannot go to ({gx:.1}, {gz:.1}): {why}."
                                        ));
                                        None
                                    }
                                }
                            };
                            if let Some((gx, gz, path_floor, stop_after)) = resolved {
                                execute_move_and_report(
                                    state,
                                    None,
                                    (gx, gz),
                                    path_floor,
                                    sprint,
                                    stop_after,
                                )
                                .await
                            } else {
                                false
                            }
                        }
                        Err(GoalError::BadDirection(dir)) => {
                            warn!("move: '{dir}' is not a direction");
                            let mut s = state.lock().await;
                            s.push_agent_event(format!(
                                "[MoveFailed] '{dir}' is not a direction, so you stayed put. \
                                 Use 16-point compass words (north, nne, ne, ...), screen \
                                 directions (up, down, left, right, up-right, ..., 1oclock..12oclock), \
                                 or facing directions (forward, back)."
                            ));
                            false
                        }
                        Err(GoalError::NoGoal) => {
                            warn!("move: no usable goal (x={x:?} z={z:?} dir={direction:?} dist={distance:?})");
                            let mut s = state.lock().await;
                            s.push_agent_event(
                                "[MoveFailed] That move had no usable goal — give a target, \
                                 both x and z, or a direction with a distance."
                                    .to_string(),
                            );
                            false
                        }
                    }
                }
            };
            if let Some(start_floor) = start_floor.filter(|_| reached_for_combat) {
                let floor_changed = state.lock().await.self_floor_level != start_floor;
                if let Some(monster_id) = pick_nearest_after_move(state, floor_changed).await {
                    last_attack_target = Some((monster_id, sprint));
                }
            }
            continue;
        }

        if matches!(action, AgentAction::Respawn { at } if at.as_deref() == Some("nearby")) {
            let need_fetch = {
                let mut s = state.lock().await;
                if s.respawn_options.is_none() {
                    let seen = s.respawn_options_replies;
                    let should_send =
                        !s.respawn_options_requested || s.take_respawn_options_request();
                    if should_send {
                        s.respawn_options_requested = true;
                        match s
                            .send_command(onlinerpg_shared::ClientMessage::RequestRespawnOptions)
                            .await
                        {
                            Ok(()) => Some(seen),
                            Err(e) => {
                                error!("Failed to request respawn options: {e}");
                                None
                            }
                        }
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
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send nearby respawn: {e}");
                    }
                }
                None => {
                    s.push_agent_event(
                        "[RespawnFailed] No nearby public shelter is open where you fell."
                            .to_string(),
                    );
                }
            }
            continue;
        }

        let ability_cmd = {
            let mut s = state.lock().await;
            if let AgentAction::Say { message } = action {
                if s.refuses_play_command(message) {
                    continue;
                }
            }
            if let AgentAction::Recite { verses } = action {
                match s.begin_recital(verses) {
                    Ok(()) => s.recited_this_turn = true,
                    Err(reason) => s.push_agent_event(format!("[ActionFailed] recite: {reason}")),
                }
                continue;
            }
            // The server answers a friendless player with nothing at all, so
            // asking would leave the LLM waiting on an event that never comes.
            if matches!(action, AgentAction::FriendsOnline) && s.friends.is_empty() {
                s.push_agent_event(
                    "[FriendsOnline] Your friend list is empty — nobody to check on.".to_string(),
                );
                continue;
            }
            let player_pos = s.self_player.as_ref().map(|p| &p.position).cloned();
            if let Some(cmd) = action_to_command(action, player_pos.as_ref()) {
                if matches!(action, AgentAction::UseAbility { .. }) {
                    Some(cmd)
                } else {
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send agent command: {e}");
                    }
                    None
                }
            } else {
                None
            }
        };
        if let Some(cmd) = ability_cmd {
            send_ability_and_wait(state, cmd, "agent command").await;
        }
    }

    if let Some((prev, mark)) = pending.take() {
        settle_action(state, prev, mark).await;
    }

    if let Some(failed) = lost_position.filter(|_| !skipped.is_empty()) {
        let mut s = state.lock().await;
        s.push_agent_event(format!(
            "[Aborted] Your {failed} invalidated the previous position, so the remaining \
             position-dependent actions did not run: {}. Reissue what still applies.",
            skipped.join(", ")
        ));
    }

    last_attack_target
}

/// Resolve the player a trade push (offer_deal / open_trade) names,
/// applying the shared gates: they must be nearby, human (the server
/// rejects NPC targets anyway; refusing here keeps a false exchange out of
/// the LLM's context), and outside the decline cooldown. Pushes the
/// failure event under `tag`; `None` means the action is done.
fn resolve_trade_push_target(
    s: &mut SharedState,
    player: &str,
    tag: &str,
) -> Option<onlinerpg_shared::PlayerId> {
    let Some((target_id, target_is_official_npc)) = s.resolve_nearby_player(player) else {
        warn!("{tag}: no nearby player named '{player}'");
        s.push_agent_event(format!(
            "[{tag}] No player named '{player}' is nearby; nothing was sent."
        ));
        return None;
    };
    if target_is_official_npc {
        s.push_agent_event(format!(
            "[{tag}] {player} is an NPC — trade offers and windows are for player \
             travelers only. Drop the subject."
        ));
        return None;
    }
    if s.trade_offer_blocked(&target_id) {
        s.push_agent_event(format!(
            "[{tag}] {player} waved off your trade window not long ago — no trade \
             pushes at them for now; just talk."
        ));
        return None;
    }
    Some(target_id)
}

/// Resolve the trader an LLM action named and walk up to them, answering with
/// their id and registry name. Trading is NPC-only server-side ("That
/// character is not a trader"), so a fellow traveler is refused here instead
/// of after a round trip. `tag` labels the failure event; `None` means the
/// event is already pushed and the action is done.
async fn reach_merchant(
    state: &Arc<Mutex<SharedState>>,
    tag: &str,
    merchant: Option<&str>,
    sprint: Option<bool>,
) -> Option<(onlinerpg_shared::PlayerId, String)> {
    let resolved = {
        let mut s = state.lock().await;
        let id = match merchant {
            // Named merchant: resolve by name.
            Some(name) => match s.resolve_nearby_player(name) {
                Some((id, true)) => Some(id),
                Some((_, false)) => {
                    s.push_agent_event(format!(
                        "[{tag}] {name} is a fellow traveler, not a shopkeeper — trading is \
                         with NPC merchants only."
                    ));
                    None
                }
                None => {
                    s.push_agent_event(format!("[{tag}] No one named '{name}' is nearby."));
                    None
                }
            },
            // No merchant given: aim at the nearest NPC merchant in range.
            None => {
                let nearest = s.nearest_merchant();
                if nearest.is_none() {
                    s.push_agent_event(format!(
                        "[{tag}] No merchant is nearby — walk to one first."
                    ));
                }
                nearest
            }
        };
        id.map(|id| (id, super::prompt::player_name(&s, &id)))
    };
    let (id, name) = resolved?;
    match approach_player(state, &id, sprint).await {
        ChaseResult::InRange => Some((id, name)),
        ChaseResult::Lost(loss) => {
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[{tag}] You could not reach {name} — {}.",
                loss.clause()
            ));
            None
        }
        ChaseResult::Error => {
            let mut s = state.lock().await;
            s.push_agent_event(format!("[{tag}] You could not reach {name}."));
            None
        }
    }
}

async fn send_ability_and_wait(
    state: &Arc<Mutex<SharedState>>,
    cmd: onlinerpg_shared::ClientMessage,
    label: &str,
) {
    let wait_seen = {
        let mut s = state.lock().await;
        let seen = s.ability_replies;
        let sent_before = s.action_progress().commands_sent;
        if let Err(e) = s.send_command(cmd).await {
            error!("Failed to send {label}: {e}");
            None
        } else {
            (s.action_progress().commands_sent > sent_before).then_some(seen)
        }
    };
    if let Some(seen) = wait_seen {
        wait_for_answer(state, seen, |s| s.ability_replies).await;
    }
}

async fn pick_nearest_after_move(
    state: &Arc<Mutex<SharedState>>,
    floor_changed: bool,
) -> Option<String> {
    let deadline =
        floor_changed.then(|| tokio::time::Instant::now() + std::time::Duration::from_millis(250));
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
            if deadline.is_none_or(|d| tokio::time::Instant::now() >= d) {
                s.push_agent_event("[Combat] No living monster in sight on arrival.".to_string());
                return None;
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

/// Walk to a dungeon floor. `depth` counts downward from the surface (1 is the
/// first floor below ground, 0 leaves the dungeon); the sign the LLM writes is
/// ignored. Runs in two legs — surface approach, then descent — because a
/// cross-floor A* started from across the map exhausts its node budget long
/// before it reaches the stairs.
async fn move_to_dungeon_floor(
    state: &Arc<Mutex<SharedState>>,
    depth: Option<i32>,
    goal_xz: Option<(f32, f32)>,
    named: Option<&str>,
    sprint: Option<bool>,
    stop_on_attack: bool,
) -> bool {
    // No depth means "walk to that entrance and stop there", which only a
    // named dungeon can ask for.
    let depth = depth.map(|d| d.unsigned_abs().min(u8::MAX as u32) as u8);

    let (dungeon, outside, floor_level, stop_after) = {
        let mut s = state.lock().await;
        let Some(position) = s.self_player.as_ref().map(|p| p.position) else {
            return false;
        };
        if depth == Some(0) && s.self_floor_level >= 0 {
            s.push_agent_event(
                "[Arrived] You are already above ground — there is no dungeon to leave."
                    .to_string(),
            );
            return true;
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
            s.push_agent_event("[MoveFailed] There is no dungeon here to go into.".to_string());
            return false;
        };
        if depth.is_some_and(|d| d > dungeon.max_depth()) {
            s.push_agent_event(format!(
                "[MoveFailed] {} only goes down to floor {}.",
                dungeon.name,
                dungeon.max_depth()
            ));
            return false;
        }
        s.request_dungeon_doors_here();
        let outside = !dungeon.footprint_contains(position.x, position.z);
        let stop_after = stop_on_attack.then_some(s.self_attacked_count());
        (dungeon, outside, s.self_floor_level, stop_after)
    };

    // A bare "go to X" from underground asks to be at X, and we already are;
    // walking the surface grid from three floors down would report the
    // opposite of what happened.
    if depth.is_none() && floor_level < 0 {
        let mut s = state.lock().await;
        let ok = !outside;
        s.push_agent_event(if outside {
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
        });
        return ok;
    }

    // Leg 1: get onto the dungeon's own grid on the surface.
    if outside || depth.is_none_or(|d| d == 0) {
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
            match execute_move(state, x, z, floor, sprint, stop_after).await {
                MoveResult::Blocked(LostReason::Attacked) => {
                    push_dungeon_attack_stop(state, &dungeon.name).await;
                    return true;
                }
                MoveResult::Blocked(_) => {
                    warn!("Could not reach the {} entrance", dungeon.name);
                    let mut s = state.lock().await;
                    s.push_agent_event(format!(
                        "[MoveFailed] You could not reach the entrance of {}.",
                        dungeon.name
                    ));
                    return false;
                }
                MoveResult::Died => return false,
                MoveResult::Arrived | MoveResult::Error => {}
            }
        }
        state.lock().await.request_dungeon_doors_here();
        match depth {
            Some(0) => {
                info!("Agent left {}", dungeon.name);
                let mut s = state.lock().await;
                s.push_agent_event(format!("[Arrived] You are back outside {}.", dungeon.name));
                return true;
            }
            None => {
                info!("Agent reached the {} entrance", dungeon.name);
                let mut s = state.lock().await;
                s.push_agent_event(format!(
                    "[Arrived] You stand at the entrance of {} ({} floors deep). Go in with \
                     {{\"type\": \"move\", \"target\": \"{}\", \"depth\": 1}}.",
                    dungeon.name,
                    dungeon.max_depth(),
                    dungeon.name
                ));
                return true;
            }
            Some(_) => {}
        }
    }
    let depth = depth.unwrap_or(1);

    let start_depth = {
        let s = state.lock().await;
        if s.self_floor_level < 0 {
            s.self_floor_level.unsigned_abs()
        } else {
            0
        }
    };
    let mut cur_depth = start_depth;
    let mut final_result = MoveResult::Arrived;
    while cur_depth != depth {
        let Some((next, pos, floor)) = dungeon.step_towards(cur_depth, depth) else {
            return false;
        };
        final_result = execute_move(state, pos.x, pos.z, floor, sprint, stop_after).await;
        match final_result {
            MoveResult::Arrived => cur_depth = next,
            _ => break,
        }
    }
    if matches!(final_result, MoveResult::Arrived) {
        if let Some((gx, gz)) = goal_xz {
            final_result = execute_move(
                state,
                gx,
                gz,
                dungeon.passability_floor(depth),
                sprint,
                stop_after,
            )
            .await;
        } else if start_depth == depth {
            let Some(landing) = dungeon.arrival_position(depth) else {
                return false;
            };
            final_result = execute_move(
                state,
                landing.x,
                landing.z,
                dungeon.passability_floor(depth),
                sprint,
                stop_after,
            )
            .await;
        }
    }
    match final_result {
        MoveResult::Arrived => {
            info!("Agent reached {} floor {depth}", dungeon.name);
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[Arrived] You are on floor {depth} of {}.",
                dungeon.name
            ));
            true
        }
        MoveResult::Blocked(LostReason::Attacked) => {
            push_dungeon_attack_stop(state, &dungeon.name).await;
            true
        }
        MoveResult::Blocked(_) => {
            warn!("Descent to {} floor {depth} blocked", dungeon.name);
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[MoveFailed] You could not get to floor {depth} of {} — the way is \
                 sealed. Try a floor closer to where you are.",
                dungeon.name
            ));
            false
        }
        MoveResult::Died => false,
        MoveResult::Error => {
            error!("Descent to {} floor {depth} errored", dungeon.name);
            let mut s = state.lock().await;
            s.push_agent_event(format!(
                "[MoveFailed] Something went wrong on the way to floor {depth} of {}.",
                dungeon.name
            ));
            false
        }
    }
}

async fn push_dungeon_attack_stop(state: &Arc<Mutex<SharedState>>, dungeon_name: &str) {
    let mut s = state.lock().await;
    let place = if s.self_floor_level < 0 {
        format!("on floor {} of {dungeon_name}", s.self_floor_level.abs())
    } else {
        format!("on the way to {dungeon_name}")
    };
    let note = match s.last_attacker_label() {
        Some(attacker) => format!("[MoveStopped] Stopped {place} because {attacker} attacked you."),
        None => format!("[MoveStopped] Stopped {place} because you were attacked."),
    };
    s.push_agent_event(note);
}

/// Resolve a pickup reference to an item the agent can actually walk to:
/// by instance id, or by name to the nearest match. Only what the agent can
/// see counts: an id it read several turns ago may have fallen out of sight
/// since, and a pickup it cannot perceive is one it never learns about.
fn resolve_ground_item(s: &SharedState, r: &PickupRef) -> Option<(u64, String)> {
    match r.as_id() {
        Some(id) => {
            let in_sight = s.ground_items_in_sight();
            let (_, item) = in_sight.iter().find(|(_, i)| i.instance_id == id)?;
            Some((item.instance_id, item.item_def_id.clone()))
        }
        None => s.ground_item_named(&r.to_string()),
    }
}

fn resolve_bookmark_ref(s: &SharedState, target: &BookmarkRef) -> Result<i64, String> {
    let found = match target {
        BookmarkRef::Number(n) => s
            .bookmark_by_number(*n)
            .or_else(|| s.bookmark_id(&n.to_string())),
        BookmarkRef::Name(name) => s.bookmark_id(name),
    };
    found.ok_or_else(|| {
        if s.bookmarks.is_empty() {
            "You have no saved bookmarks".to_string()
        } else {
            format!(
                "You have no bookmark '{target}' (bookmarks: {})",
                s.format_bookmarks()
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::tests::{ground_item, test_player, test_state};
    use crate::state::EVENT_DELIVERY_RADIUS;
    use onlinerpg_shared::inventory::GroundItem;

    #[tokio::test(start_paused = true)]
    async fn bookmark_actions_accept_numbers_and_list_bookmarks_on_miss() {
        use crate::state::tests::{p, teleport_state};
        use onlinerpg_shared::bookmark::{Bookmark, BLESSED_SCROLL};
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        let (mut s, mut rx) = teleport_state(BLESSED_SCROLL);
        s.push_event(ServerMessage::Bookmarks {
            bookmarks: vec![
                Bookmark {
                    id: 10,
                    name: "집".into(),
                    x: 100.0,
                    z: 200.0,
                },
                Bookmark {
                    id: 20,
                    name: "광산".into(),
                    x: -50.5,
                    z: 75.0,
                },
            ],
        });
        let state = Arc::new(Mutex::new(s));

        let runner_state = state.clone();
        let use_by_num = serde_json::json!({"actions": [
            {"type": "use", "target": BLESSED_SCROLL, "bookmark": 2}
        ]})
        .to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &use_by_num, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::PlayerMoveStop { .. })
        ));
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::TeleportToBookmark {
                instance_id: 100,
                bookmark_id: 20,
            })
        ));
        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerTeleported {
                player_id: 1.into(),
                position: p(-50.5, 0.0, 75.0),
                rotation: 0.0,
                floor_level: 0,
            });
        runner.await.unwrap();

        let delete_by_num =
            serde_json::json!({"actions": [{"type": "delete_bookmark", "bookmark": 1}]})
                .to_string();
        handle_response(&state, &delete_by_num, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::DeleteBookmark { id: 10 })
        ));

        let bad_use = serde_json::json!({"actions": [
            {"type": "use", "target": BLESSED_SCROLL, "bookmark": "없는곳"}
        ]})
        .to_string();
        handle_response(&state, &bad_use, &None, &None, false).await;
        let events = state.lock().await.drain_agent_events();
        assert!(
            events.iter().any(|e| {
                e.contains("[UseFailed]")
                    && e.contains(r#"1. "집" (100.0, 200.0)"#)
                    && e.contains(r#"2. "광산" (-50.5, 75.0)"#)
            }),
            "{events:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn mount_use_waits_for_mount_change_or_refusal_and_formats_feedback() {
        use crate::driver::format_event;
        use crate::state::tests::{synchronize_view, teleport_state};
        use onlinerpg_shared::mount::MountKind;
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        let (mut s, mut rx) = teleport_state("horse_reins");
        synchronize_view(&mut s);
        let state = Arc::new(Mutex::new(s));

        // Mount succeeds: waits for PlayerMountChanged and formats feedback + world state.
        let runner_state = state.clone();
        let response =
            serde_json::json!({"actions":[{"type":"use","target":"horse_reins"}]}).to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { instance_id: 100 })
        ));
        assert!(!runner.is_finished());

        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerMountChanged {
                player_id: 99.into(),
                mount: Some(MountKind::Horse),
            });
        tokio::time::advance(std::time::Duration::from_millis(50)).await;
        tokio::task::yield_now().await;
        assert!(!runner.is_finished());

        let started = tokio::time::Instant::now();
        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerMountChanged {
                player_id: 1.into(),
                mount: Some(MountKind::Horse),
            });
        assert!(runner.await.unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));

        let (events, view) = {
            let mut s = state.lock().await;
            let raw = s.drain_events();
            let lines: Vec<String> = raw.iter().filter_map(|e| format_event(&s, e)).collect();
            (lines, s.format_world_state())
        };
        assert_eq!(events, vec!["[Mount] You mounted your horse."]);
        assert!(view.contains("[mounted: horse]"), "{view}");

        let runner_state = state.clone();
        let response =
            serde_json::json!({"actions":[{"type":"use","target":"horse_reins"}]}).to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { instance_id: 100 })
        ));
        assert!(!runner.is_finished());
        let started = tokio::time::Instant::now();
        state.lock().await.push_event(ServerMessage::SystemMessage {
            message: "You cannot mount while in combat.".into(),
            localization: None,
        });
        assert!(runner.await.unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        let events: Vec<String> = {
            let mut s = state.lock().await;
            let raw = s.drain_events();
            raw.iter().filter_map(|e| format_event(&s, e)).collect()
        };
        assert_eq!(events, vec!["[System] You cannot mount while in combat."]);
    }

    #[tokio::test(start_paused = true)]
    async fn potion_use_waits_for_heal_or_cooldown_refusal() {
        use crate::driver::format_event;
        use crate::state::tests::{synchronize_view, teleport_state};
        use onlinerpg_shared::inventory::PlayerInventory;
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        let (mut s, mut rx) = teleport_state("healing_potion");
        synchronize_view(&mut s);
        let state = Arc::new(Mutex::new(s));

        let runner_state = state.clone();
        let response =
            serde_json::json!({"actions":[{"type":"use","target":"healing_potion"}]}).to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { instance_id: 100 })
        ));
        assert!(!runner.is_finished());

        let started = tokio::time::Instant::now();
        state.lock().await.push_event(ServerMessage::SystemMessage {
            message: "You can't drink another potion yet (ready in 0.8s)".into(),
            localization: None,
        });
        assert!(runner.await.unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        {
            let mut s = state.lock().await;
            let events: Vec<String> = s
                .drain_events()
                .iter()
                .filter_map(|e| format_event(&s, e))
                .collect();
            assert_eq!(
                events,
                vec!["[System] You can't drink another potion yet (ready in 0.8s)"]
            );
        }

        let runner_state = state.clone();
        let response =
            serde_json::json!({"actions":[{"type":"use","target":"healing_potion"}]}).to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::UseItem { instance_id: 100 })
        ));
        state
            .lock()
            .await
            .push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory::default(),
            });
        tokio::time::advance(std::time::Duration::from_millis(50)).await;
        tokio::task::yield_now().await;
        assert!(!runner.is_finished());

        let started = tokio::time::Instant::now();
        state
            .lock()
            .await
            .push_event(ServerMessage::PlayerHealthUpdate {
                player_id: 1.into(),
                health: 80,
                max_health: 100,
            });
        assert!(runner.await.unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        assert_eq!(state.lock().await.self_player.as_ref().unwrap().health, 80);
    }

    #[tokio::test(start_paused = true)]
    async fn sell_waits_for_server_reply_and_reports_payout() {
        use crate::state::tests::{synchronize_view, teleport_state};
        use onlinerpg_shared::inventory::PlayerInventory;
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        let (mut s, mut rx) = teleport_state("breastplate");
        synchronize_view(&mut s);
        s.self_gold = Some(500);
        let mut rica = s.self_player.clone().unwrap();
        rica.id = 99.into();
        rica.name = "Rica".into();
        rica.is_official_npc = true;
        rica.position.x += 1.0;
        s.nearby_players.insert(rica.id, rica);
        s.drain_events();
        s.drain_agent_events();
        let state = Arc::new(Mutex::new(s));

        let runner_state = state.clone();
        let response = serde_json::json!({
            "actions": [{"type": "sell", "item": "breastplate", "merchant": "Rica"}]
        })
        .to_string();
        let runner = tokio::spawn(async move {
            handle_response(&runner_state, &response, &None, &None, false).await
        });
        assert!(matches!(
            rx.recv().await,
            Some(ClientMessage::SellItems {
                merchant_player_id,
                ..
            }) if merchant_player_id == 99.into()
        ));
        assert!(!runner.is_finished());

        {
            let mut s = state.lock().await;
            s.push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory::default(),
            });
            s.push_event(ServerMessage::GoldUpdate { gold: 10500 });
        }
        runner.await.unwrap();
        let notes = state.lock().await.drain_agent_events();
        assert_eq!(notes, ["[Sold] breastplate → Rica (+1g, gold: 1g 5s)"]);
    }

    #[tokio::test(start_paused = true)]
    async fn pickup_waits_for_server_result_and_reports_actual_outcome() {
        use crate::driver::format_event;
        use crate::state::tests::{bag_item, synchronize_view, teleport_state};
        use onlinerpg_shared::inventory::{PlayerInventory, COIN_PILE_ITEM_ID};
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        async fn start_pickup(
            state: &Arc<Mutex<SharedState>>,
            rx: &mut tokio::sync::mpsc::Receiver<ClientMessage>,
            id: u64,
        ) -> tokio::task::JoinHandle<Option<(String, Option<bool>)>> {
            let runner_state = state.clone();
            let response =
                serde_json::json!({"actions":[{"type":"pickup","target":id}]}).to_string();
            let runner = tokio::spawn(async move {
                handle_response(&runner_state, &response, &None, &None, false).await
            });
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::PickupStarted)
            ));
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::PickupItem { instance_id }) if instance_id == id
            ));
            runner
        }

        fn drain_formatted(s: &mut SharedState) -> Vec<String> {
            s.drain_events()
                .iter()
                .filter_map(|e| format_event(s, e))
                .collect()
        }

        let (mut s, mut rx) = teleport_state("apple");
        synchronize_view(&mut s);
        s.push_event(ServerMessage::GroundItemSpawned {
            item: ground_item(501, "scroll_of_enchant_armor", 0.5, 0.0, 0),
        });
        let mut ore = ground_item(502, "iron_ore", 0.5, 0.0, 0);
        ore.quantity = 5;
        s.push_event(ServerMessage::GroundItemSpawned { item: ore });
        s.push_event(ServerMessage::GroundItemSpawned {
            item: ground_item(503, "iron_sword", 0.5, 0.0, 0),
        });
        s.push_event(ServerMessage::GroundItemSpawned {
            item: ground_item(504, COIN_PILE_ITEM_ID, 0.5, 0.0, 0),
        });
        s.drain_events();
        s.drain_agent_events();
        let state = Arc::new(Mutex::new(s));

        // 1. Full normal pickup ignores unrelated item removals and waits for GroundItemRemoved.
        let runner = start_pickup(&state, &mut rx, 501).await;
        assert!(!runner.is_finished());

        {
            let mut s = state.lock().await;
            s.push_event(ServerMessage::GroundItemRemoved {
                instance_id: 999,
                picked_up_by: Some(1.into()),
            });
            s.push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory {
                    bag: vec![bag_item(501, "scroll_of_enchant_armor", 1)],
                    ..Default::default()
                },
            });
        }
        tokio::time::advance(std::time::Duration::from_millis(50)).await;
        tokio::task::yield_now().await;
        assert!(!runner.is_finished());

        state
            .lock()
            .await
            .push_event(ServerMessage::GroundItemRemoved {
                instance_id: 501,
                picked_up_by: Some(1.into()),
            });
        assert!(runner.await.unwrap().is_none());
        {
            let mut s = state.lock().await;
            assert!(s.ground_item(501).is_none());
            assert_eq!(
                s.drain_agent_events(),
                vec!["[Pickup] You picked up scroll_of_enchant_armor."]
            );
        }

        // 2. Re-requesting the same id reports it is already in the bag.
        let response = serde_json::json!({"actions":[{"type":"pickup","target":501}]}).to_string();
        handle_response(&state, &response, &None, &None, false).await;
        {
            let mut s = state.lock().await;
            assert_eq!(
                s.drain_agent_events(),
                vec!["[PickupFailed] Item [id 501] (scroll_of_enchant_armor) is already in your bag."]
            );
        }

        // 3. Partial pickup waits through InventoryUpdated + SystemMessage until GroundItemQuantityChanged.
        let runner = start_pickup(&state, &mut rx, 502).await;
        {
            let mut s = state.lock().await;
            s.push_event(ServerMessage::InventoryUpdated {
                inventory: PlayerInventory {
                    bag: vec![
                        bag_item(501, "scroll_of_enchant_armor", 1),
                        bag_item(502, "iron_ore", 2),
                    ],
                    ..Default::default()
                },
            });
            s.push_event(ServerMessage::SystemMessage {
                message: "Too heavy to carry it all — took 2, left 3.".into(),
                localization: None,
            });
        }
        tokio::time::advance(std::time::Duration::from_millis(50)).await;
        tokio::task::yield_now().await;
        assert!(!runner.is_finished());

        state
            .lock()
            .await
            .push_event(ServerMessage::GroundItemQuantityChanged {
                instance_id: 502,
                quantity: 3,
                picked_up_by: Some(1.into()),
            });
        assert!(runner.await.unwrap().is_none());
        {
            let mut s = state.lock().await;
            assert_eq!(s.ground_item(502).map(|i| i.quantity), Some(3));
            assert_eq!(
                drain_formatted(&mut s),
                vec!["[System] Too heavy to carry it all — took 2, left 3."]
            );
            assert_eq!(
                s.drain_agent_events(),
                vec!["[Pickup] You picked up iron_ore x2 (3 left on the ground)."]
            );
        }

        // 4. Server refusal wakes immediately without a false [Pickup] event.
        let runner = start_pickup(&state, &mut rx, 503).await;
        let started = tokio::time::Instant::now();
        state.lock().await.push_event(ServerMessage::SystemMessage {
            message: "Too heavy to carry".into(),
            localization: None,
        });
        assert!(runner.await.unwrap().is_none());
        assert!(started.elapsed() < std::time::Duration::from_secs(1));
        {
            let mut s = state.lock().await;
            assert_eq!(drain_formatted(&mut s), vec!["[System] Too heavy to carry"]);
            assert!(s.drain_agent_events().is_empty());
        }

        // 5. Coin pile waits through GoldUpdate + SystemMessage until GroundItemRemoved.
        let runner = start_pickup(&state, &mut rx, 504).await;
        {
            let mut s = state.lock().await;
            s.push_event(ServerMessage::GoldUpdate { gold: 12 });
            s.push_event(ServerMessage::SystemMessage {
                message: "You picked up 12 copper.".into(),
                localization: None,
            });
        }
        tokio::time::advance(std::time::Duration::from_millis(50)).await;
        tokio::task::yield_now().await;
        assert!(!runner.is_finished());

        state
            .lock()
            .await
            .push_event(ServerMessage::GroundItemRemoved {
                instance_id: 504,
                picked_up_by: Some(1.into()),
            });
        assert!(runner.await.unwrap().is_none());
        {
            let mut s = state.lock().await;
            assert!(s.ground_item(504).is_none());
            assert_eq!(
                drain_formatted(&mut s),
                vec!["[System] You picked up 12 copper."]
            );
            assert!(s.drain_agent_events().is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn teleport_scrolls_wait_for_ack_and_discard_the_previous_move() {
        use crate::state::tests::{p, synchronize_view, teleport_state};
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        for scroll in [
            "scroll_of_return",
            "scroll_of_estate_return",
            "scroll_of_teleportation",
        ] {
            let (mut s, mut rx) = teleport_state(scroll);
            synchronize_view(&mut s);
            let state = Arc::new(Mutex::new(s));
            let runner_state = state.clone();
            let response = serde_json::json!({"actions":[
                {"type":"use","item":scroll},
                {"type":"move","x":10.5,"z":0.5},
                {"type":"say","message":"ready"}
            ]})
            .to_string();
            let runner = tokio::spawn(async move {
                handle_response(&runner_state, &response, &None, &None, false).await
            });
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::PlayerMoveStop { .. })
            ));
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::UseItem { instance_id: 100 })
            ));
            assert!(!runner.is_finished());
            assert!(rx.try_recv().is_err());

            state
                .lock()
                .await
                .push_event(ServerMessage::PlayerTeleported {
                    player_id: 1.into(),
                    position: p(500.5, 0.0, 500.5),
                    rotation: 0.0,
                    floor_level: 0,
                });
            assert!(runner.await.unwrap().is_none());
            assert!(
                matches!(rx.try_recv(), Ok(ClientMessage::ChatMessage { message }) if message == "ready")
            );
            assert!(
                rx.try_recv().is_err(),
                "old move must be discarded for {scroll}"
            );
            assert!(!state.lock().await.teleport_pending());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn teleport_cancellation_and_timeout_release_the_action_wait() {
        use crate::state::tests::{p, teleport_state};
        use onlinerpg_shared::messages::TeleportPhase;
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        for cancelled in [true, false] {
            let (s, mut rx) = teleport_state("scroll_of_return");
            let state = Arc::new(Mutex::new(s));
            let runner_state = state.clone();
            let response = serde_json::json!({"actions":[
                {"type":"use","item":"scroll_of_return"},
                {"type":"move","x":10.5,"z":0.5},
                {"type":"say","message":"ready"}
            ]})
            .to_string();
            let runner = tokio::spawn(async move {
                handle_response(&runner_state, &response, &None, &None, false).await
            });
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::PlayerMoveStop { .. })
            ));
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::UseItem { .. })
            ));
            if cancelled {
                state
                    .lock()
                    .await
                    .push_event(ServerMessage::PlayerTeleportEffect {
                        player_id: 1.into(),
                        position: p(0.5, 0.0, 0.5),
                        floor_level: 0,
                        phase: TeleportPhase::Cancelled,
                    });
            } else {
                tokio::time::advance(crate::state::TELEPORT_ACK_TIMEOUT).await;
            }
            runner.await.unwrap();
            assert!(
                matches!(rx.try_recv(), Ok(ClientMessage::ChatMessage { message }) if message == "ready")
            );
            assert!(rx.try_recv().is_err());
            let mut s = state.lock().await;
            assert!(!s.teleport_pending());
            assert!(s
                .drain_agent_events()
                .iter()
                .any(|event| event.contains("[TeleportFailed]")));
        }
    }

    #[tokio::test]
    async fn a_deal_with_a_titled_name_reaches_the_correct_player() {
        let (mut s, mut rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        s.self_player_id = Some(1.into());
        let mut event = test_player(3.0, 0.0);
        event.id = 2.into();
        event.name = "Event".to_string();
        event.title = Some("ogre_slayer_solo".to_string());
        s.nearby_players.insert(event.id, event);
        let state = Arc::new(Mutex::new(s));

        handle_response(
            &state,
            r#"{"actions":[{"type":"offer_deal","target":"Event \"Who Slew the Ogre Warlord Alone\"","item":"healing_potion","kind":"buy","modifier_pct":-5}],"favor":{"Event \"Who Slew the Ogre Warlord Alone\"":1}}"#,
            &None,
            &None,
            false,
        )
        .await;

        assert!(matches!(
            rx.try_recv(),
            Ok(onlinerpg_shared::ClientMessage::OfferDeal {
                target_player_id,
                item_def_id,
                modifier_pct: -5,
                ..
            }) if target_player_id == 2.into() && item_def_id == "healing_potion"
        ));
        let s = state.lock().await;
        assert_eq!(s.favor.get("Event"), Some(&1));
        assert_eq!(s.favor.len(), 1);
    }

    /// Resolution only reads state, so the dropped command receiver is fine.
    fn state_with(items: Vec<GroundItem>) -> SharedState {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        for item in items {
            s.remember_ground_item(item);
        }
        s
    }

    /// Keep the returned `RunDir` alive — dropping it deletes the file.
    fn temp_memory_file() -> (crate::driver::RunDir, String) {
        let dir = crate::driver::RunDir::create().unwrap();
        let path = dir.path().join("memory.txt").to_str().unwrap().to_string();
        (dir, path)
    }

    #[test]
    fn append_memory_skips_lines_already_in_the_file() {
        let (_dir, path) = temp_memory_file();
        append_memory(&path, "jake1 speaks Korean.\nRica is a trader.");
        append_memory(&path, "jake1 speaks Korean.\njake1 sold me a torch.");
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            content.lines().collect::<Vec<_>>(),
            vec![
                "jake1 speaks Korean.",
                "Rica is a trader.",
                "jake1 sold me a torch."
            ]
        );
    }

    #[test]
    fn append_memory_dedups_within_one_update_and_skips_all_duplicate_updates() {
        let (_dir, path) = temp_memory_file();
        append_memory(&path, "a\na\nb");
        let after_first = std::fs::read_to_string(&path).unwrap();
        append_memory(&path, "  a  \nb");
        let after_second = std::fs::read_to_string(&path).unwrap();
        assert_eq!(after_first, after_second);
        assert_eq!(after_second.lines().collect::<Vec<_>>(), vec!["a", "b"]);
    }

    #[test]
    fn append_memory_caps_the_file_at_the_newest_lines() {
        let (_dir, path) = temp_memory_file();
        let bulk: Vec<String> = (0..MEMORY_LINES).map(|i| format!("note {i}")).collect();
        append_memory(&path, &bulk.join("\n"));
        append_memory(&path, "the newest note");
        let content = std::fs::read_to_string(&path).unwrap();
        let lines: Vec<&str> = content.lines().collect();
        assert_eq!(lines.len(), MEMORY_LINES);
        assert_eq!(lines.first(), Some(&"note 1"));
        assert_eq!(lines.last(), Some(&"the newest note"));
    }

    #[test]
    fn resolve_qty_lines_defaults_to_one_unit_from_the_first_copy() {
        let lines = resolve_qty_lines(&[(1, 3), (2, 2)], None).unwrap();
        assert_eq!(
            lines,
            vec![BagLineItem {
                instance_id: 1,
                qty: 1
            }]
        );
    }

    #[test]
    fn resolve_qty_lines_spans_several_copies_when_one_is_not_enough() {
        // Two separately-picked-up non-stackable copies (qty 1 each) plus a
        // fragmented stack — asking for 3 should drain the first two copies
        // fully before touching the third.
        let lines = resolve_qty_lines(&[(1, 1), (2, 1), (3, 5)], Some(&Qty::Count(3))).unwrap();
        assert_eq!(
            lines,
            vec![
                BagLineItem {
                    instance_id: 1,
                    qty: 1
                },
                BagLineItem {
                    instance_id: 2,
                    qty: 1
                },
                BagLineItem {
                    instance_id: 3,
                    qty: 1
                },
            ]
        );
    }

    #[test]
    fn resolve_qty_lines_all_takes_every_copy_in_full() {
        let lines =
            resolve_qty_lines(&[(1, 3), (2, 2)], Some(&Qty::Named("all".to_string()))).unwrap();
        assert_eq!(
            lines,
            vec![
                BagLineItem {
                    instance_id: 1,
                    qty: 3
                },
                BagLineItem {
                    instance_id: 2,
                    qty: 2
                },
            ]
        );
    }

    #[test]
    fn resolve_qty_lines_rejects_more_than_is_available() {
        let err = resolve_qty_lines(&[(1, 3), (2, 2)], Some(&Qty::Count(10))).unwrap_err();
        assert_eq!(err, "only 5 left, not 10");
    }

    #[test]
    fn resolve_qty_lines_rejects_a_bad_qty_value() {
        let err = resolve_qty_lines(&[(1, 3)], Some(&Qty::Count(0))).unwrap_err();
        assert!(err.contains("positive number"), "{err}");

        let err = resolve_qty_lines(&[(1, 3)], Some(&Qty::Named("half".to_string()))).unwrap_err();
        assert!(err.contains("positive number"), "{err}");
    }

    #[test]
    fn resolves_by_instance_id_however_the_llm_spells_it() {
        let s = state_with(vec![ground_item(9215, "goblin_sword", 2.0, 0.0, 0)]);

        for r in [PickupRef::Id(9215), PickupRef::Name("9215".to_string())] {
            assert_eq!(
                resolve_ground_item(&s, &r),
                Some((9215, "goblin_sword".to_string())),
                "for {r}"
            );
        }
    }

    /// Names resolve the way `use` resolves them — a partial id, or the
    /// display name from items.json — and a loose match takes the nearest.
    #[test]
    fn resolves_a_name_the_same_way_the_use_action_does() {
        let s = state_with(vec![
            ground_item(1, "iron_sword", 6.0, 0.0, 0),
            ground_item(2, "small_sword", 3.0, 0.0, 0),
            ground_item(3, "wooden_shield", 1.0, 0.0, 0),
        ]);

        for asked in ["Sword", "sword"] {
            assert_eq!(
                resolve_ground_item(&s, &PickupRef::Name(asked.to_string())),
                Some((2, "small_sword".to_string())),
                "for {asked}"
            );
        }
        // An exact display name wins over the nearer loose match.
        assert_eq!(
            resolve_ground_item(&s, &PickupRef::Name("Iron Sword".to_string())),
            Some((1, "iron_sword".to_string()))
        );
    }

    /// A too-far monster, a walled-off one, and a vanished one produce
    /// different guidance: walk up to the first, retarget off the other two
    /// instead of re-attacking.
    #[test]
    fn a_walk_that_stops_short_names_the_reason_not_the_floor() {
        let note = stopped_short_note(
            (-1451.5, 4750.0),
            Some(onlinerpg_shared::Position {
                x: -1450.0,
                y: 1.0,
                z: 4751.0,
            }),
            &LostReason::NoPath,
        );
        assert!(note.contains("no route leads there"), "{note}");
        assert!(note.contains("(-1450.0, 4751.0)"), "{note}");
        assert!(!note.contains("this floor"), "{note}");
    }

    #[test]
    fn an_unreachable_attack_tells_the_agent_why() {
        let far = unreachable_note("m19_21", &LostReason::TooFar(22.8));
        assert!(far.contains("m19_21"));
        assert!(far.contains("23m"));
        assert!(far.to_lowercase().contains("closer"));

        let walled = unreachable_note("m7_3", &LostReason::NoPath);
        assert!(walled.contains("m7_3"));
        assert!(walled.to_lowercase().contains("no route"));
        assert!(!walled.to_lowercase().contains("closer"));

        let gone = unreachable_note("m5_2", &LostReason::TargetGone);
        assert!(gone.contains("m5_2"));
        assert!(gone.to_lowercase().contains("gone"));
    }

    /// The item map reaches further than both the world state and the chase,
    /// so a stale id the agent read turns ago is refused instead of walked
    /// at — and refused the same way a nonexistent one is.
    #[test]
    fn resolves_active_items_and_refuses_missing_or_other_floor_items() {
        let s = state_with(vec![
            ground_item(1, "iron_sword", EVENT_DELIVERY_RADIUS + 5.0, 0.0, 0),
            ground_item(2, "healing_potion", 3.0, 0.0, -1),
        ]);

        assert!(resolve_ground_item(&s, &PickupRef::Id(1)).is_some());
        assert!(resolve_ground_item(&s, &PickupRef::Name("sword".into())).is_some());
        for r in [
            PickupRef::Id(2),
            PickupRef::Id(42),
            PickupRef::Name("potion".to_string()),
        ] {
            assert!(resolve_ground_item(&s, &r).is_none(), "for {r}");
        }
    }

    #[test]
    fn failure_is_read_off_the_event_tag() {
        for failure in [
            "[MoveFailed] No route to (1.0, 2.0).",
            "[ChestFailed] You see no chest.",
            "[PropFailed] Prop 3 is already smashed.",
            "[ActionFailed] 'dance' is not an action type.",
            "[NoResult] Your use did nothing.",
            "[Unreachable] Monster m2_1 is gone.",
        ] {
            assert!(reports_failure(failure), "{failure}");
        }
        for fine in [
            "[Arrived] You reached (1.0, 2.0).",
            "[Chat] Karl: hello",
            "[Following] You are now following Karl.",
            "no tag at all",
        ] {
            assert!(!reports_failure(fine), "{fine}");
        }
    }

    async fn assert_torch_use_gets_no_result(noise: impl std::ops::AsyncFnOnce(&mut SharedState)) {
        let (s, _rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        let mark = state.lock().await.action_progress();
        noise(&mut *state.lock().await).await;

        let outcome = settle_action(
            &state,
            &AgentAction::Use {
                item: "torch".to_string(),
                bookmark: None,
                member: None,
            },
            mark,
        )
        .await;

        assert_eq!(outcome, ActionOutcome::Failed);
        let events = state.lock().await.drain_agent_events();
        assert!(
            events.iter().any(|e| e.starts_with("[NoResult]")),
            "{events:?}"
        );
    }

    #[tokio::test]
    async fn an_action_that_left_no_trace_gets_a_no_result() {
        assert_torch_use_gets_no_result(async |_| {}).await;
    }

    #[tokio::test]
    async fn self_reporting_actions_are_left_alone() {
        let (s, _rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        let mark = state.lock().await.action_progress();

        for action in [
            AgentAction::Say {
                message: "hello".to_string(),
            },
            AgentAction::Wait,
        ] {
            assert_eq!(
                settle_action(&state, &action, mark).await,
                ActionOutcome::Ran
            );
        }
        assert!(state.lock().await.drain_agent_events().is_empty());
    }

    #[tokio::test]
    async fn a_dispatched_command_counts_as_a_result() {
        let (s, _rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        let mark = state.lock().await.action_progress();
        state
            .lock()
            .await
            .send_command(onlinerpg_shared::ClientMessage::PartyLeave)
            .await
            .unwrap();

        let outcome = settle_action(&state, &AgentAction::PartyLeave, mark).await;

        assert_eq!(outcome, ActionOutcome::Ran);
        assert!(state.lock().await.drain_agent_events().is_empty());
    }

    #[tokio::test]
    async fn an_ambient_event_is_not_an_actions_result() {
        assert_torch_use_gets_no_result(async |s| {
            s.push_ambient_event("[TimeChange] It is now 21:00 (night).".to_string());
        })
        .await;
    }

    #[tokio::test]
    async fn background_traffic_is_not_an_actions_result() {
        assert_torch_use_gets_no_result(async |s| {
            s.send_background_command(onlinerpg_shared::ClientMessage::Heartbeat)
                .await
                .unwrap();
        })
        .await;
    }

    #[tokio::test]
    async fn friends_online_answers_an_empty_roster_without_asking() {
        let (s, mut rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        handle_response(
            &state,
            r#"{"actions": [{"type": "friends_online"}]}"#,
            &None,
            &None,
            true,
        )
        .await;

        assert!(rx.try_recv().is_err(), "nothing goes to the server");
        let events = state.lock().await.drain_agent_events();
        assert!(
            events.iter().any(|e| e.starts_with("[FriendsOnline]")),
            "{events:?}"
        );
    }

    /// With someone on the roster the ask goes out as it always did.
    #[tokio::test]
    async fn friends_online_asks_the_server_when_the_roster_has_someone() {
        let (mut s, mut rx) = test_state();
        s.friends = vec![onlinerpg_shared::messages::FriendEntry {
            character_id: 7,
            name: "jake1".to_string(),
            level: 3,
            class: onlinerpg_shared::character::CharacterClass::Knight,
            family: None,
        }];
        let state = Arc::new(Mutex::new(s));
        handle_response(
            &state,
            r#"{"actions": [{"type": "friends_online"}]}"#,
            &None,
            &None,
            true,
        )
        .await;

        assert!(matches!(
            rx.try_recv(),
            Ok(onlinerpg_shared::ClientMessage::RequestFriendsOnline)
        ));
    }

    #[tokio::test]
    async fn a_seated_maid_serves_herself_without_a_trip() {
        let (mut s, mut rx) = test_state();
        let mut me = crate::state::tests::test_player(-1450.0, 4754.0);
        me.name = "Miriel".to_string();
        me.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
        me.object_id = Some(41);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        let state = Arc::new(Mutex::new(s));
        handle_response(
            &state,
            r#"{"actions": [{"type": "serve", "player": "Miriel", "dish": "chicken_rice"}]}"#,
            &None,
            &None,
            true,
        )
        .await;

        assert!(rx.try_recv().is_err(), "the driver loop sends the plate");
        let s = state.lock().await;
        let req = &s.pending_serve[0];
        assert_eq!(req.guest_id, s.self_player_id.unwrap());
        assert_eq!(req.chair_object_id, 41);
        assert_eq!(req.dishes, vec!["chicken_rice".to_string()]);
    }

    #[tokio::test(start_paused = true)]
    async fn sit_keeps_the_seat_we_have_and_stand_leaves_it() {
        let (mut s, mut rx) = test_state();
        let mut me = crate::state::tests::test_player(-1450.0, 4754.0);
        me.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
        me.object_id = Some(41);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        let state = Arc::new(Mutex::new(s));
        let act = |json: &'static str| handle_response(&state, json, &None, &None, false);

        act(r#"{"actions": [{"type": "sit"}]}"#).await;
        assert!(rx.try_recv().is_err());
        let events = state.lock().await.drain_agent_events();
        assert!(
            events
                .iter()
                .any(|e| e.contains("already sitting on chair 41")),
            "{events:?}"
        );

        act(r#"{"actions": [{"type": "stand"}]}"#).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(onlinerpg_shared::ClientMessage::StopInteraction)
        ));
        let events = state.lock().await.drain_agent_events();
        assert!(events.iter().any(|e| e.starts_with("[Stood]")));

        act(r#"{"actions": [{"type": "stand"}]}"#).await;
        assert!(rx.try_recv().is_err());
        let events = state.lock().await.drain_agent_events();
        assert!(events.iter().any(|e| e.starts_with("[StandFailed]")));
    }
}

/// How far around the agent a notice board or mailbox is looked up.
const BOARD_REACH_SEARCH_M: f32 = 64.0;
/// Inside the server's reach of 2.5 m from the board's origin.
const BOARD_ARRIVE_M: f32 = 1.8;

/// The client's chair approach: close enough that the snap onto the seat barely shows.
const SIT_ARRIVE_M: f32 = 1.5;

/// Leave the chair or bed we are on and wait for the server to put us beside it.
/// False when we were on neither.
async fn stand_up(state: &Arc<Mutex<SharedState>>) -> bool {
    let mut s = state.lock().await;
    if s.own_furniture().is_none() {
        return false;
    }
    let seen = s.self_pose_echoes;
    if let Err(e) = s
        .send_command(onlinerpg_shared::ClientMessage::StopInteraction)
        .await
    {
        error!("Failed to send stand: {e}");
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
    let chair = {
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
        chair
    };
    // The server measures the way to a seat from where we are, and our own seat blocks it.
    stand_up(state).await;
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
    if let Err(e) = s.send_command(cmd).await {
        error!("Failed to send sit: {e}");
        return;
    }
    drop(s);
    wait_for_answer(state, seen, |s| s.self_pose_echoes).await;
    let mut s = state.lock().await;
    let event = if s.self_pose_echoes != seen && s.own_chair() == Some(chair.id) {
        format!("[Seated] You sit on chair {}.", chair.id)
    } else {
        format!("[SitFailed] You could not sit on chair {}.", chair.id)
    };
    s.push_agent_event(event);
}

/// Walks to a board or mailbox and sends `cmd`; `failure` starts the event when it cannot.
async fn walk_then_send(
    state: &Arc<Mutex<SharedState>>,
    pos: onlinerpg_shared::Position,
    floor_level: i8,
    sprint: Option<bool>,
    cmd: onlinerpg_shared::ClientMessage,
    failure: &str,
) {
    let shortfall = walk_to_point(state, pos, floor_level, BOARD_ARRIVE_M, sprint)
        .await
        .shortfall();
    let mut s = state.lock().await;
    match shortfall {
        Some(why) => s.push_agent_event(format!("{failure}{why}.")),
        None => {
            if let Err(e) = s.send_command(cmd).await {
                error!("Failed to send board or mail action: {e}");
            }
        }
    }
}

async fn wait_until(state: &Arc<Mutex<SharedState>>, ready: impl Fn(&SharedState) -> bool) {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        if ready(&*state.lock().await) {
            return;
        }
    }
}

/// Until a server answer moves the `answered` counter off `seen`, or 3 s pass.
pub(super) async fn wait_for_answer(
    state: &Arc<Mutex<SharedState>>,
    seen: u64,
    answered: impl Fn(&SharedState) -> u64,
) {
    wait_until(state, |s| answered(s) != seen).await;
}

fn estate_chest_deposit_command(
    s: &SharedState,
    chest_id: i64,
    item: &str,
    qty: Option<&Qty>,
    spent: &HashMap<u64, u32>,
    not_open_err: impl FnOnce() -> String,
    blocked_err: impl FnOnce() -> String,
) -> Result<(Vec<BagLineItem>, onlinerpg_shared::ClientMessage), String> {
    let open = s
        .open_family_chest
        .as_ref()
        .map(|p| &p.state)
        .filter(|state| state.chest_id == chest_id)
        .ok_or_else(not_open_err)?;
    if !open.can_deposit {
        return Err(blocked_err());
    }
    match s.find_carried_bag_copies(item, spent) {
        Some(CarriedBagCopies::InBag { def_id, copies }) => {
            let lines =
                resolve_qty_lines(&copies, qty).map_err(|reason| format!("{def_id}: {reason}"))?;
            let msg = onlinerpg_shared::ClientMessage::TransferEstateItems {
                chest_id,
                deposits: lines.clone(),
                withdrawals: Vec::new(),
                expected_revision: open.revision,
            };
            Ok((lines, msg))
        }
        Some(CarriedBagCopies::WornOnly { def_id }) => {
            Err(format!("{def_id} is equipped — take it off first"))
        }
        None => Err(format!("Nothing called '{item}' is left in your bag")),
    }
}

fn estate_chest_command(
    s: &SharedState,
    action: &AgentAction,
    chest_id: i64,
    spent: &HashMap<u64, u32>,
) -> Result<onlinerpg_shared::ClientMessage, String> {
    use onlinerpg_shared::ClientMessage;
    let Some((kind, ..)) = action.estate_chest() else {
        return Err("not an estate chest action".into());
    };
    let noun = kind.noun();
    if matches!(
        action,
        AgentAction::OpenFamilyChest { .. } | AgentAction::OpenStorageChest { .. }
    ) {
        return Ok(ClientMessage::OpenEstateChest { chest_id });
    }
    if let AgentAction::FamilyChestDeposit { item, qty, .. }
    | AgentAction::StorageChestDeposit { item, qty, .. } = action
    {
        return estate_chest_deposit_command(
            s,
            chest_id,
            item,
            qty.as_ref(),
            spent,
            || format!("Open {noun} {chest_id} first to see what it holds"),
            || format!("You may not store items in {noun} {chest_id}"),
        )
        .map(|(_, msg)| msg);
    }
    let open = s
        .open_family_chest
        .as_ref()
        .map(|p| &p.state)
        .filter(|state| state.chest_id == chest_id)
        .ok_or_else(|| format!("Open {noun} {chest_id} first to see what it holds"))?;
    let transfer = |deposits, withdrawals| ClientMessage::TransferEstateItems {
        chest_id,
        deposits,
        withdrawals,
        expected_revision: open.revision,
    };
    match action {
        AgentAction::FamilyChestWithdraw { item, qty, .. }
        | AgentAction::StorageChestWithdraw { item, qty, .. } => {
            if !open.can_withdraw {
                return Err(match kind {
                    crate::state::EstateChestKind::Family => {
                        format!("Your family rank may not take items from family chest {chest_id}")
                    }
                    crate::state::EstateChestKind::Storage => {
                        format!("You may not take items from storage chest {chest_id}")
                    }
                });
            }
            let def = match item {
                PickupRef::Name(name) if item.as_id().is_none() => {
                    let held: Vec<&str> =
                        open.items.iter().map(|i| i.item_def_id.as_str()).collect();
                    crate::item_defs::resolve_named(&held, name)
                }
                _ => None,
            };
            let copies: Vec<(u64, u32)> = open
                .items
                .iter()
                .filter(|i| match item.as_id() {
                    Some(id) => i.instance_id == id,
                    None => Some(i.item_def_id.as_str()) == def,
                })
                .map(|i| (i.instance_id, i.quantity))
                .collect();
            if copies.is_empty() {
                return Err(format!(
                    "{} {chest_id} holds no '{item}' — use an id the open chest lists",
                    kind.label()
                ));
            }
            let lines =
                resolve_qty_lines(&copies, qty.as_ref()).map_err(|r| format!("{item}: {r}"))?;
            Ok(transfer(Vec::new(), lines))
        }
        _ => Err(format!("not a {noun} action")),
    }
}

/// Where a board stands: a village board in sight, or a family board of our family.
fn board_spot(s: &SharedState, board: NoticeBoardRef) -> Option<(onlinerpg_shared::Position, i8)> {
    let player = s.self_player.as_ref()?;
    match board {
        NoticeBoardRef::Village { object_id } => s
            .world_cache
            .read()
            .unwrap()
            .notice_board(object_id, &player.position, BOARD_REACH_SEARCH_M)
            .map(|b| {
                (
                    onlinerpg_shared::Position {
                        x: b.x,
                        y: b.y,
                        z: b.z,
                    },
                    b.floor_level as i8,
                )
            }),
        NoticeBoardRef::Estate { furniture_id } => s
            .family_boards_near(BOARD_REACH_SEARCH_M)
            .into_iter()
            .find(|(_, b)| b.id == furniture_id)
            .map(|(_, b)| (b.position, b.floor_level)),
    }
}

/// The server message for a notice board action, or why its text would be
/// refused.
fn notice_board_command(
    action: &AgentAction,
    board: NoticeBoardRef,
) -> Result<onlinerpg_shared::ClientMessage, &'static str> {
    use onlinerpg_shared::notice_board::{
        validate_notice_text, NOTICE_BODY_MAX_CHARS, NOTICE_COMMENT_MAX_CHARS,
        NOTICE_TITLE_MAX_CHARS,
    };
    use onlinerpg_shared::ClientMessage;
    let checked = |text: &str, max: usize| {
        validate_notice_text(text, max)
            .map(str::to_string)
            .map_err(crate::state::notice_board_refusal_text)
    };
    Ok(match action {
        AgentAction::ReadPost { post_id, .. } => ClientMessage::ReadNoticePost {
            board,
            post_id: *post_id,
        },
        AgentAction::WritePost { title, body, .. } => ClientMessage::WriteNoticePost {
            board,
            title: checked(title, NOTICE_TITLE_MAX_CHARS)?,
            body: checked(body, NOTICE_BODY_MAX_CHARS)?,
            image: None,
            position: None,
        },
        AgentAction::CommentPost { post_id, body, .. } => ClientMessage::WriteNoticeComment {
            board,
            post_id: *post_id,
            body: checked(body, NOTICE_COMMENT_MAX_CHARS)?,
        },
        AgentAction::RemovePost { post_id, .. } => ClientMessage::RemoveNoticePost {
            board,
            post_id: *post_id,
        },
        AgentAction::OpenBoard { .. } => ClientMessage::OpenNoticeBoard { board },
        _ => return Err("not a notice board action"),
    })
}

/// The server message for a mail action at `mailbox`, or why it would be refused.
fn mail_command(
    action: &AgentAction,
    mailbox: onlinerpg_shared::mail::MailboxRef,
) -> Result<onlinerpg_shared::ClientMessage, String> {
    use onlinerpg_shared::mail::{validate_letter_body, MailRefusal};
    use onlinerpg_shared::ClientMessage;
    let refused = crate::state::mail_refusal_text;
    Ok(match action {
        AgentAction::OpenMailbox { .. } => ClientMessage::OpenMailbox { mailbox },
        AgentAction::ReadLetter { letter_id, .. } => ClientMessage::ReadMail {
            mailbox,
            letter_id: *letter_id,
        },
        AgentAction::DeleteLetter { letter_id, .. } => ClientMessage::DeleteMail {
            mailbox,
            letter_id: *letter_id,
        },
        AgentAction::SendLetter {
            recipient, body, ..
        } => {
            let recipient = recipient.trim();
            if recipient.is_empty() {
                return Err(refused(MailRefusal::NoSuchRecipient));
            }
            ClientMessage::SendMail {
                mailbox,
                recipient: recipient.to_string(),
                body: validate_letter_body(body).map_err(refused)?.to_string(),
            }
        }
        _ => return Err("not a mail action".into()),
    })
}

#[cfg(test)]
mod mail_command_tests {
    use super::*;
    use onlinerpg_shared::mail::MailboxRef;
    use onlinerpg_shared::ClientMessage;

    #[test]
    fn a_letter_is_checked_before_the_walk() {
        let send = |body: String| {
            mail_command(
                &AgentAction::SendLetter {
                    recipient: " jake5 ".into(),
                    body,
                    sprint: None,
                },
                MailboxRef::Estate { furniture_id: 3 },
            )
        };
        assert!(matches!(
            send(" Meet at dusk ".into()),
            Ok(ClientMessage::SendMail { ref recipient, ref body, mailbox: MailboxRef::Estate { furniture_id: 3 } })
                if recipient == "jake5" && body == "Meet at dusk"
        ));
        assert!(send("a".repeat(1001)).unwrap_err().contains("too long"));
        assert!(send("  ".into()).unwrap_err().contains("empty"));
        assert!(AgentAction::Wait.mail().is_none());
    }
}

#[cfg(test)]
mod notice_board_command_tests {
    use super::*;
    use onlinerpg_shared::ClientMessage;

    #[test]
    fn writes_are_checked_before_walking_and_trimmed_when_sent() {
        let write = |title: &str, body: &str| {
            notice_board_command(
                &AgentAction::WritePost {
                    board_id: Some(7),
                    family_board_id: None,
                    title: title.into(),
                    body: body.into(),
                    sprint: None,
                },
                NoticeBoardRef::Village { object_id: 7 },
            )
        };
        assert!(write("  ", "body").unwrap_err().contains("empty"));
        assert!(write("t", &"x".repeat(2001))
            .unwrap_err()
            .contains("too long"));
        assert!(matches!(
            write(" Party ", "inn"),
            Ok(ClientMessage::WriteNoticePost { board: NoticeBoardRef::Village { object_id: 7 }, ref title, .. }) if title == "Party"
        ));
        assert!(AgentAction::Wait.notice_board().is_none());
    }
}

#[cfg(test)]
mod family_chest_command_tests {
    use super::*;
    use crate::state::tests::{bag_item, test_player, test_state};
    use onlinerpg_shared::estate_storage::EstateChestState;
    use onlinerpg_shared::{ClientMessage, ServerMessage};

    fn opened(can_deposit: bool, can_withdraw: bool) -> SharedState {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        s.self_bag = vec![bag_item(5, "iron_ore", 4), bag_item(6, "iron_ore", 3)];
        s.push_event(ServerMessage::EstateChestState {
            state: Some(EstateChestState {
                chest_id: 31,
                item_def_id: "family_chest".into(),
                revision: 7,
                max_weight: 2000.0,
                can_deposit,
                can_withdraw,
                family: true,
                items: vec![
                    bag_item(991, "healing_potion", 12),
                    bag_item(992, "healing_potion", 2),
                ],
                item_ids: vec![],
            }),
            error: None,
        });
        s
    }

    fn lines(lines: &[BagLineItem]) -> Vec<(u64, u32)> {
        lines.iter().map(|l| (l.instance_id, l.qty)).collect()
    }

    #[test]
    fn a_deposit_spans_bag_copies_and_carries_the_open_revision() {
        let s = opened(true, false);
        let deposit = AgentAction::FamilyChestDeposit {
            chest_id: None,
            item: "iron_ore".into(),
            qty: Some(Qty::Count(6)),
            sprint: None,
        };
        let cmd = estate_chest_command(&s, &deposit, 31, &HashMap::new()).unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 31,
            deposits,
            withdrawals,
            expected_revision: 7,
        } = cmd
        else {
            panic!("{cmd:?}");
        };
        assert_eq!(lines(&deposits), vec![(5, 4), (6, 2)]);
        assert!(withdrawals.is_empty());

        let withdraw = AgentAction::FamilyChestWithdraw {
            chest_id: None,
            item: PickupRef::Id(991),
            qty: None,
            sprint: None,
        };
        assert!(estate_chest_command(&s, &withdraw, 31, &HashMap::new())
            .unwrap_err()
            .contains("may not take"));
        assert!(estate_chest_command(&s, &deposit, 32, &HashMap::new())
            .unwrap_err()
            .starts_with("Open family chest 32 first"));
    }

    #[test]
    fn a_withdrawal_takes_chest_items_by_id_or_name() {
        let s = opened(false, true);
        let withdraw = |item: PickupRef, qty: Option<Qty>| {
            estate_chest_command(
                &s,
                &AgentAction::FamilyChestWithdraw {
                    chest_id: Some(31),
                    item,
                    qty,
                    sprint: None,
                },
                31,
                &HashMap::new(),
            )
        };
        let withdrawn = |r: Result<ClientMessage, String>| match r.unwrap() {
            ClientMessage::TransferEstateItems {
                deposits,
                withdrawals,
                ..
            } if deposits.is_empty() => lines(&withdrawals),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            withdrawn(withdraw(PickupRef::Id(992), None)),
            vec![(992, 1)]
        );
        assert_eq!(
            withdrawn(withdraw(
                PickupRef::Name("healing potion".into()),
                Some(Qty::Named("all".into()))
            )),
            vec![(991, 12), (992, 2)]
        );
        assert!(withdraw(PickupRef::Name("apple".into()), None)
            .unwrap_err()
            .contains("holds no 'apple'"));
        assert!(withdraw(PickupRef::Id(992), Some(Qty::Count(3)))
            .unwrap_err()
            .contains("only 2 left"));
        assert!(estate_chest_command(
            &s,
            &AgentAction::FamilyChestDeposit {
                chest_id: None,
                item: "iron_ore".into(),
                qty: None,
                sprint: None,
            },
            31,
            &HashMap::new()
        )
        .unwrap_err()
        .contains("may not store"));
    }

    #[test]
    fn opening_needs_no_open_panel() {
        let (s, _rx) = test_state();
        assert!(matches!(
            estate_chest_command(
                &s,
                &AgentAction::OpenFamilyChest {
                    chest_id: Some(31),
                    sprint: None
                },
                31,
                &HashMap::new()
            ),
            Ok(ClientMessage::OpenEstateChest { chest_id: 31 })
        ));
        assert!(matches!(
            estate_chest_command(
                &s,
                &AgentAction::OpenStorageChest {
                    chest_id: Some(12),
                    sprint: None
                },
                12,
                &HashMap::new()
            ),
            Ok(ClientMessage::OpenEstateChest { chest_id: 12 })
        ));
    }

    #[test]
    fn storage_chest_commands_deposit_and_withdraw_personal_storage() {
        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(0.0, 0.0));
        s.self_bag = vec![bag_item(5, "iron_ore", 4)];
        s.push_event(ServerMessage::EstateChestState {
            state: Some(EstateChestState {
                chest_id: 12,
                item_def_id: "storage_chest".into(),
                revision: 3,
                max_weight: 500.0,
                can_deposit: true,
                can_withdraw: true,
                family: false,
                items: vec![bag_item(777, "bread", 5)],
                item_ids: vec![],
            }),
            error: None,
        });
        let deposit = estate_chest_command(
            &s,
            &AgentAction::StorageChestDeposit {
                chest_id: None,
                item: "iron_ore".into(),
                qty: Some(Qty::Count(2)),
                sprint: None,
            },
            12,
            &HashMap::new(),
        )
        .unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 12,
            deposits,
            withdrawals,
            expected_revision: 3,
        } = deposit
        else {
            panic!("{deposit:?}");
        };
        assert_eq!(lines(&deposits), vec![(5, 2)]);
        assert!(withdrawals.is_empty());

        let withdraw = estate_chest_command(
            &s,
            &AgentAction::StorageChestWithdraw {
                chest_id: None,
                item: PickupRef::Name("bread".into()),
                qty: Some(Qty::Count(3)),
                sprint: None,
            },
            12,
            &HashMap::new(),
        )
        .unwrap();
        let ClientMessage::TransferEstateItems {
            chest_id: 12,
            deposits,
            withdrawals,
            expected_revision: 3,
        } = withdraw
        else {
            panic!("{withdraw:?}");
        };
        assert!(deposits.is_empty());
        assert_eq!(lines(&withdrawals), vec![(777, 3)]);
    }

    #[tokio::test]
    async fn respawn_nearby_uses_offered_estate_id_and_reports_when_none() {
        use onlinerpg_shared::respawn::{NearbyShelter, RespawnPlace};

        let (mut s, mut rx) = test_state();
        let mut me = test_player(-1066.0, 3959.0);
        me.health = 0;
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        s.respawn_options = Some(crate::state::RespawnOptions {
            nearby: Some(NearbyShelter {
                estate_id: 2,
                name: "jake5".into(),
                distance_m: 8.0,
            }),
            nearby_maid: true,
            ..Default::default()
        });
        let state = Arc::new(Mutex::new(s));
        let response =
            serde_json::json!({"actions":[{"type":"respawn","at":"nearby"}]}).to_string();
        handle_response(&state, &response, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::RequestRespawn {
                place: RespawnPlace::Nearby { estate_id: 2 }
            })
        ));

        state.lock().await.respawn_options = Some(crate::state::RespawnOptions::default());
        handle_response(&state, &response, &None, &None, false).await;
        assert!(rx.try_recv().is_err());
        let events = state.lock().await.drain_agent_events();
        assert!(
            events.iter().any(|e| e.contains("[RespawnFailed]")),
            "expected failure event, got {events:?}"
        );
    }

    #[tokio::test]
    async fn maid_hire_resolves_roster_name_and_shift() {
        use onlinerpg_shared::maid::MaidShift;
        use onlinerpg_shared::PlayerId;

        let (mut s, mut rx) = test_state();
        let mut manager = test_player(1.0, 1.0);
        manager.id = PlayerId::from(9);
        manager.name = "Hortensia".into();
        manager.is_official_npc = true;
        s.nearby_players.insert(manager.id, manager);
        s.maid_roster = vec![(42, "Fenna".into())];
        let state = Arc::new(Mutex::new(s));

        let response = serde_json::json!({
            "actions": [{"type": "maid_hire", "target": "fenna", "shift": "night", "days": 3}]
        })
        .to_string();
        handle_response(&state, &response, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::MaidOffer {
                npc_player_id,
                maid_character_id: 42,
                shift: MaidShift::Night,
                days: 3,
            }) if npc_player_id == PlayerId::from(9)
        ));
    }

    #[tokio::test]
    async fn eat_meal_picks_served_plate_and_sends_eat_meal() {
        use onlinerpg_shared::meal::Meal;

        let (mut s, mut rx) = test_state();
        let me = test_player(0.0, 0.0);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me.clone());
        s.meals.insert(
            77,
            Meal {
                id: 77,
                item_def_id: onlinerpg_shared::maid::MAID_SOUP.into(),
                seat_object_id: 1770,
                seat_kind: onlinerpg_shared::respawn::AID_COT.into(),
                for_player: me.id,
                position: me.position,
                rotation: 0.0,
                floor_level: 0,
                eaten: false,
            },
        );
        let state = Arc::new(Mutex::new(s));
        let response = serde_json::json!({"actions": [{"type": "eat_meal"}]}).to_string();
        handle_response(&state, &response, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::EatMeal { meal_id: 77 })
        ));
    }

    #[tokio::test]
    async fn buy_and_place_furniture_send_checkout_and_place_commands() {
        use onlinerpg_shared::furniture_shop::FurnitureOrderLine;

        let (mut s, mut rx) = test_state();
        let me = test_player(-1065.0, 3957.0);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        s.self_gold = Some(5000);
        s.self_bag
            .push(bag_item(88, onlinerpg_shared::meal::ESTATE_NIGHTSTAND, 1));
        let state = Arc::new(Mutex::new(s));

        let buy = serde_json::json!({
            "actions": [{"type": "buy_furniture", "item": "nightstand", "quantity": 1}]
        })
        .to_string();
        handle_response(&state, &buy, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::CheckoutFurniture {
                items,
                expected_gold: 5000,
                expected_total: 1200,
            }) if matches!(
                items.as_slice(),
                [FurnitureOrderLine {
                    display_id: 179,
                    quantity: 1
                }]
            )
        ));

        let place = serde_json::json!({
            "actions": [{"type": "place_furniture", "item": "furniture_nightstand", "x": -1065.4, "y": 1.1, "z": 3956.9, "rotation": 90}]
        })
        .to_string();
        handle_response(&state, &place, &None, &None, false).await;
        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::PlaceEstateChest {
                instance_id: 88,
                rotation_deg,
                floor_level: 0,
                ..
            }) if (rotation_deg - 90.0).abs() < 1e-4
        ));
    }
}

async fn furniture_command(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    spent_units: &HashMap<u64, u32>,
) -> Option<Result<onlinerpg_shared::ClientMessage, String>> {
    use onlinerpg_shared::estate_storage::estate_storage_def;
    use onlinerpg_shared::furniture_shop::{FurnitureOrderLine, SHOP};
    use onlinerpg_shared::ClientMessage as Msg;

    match action {
        AgentAction::BuyFurniture { item, quantity } => {
            if *quantity == 0 || *quantity > 64 {
                return Some(Err("Invalid furniture quantity.".to_string()));
            }
            let needle = item.trim();
            let Some(product) = SHOP.products.iter().find(|p| {
                p.item_def_id.eq_ignore_ascii_case(needle)
                    || p.object_type.eq_ignore_ascii_case(needle)
            }) else {
                return Some(Err(format!("ORKEA does not sell '{needle}'.")));
            };
            let Some(&display_id) = product.display_ids.first() else {
                return Some(Err(format!("No showroom display for '{needle}'.")));
            };
            let expected_total = product.price * i64::from(*quantity);
            let Some(expected_gold) = state.lock().await.self_gold else {
                return Some(Err("Gold state is not ready yet.".to_string()));
            };
            Some(Ok(Msg::CheckoutFurniture {
                items: vec![FurnitureOrderLine {
                    display_id,
                    quantity: *quantity,
                }],
                expected_gold,
                expected_total,
            }))
        }
        AgentAction::PlaceFurniture {
            item,
            x,
            z,
            y,
            rotation,
            floor,
        } => {
            if !x.is_finite()
                || !z.is_finite()
                || !rotation.is_finite()
                || y.is_some_and(|y| !y.is_finite())
            {
                return Some(Err(
                    "Coordinates and rotation must be finite numbers.".to_string()
                ));
            }
            let needle = item.trim();
            let parsed_id = needle.parse::<u64>().ok();
            let (instance_id, floor_level, sampler, fallback_y) = {
                let s = state.lock().await;
                let available = |i: &onlinerpg_shared::inventory::ItemInstance| {
                    i.quantity > spent_units.get(&i.instance_id).copied().unwrap_or(0)
                };
                let matches_furniture = |i: &onlinerpg_shared::inventory::ItemInstance| {
                    estate_storage_def(&i.item_def_id).is_some_and(|def| {
                        i.item_def_id.eq_ignore_ascii_case(needle)
                            || def.model_id.eq_ignore_ascii_case(needle)
                    })
                };
                let instance_id = parsed_id
                    .and_then(|id| {
                        s.self_bag.iter().find(|i| {
                            i.instance_id == id
                                && available(i)
                                && estate_storage_def(&i.item_def_id).is_some()
                        })
                    })
                    .or_else(|| {
                        s.self_bag
                            .iter()
                            .find(|i| available(i) && matches_furniture(i))
                    })
                    .map(|i| i.instance_id);
                let Some(instance_id) = instance_id else {
                    return Some(Err(format!(
                        "You have no placeable '{needle}' in your bag."
                    )));
                };
                let floor_level = floor.unwrap_or(s.self_floor_level);
                let fallback_y = s.self_player.as_ref().map_or(0.0, |p| p.position.y);
                let sampler =
                    (y.is_none() && floor_level == 0).then(|| Arc::clone(&s.height_sampler));
                (instance_id, floor_level, sampler, fallback_y)
            };
            let y = match (y, sampler) {
                (Some(y), _) => *y,
                (None, Some(sampler)) => sampler.sample_height(*x, *z).await.unwrap_or(fallback_y),
                (None, None) => fallback_y,
            };
            Some(Ok(Msg::PlaceEstateChest {
                instance_id,
                position: onlinerpg_shared::Position { x: *x, y, z: *z },
                rotation_deg: *rotation,
                floor_level,
            }))
        }
        _ => None,
    }
}

/// A player maid's office and shift actions (doc/MAID_HIRE.md): the command
/// to send, a reason it cannot be sent, or `None` for other actions.
async fn maid_command(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
) -> Option<Result<onlinerpg_shared::ClientMessage, String>> {
    use onlinerpg_shared::ClientMessage as Msg;
    let s = state.lock().await;
    let manager = || {
        s.nearby_maid_manager()
            .ok_or_else(|| "Hortensia is not in sight; go to the hiring office first.".to_string())
    };
    Some(match action {
        AgentAction::MaidOffice => {
            manager().map(|npc_player_id| Msg::MaidDeskVisit { npc_player_id })
        }
        AgentAction::MaidApply { intro } => manager().map(|npc_player_id| Msg::MaidApply {
            npc_player_id,
            intro: intro.clone(),
        }),
        AgentAction::MaidHire {
            target,
            shift,
            days,
        } => manager().and_then(|npc_player_id| {
            let shift = match shift.trim().to_ascii_lowercase().as_str() {
                "day" => onlinerpg_shared::maid::MaidShift::Day,
                "night" => onlinerpg_shared::maid::MaidShift::Night,
                _ => return Err("Specify shift as \"day\" or \"night\".".to_string()),
            };
            let needle = target.trim();
            let maid_character_id = needle
                .parse::<i64>()
                .ok()
                .or_else(|| {
                    s.maid_roster
                        .iter()
                        .find(|(_, name)| name.eq_ignore_ascii_case(needle))
                        .map(|(id, _)| *id)
                })
                .ok_or_else(|| {
                    format!("Unknown maid '{needle}'; check the roster with maid_office first.")
                })?;
            Ok(Msg::MaidOffer {
                npc_player_id,
                maid_character_id,
                shift,
                days: *days,
            })
        }),
        AgentAction::MaidAccept { offer } => manager().and_then(|npc_player_id| {
            let offer_id = offer
                .or_else(|| s.maid_offers.first().copied())
                .ok_or_else(|| "No offer is open to you; look with maid_office.".to_string())?;
            Ok(Msg::MaidOfferRespond {
                npc_player_id,
                offer_id,
                accept: true,
            })
        }),
        AgentAction::MaidQuit => s
            .maid_contract
            .map(|contract_id| Msg::MaidEndContract { contract_id })
            .ok_or_else(|| "You work no maid contract.".to_string()),
        AgentAction::TakeSoup => s
            .estate_furniture_near(onlinerpg_shared::maid::SOUP_POT, 3.0)
            .map(|furniture_id| Msg::TakeMaidSoup { furniture_id })
            .ok_or_else(|| "No soup pot within reach; stand beside the estate's pot.".to_string()),
        AgentAction::Uniform => s
            .estate_furniture_near(onlinerpg_shared::maid::UNIFORM_WARDROBE, 3.0)
            .map(|wardrobe_id| Msg::UniformWardrobeUse { wardrobe_id })
            .ok_or_else(|| {
                "No uniform wardrobe within reach; stand beside the estate's wardrobe.".to_string()
            }),
        AgentAction::ServeSoup { player } => s
            .resolve_nearby_player(player)
            .and_then(|(id, _)| s.nearby_players.get(&id))
            .filter(|guest| {
                guest.object_type.as_deref() == Some(onlinerpg_shared::respawn::AID_COT)
            })
            .and_then(|guest| guest.object_id)
            .map(|seat_object_id| Msg::ServeMeal {
                seat_object_id,
                item_def_id: onlinerpg_shared::maid::MAID_SOUP.to_string(),
            })
            .ok_or_else(|| format!("{player} is not lying on an aid cot nearby.")),
        _ => return None,
    })
}
