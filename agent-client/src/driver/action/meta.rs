use onlinerpg_shared::notice_board::NoticeBoardRef;

use super::{AgentAbility, AgentAction};

impl AgentAction {
    pub(in crate::driver) fn takes_over_movement(&self) -> bool {
        match self {
            Self::Move { .. }
            | Self::Attack { .. }
            | Self::Follow { .. }
            | Self::Pickup { .. }
            | Self::OpenBundle { .. }
            | Self::TakeFromBundle { .. }
            | Self::OpenChest { .. }
            | Self::BreakProp { .. }
            | Self::OpenBoard { .. }
            | Self::ReadPost { .. }
            | Self::WritePost { .. }
            | Self::CommentPost { .. }
            | Self::RemovePost { .. }
            | Self::OpenMailbox { .. }
            | Self::ReadLetter { .. }
            | Self::SendLetter { .. }
            | Self::DeleteLetter { .. }
            | Self::OpenFamilyChest { .. }
            | Self::FamilyChestDeposit { .. }
            | Self::FamilyChestWithdraw { .. }
            | Self::OpenStorageChest { .. }
            | Self::StorageChestDeposit { .. }
            | Self::StorageChestWithdraw { .. }
            | Self::Sell { .. }
            | Self::BlessScrolls { .. }
            | Self::PayInnBill
            | Self::Buy { .. }
            | Self::Buyback { .. }
            | Self::LandAccount
            | Self::LandDeposit { .. }
            | Self::LandWithdraw { .. }
            | Self::Salon { .. }
            | Self::Pawnshop { .. }
            | Self::ListPawnItem { .. }
            | Self::BuyPawnItem { .. }
            | Self::WithdrawPawnItem { .. }
            | Self::CollectPawnProceeds
            | Self::Inspect { .. }
            | Self::Fish { .. }
            | Self::Respawn { .. }
            | Self::Sit { .. }
            | Self::UseAbility {
                ability: AgentAbility::ValhallaCharge | AgentAbility::Auscultation,
                ..
            } => true,
            Self::Say { .. }
            | Self::UseAbility { .. }
            | Self::BuyFromPlayer { .. }
            | Self::SellToPlayer { .. }
            | Self::CancelPlayerTrade
            | Self::OpenStall { .. }
            | Self::CloseStall
            | Self::BuyFromStall { .. }
            | Self::SellToStall { .. }
            | Self::SetStallBuyOrder { .. }
            | Self::RemoveStallBuyOrder { .. }
            | Self::ListStallItem { .. }
            | Self::UnlistStallItem { .. }
            | Self::SetStallSign { .. }
            | Self::Recite { .. }
            | Self::StopFishing
            | Self::Stand
            | Self::EatMeal { .. }
            | Self::OfferDeal { .. }
            | Self::OpenTrade { .. }
            | Self::OfferPledge { .. }
            | Self::OfferBlessing { .. }
            | Self::OpenImpound { .. }
            | Self::WatchShift { .. }
            | Self::MaidDesk { .. }
            | Self::MaidOffice
            | Self::MaidApply { .. }
            | Self::MaidHire { .. }
            | Self::MaidAccept { .. }
            | Self::MaidQuit
            | Self::MercenaryOffice
            | Self::MercenaryApply { .. }
            | Self::MercenaryWithdraw
            | Self::MercenaryHire { .. }
            | Self::MercenaryAccept { .. }
            | Self::MercenaryQuit
            | Self::MercenaryStance { .. }
            | Self::TakeSoup
            | Self::ServeSoup { .. }
            | Self::Uniform
            | Self::WardrobeStore { .. }
            | Self::BuyFurniture { .. }
            | Self::PlaceFurniture { .. }
            | Self::PlaceFence(_)
            | Self::RemoveFence(_)
            | Self::LandscapingInfo
            | Self::PaintLandscape(_)
            | Self::WatchWork
            | Self::WatchAccept
            | Self::WatchRack
            | Self::ClearRoad
            | Self::ShovelSnow
            | Self::PartyInvite { .. }
            | Self::PartyAccept { .. }
            | Self::PartyDecline { .. }
            | Self::SummonAccept { .. }
            | Self::SummonDecline { .. }
            | Self::PartyLeave
            | Self::PartyKick { .. }
            | Self::PartyPromote { .. }
            | Self::PartySay { .. }
            | Self::FriendAccept { .. }
            | Self::FriendDecline { .. }
            | Self::FriendRemove { .. }
            | Self::Info { .. }
            | Self::FriendsOnline
            | Self::FamilyInvite { .. }
            | Self::FamilyAccept { .. }
            | Self::FamilyDecline { .. }
            | Self::FamilySay { .. }
            | Self::FamilyMergePropose { .. }
            | Self::FamilyMergeAccept { .. }
            | Self::FamilyMergeDecline { .. }
            | Self::FamilyCapeEmblem { .. }
            | Self::TipHat { .. }
            | Self::Serve { .. }
            | Self::DeclineTrade
            | Self::Dismount
            | Self::Use { .. }
            | Self::Bookmark { .. }
            | Self::DeleteBookmark { .. }
            | Self::Drop { .. }
            | Self::Reroll
            | Self::Wait => false,
        }
    }

