use super::*;
use crate::shop_info::format_price;
use onlinerpg_shared::pawnshop::{PawnAction, PawnListing, PawnRefusal, PAWN_PAGE_SIZE};

pub(super) const HINT: &str = "  Pawnshop: goods sell for their owners even while they are offline — use {\"type\": \"pawnshop\"} to see your goods, proceeds and what is for sale";

fn lot_text(lot: &PawnListing) -> String {
    let left = match lot.secs_left {
        ..=0 => "expired".to_string(),
        secs if secs < 86_400 => format!("{}h left", (secs / 3600).max(1)),
        secs => format!("{}d left", secs / 86_400),
    };
    format!(
        "[listing_id {}] {} +{} x{}, {} ({}c) for the lot, {left}",
        lot.id,
        lot.item_def_id,
        lot.enchant,
        lot.quantity,
        format_price(lot.price),
        lot.price,
    )
}

fn refusal_text(reason: PawnRefusal) -> &'static str {
    match reason {
        PawnRefusal::TooFar => "The pawnbroker is too far away",
        PawnRefusal::Asleep => "The pawnbroker is asleep",
        PawnRefusal::Defeated => "You cannot do that while defeated",
        PawnRefusal::Trading => "Finish your current trade first",
        PawnRefusal::NotAllowed => "You cannot use the pawnshop",
        PawnRefusal::BadPrice => "The price is outside the allowed range",
        PawnRefusal::BadQuantity => "You do not have that many",
        PawnRefusal::ItemMissing => "That item is not in your bag; worn gear must come off first",
        PawnRefusal::ItemLocked => "That item is locked; only the owner can unlock it",
        PawnRefusal::ItemLent => "Lent items cannot be sold",
        PawnRefusal::ItemUntradeable => "That item cannot be traded",
        PawnRefusal::ItemInUse => "That item is on your stall or set out in the world",
        PawnRefusal::ListingsFull => {
            "Your account has no free slots; take back or sell something first"
        }
        PawnRefusal::Gone => "That lot is no longer there",
        PawnRefusal::PriceChanged => "That is not the lot's price; check it again",
        PawnRefusal::OwnListing => "Your own account listed that lot",
        PawnRefusal::NotEnoughGold => "You do not have enough gold",
        PawnRefusal::TooHeavy => "You cannot carry that much",
        PawnRefusal::NothingToCollect => "There are no proceeds to collect",
        PawnRefusal::Busy => "The pawnbroker is busy; wait a moment and try again",
        PawnRefusal::ServerError => "The shop could not do that; nothing changed",
    }
}

impl SharedState {
    pub(super) fn on_pawnshop(&mut self, msg: &ServerMessage) {
        if let ServerMessage::PawnshopNotice {
            sold,
            proceeds,
            expired,
        } = msg
        {
            let mut parts = Vec::new();
            if *sold > 0 {
                parts.push(format!(
                    "{sold} of your lots sold; {} ({proceeds}c) waits for you",
                    format_price(*proceeds)
                ));
            }
            if *expired > 0 {
                parts.push(format!("{expired} unsold lots can be taken back"));
            }
            self.push_ambient_event(format!("[Pawnshop] {}.", parts.join("; ")));
            return;
        }
        // A change is answered twice: the outcome, then the new state.
        let trailing = std::mem::replace(
            &mut self.pawnshop_state_follows,
            matches!(
                msg,
                ServerMessage::PawnshopDone { .. } | ServerMessage::PawnshopCollected { .. }
            ),
        );
        if !(trailing && matches!(msg, ServerMessage::PawnshopState { .. })) {
            self.pawnshop_replies += 1;
        }
        let text = match msg {
            ServerMessage::PawnshopState {
                terms,
                listings,
                proceeds,
                ..
            } => {
                let mut lines = vec![format!(
                    "[Pawnshop] Your account's goods {}/{}; lots stay for sale {} real days. {}% total tax includes a nonrefundable {}% fee paid each time you list. Proceeds to collect: {} ({proceeds}c).",
                    listings.len(),
                    terms.max_listings,
                    terms.listing_days,
                    terms.tax_percent,
                    f64::from(terms.listing_fee_bps) / 100.0,
                    format_price(*proceeds),
                )];
                lines.extend(
                    listings
                        .iter()
                        .map(|lot| format!("  Yours {}", lot_text(lot))),
                );
                lines.extend(
                    self.self_bag
                        .iter()
                        .filter(|item| {
                            !item.locked
                                && !item.lent
                                && crate::item_defs::get(&item.item_def_id)
                                    .is_none_or(|def| !def.untradeable)
                        })
                        .map(|item| {
                            format!(
                                "  Your bag [instance_id {}] {} +{} x{}",
                                item.instance_id, item.item_def_id, item.enchant, item.quantity
                            )
                        }),
                );
                lines.join("\n")
            }
            ServerMessage::PawnshopPage {
                listings,
                page,
                total,
            } => {
                let pages = total.div_ceil(PAWN_PAGE_SIZE).max(1);
                let mut lines = vec![format!(
                    "[Pawnshop] For sale, page {} of {pages} ({total} lots):",
                    page + 1
                )];
                lines.extend(listings.iter().map(|lot| {
                    let own = if lot.own { ", yours" } else { "" };
                    format!("  {}, from {}{own}", lot_text(lot), lot.seller_name)
                }));
                lines.join("\n")
            }
            ServerMessage::PawnshopDone { action, listing } => {
                let done = match action {
                    PawnAction::Listed => "Listed",
                    PawnAction::Bought => "Bought",
                    PawnAction::Withdrawn => "Took back",
                };
                format!("[Pawnshop] {done} {}.", lot_text(listing))
            }
            ServerMessage::PawnshopCollected { copper } => format!(
                "[Pawnshop] Collected {} ({copper}c).",
                format_price(*copper)
            ),
            ServerMessage::PawnshopRefused { reason } => {
                self.pawnshop_refusals += 1;
                format!("[PawnshopFailed] {}.", refusal_text(*reason))
            }
            _ => return,
        };
        self.push_agent_event(text);
    }
}
