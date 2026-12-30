use std::collections::HashMap;
use std::sync::Arc;

use tokio::sync::Mutex;

use crate::state::SharedState;
use onlinerpg_shared::estate_storage::EstateChestState;
use onlinerpg_shared::messages::BagLineItem;
use onlinerpg_shared::notice_board::NoticeBoardRef;
use onlinerpg_shared::ClientMessage;

use super::super::action::{
    resolve_landscaping_palette, AgentAction, FenceEditArgs, PaintLandscapeArgs, PickupRef, Qty,
};
use super::super::combat::{approach_player, walk_to_point};
use super::{
    resolve_bag_lines, resolve_qty_lines, send_and_wait, send_or_log, wait_for_answer,
    walk_then_send, TurnCtx, BOARD_ARRIVE_M, BOARD_REACH_SEARCH_M,
};

const MAID_FURNITURE_REACH_M: f32 = 3.0;

pub(super) async fn try_handle(
    state: &Arc<Mutex<SharedState>>,
    action: &AgentAction,
    ctx: &mut TurnCtx,
) -> bool {
    if let AgentAction::WardrobeStore { item } = action {
        handle_wardrobe_store(state, item, ctx).await;
        return true;
    }

    if is_maid_action(action) {
        let cmd = {
            let mut s = state.lock().await;
            match maid_command(&s, action) {
                Ok(cmd) => Some(cmd),
                Err(reason) => {
                    s.push_agent_event(format!("[Maid] {reason}"));
                    None
                }
            }
        };
        if let Some(cmd) = cmd {
            send_and_wait(state, cmd, action.label(), |s| {
                s.maid_replies
                    .wrapping_add(s.inventory_replies)
                    .wrapping_add(s.system_message_replies)
            })
            .await;
        }
        return true;
    }

    if let AgentAction::BuyFurniture { item, quantity } = action {
        let cmd = {
            let mut s = state.lock().await;
            match buy_furniture_command(&s, item, *quantity) {
                Ok(cmd) => Some(cmd),
                Err(reason) => {
                    s.push_agent_event(format!("[FurnitureFailed] {reason}"));
                    None
                }
            }
        };
        if let Some(cmd) = cmd {
            send_and_wait(state, cmd, action.label(), |s| {
                s.furniture_replies.wrapping_add(s.system_message_replies)
            })
            .await;
        }
        return true;
    }

    if let AgentAction::PlaceFurniture {
        item,
        x,
        z,
        y,
        rotation,
        floor,
    } = action
    {
        let res =
            place_furniture_command(state, item, *x, *z, *y, *rotation, *floor, &ctx.spent_units)
                .await;
        match res {
            Ok((instance_id, cmd)) => {
                let seen_inv = state.lock().await.inventory_replies;
                if send_and_wait(state, cmd, action.label(), |s| {
                    s.furniture_replies.wrapping_add(s.system_message_replies)
                })
                .await
                {
                    if state.lock().await.inventory_replies != seen_inv {
                        ctx.spent_units.clear();
                    } else {
                        *ctx.spent_units.entry(instance_id).or_default() += 1;
                    }
                }
            }
            Err(reason) => state
                .lock()
                .await
                .push_agent_event(format!("[FurnitureFailed] {reason}")),
        }
        return true;
    }

    if let AgentAction::PlaceFence(args) | AgentAction::RemoveFence(args) = action {
        let place = matches!(action, AgentAction::PlaceFence(_));
        handle_edit_fence(state, args, place).await;
        return true;
    }

    if matches!(action, AgentAction::LandscapingInfo) {
        let cmd = ClientMessage::StartLandscapingMode {
            tool: onlinerpg_shared::landscaping::LandscapingTool::Fence,
        };
        send_and_wait(state, cmd, action.label(), |s| {
            s.landscaping_mode_replies
                .wrapping_add(s.system_message_replies)
        })
        .await;
        return true;
    }

    if let AgentAction::PaintLandscape(args) = action {
        handle_paint_landscape(state, args).await;
        return true;
    }

    match action {
        AgentAction::LandAccount => {
            handle_land_account(state, None, action.label()).await;
            return true;
        }
        AgentAction::LandDeposit { amount } => {
            handle_land_account(state, Some((*amount, true)), action.label()).await;
            return true;
        }
        AgentAction::LandWithdraw { amount } => {
            handle_land_account(state, Some((*amount, false)), action.label()).await;
            return true;
        }
        AgentAction::Pawnshop { .. }
        | AgentAction::ListPawnItem { .. }
        | AgentAction::BuyPawnItem { .. }
        | AgentAction::WithdrawPawnItem { .. }
        | AgentAction::CollectPawnProceeds => {
            handle_pawnshop(state, action).await;
            return true;
        }
        AgentAction::Salon {
            face,
            hair,
            hair_color,
            eye_color,
        } => {
            handle_salon(
                state,
                &crate::salon_info::SalonRequest {
                    face: face.as_deref(),
                    hair: hair.as_deref(),
                    hair_color: hair_color.as_deref(),
                    eye_color: eye_color.as_deref(),
                },
            )
            .await;
            return true;
        }
        _ => {}
    }

    if let Some((board, sprint)) = action.notice_board() {
        let (board, cmd) = match board.and_then(|b| Ok((b, notice_board_command(action, b)?))) {
            Ok(pair) => pair,
            Err(reason) => {
                state
                    .lock()
                    .await
                    .push_agent_event(format!("[BoardFailed] {reason}."));
                return true;
            }
        };
        let spot = {
            let mut s = state.lock().await;
            let found = board_spot(&s, board);
            if found.is_none() {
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
            }
            found
        };
        if let Some((pos, floor_level)) = spot {
            let failure = match board {
                NoticeBoardRef::Village { object_id } => {
                    format!("[BoardFailed] You could not get to notice board {object_id}")
                }
                NoticeBoardRef::Estate { furniture_id } => {
                    format!("[BoardFailed] You could not get to family notice board {furniture_id}")
                }
            };
            walk_then_send(state, pos, floor_level, sprint, cmd, &failure, |s| {
                s.board_replies.wrapping_add(s.system_message_replies)
            })
            .await;
        }
        return true;
    }

    if let Some(sprint) = action.mail() {
        let ready = {
            let mut s = state.lock().await;
            let mailbox = s.self_player.as_ref().and_then(|p| {
                s.world_cache
                    .read()
                    .unwrap()
                    .mailboxes_near(&p.position, BOARD_REACH_SEARCH_M)
                    .into_iter()
                    .next()
                    .map(|(_, m)| m)
            });
            match mailbox {
                None => {
                    s.push_agent_event(
                        "[MailFailed] There is no mailbox nearby — go to one the world state lists."
                            .to_string(),
                    );
                    None
                }
                Some(mailbox) => match mail_command(action, mailbox.mailbox) {
                    Ok(cmd) => Some((mailbox.position, mailbox.floor_level, cmd)),
                    Err(reason) => {
                        s.push_agent_event(format!("[MailFailed] {reason}."));
                        None
                    }
                },
            }
        };
        if let Some((pos, floor_level, cmd)) = ready {
            walk_then_send(
                state,
                pos,
                floor_level,
                sprint,
                cmd,
                "[MailFailed] You could not get to the mailbox",
                |s| s.mail_replies.wrapping_add(s.system_message_replies),
            )
            .await;
        }
        return true;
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
                    return true;
                }
                Some(c) if transfer && opened != Some(c.id) => {
                    s.push_agent_event(format!(
                        "[{tag}] Open {noun} {} first to see what it holds.",
                        c.id
                    ));
                    return true;
                }
                Some(c) => c,
            }
        };
        let shortfall = walk_to_point(
            state,
            chest.position,
            chest.floor_level,
            BOARD_ARRIVE_M,
            sprint,
        )
        .await
        .shortfall();
        let mut s = state.lock().await;
        if let Some(why) = shortfall {
            s.push_agent_event(format!(
                "[{tag}] You could not get to {noun} {}{why}.",
                chest.id
            ));
            return true;
        }
        let cmd = match estate_chest_command(&s, action, chest.id, &ctx.spent_units) {
            Ok(cmd) => cmd,
            Err(reason) => {
                s.push_agent_event(format!("[{tag}] {reason}."));
                return true;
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
        if !send_or_log(&mut s, cmd, &format!("{noun} action")).await {
            return true;
        }
        drop(s);
        wait_for_answer(state, seen, answered).await;
        return true;
    }

    false
}

