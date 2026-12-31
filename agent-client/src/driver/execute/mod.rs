mod combat;
mod estate;
mod items;
mod movement;
pub(super) use movement::escort_to_dungeon_floor;
mod social;
#[cfg(test)]
mod tests;
mod trade;

use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

use crate::state::{CarriedBagCopies, SharedState, SkippedBagUnits};
use onlinerpg_shared::messages::BagLineItem;

use super::action::{action_to_command, parse_turn_tolerant, AgentAction, ParsedTurn, Qty};
use super::combat::walk_to_point;
use super::outcome::{settle_action, ActionOutcome};
use super::MEMORY_LINES;

const BOARD_REACH_SEARCH_M: f32 = 64.0;
const BOARD_ARRIVE_M: f32 = 1.8;

#[derive(Default)]
struct TurnCtx {
    spent_units: HashMap<u64, u32>,
    last_attack_target: Option<(String, Option<bool>)>,
    lost_position: Option<&'static str>,
}

impl TurnCtx {
    fn spend_lines(&mut self, lines: &[BagLineItem]) {
        for line in lines {
            *self.spent_units.entry(line.instance_id).or_default() += line.qty;
        }
    }
}

pub(super) async fn send_or_log(
    s: &mut SharedState,
    cmd: onlinerpg_shared::ClientMessage,
    label: &str,
) -> bool {
    match s.send_command(cmd).await {
        Ok(()) => true,
        Err(e) => {
            error!("Failed to send {label}: {e}");
            false
        }
    }
}

fn resolve_qty_lines(copies: &[(u64, u32)], qty: Option<&Qty>) -> Result<Vec<BagLineItem>, String> {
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

#[derive(Clone, Copy)]
enum BagAction {
    Sell,
    Drop,
    Deposit,
}

fn resolve_bag_lines(
    s: &SharedState,
    item: &str,
    qty: Option<&Qty>,
    spent: &HashMap<u64, u32>,
    action: BagAction,
) -> Result<(String, Vec<BagLineItem>, SkippedBagUnits), String> {
    let (verb, worn_reason) = match action {
        BagAction::Sell => ("sold", "worn gear is not for sale"),
        BagAction::Drop => ("dropped", "worn gear cannot be dropped"),
        BagAction::Deposit => ("deposited", "take it off first"),
    };
    match s.find_carried_bag_copies(item, spent, !matches!(action, BagAction::Deposit)) {
        Some(CarriedBagCopies::InBag {
            def_id,
            copies,
            skipped,
        }) => {
            if copies.is_empty() {
                if skipped.lent > 0 {
                    return Err(format!(
                        "{def_id}: {skipped}, none {verb} (lent uniforms can only be worn or returned to the wardrobe)"
                    ));
                }
                return Err(format!(
                    "{def_id}: all {skipped}, none {verb} (only the owner can unlock items)"
                ));
            }
            let lines = resolve_qty_lines(&copies, qty).map_err(|reason| {
                if skipped.lent > 0 {
                    format!("{def_id}: {reason} ({skipped})")
                } else if skipped.locked > 0 {
                    format!("{def_id}: {reason} ({} more locked)", skipped.locked)
                } else {
                    format!("{def_id}: {reason}")
                }
            })?;
            Ok((def_id, lines, skipped))
        }
        Some(CarriedBagCopies::WornOnly { def_id }) => {
            Err(format!("{def_id} is equipped — {worn_reason}"))
        }
        None => Err(format!("Nothing called '{item}' is left in your bag")),
    }
}

pub(in crate::driver) fn append_memory(path: &str, update: &str) {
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
    ctx: &mut TurnCtx,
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
            ctx.lost_position = Some("teleport");
            ctx.last_attack_target = None;
            return;
        }
        drop(s);
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
    }
}

async fn send_and_wait(
    state: &Arc<Mutex<SharedState>>,
    cmd: onlinerpg_shared::ClientMessage,
    label: &str,
    answered: impl Fn(&SharedState) -> u64,
) -> bool {
    let seen = {
        let mut s = state.lock().await;
        let seen = answered(&s);
        if !send_or_log(&mut s, cmd, label).await {
            return false;
        }
        seen
    };
    wait_for_answer(state, seen, answered).await;
    true
}

async fn walk_then_send(
    state: &Arc<Mutex<SharedState>>,
    pos: onlinerpg_shared::Position,
    floor_level: i8,
    sprint: Option<bool>,
    cmd: onlinerpg_shared::ClientMessage,
    failure: &str,
    answered: impl Fn(&SharedState) -> u64,
) {
    let shortfall = walk_to_point(state, pos, floor_level, BOARD_ARRIVE_M, sprint)
        .await
        .shortfall();
    if let Some(why) = shortfall {
        state
            .lock()
            .await
            .push_agent_event(format!("{failure}{why}."));
        return;
    }
    send_and_wait(state, cmd, "board or mail action", answered).await;
}

