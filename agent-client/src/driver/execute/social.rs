use std::sync::Arc;

use tokio::sync::Mutex;

use crate::state::SharedState;
use onlinerpg_shared::ClientMessage;

use super::super::action::AgentAction;
use super::{
    send_and_wait, send_or_log, wait_for_teleport, walk_then_send, TurnCtx, BOARD_REACH_SEARCH_M,
};

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    match action {
        AgentAction::OfferPledge { player } => {
            offer_desk(
                state,
                player,
                action.label(),
                format!(
                    "[Rite] No one named '{player}' is nearby; no pledge form was handed over."
                ),
                |target_player_id| ClientMessage::OfferMergerPledge { target_player_id },
            )
            .await;
        }
        AgentAction::OfferBlessing { player } => {
            offer_desk(
                state,
                player,
                action.label(),
                format!("[Rite] No one named '{player}' is nearby; no blessing window was opened."),
                |target_player_id| ClientMessage::OfferBlessing { target_player_id },
            )
            .await;
        }
        AgentAction::OpenImpound { player } => {
            offer_desk(
                state,
                player,
                action.label(),
                format!(
                    "[Impound] No one named '{player}' is nearby; no reclaim window was opened."
                ),
                |target_player_id| ClientMessage::OfferImpound { target_player_id },
            )
            .await;
        }
        AgentAction::MaidDesk { player } => {
            offer_desk(
                state,
                player,
                action.label(),
                format!("[Maid] No one named '{player}' is nearby; the roster stayed shut."),
                |target_player_id| ClientMessage::OfferMaidDesk { target_player_id },
            )
            .await;
        }
        AgentAction::WatchShift { player } => {
            offer_desk(
                state,
                player,
                action.label(),
                format!("[Watch] No one named '{player}' is nearby; your roll stayed shut."),
                |target_player_id| ClientMessage::OfferWatchShift { target_player_id },
            )
            .await;
        }
        AgentAction::WatchRack => {
            let rack = {
                let mut s = state.lock().await;
                let found = s.self_player.as_ref().and_then(|p| {
                    s.world_cache
                        .read()
                        .unwrap()
                        .watch_rack_near(&p.position, BOARD_REACH_SEARCH_M)
                });
                if found.is_none() {
                    s.push_agent_event(
                        "[Watch] There is no gear rack nearby; it stands by the watch house door \
                         behind Captain Karl's post in Aldermark."
                            .to_string(),
                    );
                }
                found
            };
            if let Some((object_id, at, floor_level)) = rack {
                let cmd = ClientMessage::WatchRackUse { object_id };
                let failure = "[Watch] You could not get to the gear rack";
                walk_then_send(state, at, floor_level, None, cmd, failure, |s| {
                    s.social_replies
                        .wrapping_add(s.inventory_replies)
                        .wrapping_add(s.system_message_replies)
                })
                .await;
            }
        }
        AgentAction::WatchWork | AgentAction::WatchAccept => {
            let cmd = {
                let mut s = state.lock().await;
                let Some(npc_player_id) = s.nearby_guard_captain() else {
                    s.push_agent_event(
                        "[Watch] Captain Karl is not in sight; go to his post in Aldermark first."
                            .to_string(),
                    );
                    return true;
                };
                match (action, s.watch_offered.take()) {
                    (AgentAction::WatchWork, _) => {
                        Some(ClientMessage::WatchShiftVisit { npc_player_id })
                    }
                    (_, Some(sergeant)) => Some(ClientMessage::WatchShiftAccept {
                        npc_player_id,
                        sergeant,
                    }),
                    (_, None) => {
                        s.push_agent_event(
                            "[Watch] Captain Karl has put no terms to you; ask with watch_work first."
                                .to_string(),
                        );
                        None
                    }
                }
            };
            if let Some(cmd) = cmd {
                send_and_wait(state, cmd, action.label(), |s| {
                    s.social_replies.wrapping_add(s.system_message_replies)
                })
                .await;
            }
        }
        AgentAction::PartyAccept { player } | AgentAction::PartyDecline { player } => {
            let accept = matches!(action, AgentAction::PartyAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_party_invites();
            let resolved = take_pending(&mut s.pending_party_invites, player.as_deref(), |i| {
                &i.inviter_name
            })
            .map(|invite| {
                (
                    ClientMessage::PartyRespond {
                        inviter_id: invite.inviter_id,
                        accept,
                    },
                    format!("[Party] You declined {}'s invite.", invite.inviter_name),
                )
            });
            finish_pending_response(
                &mut s,
                accept,
                resolved,
                "[PartyFailed] No pending party invite to answer.",
                "party response",
            )
            .await;
        }
        AgentAction::SummonAccept { player } | AgentAction::SummonDecline { player } => {
            let accept = matches!(action, AgentAction::SummonAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_party_summons();
            let idx = pick_pending(&s.pending_party_summons, player.as_deref(), |i| {
                &i.caster_name
            });
            let Some(idx) = idx else {
                s.push_agent_event("[SummonFailed] No pending summons to answer.".to_string());
                return true;
            };
            let (caster_id, declined_name) = if accept {
                (s.pending_party_summons[idx].caster_id, None)
            } else {
                let summon = s.pending_party_summons.remove(idx);
                (summon.caster_id, Some(summon.caster_name))
            };
            let cmd = ClientMessage::PartySummonRespond { caster_id, accept };
            if !send_or_log(&mut s, cmd, "summon response").await {
                return true;
            }
            if s.teleport_pending() {
                wait_for_teleport(state, s, ctx).await;
            } else if let Some(caster_name) = declined_name {
                s.push_agent_event(format!("[Party] You declined {caster_name}'s summons."));
            }
        }
        AgentAction::PartyKick { player } | AgentAction::PartyPromote { player } => {
            let kick = matches!(action, AgentAction::PartyKick { .. });
            let verb = if kick { "remove" } else { "promote" };
            let mut s = state.lock().await;
            if s.party_members.is_empty() {
                s.push_agent_event(format!(
                    "[PartyFailed] You are not in a party — nobody to {verb}."
                ));
                return true;
            }
            if s.party_leader != s.self_player_id {
                s.push_agent_event(format!(
                    "[PartyFailed] Only the party leader can {verb} members."
                ));
                return true;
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
                return true;
            };
            let (target_id, target_name) = (member.id, member.name.clone());
            if Some(target_id) == s.self_player_id {
                s.push_agent_event(format!(
                    "[PartyFailed] That names yourself — party_leave quits, and you \
                     already lead. Name another member to {verb}."
                ));
                return true;
            }
            let cmd = if kick {
                ClientMessage::PartyKick { target_id }
            } else {
                ClientMessage::PartyPromote { target_id }
            };
            if send_or_log(&mut s, cmd, &format!("party {verb}")).await {
                let msg = if kick {
                    format!("[Party] You removed {target_name} from the party.")
                } else {
                    format!("[Party] {target_name} now leads the party.")
                };
                s.push_agent_event(msg);
            }
        }
        AgentAction::FriendAccept { player } | AgentAction::FriendDecline { player } => {
            let accept = matches!(action, AgentAction::FriendAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_friend_requests();
            let resolved = take_pending(&mut s.pending_friend_requests, player.as_deref(), |r| {
                &r.requester_name
            })
            .map(|request| {
                (
                    ClientMessage::FriendRespond {
                        requester_id: request.requester_id,
                        accept,
                    },
                    format!(
                        "[Friend] You declined {}'s friend request.",
                        request.requester_name
                    ),
                )
            });
            finish_pending_response(
                &mut s,
                accept,
                resolved,
                "[FriendFailed] No pending friend request to answer.",
                "friend response",
            )
            .await;
        }
        AgentAction::FamilyAccept { player } | AgentAction::FamilyDecline { player } => {
            let accept = matches!(action, AgentAction::FamilyAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_family_invites();
            let resolved = take_pending(&mut s.pending_family_invites, player.as_deref(), |i| {
                &i.inviter_name
            })
            .map(|invite| {
                (
                    ClientMessage::RespondFamilyInvite {
                        inviter_id: invite.inviter_id,
                        accept,
                    },
                    format!(
                        "[Family] You declined {}'s invite to the {} family.",
                        invite.inviter_name, invite.family_name
                    ),
                )
            });
            finish_pending_response(
                &mut s,
                accept,
                resolved,
                "[FamilyFailed] No pending family invite to answer.",
                "family invite response",
            )
            .await;
        }
        AgentAction::FamilyMergeAccept { player } | AgentAction::FamilyMergeDecline { player } => {
            let accept = matches!(action, AgentAction::FamilyMergeAccept { .. });
            let mut s = state.lock().await;
            s.prune_expired_family_merges();
            let self_id = s.self_player_id;
            let resolved = take_pending(&mut s.pending_family_merges, player.as_deref(), |m| {
                &m.proposal.proposer_name
            })
            .map(|merge| {
                let cmd = if Some(merge.proposal.proposer_id) == self_id {
                    ClientMessage::ConfirmFamilyMerge { accept }
                } else {
                    ClientMessage::RespondFamilyMerge {
                        proposer_id: merge.proposal.proposer_id,
                        accept,
                    }
                };
                (
                    cmd,
                    format!(
                        "[Family] You declined {}'s merge offer.",
                        merge.proposal.proposer_name
                    ),
                )
            });
            finish_pending_response(
                &mut s,
                accept,
                resolved,
                "[FamilyFailed] No pending merge offer to answer.",
                "family merge response",
            )
            .await;
        }
        AgentAction::FamilyInvite { player } => {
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
                return true;
            }
            let cmd = ClientMessage::InviteToFamily {
                name: player.trim().to_string(),
            };
            send_or_log(&mut s, cmd, "family invite").await;
        }
        AgentAction::FamilyMergePropose {
            head,
            keep_name,
            keep_emblem,
            keep_head,
        } => {
            let mut s = state.lock().await;
            if !s.is_family_head() {
                s.push_agent_event(
                    "[FamilyFailed] Only the head of a family can propose a merge.".to_string(),
                );
                return true;
            }
            let cmd = ClientMessage::ProposeFamilyMerge {
                head_name: head.trim().to_string(),
                terms: onlinerpg_shared::family::FamilyMergeTerms {
                    keep_name: keep_name.side(),
                    keep_emblem: keep_emblem.side(),
                    keep_head: keep_head.side(),
                },
            };
            send_or_log(&mut s, cmd, "family merge offer").await;
        }
        AgentAction::FriendRemove { player } => {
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
                return true;
            };
            let cmd = ClientMessage::FriendRemove { name: name.clone() };
            if send_or_log(&mut s, cmd, "friend removal").await {
                s.push_agent_event(format!("[Friend] You dropped {name} as a friend."));
            }
        }
        AgentAction::Serve { player, dish } => {
            let Some(dish_id) = crate::item_defs::resolve_dish(dish) else {
                let event = format!(
                    "[ServeFailed] '{dish}' is not on the menu: {}.",
                    crate::item_defs::menu_line()
                );
                state.lock().await.push_agent_event(event);
                return true;
            };
            let mut s = state.lock().await;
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
                    let chair = crate::state::seated_chair(p);
                    (id, chair, p.name.clone())
                })
            };
            let Some((guest_id, chair, guest_name)) = seat else {
                s.push_agent_event(format!(
                    "[ServeFailed] No one named '{player}' is nearby; nothing was served."
                ));
                return true;
            };
            let Some(chair_object_id) = chair else {
                s.push_agent_event(format!(
                    "[ServeFailed] {guest_name} is not sitting at a table — a seat first, then \
                     serve."
                ));
                return true;
            };
            match s.pending_serve.iter_mut().find(|r| {
                r.order_id.is_none()
                    && r.guest_id == guest_id
                    && r.chair_object_id == chair_object_id
            }) {
                Some(r) => r.dishes.push(dish_id.to_string()),
                None => s.pending_serve.push(crate::state::ServeRequest {
                    order_id: None,
                    guest_id,
                    guest_name: guest_name.clone(),
                    chair_object_id,
                    dishes: vec![dish_id.to_string()],
                }),
            }
            if onlinerpg_shared::meal::is_inn_special(dish_id) {
                s.record_action_progress();
                return true;
            }
            s.push_agent_event_quiet(format!(
                "[Serve] You go to fetch the {dish_id} and bring it to {guest_name}'s table \
                 — no move action needed."
            ));
        }
        _ => return false,
    }
    true
}