async fn handle_wardrobe_store(state: &Arc<Mutex<SharedState>>, item: &str, ctx: &mut TurnCtx) {
    let mut s = state.lock().await;
    let Some(chest_id) = s.estate_furniture_near(
        onlinerpg_shared::maid::UNIFORM_WARDROBE,
        MAID_FURNITURE_REACH_M,
    ) else {
        s.push_agent_event(
            "[Maid] No uniform wardrobe within reach; stand beside the estate's wardrobe."
                .to_string(),
        );
        return;
    };
    if open_estate_chest(&s, chest_id).is_none() {
        s.last_estate_chest_kind = None;
        let seen = s.family_chest_replies;
        let cmd = ClientMessage::OpenEstateChest { chest_id };
        if !send_or_log(&mut s, cmd, "open uniform wardrobe").await {
            return;
        }
        drop(s);
        wait_for_answer(state, seen, |s| s.family_chest_replies).await;
        s = state.lock().await;
    }
    let cmd = estate_chest_deposit_command(
        &s,
        chest_id,
        item,
        None,
        &ctx.spent_units,
        || "Could not open the uniform wardrobe.".to_string(),
        || "You may not store items in this uniform wardrobe.".to_string(),
    );
    match cmd {
        Ok((lines, transfer)) => {
            s.last_estate_chest_kind = None;
            let seen = s.family_chest_replies;
            if send_or_log(&mut s, transfer, "store in uniform wardrobe").await {
                drop(s);
                ctx.spend_lines(&lines);
                wait_for_answer(state, seen, |s| s.family_chest_replies).await;
            }
        }
        Err(reason) => s.push_agent_event(format!("[Maid] {reason}")),
    }
}