pub(super) async fn wait_until(
    state: &Arc<Mutex<SharedState>>,
    ready: impl Fn(&SharedState) -> bool,
) -> bool {
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(3);
    while tokio::time::Instant::now() < deadline {
        tokio::time::sleep(std::time::Duration::from_millis(25)).await;
        if ready(&*state.lock().await) {
            return true;
        }
    }
    false
}

pub(in crate::driver) async fn wait_for_answer(
    state: &Arc<Mutex<SharedState>>,
    seen: u64,
    answered: impl Fn(&SharedState) -> u64,
) {
    wait_until(state, |s| answered(s) != seen).await;
}

pub(in crate::driver) async fn handle_response(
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

pub(in crate::driver) async fn run_turn(
    state: &Arc<Mutex<SharedState>>,
    mut agent_resp: ParsedTurn,
    memory_file: &Option<String>,
    favor_file: &Option<String>,
    skip_movement: bool,
) -> Option<(String, Option<bool>)> {
    // Validate before a paired "say" can promise a meal.
    if agent_resp
        .actions
        .iter()
        .any(|a| matches!(a, AgentAction::Serve { .. }))
    {
        let mut s = state.lock().await;
        let mut rejected = false;
        agent_resp.actions.retain(|action| {
            if let AgentAction::Serve { player, dish } = action {
                if crate::item_defs::resolve_dish(dish)
                    .is_some_and(onlinerpg_shared::meal::is_inn_special)
                    && !s.take_special_request(player)
                {
                    rejected = true;
                    return false;
                }
            }
            true
        });
        if rejected {
            agent_resp
                .actions
                .retain(|a| !matches!(a, AgentAction::Say { .. }));
        }
    }
    if !agent_resp.errors.is_empty() {
        let mut s = state.lock().await;
        for err in &agent_resp.errors {
            s.push_agent_event(format!("[BadAction] {err}."));
        }
    }

    if let (Some(update), Some(path)) = (agent_resp.memory_update.clone(), memory_file.clone()) {
        let _ = tokio::task::spawn_blocking(move || append_memory(&path, &update)).await;
    }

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
                if let Err(e) = tokio::fs::write(path, json).await {
                    warn!("Failed to write favor file {path}: {e}");
                } else {
                    info!("Favor updated: {path}");
                }
            }
        }
    }

    if skip_movement {
        let mut s = state.lock().await;
        if !mercenary_owns_movement(&s) {
            if let Some(name) = s.cancel_follow() {
                info!("Follow of {name} cancelled — NPC is holding position");
            }
        }
    }

    let mut ctx = TurnCtx::default();
    let mut pending: Option<(&AgentAction, crate::state::ActionProgress)> = None;
    let mut skipped: Vec<&str> = Vec::new();

    for (index, action) in agent_resp.actions.iter().enumerate() {
        if let Some((prev, mark)) = pending.take() {
            if settle_action(state, prev, mark).await == ActionOutcome::Failed
                && prev.takes_over_movement()
            {
                if let Some(next_positional) = agent_resp.actions[index..]
                    .iter()
                    .find(|a| a.needs_position())
                {
                    let s = state.lock().await;
                    // Each purchase resolves its merchant from the current position,
                    // and an attack that never started moving keeps the agent in place.
                    let can_resume = !s.is_dead()
                        && match prev {
                            AgentAction::Buy { .. } => {
                                matches!(next_positional, AgentAction::Buy { .. })
                            }
                            AgentAction::Attack { .. } => {
                                s.action_progress().commands_sent == mark.commands_sent
                            }
                            _ => false,
                        };
                    if !can_resume {
                        warn!(
                            npc = s.self_player.as_ref().map(|p| p.name.as_str()),
                            player_id = s.self_player_id.map(onlinerpg_shared::PlayerId::get),
                            action = prev.label(),
                            "Position lost by a failed action"
                        );
                        ctx.lost_position = ctx.lost_position.or(Some(prev.label()));
                    }
                }
            }
        }

        if ctx.lost_position.is_some() && action.needs_position() {
            skipped.push(action.label());
            continue;
        }

        let progress = {
            let mut s = state.lock().await;
            let takes_movement = action.takes_over_movement();
            let non_respawn_move = takes_movement && !matches!(action, AgentAction::Respawn { .. });
            if non_respawn_move && mercenary_owns_movement(&s) {
                debug!(
                    "Skipping {:?} action — mercenary driver owns movement and combat",
                    action
                );
                s.push_agent_event_quiet(format!(
                    "[ActionSkipped] Your driver handles escort movement and combat during a \
                     mercenary contract, so your {} was skipped.",
                    action.label()
                ));
                None
            } else if (skip_movement && action.blocked_while_holding_position())
                || (non_respawn_move && s.player_trade_in_progress())
            {
                debug!("Skipping {:?} action — NPC is holding position", action);
                s.push_agent_event(format!(
                    "[ActionFailed] You are holding position right now, so your {} did not \
                     run. Finish what you are doing first.",
                    action.label()
                ));
                None
            } else {
                let mark = s.action_progress();
                if takes_movement {
                    if let Some(name) = s.cancel_follow() {
                        info!("Follow of {name} cancelled by a new movement action");
                    }
                }
                Some(mark)
            }
        };
        let Some(mark) = progress else {
            continue;
        };
        pending = Some((action, mark));

        if movement::try_handle(state, action, &mut ctx).await
            || combat::try_handle(state, action, &mut ctx).await
            || trade::try_handle(state, action, &mut ctx).await
            || estate::try_handle(state, action, &mut ctx).await
            || social::try_handle(state, action, &mut ctx).await
            || items::try_handle(state, action, &mut ctx).await
        {
            continue;
        }

        let mut s = state.lock().await;
        if let AgentAction::SellToStall { instance_id, .. }
        | AgentAction::ListStallItem { instance_id, .. } = action
        {
            if s.self_bag
                .iter()
                .any(|i| i.instance_id == *instance_id && (i.locked || i.lent))
            {
                s.push_agent_event(format!(
                    "[StallFailed] Locked or lent items cannot be sold (instance_id {instance_id})."
                ));
                continue;
            }
        }
        if let AgentAction::Info { topic } = action {
            let result = s.game_info(topic.as_deref());
            s.push_agent_event(format!("[Info] {result}"));
            continue;
        }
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
        if matches!(action, AgentAction::FriendsOnline) && s.friends.is_empty() {
            s.push_agent_event(
                "[FriendsOnline] Your friend list is empty — nobody to check on.".to_string(),
            );
            continue;
        }
        let player_pos = s.self_player.as_ref().map(|p| p.position);
        if let Some(cmd) = action_to_command(action, player_pos.as_ref()) {
            if matches!(
                action,
                AgentAction::Say { .. }
                    | AgentAction::PartySay { .. }
                    | AgentAction::FamilySay { .. }
            ) && !s.self_player.as_ref().is_some_and(|p| p.is_official_npc)
            {
                drop(s);
                match SharedState::send_chat(state, cmd).await {
                    Ok(Some(line)) => state.lock().await.push_agent_event_quiet(line),
                    Ok(None) => {}
                    Err(error) => state
                        .lock()
                        .await
                        .push_agent_event_quiet(format!("[ChatFailed] {error}")),
                }
            } else if matches!(action, AgentAction::UseAbility { .. }) {
                combat::send_ability_and_wait(state, s, cmd, "agent command").await;
            } else if let Some(answered) = stateless_reply_counter(action, &s) {
                let seen = answered(&s);
                if send_or_log(&mut s, cmd, action.label()).await {
                    drop(s);
                    wait_for_answer(state, seen, answered).await;
                }
            } else {
                send_or_log(&mut s, cmd, "agent command").await;
            }
        }
    }

    if let Some((prev, mark)) = pending.take() {
        settle_action(state, prev, mark).await;
    }

    if let Some(failed) = ctx.lost_position.filter(|_| !skipped.is_empty()) {
        let mut s = state.lock().await;
        s.push_agent_event(format!(
            "[Aborted] Your {failed} invalidated the previous position, so the remaining \
             position-dependent actions did not run: {}. Reissue what still applies.",
            skipped.join(", ")
        ));
    }

    ctx.last_attack_target
}

