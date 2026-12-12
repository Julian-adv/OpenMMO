use onlinerpg_shared::respawn::RespawnPlace;
use onlinerpg_shared::ClientMessage;

use super::{AgentAbility, AgentAction, AttackSkill};

#[derive(Debug, Clone, Copy)]
pub(in crate::driver) struct MoveBasis {
    pub heading: f32,
    pub camera_yaw: f32,
}

pub(in crate::driver) fn resolve_move_goal(
    x: &Option<f32>,
    z: &Option<f32>,
    direction: &Option<String>,
    distance: &Option<f32>,
    player_pos: Option<&onlinerpg_shared::Position>,
    basis: Option<MoveBasis>,
) -> Result<(f32, f32), GoalError> {
    if let (Some(x), Some(z)) = (x, z) {
        Ok((*x, *z))
    } else if let (Some(dir), Some(dist), Some(pp)) = (direction.as_deref(), distance, player_pos) {
        let (dx, dz) =
            direction_to_offset(dir, basis).ok_or_else(|| GoalError::BadDirection(dir.into()))?;
        Ok((pp.x + dx * dist, pp.z + dz * dist))
    } else {
        Err(GoalError::NoGoal)
    }
}

#[derive(Debug, PartialEq)]
pub(in crate::driver) enum GoalError {
    BadDirection(String),
    NoGoal,
}

pub(in crate::driver) fn attack_command(
    monster_id: String,
    skill: Option<&AttackSkill>,
) -> ClientMessage {
    match skill {
        Some(AttackSkill::DoubleSlash) => ClientMessage::UseAbility {
            ability: onlinerpg_shared::ability::AbilityId::DaggerDoubleSlash,
            monster_id: Some(monster_id),
            target_player_id: None,
        },
        None => ClientMessage::StartPlayerAttack {
            monster_id,
            dagger_skill: false,
            request_id: 0,
        },
    }
}