fn open_estate_chest(s: &SharedState, chest_id: i64) -> Option<&EstateChestState> {
    s.open_family_chest
        .as_ref()
        .map(|p| &p.state)
        .filter(|state| state.chest_id == chest_id)
}

fn estate_chest_deposit_command(
    s: &SharedState,
    chest_id: i64,
    item: &str,
    qty: Option<&Qty>,
    spent: &HashMap<u64, u32>,
    not_open_err: impl FnOnce() -> String,
    blocked_err: impl FnOnce() -> String,
) -> Result<(Vec<BagLineItem>, ClientMessage), String> {
    let open = open_estate_chest(s, chest_id).ok_or_else(not_open_err)?;
    if !open.can_deposit {
        return Err(blocked_err());
    }
    let (_, lines, _) = resolve_bag_lines(s, item, qty, spent, super::BagAction::Deposit)?;
    let msg = ClientMessage::TransferEstateItems {
        chest_id,
        deposits: lines.clone(),
        withdrawals: Vec::new(),
        expected_revision: open.revision,
    };
    Ok((lines, msg))
}

pub(super) fn estate_chest_command(
    s: &SharedState,
    action: &AgentAction,
    chest_id: i64,
    spent: &HashMap<u64, u32>,
) -> Result<ClientMessage, String> {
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
    let open = open_estate_chest(s, chest_id)
        .ok_or_else(|| format!("Open {noun} {chest_id} first to see what it holds"))?;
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
            let item_id = item.as_id();
            let def = match item {
                PickupRef::Name(name) if item_id.is_none() => {
                    let held: Vec<&str> =
                        open.items.iter().map(|i| i.item_def_id.as_str()).collect();
                    crate::item_defs::resolve_named(&held, name)
                }
                _ => None,
            };
            let copies: Vec<(u64, u32)> = if item_id.is_none() && def.is_none() {
                Vec::new()
            } else {
                open.items
                    .iter()
                    .filter(|i| match item_id {
                        Some(id) => i.instance_id == id,
                        None => Some(i.item_def_id.as_str()) == def,
                    })
                    .map(|i| (i.instance_id, i.quantity))
                    .collect()
            };
            if copies.is_empty() {
                return Err(format!(
                    "{} {chest_id} holds no '{item}' — use an id the open chest lists",
                    kind.label()
                ));
            }
            let lines =
                resolve_qty_lines(&copies, qty.as_ref()).map_err(|r| format!("{item}: {r}"))?;
            Ok(ClientMessage::TransferEstateItems {
                chest_id,
                deposits: Vec::new(),
                withdrawals: lines,
                expected_revision: open.revision,
            })
        }
        _ => Err(format!("not a {noun} action")),
    }
}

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

pub(super) fn notice_board_command(
    action: &AgentAction,
    board: NoticeBoardRef,
) -> Result<ClientMessage, &'static str> {
    use onlinerpg_shared::notice_board::{
        validate_notice_text, NOTICE_BODY_MAX_CHARS, NOTICE_COMMENT_MAX_CHARS,
        NOTICE_TITLE_MAX_CHARS,
    };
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

pub(super) fn mail_command(
    action: &AgentAction,
    mailbox: onlinerpg_shared::mail::MailboxRef,
) -> Result<ClientMessage, String> {
    use onlinerpg_shared::mail::{validate_letter_body, MailRefusal};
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

fn resolve_furniture_product(
    needle: &str,
) -> Option<&'static onlinerpg_shared::furniture_shop::FurnitureProduct> {
    use onlinerpg_shared::furniture_shop::SHOP;
    use std::sync::OnceLock;

    let needle = needle.trim();
    if needle.is_empty() {
        return None;
    }
    let normalized = needle
        .split(|c: char| c.is_whitespace() || c == '-')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("_");
    let mut by_object_type = None;
    for p in &SHOP.products {
        if p.item_def_id.eq_ignore_ascii_case(&normalized) {
            return Some(p);
        }
        if by_object_type.is_none() && p.object_type.eq_ignore_ascii_case(&normalized) {
            by_object_type = Some(p);
        }
    }
    if by_object_type.is_some() {
        return by_object_type;
    }
    static PRODUCT_DEFS: OnceLock<Vec<&'static str>> = OnceLock::new();
    let defs = PRODUCT_DEFS.get_or_init(|| {
        SHOP.products
            .iter()
            .map(|p| p.item_def_id.as_str())
            .collect()
    });
    let matched = crate::item_defs::resolve_named(defs, needle)?;
    SHOP.products.iter().find(|p| p.item_def_id == matched)
}