    pub(in crate::driver) fn blocked_while_holding_position(&self) -> bool {
        self.takes_over_movement() && !matches!(self, Self::Fish { .. } | Self::Respawn { .. })
    }

    pub(in crate::driver) fn needs_position(&self) -> bool {
        self.takes_over_movement()
            || matches!(
                self,
                Self::OpenTrade { .. }
                    | Self::OpenStall { .. }
                    | Self::BuyFromStall { .. }
                    | Self::SellToStall { .. }
                    | Self::OfferDeal { .. }
                    | Self::BuyFromPlayer { .. }
                    | Self::SellToPlayer { .. }
                    | Self::Dismount
                    | Self::Use { .. }
                    | Self::Bookmark { .. }
                    | Self::Drop { .. }
                    | Self::TipHat { .. }
                    | Self::BuyFurniture { .. }
                    | Self::PlaceFurniture { .. }
                    | Self::PlaceFence(_)
                    | Self::RemoveFence(_)
                    | Self::PaintLandscape(_)
            )
    }

    pub(in crate::driver) fn notice_board(
        &self,
    ) -> Option<(Result<NoticeBoardRef, &'static str>, Option<bool>)> {
        let (board_id, family_board_id, sprint) = match self {
            Self::OpenBoard {
                board_id,
                family_board_id,
                sprint,
            }
            | Self::ReadPost {
                board_id,
                family_board_id,
                sprint,
                ..
            }
            | Self::WritePost {
                board_id,
                family_board_id,
                sprint,
                ..
            }
            | Self::CommentPost {
                board_id,
                family_board_id,
                sprint,
                ..
            }
            | Self::RemovePost {
                board_id,
                family_board_id,
                sprint,
                ..
            } => (board_id, family_board_id, sprint),
            _ => return None,
        };
        let board = match (board_id, family_board_id) {
            (Some(object_id), None) => Ok(NoticeBoardRef::Village {
                object_id: *object_id,
            }),
            (None, Some(furniture_id)) => Ok(NoticeBoardRef::Estate {
                furniture_id: *furniture_id,
            }),
            (None, None) => Err("name the board_id or family_board_id the world state lists"),
            (Some(_), Some(_)) => Err("give a board_id or a family_board_id, not both"),
        };
        Some((board, *sprint))
    }

    pub(in crate::driver) fn estate_chest(
        &self,
    ) -> Option<(
        crate::state::EstateChestKind,
        Option<i64>,
        bool,
        Option<bool>,
    )> {
        use crate::state::EstateChestKind;
        match self {
            Self::OpenFamilyChest { chest_id, sprint } => {
                Some((EstateChestKind::Family, *chest_id, false, *sprint))
            }
            Self::FamilyChestDeposit {
                chest_id, sprint, ..
            }
            | Self::FamilyChestWithdraw {
                chest_id, sprint, ..
            } => Some((EstateChestKind::Family, *chest_id, true, *sprint)),
            Self::OpenStorageChest { chest_id, sprint } => {
                Some((EstateChestKind::Storage, *chest_id, false, *sprint))
            }
            Self::StorageChestDeposit {
                chest_id, sprint, ..
            }
            | Self::StorageChestWithdraw {
                chest_id, sprint, ..
            } => Some((EstateChestKind::Storage, *chest_id, true, *sprint)),
            _ => None,
        }
    }