/// Converts a stateless `AgentAction` into a `ClientMessage`; `player_pos`
/// resolves relative moves and default fishing casts.
pub(in crate::driver) fn action_to_command(
    action: &AgentAction,
    player_pos: Option<&onlinerpg_shared::Position>,
) -> Option<ClientMessage> {
    match action {
        AgentAction::OpenStall { stall_id } => Some(ClientMessage::OpenStall {
            stall_id: *stall_id,
        }),
        AgentAction::CloseStall => Some(ClientMessage::CloseStall),
        AgentAction::BuyFromStall { stall_id, lines } => Some(ClientMessage::BuyFromStall {
            stall_id: *stall_id,
            lines: lines.clone(),
        }),
        AgentAction::SellToStall {
            stall_id,
            order_id,
            instance_id,
            quantity,
        } => Some(ClientMessage::SellToStall {
            stall_id: *stall_id,
            order_id: *order_id,
            instance_id: *instance_id,
            quantity: *quantity,
        }),
        AgentAction::SetStallBuyOrder {
            item_def_id,
            quantity,
            enchant,
            unit_price,
        } => Some(ClientMessage::SetStallBuyOrder {
            item_def_id: item_def_id.clone(),
            quantity: *quantity,
            enchant: *enchant,
            unit_price: *unit_price,
        }),
        AgentAction::RemoveStallBuyOrder { order_id } => Some(ClientMessage::RemoveStallBuyOrder {
            order_id: *order_id,
        }),
        AgentAction::ListStallItem {
            instance_id,
            quantity,
            unit_price,
        } => Some(ClientMessage::ListStallItem {
            instance_id: *instance_id,
            quantity: *quantity,
            unit_price: *unit_price,
        }),
        AgentAction::UnlistStallItem { instance_id } => Some(ClientMessage::UnlistStallItem {
            instance_id: *instance_id,
        }),
        AgentAction::SetStallSign { sign } => {
            Some(ClientMessage::SetStallSign { sign: sign.clone() })
        }
        AgentAction::Say { message } => Some(ClientMessage::ChatMessage {
            message: message.clone(),
        }),
        AgentAction::Attack {
            monster_id, skill, ..
        } => Some(attack_command(monster_id.clone(), skill.as_ref())),
        AgentAction::UseAbility {
            ability,
            monster_id,
        } => {
            let ability = match ability {
                AgentAbility::GuardianWard => onlinerpg_shared::ability::AbilityId::GuardianWard,
                AgentAbility::Rage => onlinerpg_shared::ability::AbilityId::Rage,
                AgentAbility::PrimalRoar => onlinerpg_shared::ability::AbilityId::PrimalRoar,
                AgentAbility::ValhallaCharge => {
                    onlinerpg_shared::ability::AbilityId::ValhallaCharge
                }
                AgentAbility::HealingPrayer => onlinerpg_shared::ability::AbilityId::HealingPrayer,
                AgentAbility::BattleHymn => onlinerpg_shared::ability::AbilityId::BattleHymn,
                AgentAbility::Auscultation => return None,
            };
            Some(ClientMessage::UseAbility {
                ability,
                monster_id: monster_id.clone(),
                target_player_id: None,
            })
        }
        AgentAction::Move {
            target,
            x,
            y: _,
            z,
            direction,
            distance,
            depth,
            floor,
            ..
        } => {
            if target.is_some() || depth.is_some() || floor.is_some() {
                return None;
            }
            let (gx, gz) = resolve_move_goal(x, z, direction, distance, player_pos, None).ok()?;
            Some(ClientMessage::PlayerMoveGoal {
                request_id: 0,
                x: gx,
                z: gz,
                y: None,
                sprinting: false,
                stop_at_entrance: false,
                client_position: None,
            })
        }
        AgentAction::Respawn { at } => match at.as_deref() {
            Some("nearby") => None,
            Some("estate") => Some(ClientMessage::RequestRespawn {
                place: RespawnPlace::Estate,
            }),
            Some("family" | "family_seat") => Some(ClientMessage::RequestRespawn {
                place: RespawnPlace::FamilySeat,
            }),
            _ => Some(ClientMessage::RequestRespawn {
                place: RespawnPlace::Town,
            }),
        },
        AgentAction::Fish { x, z } => {
            let (cx, cz) = match (x, z, player_pos) {
                (Some(x), Some(z), _) => (*x, *z),
                (_, _, Some(pp)) => (pp.x, pp.z + 4.0),
                _ => return None,
            };
            Some(ClientMessage::FishingCast {
                position: onlinerpg_shared::Position {
                    x: cx,
                    y: 0.0,
                    z: cz,
                },
            })
        }
        AgentAction::StopFishing => Some(ClientMessage::FishingStop),
        AgentAction::PartyInvite { player } => Some(ClientMessage::PartyInvite {
            target_name: player.clone(),
        }),
        AgentAction::PartyLeave => Some(ClientMessage::PartyLeave),
        AgentAction::PartySay { message } => Some(ClientMessage::PartyChat {
            message: message.clone(),
        }),
        AgentAction::FamilySay { message } => Some(ClientMessage::FamilyChat {
            message: message.clone(),
        }),
        AgentAction::FamilyCapeEmblem { show } => {
            Some(ClientMessage::SetFamilyCapeEmblem { show: *show })
        }
        AgentAction::FriendsOnline => Some(ClientMessage::RequestFriendsOnline),
        AgentAction::ClearRoad => Some(ClientMessage::WatchToolUse {
            tool: onlinerpg_shared::messages::WatchTool::Spear,
        }),
        AgentAction::ShovelSnow => Some(ClientMessage::WatchToolUse {
            tool: onlinerpg_shared::messages::WatchTool::Shovel,
        }),
        AgentAction::Bookmark { name } => Some(ClientMessage::SaveBookmark { name: name.clone() }),
        // Handled in `execute`, or no-op in-world.
        AgentAction::Follow { .. }
        | AgentAction::BuyFromPlayer { .. }
        | AgentAction::SellToPlayer { .. }
        | AgentAction::CancelPlayerTrade
        | AgentAction::Recite { .. }
        | AgentAction::PartyAccept { .. }
        | AgentAction::PartyDecline { .. }
        | AgentAction::SummonAccept { .. }
        | AgentAction::SummonDecline { .. }
        | AgentAction::FamilyAccept { .. }
        | AgentAction::FamilyDecline { .. }
        | AgentAction::FamilyMergeAccept { .. }
        | AgentAction::FamilyMergeDecline { .. }
        | AgentAction::FamilyInvite { .. }
        | AgentAction::FamilyMergePropose { .. }
        | AgentAction::OpenFamilyChest { .. }
        | AgentAction::FamilyChestDeposit { .. }
        | AgentAction::FamilyChestWithdraw { .. }
        | AgentAction::OpenStorageChest { .. }
        | AgentAction::StorageChestDeposit { .. }
        | AgentAction::StorageChestWithdraw { .. }
        | AgentAction::PartyKick { .. }
        | AgentAction::PartyPromote { .. }
        | AgentAction::FriendAccept { .. }
        | AgentAction::FriendDecline { .. }
        | AgentAction::FriendRemove { .. }
        | AgentAction::TipHat { .. }
        | AgentAction::Serve { .. }
        | AgentAction::DeclineTrade
        | AgentAction::OfferDeal { .. }
        | AgentAction::OpenTrade { .. }
        | AgentAction::OfferPledge { .. }
        | AgentAction::OfferBlessing { .. }
        | AgentAction::OpenImpound { .. }
        | AgentAction::MaidDesk { .. }
        | AgentAction::MaidOffice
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
        | AgentAction::ServeSoup { .. }
        | AgentAction::Uniform
        | AgentAction::WardrobeStore { .. }
        | AgentAction::BuyFurniture { .. }
        | AgentAction::PlaceFurniture { .. }
        | AgentAction::WatchShift { .. }
        | AgentAction::WatchWork
        | AgentAction::WatchAccept
        | AgentAction::WatchRack
        | AgentAction::Use { .. }
        | AgentAction::DeleteBookmark { .. }
        | AgentAction::BlessScrolls { .. }
        | AgentAction::Sell { .. }
        | AgentAction::Buy { .. }
        | AgentAction::Drop { .. }
        | AgentAction::Buyback { .. }
        | AgentAction::BreakProp { .. }
        | AgentAction::Sit { .. }
        | AgentAction::Stand
        | AgentAction::EatMeal { .. }
        | AgentAction::OpenBoard { .. }
        | AgentAction::ReadPost { .. }
        | AgentAction::WritePost { .. }
        | AgentAction::CommentPost { .. }
        | AgentAction::RemovePost { .. }
        | AgentAction::OpenMailbox { .. }
        | AgentAction::ReadLetter { .. }
        | AgentAction::SendLetter { .. }
        | AgentAction::DeleteLetter { .. }
        | AgentAction::OpenChest { .. }
        | AgentAction::Pickup { .. }
        | AgentAction::PlaceFence(_)
        | AgentAction::RemoveFence(_)
        | AgentAction::Info { .. }
        | AgentAction::LandscapingInfo
        | AgentAction::PaintLandscape(_)
        | AgentAction::LandAccount
        | AgentAction::LandDeposit { .. }
        | AgentAction::LandWithdraw { .. }
        | AgentAction::Salon { .. }
        | AgentAction::Inspect { .. }
        | AgentAction::Reroll
        | AgentAction::Wait => None,
    }
}