fn buy_furniture_command(
    s: &SharedState,
    item: &str,
    quantity: u32,
) -> Result<ClientMessage, String> {
    use onlinerpg_shared::furniture_shop::{FurnitureOrderLine, SHOP};

    if quantity == 0 || quantity > 64 {
        return Err("Invalid furniture quantity.".to_string());
    }
    let needle = item.trim();
    let Some(product) = resolve_furniture_product(needle) else {
        return Err(format!(
            "ORKEA does not sell '{needle}' — look near {} to see the catalog.",
            SHOP.clerk_npc_name
        ));
    };
    let Some(&display_id) = product.display_ids.first() else {
        return Err(format!("No showroom display for '{needle}'."));
    };
    let expected_total = product.price * i64::from(quantity);
    let Some(expected_gold) = s.self_gold else {
        return Err("Gold state is not ready yet.".to_string());
    };
    Ok(ClientMessage::CheckoutFurniture {
        items: vec![FurnitureOrderLine {
            display_id,
            quantity,
        }],
        expected_gold,
        expected_total,
    })
}

#[allow(clippy::too_many_arguments)]
async fn place_furniture_command(
    state: &Arc<Mutex<SharedState>>,
    item: &str,
    x: f32,
    z: f32,
    y: Option<f32>,
    rotation: f32,
    floor: Option<i8>,
    spent_units: &HashMap<u64, u32>,
) -> Result<(u64, ClientMessage), String> {
    use onlinerpg_shared::estate_storage::estate_storage_def;

    if !x.is_finite()
        || !z.is_finite()
        || !rotation.is_finite()
        || y.is_some_and(|y| !y.is_finite())
    {
        return Err("Coordinates and rotation must be finite numbers.".to_string());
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
            let bag_def = parsed_id
                .and_then(|id| s.self_bag.iter().find(|i| i.instance_id == id))
                .or_else(|| {
                    s.self_bag.iter().find(|i| {
                        i.item_def_id.eq_ignore_ascii_case(needle)
                            || crate::item_defs::get(&i.item_def_id)
                                .is_some_and(|d| d.name.eq_ignore_ascii_case(needle))
                    })
                })
                .map(|i| i.item_def_id.as_str());
            let target = bag_def.unwrap_or(needle);
            if target.eq_ignore_ascii_case(onlinerpg_shared::fence::ITEM_ID)
                || target.eq_ignore_ascii_case("wooden fence")
                || target.eq_ignore_ascii_case("fence")
            {
                return Err(
                    "wooden_fence is a fence, not furniture — use place_fence with x, z, and axis (\"x\" or \"z\")."
                        .to_string(),
                );
            }
            if target.eq_ignore_ascii_case(onlinerpg_shared::landscaping::TOOLBOX_ITEM)
                || target.eq_ignore_ascii_case("landscaper's toolbox")
            {
                return Err(
                    "landscaping_toolbox is not placeable furniture — use landscaping_info and paint_landscape."
                        .to_string(),
                );
            }
            if target
                .get(.."landscaping_palette".len())
                .is_some_and(|p| p.eq_ignore_ascii_case("landscaping_palette"))
            {
                return Err(format!(
                    "'{target}' is a landscaping palette — learn it once with {{\"type\": \"use\", \"target\": \"{target}\"}}, then paint with paint_landscape."
                ));
            }
            return Err(format!("You have no placeable '{needle}' in your bag."));
        };
        let floor_level = floor.unwrap_or(s.self_floor_level);
        let fallback_y = s.self_player.as_ref().map_or(0.0, |p| p.position.y);
        let sampler = (y.is_none() && floor_level == 0).then(|| Arc::clone(&s.height_sampler));
        (instance_id, floor_level, sampler, fallback_y)
    };
    let y = match (y, sampler) {
        (Some(y), _) => y,
        (None, Some(sampler)) => sampler.sample_height(x, z).await.unwrap_or(fallback_y),
        (None, None) => fallback_y,
    };
    Ok((
        instance_id,
        ClientMessage::PlaceEstateChest {
            instance_id,
            position: onlinerpg_shared::Position { x, y, z },
            rotation_deg: rotation,
            floor_level,
        },
    ))
}

const MAX_FENCE_LINE: u32 = 64;

