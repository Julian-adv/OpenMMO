use std::sync::Arc;

use tokio::sync::Mutex;
use tracing::{info, warn};

use crate::state::{PlayerTradePrice, PlayerTradeTerms, SharedState};

use super::super::action::AgentAction;
use super::super::combat::ChaseResult;
use super::super::walk::{walk, WalkTo};
use super::{resolve_bag_lines, send_or_log, wait_for_answer, wait_until, TurnCtx};

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    match action {
        AgentAction::BuyFromPlayer {
            player,
            item,
            quantity,
            max_copper,
            enchant,
        } => {
            start_player_trade(
                state,
                player,
                PlayerTradeTerms {
                    item: item.clone(),
                    quantity: *quantity,
                    enchant: *enchant,
                    price: PlayerTradePrice::Buy {
                        max_copper: *max_copper,
                    },
                },
            )
            .await;
        }
        AgentAction::SellToPlayer {
            player,
            item,
            quantity,
            min_copper,
            enchant,
        } => {
            start_player_trade(
                state,
                player,
                PlayerTradeTerms {
                    item: item.clone(),
                    quantity: *quantity,
                    enchant: *enchant,
                    price: PlayerTradePrice::Sell {
                        min_copper: *min_copper,
                    },
                },
            )
            .await;
        }
        AgentAction::CancelPlayerTrade => {
            state.lock().await.cancel_player_trade().await;
        }
        AgentAction::OfferDeal {
            player,
            item,
            kind,
            modifier_pct,
            reason,
        } => {
            let mut s = state.lock().await;
            let Some(target_id) = resolve_trade_push_target(&mut s, player, "DealFailed") else {
                return true;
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
            send_or_log(&mut s, cmd, "offer_deal").await;
        }
        AgentAction::OpenTrade { player } => {
            let mut s = state.lock().await;
            let Some(target_id) = resolve_trade_push_target(&mut s, player, "TradeFailed") else {
                return true;
            };
            let cmd = onlinerpg_shared::ClientMessage::OpenTrade {
                target_player_id: target_id,
            };
            if send_or_log(&mut s, cmd, "open_trade").await {
                s.push_agent_event(format!(
                    "[OpenTrade] You asked the server to open your trade window for {player} — \
                     it only appears on their screen if they are within a few meters and accept."
                ));
            }
        }
        AgentAction::DeclineTrade => {
            let mut s = state.lock().await;
            let Some(offer) = s.pushed_trade.take().filter(|t| t.is_live()) else {
                s.push_agent_event(
                    "[TradeFailed] No trade window is open on your screen to decline.".to_string(),
                );
                return true;
            };
            let cmd = onlinerpg_shared::ClientMessage::DeclineTrade {
                merchant_player_id: offer.merchant_id,
            };
            if send_or_log(&mut s, cmd, "trade decline").await {
                s.push_agent_event(format!(
                    "[Trade] You waved off {}'s trade window.",
                    offer.merchant_name
                ));
            }
        }
        AgentAction::TipHat { hat, amount } => {
            let mut s = state.lock().await;
            if *amount <= 0 {
                s.push_agent_event(
                    "[TipFailed] \"amount\" must be a positive number of copper.".to_string(),
                );
                return true;
            }
            let hat_id = match hat {
                Some(id) if s.tip_hats.contains_key(id) => Some(*id),
                Some(id) => {
                    s.push_agent_event(format!(
                        "[TipFailed] No tip hat with id {id} is around — the world state \
                         lists the hats you can see."
                    ));
                    return true;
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
                return true;
            };
            let cmd = onlinerpg_shared::ClientMessage::TipHat {
                hat_id,
                amount: *amount,
                song: None,
            };
            let answered = |s: &SharedState| s.gold_replies.wrapping_add(s.system_message_replies);
            let seen = answered(&s);
            if send_or_log(&mut s, cmd, "tip").await {
                drop(s);
                wait_for_answer(state, seen, answered).await;
            }
        }
        AgentAction::Sell { item, qty, .. } => {
            let Some((merchant_id, merchant_name)) = reach_merchant(state, action).await else {
                return true;
            };
            let mut s = state.lock().await;
            let (def_id, lines, locked) = match resolve_bag_lines(
                &s,
                item,
                qty.as_ref(),
                &ctx.spent_units,
                "worn gear is not for sale",
                Some("sold"),
            ) {
                Ok(resolved) => resolved,
                Err(reason) => {
                    s.push_agent_event(format!("[SellFailed] {reason}."));
                    return true;
                }
            };
            let total: u32 = lines.iter().map(|l| l.qty).sum();
            let before_gold = s.self_gold;
            let seen = TradeReplyMark::capture(&s);
            let cmd = onlinerpg_shared::ClientMessage::SellItems {
                merchant_player_id: merchant_id,
                items: lines.clone(),
            };
            if !send_or_log(&mut s, cmd, "sell").await {
                return true;
            }
            s.clear_pushed_trade(&merchant_id);
            info!(
                "Agent selling {total}x {def_id} [{} instance(s)] to {merchant_name}",
                lines.len()
            );
            drop(s);
            wait_for_trade_reply(state, seen).await;
            let mut s = state.lock().await;
            if s.inventory_replies != seen.inv {
                ctx.spent_units.clear();
            }
            if seen.settled(&s) {
                let item_label = if total > 1 {
                    format!("{def_id} x{total}")
                } else {
                    def_id
                };
                let payout = format_gold_delta(before_gold, s.self_gold);
                let mut note = if payout.is_empty() {
                    format!("[Sold] {item_label} → {merchant_name}")
                } else {
                    format!("[Sold] {item_label} → {merchant_name} ({payout})")
                };
                if locked > 0 {
                    note.push_str(&format!("; kept {locked} locked"));
                }
                s.push_agent_event(note);
            } else if !seen.errored(&s) {
                ctx.spend_lines(&lines);
            }
        }
        AgentAction::Buy { item, .. } => {
            let Some((merchant_id, merchant_name)) = reach_merchant(state, action).await else {
                return true;
            };
            let shelf = crate::shop_info::merchant_shop(&merchant_name)
                .map_or_else(crate::item_defs::all_ids, |(catalog, _)| catalog);
            let def_id = crate::item_defs::resolve_named(&shelf, item)
                .unwrap_or_else(|| item.trim())
                .to_string();
            let cmd = onlinerpg_shared::ClientMessage::BuyItem {
                merchant_player_id: merchant_id,
                item_def_id: def_id.clone(),
            };
            let mut s = state.lock().await;
            let before_gold = s.self_gold;
            let seen = TradeReplyMark::capture(&s);
            if !send_or_log(&mut s, cmd, "buy").await {
                return true;
            }
            s.clear_pushed_trade(&merchant_id);
            info!("Agent buying {def_id} from {merchant_name}");
            drop(s);
            wait_for_trade_reply(state, seen).await;
            let mut s = state.lock().await;
            if s.inventory_replies != seen.inv {
                ctx.spent_units.clear();
            }
            if seen.settled(&s) {
                let cost = format_gold_delta(before_gold, s.self_gold);
                let note = if cost.is_empty() {
                    format!("[Bought] {def_id} ← {merchant_name}")
                } else {
                    format!("[Bought] {def_id} ← {merchant_name} ({cost})")
                };
                s.push_agent_event(note);
            }
        }
        AgentAction::Buyback { item, .. } => {
            let Some((merchant_id, merchant_name)) = reach_merchant(state, action).await else {
                return true;
            };
            let mut s = state.lock().await;
            let resolved = match s.merchant_buyback.get(&merchant_id) {
                Some(entries) if !entries.is_empty() => {
                    let held: Vec<&str> = entries.iter().map(|e| e.item_def_id.as_str()).collect();
                    let want =
                        crate::item_defs::resolve_named(&held, item).unwrap_or_else(|| item.trim());
                    match entries
                        .iter()
                        .filter(|e| e.item_def_id == want)
                        .max_by_key(|e| e.enchant)
                    {
                        Some(entry) => Ok((entry.entry_id, want.to_string())),
                        None => Err(format!(
                            "[BuybackFailed] {merchant_name}'s buyback list has no '{item}' — it holds: {}.",
                            held.join(", ")
                        )),
                    }
                }
                _ => Err(format!(
                    "[BuybackFailed] Nothing of yours is waiting with {merchant_name} — the \
                     [Buyback] event after a sale lists what they still hold."
                )),
            };
            let (entry_id, want) = match resolved {
                Ok(found) => found,
                Err(event) => {
                    s.push_agent_event(event);
                    return true;
                }
            };
            let before_gold = s.self_gold;
            let seen = TradeReplyMark::capture(&s);
            let cmd = onlinerpg_shared::ClientMessage::BuybackItem {
                merchant_player_id: merchant_id,
                entry_id,
            };
            if !send_or_log(&mut s, cmd, "buyback").await {
                return true;
            }
            s.clear_pushed_trade(&merchant_id);
            info!("Agent buying back {want} [entry {entry_id}] from {merchant_name}");
            drop(s);
            wait_for_trade_reply(state, seen).await;
            let mut s = state.lock().await;
            if s.inventory_replies != seen.inv {
                ctx.spent_units.clear();
            }
            if seen.settled(&s) {
                let cost = format_gold_delta(before_gold, s.self_gold);
                let note = if cost.is_empty() {
                    format!("[Buyback] {want} ← {merchant_name}")
                } else {
                    format!("[Buyback] {want} ← {merchant_name} ({cost})")
                };
                s.push_agent_event(note);
            }
        }
        _ => return false,
    }
    true
}

#[derive(Clone, Copy)]
struct TradeReplyMark {
    inv: u64,
    gold: u64,
    trade_err: u64,
    sys: u64,
}

impl TradeReplyMark {
    fn capture(s: &SharedState) -> Self {
        Self {
            inv: s.inventory_replies,
            gold: s.gold_replies,
            trade_err: s.trade_error_replies,
            sys: s.system_message_replies,
        }
    }

    fn settled(self, s: &SharedState) -> bool {
        s.inventory_replies != self.inv && s.gold_replies != self.gold
    }

    fn errored(self, s: &SharedState) -> bool {
        s.trade_error_replies != self.trade_err || s.system_message_replies != self.sys
    }
}

async fn wait_for_trade_reply(state: &Arc<Mutex<SharedState>>, seen: TradeReplyMark) {
    wait_until(state, |s| seen.settled(s) || seen.errored(s) || s.is_dead()).await;
}

fn format_gold_delta(before: Option<i64>, after: Option<i64>) -> String {
    match (before, after) {
        (Some(before), Some(after)) if after > before => format!(
            "+{}, gold: {}",
            crate::shop_info::format_price(after - before),
            crate::shop_info::format_price(after)
        ),
        (Some(before), Some(after)) if after < before => format!(
            "-{}, gold: {}",
            crate::shop_info::format_price(before - after),
            crate::shop_info::format_price(after)
        ),
        (_, Some(after)) => format!("gold: {}", crate::shop_info::format_price(after)),
        _ => String::new(),
    }
}

async fn start_player_trade(
    state: &Arc<Mutex<SharedState>>,
    player: &str,
    terms: PlayerTradeTerms,
) {
    let mut s = state.lock().await;
    if let Err(reason) = s.start_player_trade(player, terms).await {
        s.push_agent_event(format!("[PlayerTradeFailed] {reason}"));
    }
}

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

pub(super) async fn reach_merchant(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
) -> Option<(onlinerpg_shared::PlayerId, String)> {
    let (tag, merchant, sprint) = match action {
        AgentAction::PayInnBill => ("InnBill", Some("Brigid"), None),
        AgentAction::Buy {
            merchant, sprint, ..
        } => ("BuyFailed", merchant.as_deref(), *sprint),
        AgentAction::Sell {
            merchant, sprint, ..
        } => ("SellFailed", merchant.as_deref(), *sprint),
        AgentAction::Buyback {
            merchant, sprint, ..
        } => ("BuybackFailed", merchant.as_deref(), *sprint),
        AgentAction::BlessScrolls { .. } => (
            "BlessFailed",
            Some(onlinerpg_shared::family::MERGER_OFFICIANT),
            None,
        ),
        _ => unreachable!("expected a merchant action"),
    };
    let resolved = {
        let mut s = state.lock().await;
        let id = match merchant {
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
        id.map(|id| (id, s.player_display_name(&id)))
    };
    let (id, name) = resolved?;
    let target = match action {
        AgentAction::Buy { .. } => WalkTo::Merchant(&id),
        _ => WalkTo::Character(&id),
    };
    let result = ChaseResult::from(walk(state, &target, false, sprint).await);
    if let Some(why) = result.shortfall() {
        state
            .lock()
            .await
            .push_agent_event(format!("[{tag}] You could not reach {name}{why}."));
        return None;
    }
    Some((id, name))
}
