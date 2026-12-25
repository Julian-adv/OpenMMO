use std::collections::HashMap;
use std::sync::Arc;

use onlinerpg_shared::messages::BagLineItem;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use crate::dungeon::ChestKind;
use crate::state::{Carried, SharedState};

use super::super::action::{asks_for_great_chest, AgentAction, BookmarkRef, PickupRef};
use super::super::combat::{chest_arrive_range, walk_to_ground_item, walk_to_point, ChaseResult};
use super::super::walk::LostReason;
use super::trade::reach_merchant;
use super::{
    resolve_bag_lines, send_and_wait, send_or_log, wait_for_answer, wait_for_teleport, wait_until,
    TurnCtx,
};

const PICKUP_GRAB_DELAY_MS: u64 = 700;
const PROP_SWING_WAIT_MS: u64 = 1000;

pub(super) type Approach = (onlinerpg_shared::Position, i8, f32);

async fn bundle_request(state: &Arc<Mutex<SharedState>>, cmd: onlinerpg_shared::ClientMessage) {
    let mut s = state.lock().await;
    let seen = (s.bundle_replies, s.system_message_replies);
    if !send_or_log(&mut s, cmd, "bundle").await {
        return;
    }
    drop(s);
    let answered = |s: &SharedState| (s.bundle_replies, s.system_message_replies) != seen;
    wait_until(state, answered).await;
    let mut s = state.lock().await;
    if !answered(&s) {
        s.push_agent_event(
            "[BundleFailed] No response. Check your bag before retrying.".to_string(),
        );
    }
}

fn mount_answered(s: &SharedState) -> u64 {
    s.mount_replies.wrapping_add(s.system_message_replies)
}