fn parse_fence_edges(
    args: &FenceEditArgs,
) -> Result<Vec<onlinerpg_shared::fence::FenceEdge>, String> {
    use onlinerpg_shared::fence::{FenceAxis, FenceEdge};
    use onlinerpg_shared::{shortest_world_delta_x, wrap_world_x, WORLD_MAX_X, WORLD_MIN_X};

    let bounds = WORLD_MIN_X as i32..WORLD_MAX_X as i32;
    let in_bounds = |v: i32| bounds.contains(&v);
    if !in_bounds(args.x) || !in_bounds(args.z) {
        return Err(format!(
            "Fence edge ({}, {}) is outside world bounds.",
            args.x, args.z
        ));
    }

    let key = args.axis.trim().to_ascii_lowercase();
    let (axis, default_step): (FenceAxis, i32) = match key.as_str() {
        "x" | "e" | "east" | "ew" | "horizontal" => (FenceAxis::X, 1),
        "w" | "west" => (FenceAxis::X, -1),
        "z" | "s" | "south" | "ns" | "vertical" => (FenceAxis::Z, 1),
        "n" | "north" => (FenceAxis::Z, -1),
        _ => {
            return Err(format!(
                "Unknown fence axis '{}' — use \"x\" (east/west) or \"z\" (north/south).",
                args.axis
            ));
        }
    };

    let (len, step): (u32, i32) = match (args.count, args.end_x, args.end_z) {
        (Some(_), Some(_), _) | (Some(_), _, Some(_)) => {
            return Err("Specify either count or end_x/end_z, not both.".to_string());
        }
        (_, Some(_), Some(_)) => {
            return Err(
                "Specify only end_x (for axis \"x\") or end_z (for axis \"z\").".to_string(),
            );
        }
        (_, Some(_), None) if axis != FenceAxis::X => {
            return Err("end_x only applies to axis \"x\" (use end_z for axis \"z\").".to_string());
        }
        (_, None, Some(_)) if axis != FenceAxis::Z => {
            return Err("end_z only applies to axis \"z\" (use end_x for axis \"x\").".to_string());
        }
        (None, Some(ex), None) => {
            if !in_bounds(ex) {
                return Err(format!("Fence end_x {ex} is outside world bounds."));
            }
            let dx = shortest_world_delta_x(args.x as f32, ex as f32).round() as i32;
            let len = dx.unsigned_abs().saturating_add(1);
            if len > MAX_FENCE_LINE {
                return Err(format!(
                    "Fence line too long ({len}; max {MAX_FENCE_LINE})."
                ));
            }
            (len, if dx >= 0 { 1 } else { -1 })
        }
        (None, None, Some(ez)) => {
            if !in_bounds(ez) {
                return Err(format!("Fence end_z {ez} is outside world bounds."));
            }
            let len = ez.abs_diff(args.z).saturating_add(1);
            if len > MAX_FENCE_LINE {
                return Err(format!(
                    "Fence line too long ({len}; max {MAX_FENCE_LINE})."
                ));
            }
            (len, if ez >= args.z { 1 } else { -1 })
        }
        (count, None, None) => {
            let len = count.unwrap_or(1);
            if len == 0 || len > MAX_FENCE_LINE {
                return Err(format!(
                    "Fence count must be between 1 and {MAX_FENCE_LINE}."
                ));
            }
            (len, default_step)
        }
    };

    let edges: Vec<FenceEdge> = (0..len as i32)
        .map(|i| match axis {
            FenceAxis::X => FenceEdge {
                x: wrap_world_x((args.x + i * step) as f32) as i32,
                z: args.z,
                axis,
            },
            FenceAxis::Z => FenceEdge {
                x: args.x,
                z: args.z + i * step,
                axis,
            },
        })
        .collect();

    if let Some(bad) = edges.iter().find(|e| !e.valid()) {
        return Err(format!(
            "Fence edge ({}, {}) is outside world bounds.",
            bad.x, bad.z
        ));
    }
    Ok(edges)
}

async fn handle_edit_fence(state: &Arc<Mutex<SharedState>>, args: &FenceEditArgs, place: bool) {
    let edges = match parse_fence_edges(args) {
        Ok(edges) => edges,
        Err(reason) => {
            state
                .lock()
                .await
                .push_agent_event(format!("[FenceFailed] {reason}"));
            return;
        }
    };
    let verb = if place { "Placed" } else { "Removed" };
    let axis_label = match edges[0].axis {
        onlinerpg_shared::fence::FenceAxis::X => "X",
        onlinerpg_shared::fence::FenceAxis::Z => "Z",
    };
    let total = edges.len();
    let mut done = 0usize;
    let mut s = state.lock().await;
    for edge in &edges {
        s.last_fence_edit_failed = false;
        let seen = s.fence_edit_replies;
        if !send_or_log(
            &mut s,
            ClientMessage::EditFence { edge: *edge, place },
            "edit_fence",
        )
        .await
        {
            return;
        }
        drop(s);
        wait_for_answer(state, seen, |s| s.fence_edit_replies).await;
        s = state.lock().await;
        if s.fence_edit_replies == seen {
            s.push_agent_event(format!(
                "[FenceFailed] Timed out waiting for server reply after {done}/{total} fences."
            ));
            return;
        }
        if s.last_fence_edit_failed {
            if total > 1 {
                s.push_agent_event(format!(
                    "[Fence] {verb} {done}/{total} fences; stopped at ({}, {}, {axis_label}).",
                    edge.x, edge.z
                ));
            }
            return;
        }
        done += 1;
    }
    let first = edges[0];
    let last = edges[total - 1];
    let note = if total == 1 {
        format!(
            "[Fence] {verb} fence at ({}, {}, {axis_label}).",
            first.x, first.z
        )
    } else {
        format!(
            "[Fence] {verb} {total} fences along {axis_label} from ({}, {}) to ({}, {}).",
            first.x, first.z, last.x, last.z
        )
    };
    s.push_agent_event(note);
}