fn mercenary_owns_movement(s: &SharedState) -> bool {
    s.mercenary_posting.is_some() && s.self_player.as_ref().is_some_and(|p| p.is_official_npc)
}

fn stateless_reply_counter(
    action: &AgentAction,
    s: &SharedState,
) -> Option<fn(&SharedState) -> u64> {
    match action {
        AgentAction::StopFishing if s.self_fishing => {
            Some(|s| s.fishing_replies.wrapping_add(s.system_message_replies))
        }
        AgentAction::Bookmark { .. } => {
            Some(|s| s.bookmark_replies.wrapping_add(s.system_message_replies))
        }
        AgentAction::FriendsOnline => {
            Some(|s| s.social_replies.wrapping_add(s.system_message_replies))
        }
        AgentAction::OpenStall { .. }
        | AgentAction::BuyFromStall { .. }
        | AgentAction::SellToStall { .. }
        | AgentAction::SetStallBuyOrder { .. }
        | AgentAction::RemoveStallBuyOrder { .. }
        | AgentAction::ListStallItem { .. }
        | AgentAction::UnlistStallItem { .. }
        | AgentAction::SetStallSign { .. } => Some(|s| {
            s.stall_replies
                .wrapping_add(s.inventory_replies)
                .wrapping_add(s.trade_error_replies)
                .wrapping_add(s.system_message_replies)
        }),
        _ => None,
    }
}