fn drop_confirmation(
    s: &SharedState,
    lines: &[BagLineItem],
    ctx: &TurnCtx,
) -> impl Fn(&SharedState) -> bool {
    let seen = s.inventory_replies;
    let mut expected: HashMap<_, _> = lines.iter().map(|l| (l.instance_id, l.qty)).collect();
    let mut partial_stacks = 0;
    for item in &s.self_bag {
        if let Some(qty) = expected.get_mut(&item.instance_id) {
            let spent = ctx.spent_units.get(&item.instance_id).copied().unwrap_or(0);
            *qty = item.quantity - spent - *qty;
            if *qty > 0 {
                partial_stacks += 1;
            }
        }
    }
    move |s| {
        if s.inventory_replies == seen {
            return false;
        }
        let mut matched = 0;
        for item in s.self_bag.iter().chain(s.self_equipped.values()) {
            if let Some(&remaining) = expected.get(&item.instance_id) {
                if item.quantity != remaining {
                    return false;
                }
                matched += 1;
            }
        }
        matched == partial_stacks
    }
}

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    match action {
        AgentAction::Fish { x, z } => {
            let target = match (*x, *z) {
                (Some(x), Some(z)) => Ok(onlinerpg_shared::Position { x, y: 0.0, z }),
                (None, None) => SharedState::auto_cast_target(state).await,
                _ => Err("Provide both x and z, or omit both to find water."),
            };
            match target {
                Ok(position) => {
                    send_and_wait(
                        state,
                        onlinerpg_shared::ClientMessage::FishingCast { position },
                        "fish",
                        |s| s.fishing_replies.wrapping_add(s.system_message_replies),
                    )
                    .await;
                }
                Err(reason) => state
                    .lock()
                    .await
                    .push_agent_event(format!("[FishFailed] {reason}")),
            }
        }
        AgentAction::DeleteBookmark { name } => {
            let id = {
                let mut s = state.lock().await;
                match resolve_bookmark_ref(&s, name) {
                    Ok(id) => Some(id),
                    Err(reason) => {
                        s.push_agent_event(format!("[BookmarkFailed] {reason}."));
                        None
                    }
                }
            };
            if let Some(id) = id {
                send_and_wait(
                    state,
                    onlinerpg_shared::ClientMessage::DeleteBookmark { id },
                    "delete_bookmark",
                    |s| s.bookmark_replies.wrapping_add(s.system_message_replies),
                )
                .await;
            }
        }
        AgentAction::BlessScrolls { qty } => {
            let Some((npc_player_id, _)) = reach_merchant(state, action).await else {
                return true;
            };
            let quantity = {
                let mut s = state.lock().await;
                let quantity = qty.unwrap_or_else(|| s.plain_teleport_scrolls());
                if quantity == 0 {
                    s.push_agent_event(
                        "[BlessFailed] You carry no plain Scroll of Teleportation.".to_string(),
                    );
                }
                quantity
            };
            if quantity > 0 {
                send_and_wait(
                    state,
                    onlinerpg_shared::ClientMessage::BlessScrolls {
                        npc_player_id,
                        quantity,
                    },
                    "bless_scrolls",
                    |s| s.bless_replies.wrapping_add(s.system_message_replies),
                )
                .await;
            }
        }
        AgentAction::Dismount => {
            let mut s = state.lock().await;
            let Some(mount) = s.self_player.as_ref().and_then(|p| p.mount) else {
                s.push_agent_event("[Mount] You are already on foot.".into());
                return true;
            };
            let item_id = mount.item_id();
            let Some(item) = s.self_bag.iter().find(|i| i.item_def_id == item_id) else {
                s.push_agent_event(format!("[UseFailed] Missing {item_id} to dismount."));
                return true;
            };
            let cmd = onlinerpg_shared::ClientMessage::UseItem {
                instance_id: item.instance_id,
            };
            let seen = mount_answered(&s);
            if send_or_log(&mut s, cmd, "dismount").await {
                drop(s);
                wait_for_answer(state, seen, mount_answered).await;
            }
        }
        AgentAction::Use {
            item,
            bookmark,
            member,
        } => {
            let mut s = state.lock().await;
            let Some((def_id, placed)) = s.find_carried(item) else {
                warn!("use: nothing carried matching '{item}'");
                s.push_agent_event(format!(
                    "[UseFailed] You are not carrying anything called '{item}'."
                ));
                return true;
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
                                return true;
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
                            let roster = s
                                .party_members
                                .iter()
                                .map(|m| m.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            s.push_agent_event(format!(
                                "[UseFailed] No party member is called '{name}' (party: {roster}); {def_id} was not read."
                            ));
                            return true;
                        };
                        onlinerpg_shared::ClientMessage::SummonPartyMember {
                            instance_id,
                            member_id,
                        }
                    } else if def.is_some_and(|d| d.is_consumable()) {
                        onlinerpg_shared::ClientMessage::UseItem { instance_id }
                    } else {
                        s.push_agent_event(format!("[UseFailed] {def_id} cannot be worn or used."));
                        return true;
                    }
                }
            };
            let is_use_item = matches!(cmd, onlinerpg_shared::ClientMessage::UseItem { .. });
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
            let landscaping_answered = |s: &SharedState| {
                s.landscaping_palette_replies
                    .wrapping_add(s.landscaping_mode_replies)
                    .wrapping_add(s.system_message_replies)
            };
            let landscaping_seen = (mount_seen.is_none()
                && potion_seen.is_none()
                && is_use_item
                && (onlinerpg_shared::landscaping::is_landscaping_item(&def_id)
                    || def_id == onlinerpg_shared::fence::ITEM_ID))
                .then(|| landscaping_answered(&s));
            let default_answered = |s: &SharedState| {
                s.inventory_replies
                    .wrapping_add(s.stall_replies)
                    .wrapping_add(s.social_replies)
                    .wrapping_add(s.system_message_replies)
            };
            let default_seen = default_answered(&s);
            if !send_or_log(&mut s, cmd, "use action").await {
                return true;
            }
            if s.teleport_pending() {
                wait_for_teleport(state, s, ctx).await;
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
            } else if let Some(seen) = landscaping_seen {
                drop(s);
                wait_for_answer(state, seen, landscaping_answered).await;
            } else {
                drop(s);
                wait_for_answer(state, default_seen, default_answered).await;
            }
        }
        AgentAction::Drop { item, qty } => {
            let mut s = state.lock().await;
            let (def_id, lines, skipped) = match resolve_bag_lines(
                &s,
                item,
                qty.as_ref(),
                &ctx.spent_units,
                super::BagAction::Drop,
            ) {
                Ok(resolved) => resolved,
                Err(reason) => {
                    s.push_agent_event(format!("[DropFailed] {reason}."));
                    return true;
                }
            };
            if lines.len() > onlinerpg_shared::inventory::BUNDLE_CAPACITY {
                s.push_agent_event(format!(
                    "[DropFailed] {def_id}: drop at most 100 piles per action."
                ));
                return true;
            }
            let total: u64 = lines.iter().map(|l| u64::from(l.qty)).sum();
            let dropped = drop_confirmation(&s, &lines, ctx);
            let seen_err = s.trade_error_replies;
            let seen_sys = s.system_message_replies;
            let rejected = |s: &SharedState| {
                s.trade_error_replies != seen_err || s.system_message_replies != seen_sys
            };
            let cmd = onlinerpg_shared::ClientMessage::DropItems {
                items: lines.clone(),
            };
            if send_or_log(&mut s, cmd, "drop").await {
                info!(
                    "Agent requested drop of {total}x {def_id} [{} instance(s)]",
                    lines.len()
                );
                drop(s);
                wait_until(state, |s| dropped(s) || rejected(s) || s.is_dead()).await;
                let mut s = state.lock().await;
                if dropped(&s) {
                    ctx.spent_units.clear();
                    if !skipped.is_empty() && !rejected(&s) {
                        s.push_agent_event(format!("[Dropped] {def_id} x{total}; kept {skipped}"));
                    }
                } else if !rejected(&s) {
                    ctx.spend_lines(&lines);
                }
            }
        }
        AgentAction::PayInnBill => {
            if let Some((npc_player_id, _)) = reach_merchant(state, action).await {
                let mut s = state.lock().await;
                send_or_log(
                    &mut s,
                    onlinerpg_shared::ClientMessage::PayInnBill { npc_player_id },
                    "pay inn bill",
                )
                .await;
            }
        }
        AgentAction::EatMeal { meal_id } => {
            let resolved = {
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
                if resolved.is_none() {
                    s.push_agent_event(
                        "[MealFailed] No uneaten plate is served at your seat or bed.".to_string(),
                    );
                }
                resolved
            };
            if let Some(meal_id) = resolved {
                send_and_wait(
                    state,
                    onlinerpg_shared::ClientMessage::EatMeal { meal_id },
                    "eat_meal",
                    |s| s.social_replies.wrapping_add(s.system_message_replies),
                )
                .await;
            }
        }
        AgentAction::BreakProp { prop_id, sprint } => {
            let sighted = {
                let mut s = state.lock().await;
                let dungeon_id = s.dungeon_here().map(|d| d.id.clone());
                let found = dungeon_id.as_ref().and_then(|id| {
                    s.breakables_in_sight()
                        .into_iter()
                        .find(|b| b.prop_id == *prop_id)
                        .map(|prop| (id.clone(), s.self_floor_level, prop))
                });
                if found.is_none() {
                    let depth = s.self_floor_level.unsigned_abs();
                    let smashed = dungeon_id
                        .as_deref()
                        .is_some_and(|id| s.is_prop_broken(id, depth, *prop_id));
                    s.push_agent_event(if smashed {
                        format!("[PropFailed] Prop {prop_id} is already smashed.")
                    } else {
                        format!(
                            "[PropFailed] Prop {prop_id} is not a barrel or crate standing in this \
                             room — smash one of the props the world state lists."
                        )
                    });
                }
                found
            };
            let Some((entrance_id, floor_level, prop)) = sighted else {
                return true;
            };
            let (pos, floor, range) = approach_beside(&prop.position, prop.approach, floor_level);
            if let Some(why) = walk_to_point(state, pos, floor, range, *sprint)
                .await
                .shortfall()
            {
                state.lock().await.push_agent_event(format!(
                    "[PropFailed] You could not get to prop {prop_id}{why}."
                ));
                return true;
            }
            let sent = {
                let mut s = state.lock().await;
                if let Some(face_cmd) = s.face_position_command(prop.position) {
                    send_or_log(&mut s, face_cmd, "face-prop move").await;
                }
                let cmd = onlinerpg_shared::ClientMessage::BreakDungeonProp {
                    entrance_id,
                    depth: floor_level.unsigned_abs(),
                    prop_id: *prop_id,
                };
                if send_or_log(&mut s, cmd, "break_prop").await {
                    info!("Agent requested break on prop {prop_id}");
                    true
                } else {
                    false
                }
            };
            if sent {
                tokio::time::sleep(std::time::Duration::from_millis(PROP_SWING_WAIT_MS)).await;
            }
        }
        AgentAction::OpenChest {
            chest: want,
            sprint,
        } => {
            let target = {
                let mut s = state.lock().await;
                let sighted = s.chests_in_sight();
                let found = pick_chest(&sighted, want.as_deref())
                    .copied()
                    .zip(s.dungeon_here())
                    .map(|(c, d)| (c, d.id.clone(), s.self_floor_level));
                if found.is_none() {
                    let event = match s.great_chest_out_of_sight(&sighted) {
                        Some((chest, gap)) => {
                            format!(
                                "[ChestFailed] No chest stands where you are, but this floor's \
                                 great chest is {gap:.0}m away at ({:.1}, {:.1}) — move into its \
                                 room, then open it.",
                                chest.x, chest.z
                            )
                        }
                        None => "[ChestFailed] You see no chest in this room — go and find one."
                            .to_string(),
                    };
                    s.push_agent_event(event);
                }
                found
            };
            let Some((chest, entrance_id, chest_floor)) = target else {
                return true;
            };
            let (pos, floor, range) = approach_beside(&chest.position, chest.approach, chest_floor);
            match walk_to_point(state, pos, floor, range, *sprint).await {
                ChaseResult::InRange => {
                    let depth = chest_floor.unsigned_abs();
                    let answered = |s: &SharedState| {
                        s.interaction_replies.wrapping_add(s.system_message_replies)
                    };
                    let seen = {
                        let mut s = state.lock().await;
                        s.chest_open_sent(&entrance_id, depth, chest.kind);
                        let seen = answered(&s);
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
                        if send_or_log(&mut s, cmd, "open_chest").await {
                            info!("Agent requested chest open ({:?})", chest.kind);
                            Some(seen)
                        } else {
                            None
                        }
                    };
                    if let Some(seen) = seen {
                        wait_for_answer(state, seen, answered).await;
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
        }
        AgentAction::OpenBundle { bundle_id, sprint } => {
            if state
                .lock()
                .await
                .ground_item(*bundle_id)
                .is_none_or(|i| i.item_def_id != onlinerpg_shared::inventory::GROUND_BUNDLE_ID)
                || !matches!(
                    walk_to_ground_item(state, *bundle_id, *sprint).await,
                    ChaseResult::InRange
                )
            {
                state
                    .lock()
                    .await
                    .push_agent_event(format!("[BundleFailed] Cannot reach bundle {bundle_id}."));
                return true;
            }
            bundle_request(
                state,
                onlinerpg_shared::ClientMessage::OpenBundle {
                    bundle_id: *bundle_id,
                },
            )
            .await;
        }
        AgentAction::TakeFromBundle {
            bundle_id,
            version,
            items,
            all,
        } => {
            let mut s = state.lock().await;
            let valid = s.open_bundle.as_ref().is_some_and(|b| {
                b.id == *bundle_id
                    && b.version == *version
                    && match (all, items) {
                        (true, None) => true,
                        (false, Some(lines)) => {
                            let mut seen = std::collections::HashSet::new();
                            !lines.is_empty()
                                && lines.iter().all(|i| {
                                    i.qty > 0
                                        && seen.insert(i.instance_id)
                                        && b.items.iter().any(|slot| {
                                            slot.instance_id == i.instance_id
                                                && slot.quantity >= i.qty
                                        })
                                })
                        }
                        _ => false,
                    }
            });
            if !valid {
                s.push_agent_event("[BundleFailed] Check the open bundle ID, version and quantities. Choose items or all.".to_string());
                return true;
            }
            drop(s);
            bundle_request(
                state,
                onlinerpg_shared::ClientMessage::TakeFromBundle {
                    bundle_id: *bundle_id,
                    version: *version,
                    items: items.clone(),
                },
            )
            .await;
        }
        AgentAction::Pickup { item, sprint } => {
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
                    return true;
                };
                if def_id == onlinerpg_shared::inventory::GROUND_BUNDLE_ID {
                    s.push_agent_event(format!(
                        "[PickupFailed] Use open_bundle with bundle_id {instance_id}."
                    ));
                    return true;
                }
                if let Some(owner) = s.ground_item(instance_id).and_then(|i| s.loot_claimant(i)) {
                    s.push_agent_event(format!(
                        "[PickupFailed] The {def_id} is {owner}'s loot for now."
                    ));
                    return true;
                }
                (instance_id, def_id)
            };
            match walk_to_ground_item(state, instance_id, *sprint).await {
                ChaseResult::InRange => {
                    {
                        let mut s = state.lock().await;
                        send_or_log(
                            &mut s,
                            onlinerpg_shared::ClientMessage::PickupStarted,
                            "pickup animation",
                        )
                        .await;
                    }
                    tokio::time::sleep(std::time::Duration::from_millis(PICKUP_GRAB_DELAY_MS))
                        .await;
                    let mut s = state.lock().await;
                    if s.is_dead() {
                        return true;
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
                    let cmd = onlinerpg_shared::ClientMessage::PickupItem { instance_id };
                    if !send_or_log(&mut s, cmd, "pickup").await {
                        return true;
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
        }
        _ => return false,
    }
    true
}

pub(super) fn approach_beside(
    position: &onlinerpg_shared::Position,
    approach: onlinerpg_shared::Position,
    floor: i8,
) -> Approach {
    let gap = crate::geom::PlanarDelta::between(&approach, position).dist;
    (approach, floor, chest_arrive_range(gap))
}

pub(super) fn pick_chest<'a>(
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

pub(super) fn resolve_ground_item(s: &SharedState, r: &PickupRef) -> Option<(u64, String)> {
    match r.as_id() {
        Some(id) => {
            s.self_player.as_ref()?;
            let item = s
                .ground_item(id)
                .filter(|i| i.floor_level == s.self_floor_level)?;
            Some((item.instance_id, item.item_def_id.clone()))
        }
        None => match r {
            PickupRef::Name(name) => s.ground_item_named(name),
            PickupRef::Id(_) => None,
        },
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