async fn handle_paint_landscape(state: &Arc<Mutex<SharedState>>, args: &PaintLandscapeArgs) {
    use onlinerpg_shared::landscaping::LandscapingStroke;

    let Some(slot) = resolve_landscaping_palette(&args.palette) else {
        state.lock().await.push_agent_event(
            "[LandscapeFailed] Unknown palette — use grass (0), sand (1), red_soil (2), gravel (4), dirt (5), pebbles (6), stone_path (7), or paving (8)."
                .to_string(),
        );
        return;
    };
    let end = match (args.end_x, args.end_z) {
        (Some(ex), Some(ez)) => Some([ex, ez]),
        (None, None) => None,
        _ => {
            state.lock().await.push_agent_event(
                "[LandscapeFailed] Give both end_x and end_z for a road stroke, or omit both for a spot."
                    .to_string(),
            );
            return;
        }
    };
    let stroke = LandscapingStroke {
        start: [args.x, args.z],
        end,
        radius: args.radius.unwrap_or(1.5),
        strength: args.strength.unwrap_or(10),
        palette: slot,
    };
    if !stroke.valid() {
        state.lock().await.push_agent_event(
            "[LandscapeFailed] Invalid stroke — check coordinates, radius (0.5..=10.0), strength (1..=10), and length."
                .to_string(),
        );
        return;
    }
    send_and_wait(
        state,
        ClientMessage::EditLandscape { stroke },
        "paint_landscape",
        |s| s.landscape_edit_replies,
    )
    .await;
}

const OFFICIAL_NPC_REACH_M: f32 = 5.5;

struct OfficialNpc {
    fail_tag: &'static str,
    npc_id: &'static str,
    role_label: &'static str,
    place_name: &'static str,
    fallback_name: &'static str,
}

const LAND_REGISTRAR: OfficialNpc = OfficialNpc {
    fail_tag: "LandAccountFailed",
    npc_id: "steward",
    role_label: "Land Registrar",
    place_name: "Land Registry",
    fallback_name: "Aldwin",
};

const PAWNBROKER: OfficialNpc = OfficialNpc {
    fail_tag: "PawnshopFailed",
    npc_id: onlinerpg_shared::pawnshop::PAWNBROKER,
    role_label: "Pawnbroker",
    place_name: "Pawnshop",
    fallback_name: "Edda",
};

const SALON_HAIRDRESSER: OfficialNpc = OfficialNpc {
    fail_tag: "SalonFailed",
    npc_id: onlinerpg_shared::salon::HAIRDRESSER,
    role_label: "Hairdresser",
    place_name: "Silver Comb Salon",
    fallback_name: "Odette",
};

async fn reach_official_npc(
    state: &Arc<Mutex<SharedState>>,
    npc: &OfficialNpc,
) -> Option<onlinerpg_shared::PlayerId> {
    let found = {
        let mut s = state.lock().await;
        match s.nearby_official_npc(npc.npc_id) {
            Some((id, name, pos)) => {
                let needs_approach = s.self_player.as_ref().is_some_and(|me| {
                    crate::geom::PlanarDelta::between(&me.position, &pos).dist
                        > OFFICIAL_NPC_REACH_M
                });
                Some((id, name, needs_approach))
            }
            None => {
                let name = crate::shop_info::npc_by_id(npc.npc_id)
                    .map(|n| n.npc_name.as_str())
                    .unwrap_or(npc.fallback_name);
                s.push_agent_event(format!(
                    "[{}] {name} ({}) is not nearby — move to \"{}\" first.",
                    npc.fail_tag, npc.role_label, npc.place_name
                ));
                None
            }
        }
    };
    let (npc_player_id, name, needs_approach) = found?;
    if needs_approach {
        if let Some(why) = approach_player(state, &npc_player_id, None)
            .await
            .shortfall()
        {
            let mut s = state.lock().await;
            let in_range = s
                .self_player
                .as_ref()
                .zip(s.nearby_players.get(&npc_player_id))
                .is_some_and(|(me, target)| {
                    crate::geom::PlanarDelta::between(&me.position, &target.position).dist
                        <= OFFICIAL_NPC_REACH_M
                });
            if !in_range {
                s.push_agent_event(format!("[{}] Could not reach {name}{why}.", npc.fail_tag));
                return None;
            }
        }
    }
    Some(npc_player_id)
}

async fn handle_land_account(
    state: &Arc<Mutex<SharedState>>,
    transfer: Option<(i64, bool)>,
    label: &str,
) {
    if let Some((amount, _)) = transfer {
        if amount <= 0 {
            state.lock().await.push_agent_event(
                "[LandAccountFailed] Amount must be positive copper (1g = 10000, 1s = 100)."
                    .to_string(),
            );
            return;
        }
    }
    let Some(merchant_player_id) = reach_official_npc(state, &LAND_REGISTRAR).await else {
        return;
    };
    let cmd = match transfer {
        None => ClientMessage::LandAccount { merchant_player_id },
        Some((amount, true)) => ClientMessage::LandDeposit {
            merchant_player_id,
            amount,
        },
        Some((amount, false)) => ClientMessage::LandWithdraw {
            merchant_player_id,
            amount,
        },
    };
    send_and_wait(state, cmd, label, |s| {
        s.land_account_replies
            .wrapping_add(s.system_message_replies)
    })
    .await;
}