async fn offer_desk(
    state: &Arc<Mutex<SharedState>>,
    player: &str,
    label: &str,
    missing_event: String,
    make_cmd: impl FnOnce(onlinerpg_shared::PlayerId) -> ClientMessage,
) {
    let mut s = state.lock().await;
    let Some((target_player_id, _)) = s.resolve_nearby_player(player) else {
        s.push_agent_event(missing_event);
        return;
    };
    send_or_log(&mut s, make_cmd(target_player_id), label).await;
}

fn pick_pending<T>(items: &[T], name: Option<&str>, name_of: impl Fn(&T) -> &str) -> Option<usize> {
    match name {
        Some(name) => items
            .iter()
            .position(|item| name_of(item).eq_ignore_ascii_case(name)),
        None => (!items.is_empty()).then_some(0),
    }
}

fn take_pending<T>(
    items: &mut Vec<T>,
    name: Option<&str>,
    name_of: impl Fn(&T) -> &str,
) -> Option<T> {
    let idx = pick_pending(items, name, name_of)?;
    Some(items.remove(idx))
}

async fn finish_pending_response(
    s: &mut SharedState,
    accept: bool,
    resolved: Option<(ClientMessage, String)>,
    empty_event: &str,
    label: &str,
) {
    let Some((cmd, declined_event)) = resolved else {
        s.push_agent_event(empty_event.to_string());
        return;
    };
    if send_or_log(s, cmd, label).await && !accept {
        s.push_agent_event(declined_event);
    }
}