    pub(in crate::driver) fn mail(&self) -> Option<Option<bool>> {
        match self {
            Self::OpenMailbox { sprint }
            | Self::ReadLetter { sprint, .. }
            | Self::SendLetter { sprint, .. }
            | Self::DeleteLetter { sprint, .. } => Some(*sprint),
            _ => None,
        }
    }

    pub(in crate::driver) fn outcome_speaks_for_itself(&self) -> bool {
        match self {
            Self::Say { .. }
            | Self::Recite { .. }
            | Self::PartySay { .. }
            | Self::FamilySay { .. }
            | Self::Wait => true,
            Self::Move { .. }
            | Self::UseAbility { .. }
            | Self::BuyFromPlayer { .. }
            | Self::SellToPlayer { .. }
            | Self::CancelPlayerTrade
            | Self::OpenStall { .. }
            | Self::CloseStall
            | Self::BuyFromStall { .. }
            | Self::SellToStall { .. }
            | Self::SetStallBuyOrder { .. }
            | Self::RemoveStallBuyOrder { .. }
            | Self::ListStallItem { .. }
            | Self::UnlistStallItem { .. }
            | Self::SetStallSign { .. }
            | Self::Attack { .. }
            | Self::Follow { .. }
            | Self::Pickup { .. }
            | Self::OpenBundle { .. }
            | Self::TakeFromBundle { .. }
            | Self::OpenChest { .. }
            | Self::BreakProp { .. }
            | Self::OpenBoard { .. }
            | Self::ReadPost { .. }
            | Self::WritePost { .. }
            | Self::CommentPost { .. }
            | Self::RemovePost { .. }
            | Self::OpenMailbox { .. }
            | Self::ReadLetter { .. }
            | Self::SendLetter { .. }
            | Self::DeleteLetter { .. }
            | Self::Sell { .. }
            | Self::Buy { .. }
            | Self::Buyback { .. }
            | Self::LandAccount
            | Self::LandDeposit { .. }
            | Self::LandWithdraw { .. }
            | Self::Salon { .. }
            | Self::Pawnshop { .. }
            | Self::ListPawnItem { .. }
            | Self::BuyPawnItem { .. }
            | Self::WithdrawPawnItem { .. }
            | Self::CollectPawnProceeds
            | Self::Inspect { .. }
            | Self::Fish { .. }
            | Self::StopFishing
            | Self::Sit { .. }
            | Self::Stand
            | Self::PayInnBill
            | Self::EatMeal { .. }
            | Self::Respawn { .. }
            | Self::OfferDeal { .. }
            | Self::OpenTrade { .. }
            | Self::OfferPledge { .. }
            | Self::OfferBlessing { .. }
            | Self::OpenImpound { .. }
            | Self::WatchShift { .. }
            | Self::MaidDesk { .. }
            | Self::MaidOffice
            | Self::MaidApply { .. }
            | Self::MaidHire { .. }
            | Self::MaidAccept { .. }
            | Self::MaidQuit
            | Self::MercenaryOffice
            | Self::MercenaryApply { .. }
            | Self::MercenaryWithdraw
            | Self::MercenaryHire { .. }
            | Self::MercenaryAccept { .. }
            | Self::MercenaryQuit
            | Self::MercenaryStance { .. }
            | Self::TakeSoup
            | Self::ServeSoup { .. }
            | Self::Uniform
            | Self::WardrobeStore { .. }
            | Self::BuyFurniture { .. }
            | Self::PlaceFurniture { .. }
            | Self::PlaceFence(_)
            | Self::RemoveFence(_)
            | Self::LandscapingInfo
            | Self::PaintLandscape(_)
            | Self::WatchWork
            | Self::WatchAccept
            | Self::WatchRack
            | Self::ClearRoad
            | Self::ShovelSnow
            | Self::PartyInvite { .. }
            | Self::PartyAccept { .. }
            | Self::PartyDecline { .. }
            | Self::SummonAccept { .. }
            | Self::SummonDecline { .. }
            | Self::PartyLeave
            | Self::PartyKick { .. }
            | Self::PartyPromote { .. }
            | Self::FriendAccept { .. }
            | Self::FriendDecline { .. }
            | Self::FriendRemove { .. }
            | Self::Info { .. }
            | Self::FriendsOnline
            | Self::FamilyInvite { .. }
            | Self::FamilyAccept { .. }
            | Self::FamilyDecline { .. }
            | Self::FamilyMergePropose { .. }
            | Self::FamilyMergeAccept { .. }
            | Self::FamilyMergeDecline { .. }
            | Self::FamilyCapeEmblem { .. }
            | Self::OpenFamilyChest { .. }
            | Self::FamilyChestDeposit { .. }
            | Self::FamilyChestWithdraw { .. }
            | Self::OpenStorageChest { .. }
            | Self::StorageChestDeposit { .. }
            | Self::StorageChestWithdraw { .. }
            | Self::TipHat { .. }
            | Self::Serve { .. }
            | Self::DeclineTrade
            | Self::Dismount
            | Self::Use { .. }
            | Self::Bookmark { .. }
            | Self::DeleteBookmark { .. }
            | Self::BlessScrolls { .. }
            | Self::Drop { .. }
            | Self::Reroll => false,
        }
    }