/// `None` when the action is not the pawnshop's.
fn pawnshop_command(
    s: &SharedState,
    action: &AgentAction,
    npc_player_id: onlinerpg_shared::PlayerId,
) -> Option<Result<ClientMessage, String>> {
    Some(Ok(match action {
        AgentAction::Pawnshop { item, sort, page } => {
            let item_def_ids = match item.as_deref().map(str::trim).filter(|i| !i.is_empty()) {
                None => Vec::new(),
                Some(asked) => {
                    let kinds = crate::item_defs::kinds_named(asked);
                    if kinds.is_empty() {
                        return Some(Err(format!("No item is called '{asked}'.")));
                    }
                    kinds
                }
            };
            ClientMessage::BrowsePawnshop {
                npc_player_id,
                item_def_ids,
                sort: *sort,
                page: page.unwrap_or(1).saturating_sub(1),
            }
        }
        AgentAction::ListPawnItem {
            instance_id,
            quantity,
            price,
        } => {
            if s.self_bag
                .iter()
                .any(|i| i.instance_id == *instance_id && (i.locked || i.lent))
            {
                return Some(Err(format!(
                    "Locked or lent items cannot be sold (instance_id {instance_id})."
                )));
            }
            ClientMessage::ListPawnItem {
                npc_player_id,
                instance_id: *instance_id,
                quantity: *quantity,
                price: *price,
            }
        }
        AgentAction::BuyPawnItem { listing_id, price } => ClientMessage::BuyPawnItem {
            npc_player_id,
            listing_id: *listing_id,
            price: *price,
        },
        AgentAction::WithdrawPawnItem { listing_id } => ClientMessage::WithdrawPawnItem {
            npc_player_id,
            listing_id: *listing_id,
        },
        AgentAction::CollectPawnProceeds => ClientMessage::CollectPawnProceeds { npc_player_id },
        _ => return None,
    }))
}

async fn handle_pawnshop(state: &Arc<Mutex<SharedState>>, action: &AgentAction) {
    let Some(npc_player_id) = reach_official_npc(state, &PAWNBROKER).await else {
        return;
    };
    let cmd = {
        let mut s = state.lock().await;
        match pawnshop_command(&s, action, npc_player_id) {
            Some(Ok(cmd)) => cmd,
            Some(Err(reason)) => {
                s.push_agent_event(format!("[PawnshopFailed] {reason}"));
                return;
            }
            None => return,
        }
    };
    let answered = |s: &SharedState| s.pawnshop_replies.wrapping_add(s.system_message_replies);
    if matches!(action, AgentAction::Pawnshop { .. }) {
        let before = state.lock().await.pawnshop_refusals;
        let open = ClientMessage::OpenPawnshop { npc_player_id };
        if !send_and_wait(state, open, action.label(), answered).await
            || state.lock().await.pawnshop_refusals != before
        {
            return;
        }
    }
    send_and_wait(state, cmd, action.label(), answered).await;
}

async fn handle_salon(state: &Arc<Mutex<SharedState>>, req: &crate::salon_info::SalonRequest<'_>) {
    let Some(npc_player_id) = reach_official_npc(state, &SALON_HAIRDRESSER).await else {
        return;
    };
    if req.is_empty() {
        let mut s = state.lock().await;
        if let Some(me) = s.self_player.as_ref() {
            let menu = crate::salon_info::format_salon_menu(me);
            s.push_agent_event(menu);
        }
        return;
    }
    let wanted = {
        let mut s = state.lock().await;
        let Some(me) = s.self_player.as_ref() else {
            return;
        };
        match crate::salon_info::apply_salon_request(&me.appearance, &me.class, me.gender, req) {
            Ok(appearance) => Some(appearance),
            Err(reason) => {
                s.push_agent_event(format!("[SalonFailed] {reason}"));
                None
            }
        }
    };
    let Some(appearance) = wanted else {
        return;
    };
    send_and_wait(
        state,
        ClientMessage::ChangeAppearance {
            npc_player_id,
            appearance,
        },
        "salon",
        |s| s.appearance_replies.wrapping_add(s.system_message_replies),
    )
    .await;
}

fn is_maid_action(action: &AgentAction) -> bool {
    matches!(
        action,
        AgentAction::MaidOffice
            | AgentAction::MaidApply { .. }
            | AgentAction::MaidHire { .. }
            | AgentAction::MaidAccept { .. }
            | AgentAction::MaidQuit
            | AgentAction::MercenaryOffice
            | AgentAction::MercenaryApply { .. }
            | AgentAction::MercenaryWithdraw
            | AgentAction::MercenaryHire { .. }
            | AgentAction::MercenaryAccept { .. }
            | AgentAction::MercenaryQuit
            | AgentAction::MercenaryStance { .. }
            | AgentAction::TakeSoup
            | AgentAction::Uniform
            | AgentAction::ServeSoup { .. }
    )
}