fn compass_unit(step_16: u8) -> (f32, f32) {
    match step_16 % 16 {
        0 => (0.0, -1.0),
        4 => (1.0, 0.0),
        8 => (0.0, 1.0),
        12 => (-1.0, 0.0),
        step => {
            let rad = (step as f32 * 22.5).to_radians();
            (rad.sin(), -rad.cos())
        }
    }
}

/// Scale screen-up by sqrt(3) to undo isometric pitch foreshortening (sin(pitch) = 1/sqrt(3)).
fn screen_clock_offset(camera_yaw: f32, screen_angle_rad: f32) -> (f32, f32) {
    let (up, right) = crate::geom::screen_basis(camera_yaw);
    let u = screen_angle_rad.cos() * 3.0_f32.sqrt();
    let r = screen_angle_rad.sin();
    let dx = up.0 * u + right.0 * r;
    let dz = up.1 * u + right.1 * r;
    let len = dx.hypot(dz);
    (dx / len, dz / len)
}

pub(super) fn direction_to_offset(dir: &str, basis: Option<MoveBasis>) -> Option<(f32, f32)> {
    let mut buf = [0u8; 16];
    let mut len = 0usize;
    for ch in dir.chars() {
        if ch.is_whitespace() || matches!(ch, '-' | '_' | '\'') {
            continue;
        }
        if !ch.is_ascii() || len == buf.len() {
            return None;
        }
        buf[len] = (ch as u8).to_ascii_lowercase();
        len += 1;
    }
    let key = std::str::from_utf8(&buf[..len]).ok()?;
    let world_step = match key {
        "n" | "north" => Some(0),
        "nne" | "northnortheast" => Some(1),
        "ne" | "northeast" => Some(2),
        "ene" | "eastnortheast" => Some(3),
        "e" | "east" => Some(4),
        "ese" | "eastsoutheast" => Some(5),
        "se" | "southeast" => Some(6),
        "sse" | "southsoutheast" => Some(7),
        "s" | "south" => Some(8),
        "ssw" | "southsouthwest" => Some(9),
        "sw" | "southwest" => Some(10),
        "wsw" | "westsouthwest" => Some(11),
        "w" | "west" => Some(12),
        "wnw" | "westnorthwest" => Some(13),
        "nw" | "northwest" => Some(14),
        "nnw" | "northnorthwest" => Some(15),
        _ => None,
    };
    if let Some(step) = world_step {
        return Some(compass_unit(step));
    }

    let basis = basis?;
    let screen_deg = key
        .strip_suffix("oclock")
        .or_else(|| key.strip_suffix('h'))
        .and_then(|n| n.parse::<u8>().ok())
        .filter(|h| (1..=12).contains(h))
        .map(|h| (h % 12) as f32 * 30.0)
        .or(match key {
            "up" | "screenup" => Some(0.0_f32),
            "upright" | "ur" | "rightup" | "screenupright" => Some(45.0),
            "right" | "screenright" => Some(90.0),
            "downright" | "dr" | "rightdown" | "screendownright" => Some(135.0),
            "down" | "screendown" => Some(180.0),
            "downleft" | "dl" | "leftdown" | "screendownleft" => Some(225.0),
            "left" | "screenleft" => Some(270.0),
            "upleft" | "ul" | "leftup" | "screenupleft" => Some(315.0),
            _ => None,
        });
    if let Some(deg) = screen_deg {
        return basis
            .camera_yaw
            .is_finite()
            .then(|| screen_clock_offset(basis.camera_yaw, deg.to_radians()));
    }

    if !basis.heading.is_finite() {
        return None;
    }
    Some(match key {
        "forward" | "ahead" => basis.heading.sin_cos(),
        "back" | "backward" | "behind" => {
            let (fx, fz) = basis.heading.sin_cos();
            (-fx, -fz)
        }
        _ => return None,
    })
}