    pub(in crate::driver) fn label(&self) -> &'static str {
        match self {
            Self::Say { .. } => "say",
            Self::Recite { .. } => "recite",
            Self::Attack { .. } => "attack",
            Self::UseAbility { .. } => "use_ability",
            Self::BuyFromPlayer { .. } => "buy_from_player",
            Self::SellToPlayer { .. } => "sell_to_player",
            Self::CancelPlayerTrade => "cancel_player_trade",
            Self::Move { .. } => "move",
            Self::Follow { .. } => "follow",
            Self::Respawn { .. } => "respawn",
            Self::Fish { .. } => "fish",
            Self::StopFishing => "stop_fishing",
            Self::Sit { .. } => "sit",
            Self::Stand => "stand",
            Self::PayInnBill => "pay_inn_bill",
            Self::EatMeal { .. } => "eat_meal",
            Self::OfferDeal { .. } => "offer_deal",
            Self::OpenTrade { .. } => "open_trade",
            Self::OfferPledge { .. } => "offer_pledge",
            Self::OfferBlessing { .. } => "offer_blessing",
            Self::OpenImpound { .. } => "open_impound",
            Self::WatchShift { .. } => "watch_shift",
            Self::MaidDesk { .. } => "maid_desk",
            Self::MaidOffice => "maid_office",
            Self::MaidApply { .. } => "maid_apply",
            Self::MaidHire { .. } => "maid_hire",
            Self::MaidAccept { .. } => "maid_accept",
            Self::MaidQuit => "maid_quit",
            Self::MercenaryOffice => "mercenary_office",
            Self::MercenaryApply { .. } => "mercenary_apply",
            Self::MercenaryWithdraw => "mercenary_withdraw",
            Self::MercenaryHire { .. } => "mercenary_hire",
            Self::MercenaryAccept { .. } => "mercenary_accept",
            Self::MercenaryQuit => "mercenary_quit",
            Self::MercenaryStance { .. } => "mercenary_stance",
            Self::TakeSoup => "take_soup",
            Self::ServeSoup { .. } => "serve_soup",
            Self::Uniform => "uniform",
            Self::WardrobeStore { .. } => "wardrobe_store",
            Self::BuyFurniture { .. } => "buy_furniture",
            Self::PlaceFurniture { .. } => "place_furniture",
            Self::PlaceFence(_) => "place_fence",
            Self::RemoveFence(_) => "remove_fence",
            Self::LandscapingInfo => "landscaping_info",
            Self::PaintLandscape(_) => "paint_landscape",
            Self::LandAccount => "land_account",
            Self::LandDeposit { .. } => "land_deposit",
            Self::LandWithdraw { .. } => "land_withdraw",
            Self::Salon { .. } => "salon",
            Self::Pawnshop { .. } => "pawnshop",
            Self::ListPawnItem { .. } => "list_pawn_item",
            Self::BuyPawnItem { .. } => "buy_pawn_item",
            Self::WithdrawPawnItem { .. } => "withdraw_pawn_item",
            Self::CollectPawnProceeds => "collect_pawn_proceeds",
            Self::Inspect { .. } => "inspect",
            Self::WatchWork => "watch_work",
            Self::WatchAccept => "watch_accept",
            Self::WatchRack => "watch_rack",
            Self::ClearRoad => "clear_road",
            Self::ShovelSnow => "shovel_snow",
            Self::OpenStall { .. } => "open_stall",
            Self::CloseStall => "close_stall",
            Self::BuyFromStall { .. } => "buy_from_stall",
            Self::SellToStall { .. } => "sell_to_stall",
            Self::SetStallBuyOrder { .. } => "set_stall_buy_order",
            Self::RemoveStallBuyOrder { .. } => "remove_stall_buy_order",
            Self::ListStallItem { .. } => "list_stall_item",
            Self::UnlistStallItem { .. } => "unlist_stall_item",
            Self::SetStallSign { .. } => "set_stall_sign",
            Self::PartyInvite { .. } => "party_invite",
            Self::PartyAccept { .. } => "party_accept",
            Self::PartyDecline { .. } => "party_decline",
            Self::SummonAccept { .. } => "summon_accept",
            Self::SummonDecline { .. } => "summon_decline",
            Self::PartyLeave => "party_leave",
            Self::PartyKick { .. } => "party_kick",
            Self::PartyPromote { .. } => "party_promote",
            Self::FriendAccept { .. } => "friend_accept",
            Self::FriendDecline { .. } => "friend_decline",
            Self::FriendRemove { .. } => "friend_remove",
            Self::Info { .. } => "info",
            Self::FriendsOnline => "friends_online",
            Self::FamilyInvite { .. } => "family_invite",
            Self::FamilyAccept { .. } => "family_accept",
            Self::FamilyDecline { .. } => "family_decline",
            Self::FamilySay { .. } => "family_say",
            Self::FamilyMergePropose { .. } => "family_merge_propose",
            Self::FamilyMergeAccept { .. } => "family_merge_accept",
            Self::FamilyMergeDecline { .. } => "family_merge_decline",
            Self::FamilyCapeEmblem { .. } => "family_cape_emblem",
            Self::OpenFamilyChest { .. } => "open_family_chest",
            Self::FamilyChestDeposit { .. } => "family_chest_deposit",
            Self::FamilyChestWithdraw { .. } => "family_chest_withdraw",
            Self::OpenStorageChest { .. } => "open_storage_chest",
            Self::StorageChestDeposit { .. } => "storage_chest_deposit",
            Self::StorageChestWithdraw { .. } => "storage_chest_withdraw",
            Self::TipHat { .. } => "tip_hat",
            Self::Serve { .. } => "serve",
            Self::DeclineTrade => "decline_trade",
            Self::PartySay { .. } => "party_say",
            Self::Dismount => "dismount",
            Self::Use { .. } => "use",
            Self::Bookmark { .. } => "bookmark",
            Self::DeleteBookmark { .. } => "delete_bookmark",
            Self::BlessScrolls { .. } => "bless_scrolls",
            Self::OpenBundle { .. } => "open_bundle",
            Self::TakeFromBundle { .. } => "take_from_bundle",
            Self::Pickup { .. } => "pickup",
            Self::Sell { .. } => "sell",
            Self::Buy { .. } => "buy",
            Self::Drop { .. } => "drop",
            Self::Buyback { .. } => "buyback",
            Self::BreakProp { .. } => "break_prop",
            Self::OpenBoard { .. } => "open_board",
            Self::ReadPost { .. } => "read_post",
            Self::WritePost { .. } => "write_post",
            Self::CommentPost { .. } => "comment_post",
            Self::RemovePost { .. } => "remove_post",
            Self::OpenMailbox { .. } => "open_mailbox",
            Self::ReadLetter { .. } => "read_letter",
            Self::SendLetter { .. } => "send_letter",
            Self::DeleteLetter { .. } => "delete_letter",
            Self::OpenChest { .. } => "open_chest",
            Self::Reroll => "reroll",
            Self::Wait => "wait",
        }
    }
}

pub(in crate::driver) fn asks_for_great_chest(chest: Option<&str>) -> bool {
    chest.is_some_and(|c| {
        let c = c.to_lowercase();
        ["great", "treasure", "big", "large"]
            .iter()
            .any(|k| c.contains(k))
    })
}