fn maid_command(s: &SharedState, action: &AgentAction) -> Result<ClientMessage, String> {
    let manager = || {
        s.nearby_maid_manager()
            .ok_or_else(|| "Hortensia is not in sight; go to the hiring office first.".to_string())
    };
    match action {
        AgentAction::MaidOffice => {
            manager().map(|npc_player_id| ClientMessage::MaidDeskVisit { npc_player_id })
        }
        AgentAction::MaidApply { intro } => {
            manager().map(|npc_player_id| ClientMessage::MaidApply {
                npc_player_id,
                intro: intro.clone(),
            })
        }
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
            let maid_character_id =
                resolve_roster_target(&s.maid_roster, target, "maid", "maid_office")?;
            Ok(ClientMessage::MaidOffer {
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
            Ok(ClientMessage::MaidOfferRespond {
                npc_player_id,
                offer_id,
                accept: true,
            })
        }),
        AgentAction::MaidQuit => s
            .maid_contract
            .map(|contract_id| ClientMessage::MaidEndContract { contract_id })
            .ok_or_else(|| "You work no maid contract.".to_string()),
        AgentAction::MercenaryOffice => {
            manager().map(|npc_player_id| ClientMessage::MercenaryDeskVisit { npc_player_id })
        }
        AgentAction::MercenaryApply { rate, intro } => {
            manager().map(|npc_player_id| ClientMessage::MercenaryApply {
                npc_player_id,
                hourly_rate: *rate,
                intro: intro.clone(),
            })
        }
        AgentAction::MercenaryWithdraw => Ok(ClientMessage::MercenaryWithdraw),
        AgentAction::MercenaryHire { target } => manager().and_then(|npc_player_id| {
            let mercenary_character_id = resolve_roster_target(
                &s.mercenary_roster,
                target,
                "mercenary",
                "mercenary_office",
            )?;
            Ok(ClientMessage::MercenaryOffer {
                npc_player_id,
                mercenary_character_id,
            })
        }),
        AgentAction::MercenaryAccept { offer } => {
            let offer_id = offer
                .or_else(|| s.mercenary_offers.first().copied())
                .ok_or_else(|| "No mercenary offer is open to you.".to_string())?;
            Ok(ClientMessage::MercenaryOfferRespond {
                offer_id,
                accept: true,
            })
        }
        AgentAction::MercenaryQuit => s
            .mercenary_contract
            .map(|contract_id| ClientMessage::MercenaryEndContract { contract_id })
            .ok_or_else(|| "You have no active mercenary contract.".to_string()),
        AgentAction::MercenaryStance { stance } => {
            let contract_id = s
                .mercenary_contract
                .ok_or_else(|| "You have no active mercenary contract.".to_string())?;
            let stance = match stance.trim().to_ascii_lowercase().as_str() {
                "guard" => onlinerpg_shared::mercenary::MercenaryStance::Guard,
                "aggressive" => onlinerpg_shared::mercenary::MercenaryStance::Aggressive,
                "follow" => onlinerpg_shared::mercenary::MercenaryStance::Follow,
                _ => {
                    return Err(
                        "Specify stance as \"guard\", \"aggressive\", or \"follow\".".to_string(),
                    )
                }
            };
            Ok(ClientMessage::MercenarySetStance {
                contract_id,
                stance,
            })
        }
        AgentAction::TakeSoup => s
            .estate_furniture_near(onlinerpg_shared::maid::SOUP_POT, MAID_FURNITURE_REACH_M)
            .map(|furniture_id| ClientMessage::TakeMaidSoup { furniture_id })
            .ok_or_else(|| "No soup pot within reach; stand beside the estate's pot.".to_string()),
        AgentAction::Uniform => s
            .estate_furniture_near(
                onlinerpg_shared::maid::UNIFORM_WARDROBE,
                MAID_FURNITURE_REACH_M,
            )
            .map(|wardrobe_id| ClientMessage::UniformWardrobeUse { wardrobe_id })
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
            .map(|seat_object_id| ClientMessage::ServeMeal {
                seat_object_id,
                item_def_id: onlinerpg_shared::maid::MAID_SOUP.to_string(),
            })
            .ok_or_else(|| format!("{player} is not lying on an aid cot nearby.")),
        _ => unreachable!("guarded by is_maid_action"),
    }
}

fn resolve_roster_target(
    roster: &[(i64, String)],
    target: &str,
    role: &str,
    office_cmd: &str,
) -> Result<i64, String> {
    let needle = target.trim();
    needle
        .parse::<i64>()
        .ok()
        .or_else(|| {
            roster
                .iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(needle))
                .map(|(id, _)| *id)
        })
        .ok_or_else(|| {
            format!("Unknown {role} '{needle}'; check the roster with {office_cmd} first.")
        })
}
