mod command;
mod meta;
mod parse;
mod specs;
#[cfg(test)]
mod tests;

use serde::Deserialize;

pub(in crate::driver) use command::{
    action_to_command, attack_command, resolve_move_goal, GoalError, MoveBasis,
};
pub(in crate::driver) use meta::asks_for_great_chest;
pub(crate) use parse::wants_reroll;
pub use parse::{
    parse_attack_action, parse_move_then_attack, ParsedAttackAction, ParsedMoveThenAttack,
};
pub(in crate::driver) use parse::{parse_turn_tolerant, ParsedTurn};
pub(crate) use specs::Roles;
pub(in crate::driver) use specs::{action_docs, action_reference, role_action_reference};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::driver) enum AttackSkill {
    DoubleSlash,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::driver) enum AgentAbility {
    GuardianWard,
    Rage,
    PrimalRoar,
    ValhallaCharge,
    HealingPrayer,
    BattleHymn,
    #[serde(alias = "inspect")]
    Auscultation,
}

fn default_one() -> u32 {
    1
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type")]
pub(in crate::driver) enum AgentAction {
    #[serde(rename = "info")]
    Info { topic: Option<String> },
    #[serde(rename = "say", alias = "chat")]
    Say { message: String },
    #[serde(rename = "recite")]
    Recite { verses: Vec<String> },
    #[serde(rename = "attack")]
    Attack {
        #[serde(
            alias = "targetId",
            alias = "target_id",
            alias = "target",
            alias = "id"
        )]
        monster_id: String,
        sprint: Option<bool>,
        skill: Option<AttackSkill>,
        #[serde(default)]
        on_skill: std::collections::HashMap<String, super::skill_dodge::SkillReaction>,
        #[serde(default)]
        retreat_hp_percent: Option<u32>,
        #[serde(default, alias = "heal_hp_percent", alias = "auto_potion_hp_percent")]
        potion_hp_percent: Option<u32>,
        #[serde(default, alias = "potion_item")]
        potion: Option<String>,
        #[serde(default, alias = "max_hits", alias = "swings", alias = "shots")]
        hits: Option<std::num::NonZeroU32>,
    },
    #[serde(rename = "use_ability")]
    UseAbility {
        ability: AgentAbility,
        /// A monster id; Healing Prayer also takes a player name.
        #[serde(
            alias = "targetId",
            alias = "target_id",
            alias = "target",
            alias = "id"
        )]
        monster_id: Option<String>,
    },
    #[serde(rename = "move")]
    Move {
        // Character name: approach them and stop a polite distance short
        // (preferred when walking up to a player or NPC)
        #[serde(alias = "player", alias = "name", alias = "character")]
        target: Option<String>,
        // Absolute coordinates (preferred for places)
        x: Option<f32>,
        #[allow(dead_code)]
        y: Option<f32>,
        z: Option<f32>,
        // Direction + distance fallback (LLMs sometimes use this)
        direction: Option<String>,
        distance: Option<f32>,
        // Dungeon floor to end up on: 1..N counted downward, 0 = surface.
        // Without coordinates the walk targets that floor's stair landing,
        // which is how the agent enters and descends a dungeon.
        #[serde(alias = "dungeon_depth")]
        depth: Option<i32>,
        // Building storey the coordinates are on: 0 ground, 1 = 2nd floor.
        // Unset takes the floor we stand on.
        #[serde(alias = "storey")]
        floor: Option<i32>,
        sprint: Option<bool>,
        /// Stop moving immediately if a monster attacks you on the way.
        #[serde(default)]
        stop_on_attack: bool,
        /// Stop moving immediately if a monster notices you and starts chasing on the way.
        #[serde(default)]
        stop_on_aggro: bool,
        #[serde(default)]
        then_attack_nearest: bool,
        #[serde(default, alias = "heal_hp_percent", alias = "auto_potion_hp_percent")]
        potion_hp_percent: Option<u32>,
        #[serde(default, alias = "potion_item")]
        potion: Option<String>,
    },
    /// Keep following a character: re-approach whenever they move, until the
    /// LLM issues anything else that walks us somewhere, or the target is lost.
    #[serde(rename = "follow", alias = "follow_player")]
    Follow {
        #[serde(alias = "player", alias = "name", alias = "character")]
        target: String,
        /// Unset walks the catch-ups (the target sets the pace anyway);
        /// true sprints them.
        sprint: Option<bool>,
    },
    /// `at`: "estate", "family", or "nearby" wakes on that estate's aid cot when
    /// open; anything else wakes at the inn.
    #[serde(rename = "respawn")]
    Respawn {
        #[serde(default)]
        at: Option<String>,
    },
    /// Cast the rod at (x, z), or 4 m south when omitted; server validates.
    /// Reflexes (the state module) fight the fish — this is only the decision to fish.
    #[serde(rename = "fish")]
    Fish { x: Option<f32>, z: Option<f32> },
    /// Reel in and stop fishing.
    #[serde(rename = "stop_fishing")]
    StopFishing,
    /// Walk to a chair and sit on it; the nearest free chair when `chair_id` is unset.
    #[serde(rename = "sit", alias = "sit_down")]
    Sit {
        #[serde(alias = "chair", alias = "id", alias = "target")]
        chair_id: Option<u32>,
        sprint: Option<bool>,
    },
    /// Eat a served plate or bowl (e.g. inn/maid soup) at your seat or bed.
    #[serde(rename = "eat_meal")]
    EatMeal {
        #[serde(default, alias = "id", alias = "meal")]
        meal_id: Option<u64>,
    },
    #[serde(rename = "pay_inn_bill")]
    PayInnBill,
    /// Get up from a chair or bed.
    #[serde(rename = "stand", alias = "stand_up", alias = "get_up")]
    Stand,
    /// Haggling (merchants only): offer a price modifier on one item to a
    /// nearby player. The server clamps/validates; see `doc/ECONOMY.md`.
    #[serde(rename = "offer_deal")]
    OfferDeal {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
        #[serde(alias = "item_def_id", alias = "item_id")]
        item: String,
        /// "buy" (player buys from you, default) or "sell" (player sells to you).
        #[serde(default)]
        kind: Option<String>,
        #[serde(alias = "modifier", alias = "modifier_percent", alias = "discount_pct")]
        modifier_pct: i32,
        #[serde(default)]
        reason: Option<String>,
    },
    /// Open your trade window on a nearby player's screen (traders only) —
    /// the conversational entry point for trading.
    #[serde(rename = "open_trade", alias = "trade")]
    OpenTrade {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Hand a nearby family head the merger pledge form (the officiant only).
    #[serde(rename = "offer_pledge")]
    OfferPledge {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Open the scroll blessing window for a nearby player (the officiant only).
    #[serde(rename = "offer_blessing")]
    OfferBlessing {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Open the reclaim window for a nearby player (the guard captain only).
    #[serde(rename = "open_impound")]
    OpenImpound {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Hire a nearby player for a watch, or settle the one they walked (the
    /// guard captain only).
    #[serde(rename = "watch_shift")]
    WatchShift {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Open the maid roster for a nearby player (the hiring office manager only).
    #[serde(rename = "maid_desk")]
    MaidDesk {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Look at the maid roster, own listing and offers at the office manager.
    #[serde(rename = "maid_office")]
    MaidOffice,
    /// Join the maid roster, at the office manager.
    #[serde(rename = "maid_apply")]
    MaidApply {
        #[serde(default)]
        intro: String,
    },
    #[serde(rename = "maid_hire")]
    MaidHire {
        #[serde(alias = "maid", alias = "name", alias = "player")]
        target: String,
        #[serde(default)]
        shift: String,
        #[serde(default = "default_one")]
        days: u32,
    },
    /// Take an estate owner's offer, at the office manager.
    #[serde(rename = "maid_accept")]
    MaidAccept {
        #[serde(default)]
        offer: Option<i64>,
    },
    /// Leave the contract one works.
    #[serde(rename = "maid_quit")]
    MaidQuit,
    /// Open the mercenary roster at the hiring office manager.
    #[serde(rename = "mercenary_office")]
    MercenaryOffice,
    /// Register on the mercenary roster at the hiring office manager.
    #[serde(rename = "mercenary_apply")]
    MercenaryApply {
        #[serde(default)]
        rate: i64,
        #[serde(default)]
        intro: String,
    },
    /// Withdraw from the mercenary roster.
    #[serde(rename = "mercenary_withdraw")]
    MercenaryWithdraw,
    /// Hire a mercenary on the roster (at the office manager).
    #[serde(rename = "mercenary_hire")]
    MercenaryHire {
        #[serde(alias = "mercenary", alias = "name", alias = "player")]
        target: String,
    },
    /// Accept an incoming mercenary hire offer.
    #[serde(rename = "mercenary_accept")]
    MercenaryAccept {
        #[serde(default)]
        offer: Option<i64>,
    },
    /// End or quit an active mercenary contract.
    #[serde(rename = "mercenary_quit")]
    MercenaryQuit,
    /// Set an official mercenary's stance ("guard", "aggressive", "follow").
    #[serde(rename = "mercenary_stance")]
    MercenaryStance { stance: String },
    /// Ladle soup from the estate's pot nearby, on shift.
    #[serde(rename = "take_soup")]
    TakeSoup,
    /// Set the pot's soup by a guest on a nearby aid cot.
    #[serde(rename = "serve_soup")]
    ServeSoup {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Draw and wear the uniform from a nearby wardrobe on shift, or return it after the shift.
    #[serde(rename = "uniform")]
    Uniform,
    /// Store a piece of clothing from your bag into a nearby uniform wardrobe (owner).
    #[serde(rename = "wardrobe_store")]
    WardrobeStore {
        #[serde(alias = "target", alias = "name")]
        item: String,
    },
    #[serde(rename = "buy_furniture")]
    BuyFurniture {
        #[serde(alias = "target", alias = "furniture", alias = "name")]
        item: String,
        #[serde(default = "default_one")]
        quantity: u32,
    },
    #[serde(rename = "place_furniture")]
    PlaceFurniture {
        #[serde(alias = "target", alias = "furniture", alias = "name")]
        item: String,
        x: f32,
        z: f32,
        #[serde(default)]
        y: Option<f32>,
        #[serde(default)]
        rotation: f32,
        #[serde(default)]
        floor: Option<i8>,
    },
    #[serde(rename = "place_fence", alias = "build_fence")]
    PlaceFence(FenceEditArgs),
    #[serde(rename = "remove_fence", alias = "recover_fence")]
    RemoveFence(FenceEditArgs),
    #[serde(
        rename = "landscaping_info",
        alias = "landscaping_mode",
        alias = "estate_landscaping"
    )]
    LandscapingInfo,
    #[serde(
        rename = "paint_landscape",
        alias = "paint_ground",
        alias = "landscape"
    )]
    PaintLandscape(PaintLandscapeArgs),
    #[serde(rename = "land_account", alias = "estate_tax", alias = "tax_account")]
    LandAccount,
    #[serde(rename = "land_deposit", alias = "tax_deposit", alias = "pay_tax")]
    LandDeposit {
        #[serde(alias = "copper", alias = "gold")]
        amount: i64,
    },
    #[serde(rename = "land_withdraw", alias = "tax_withdraw")]
    LandWithdraw {
        #[serde(alias = "copper", alias = "gold")]
        amount: i64,
    },
    #[serde(rename = "inspect", alias = "auscultation", alias = "auscultate")]
    Inspect {
        #[serde(
            alias = "player",
            alias = "monster",
            alias = "monster_id",
            alias = "player_name",
            alias = "target_id",
            alias = "targetId"
        )]
        target: String,
        #[serde(default)]
        sprint: Option<bool>,
    },
    #[serde(
        rename = "salon",
        alias = "change_appearance",
        alias = "restyle",
        alias = "salon_menu"
    )]
    Salon {
        #[serde(default, alias = "face_style")]
        face: Option<String>,
        #[serde(default, alias = "hair_style", alias = "hairstyle")]
        hair: Option<String>,
        #[serde(default)]
        hair_color: Option<String>,
        #[serde(default)]
        eye_color: Option<String>,
    },
    #[serde(
        rename = "pawnshop",
        alias = "open_pawnshop",
        alias = "browse_pawnshop"
    )]
    Pawnshop {
        #[serde(default, alias = "search", alias = "item_def_id")]
        item: Option<String>,
        #[serde(default)]
        sort: onlinerpg_shared::pawnshop::PawnSort,
        /// Counted from 1, as the page is shown.
        #[serde(default)]
        page: Option<u32>,
    },
    #[serde(rename = "list_pawn_item", alias = "pawn_item")]
    ListPawnItem {
        instance_id: u64,
        quantity: u32,
        price: i64,
    },
    #[serde(rename = "buy_pawn_item")]
    BuyPawnItem { listing_id: i64, price: i64 },
    #[serde(rename = "withdraw_pawn_item")]
    WithdrawPawnItem { listing_id: i64 },
    #[serde(rename = "collect_pawn_proceeds")]
    CollectPawnProceeds,
    /// Ask the guard captain for a day's watch work, or for the pay.
    #[serde(rename = "watch_work")]
    WatchWork,
    /// Say yes to the terms the guard captain put to us.
    #[serde(rename = "watch_accept")]
    WatchAccept,
    /// Draw the lent gear from the watch house rack, or put it back.
    #[serde(rename = "watch_rack")]
    WatchRack,
    /// On watch as a recruit: strike down what blocks the road here.
    #[serde(rename = "clear_road")]
    ClearRoad,
    /// On watch as a recruit: shovel the snow off the road here.
    #[serde(rename = "shovel_snow")]
    ShovelSnow,
    #[serde(rename = "buy_from_player")]
    BuyFromPlayer {
        player: String,
        item: String,
        quantity: u32,
        max_copper: i64,
        #[serde(default)]
        enchant: i32,
    },
    #[serde(rename = "sell_to_player")]
    SellToPlayer {
        player: String,
        item: String,
        quantity: u32,
        min_copper: i64,
        #[serde(default)]
        enchant: i32,
    },
    #[serde(rename = "cancel_player_trade")]
    CancelPlayerTrade,
    #[serde(rename = "open_stall")]
    OpenStall { stall_id: u64 },
    #[serde(rename = "close_stall")]
    CloseStall,
    #[serde(rename = "buy_from_stall")]
    BuyFromStall {
        stall_id: u64,
        lines: Vec<onlinerpg_shared::messages::StallBuyLine>,
    },
    #[serde(rename = "sell_to_stall")]
    SellToStall {
        stall_id: u64,
        order_id: u64,
        instance_id: u64,
        quantity: u32,
    },
    #[serde(rename = "set_stall_buy_order")]
    SetStallBuyOrder {
        item_def_id: String,
        quantity: u32,
        #[serde(default)]
        enchant: i32,
        unit_price: i64,
    },
    #[serde(rename = "remove_stall_buy_order")]
    RemoveStallBuyOrder { order_id: u64 },
    #[serde(rename = "list_stall_item")]
    ListStallItem {
        instance_id: u64,
        quantity: u32,
        unit_price: i64,
    },
    #[serde(rename = "unlist_stall_item")]
    UnlistStallItem { instance_id: u64 },
    #[serde(rename = "set_stall_sign")]
    SetStallSign { sign: String },
    /// Invite a player to your party by name. Works at any distance, like a
    /// whisper.
    #[serde(rename = "party_invite", alias = "invite_party", alias = "invite")]
    PartyInvite {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Accept a pending party invite — the oldest, or the named inviter's.
    #[serde(rename = "party_accept", alias = "accept_party", alias = "join_party")]
    PartyAccept {
        #[serde(default, alias = "target", alias = "player_name", alias = "inviter")]
        player: Option<String>,
    },
    /// Decline a pending party invite — the oldest, or the named inviter's.
    #[serde(rename = "party_decline", alias = "decline_party")]
    PartyDecline {
        #[serde(default, alias = "target", alias = "player_name", alias = "inviter")]
        player: Option<String>,
    },
    /// Accept a pending party summon — the oldest, or the named caster's.
    #[serde(rename = "summon_accept", alias = "accept_summon")]
    SummonAccept {
        #[serde(default, alias = "target", alias = "player_name", alias = "caster")]
        player: Option<String>,
    },
    /// Decline a pending party summon — the oldest, or the named caster's.
    #[serde(rename = "summon_decline", alias = "decline_summon")]
    SummonDecline {
        #[serde(default, alias = "target", alias = "player_name", alias = "caster")]
        player: Option<String>,
    },
    /// Leave your current party.
    #[serde(rename = "party_leave", alias = "leave_party")]
    PartyLeave,
    /// Leader-only: remove a member from the party.
    #[serde(rename = "party_kick", alias = "kick", alias = "kick_from_party")]
    PartyKick {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Leader-only: hand party leadership to a member.
    #[serde(rename = "party_promote", alias = "promote", alias = "promote_leader")]
    PartyPromote {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Accept a pending friend request — the oldest, or the named requester's.
    #[serde(rename = "friend_accept", alias = "accept_friend")]
    FriendAccept {
        #[serde(default, alias = "target", alias = "player_name", alias = "requester")]
        player: Option<String>,
    },
    /// Decline a pending friend request — the oldest, or the named requester's.
    #[serde(
        rename = "friend_decline",
        alias = "decline_friend",
        alias = "reject_friend"
    )]
    FriendDecline {
        #[serde(default, alias = "target", alias = "player_name", alias = "requester")]
        player: Option<String>,
    },
    /// Drop a friendship, both directions. Name-based: the friend may be
    /// offline.
    #[serde(rename = "friend_remove", alias = "remove_friend", alias = "unfriend")]
    FriendRemove {
        #[serde(alias = "target", alias = "player_name", alias = "friend")]
        player: String,
    },
    /// Ask which friends are online right now; the answer arrives as a
    /// [FriendsOnline] event.
    #[serde(
        rename = "friends_online",
        alias = "check_friends",
        alias = "list_friends"
    )]
    FriendsOnline,
    /// Drop copper into a performer's tip hat — the nearest one, or the
    /// named hat id.
    #[serde(rename = "tip_hat", alias = "tip")]
    TipHat {
        #[serde(default, alias = "target", alias = "id", alias = "hat_id")]
        hat: Option<u64>,
        #[serde(alias = "gold", alias = "copper", alias = "coins")]
        amount: i64,
    },
    /// Inn staff: fetch a dish from the kitchen and set it on the table in
    /// front of a seated guest. The driver walks the round trip.
    #[serde(rename = "serve", alias = "serve_meal", alias = "bring_food")]
    Serve {
        #[serde(alias = "target", alias = "guest", alias = "player_name")]
        player: String,
        #[serde(alias = "item", alias = "meal", alias = "food")]
        dish: String,
    },
    /// Wave off the trade window an NPC pushed onto our screen ("Not now"
    /// on the web client's offer toast).
    #[serde(
        rename = "decline_trade",
        alias = "wave_off_trade",
        alias = "refuse_trade"
    )]
    DeclineTrade,
    /// Say something to your party, wherever its members are.
    #[serde(rename = "party_say", alias = "party_chat")]
    PartySay {
        #[serde(alias = "text")]
        message: String,
    },
    /// Invite an online player to your family by name.
    #[serde(
        rename = "family_invite",
        alias = "invite_family",
        alias = "invite_to_family"
    )]
    FamilyInvite {
        #[serde(alias = "target", alias = "player_name", alias = "target_player")]
        player: String,
    },
    /// Accept a pending family invite — the oldest, or the named inviter's.
    #[serde(
        rename = "family_accept",
        alias = "accept_family",
        alias = "join_family"
    )]
    FamilyAccept {
        #[serde(default, alias = "target", alias = "player_name", alias = "inviter")]
        player: Option<String>,
    },
    /// Decline a pending family invite — the oldest, or the named inviter's.
    #[serde(rename = "family_decline", alias = "decline_family")]
    FamilyDecline {
        #[serde(default, alias = "target", alias = "player_name", alias = "inviter")]
        player: Option<String>,
    },
    /// Say something to every online member of your family.
    #[serde(rename = "family_say", alias = "family_chat")]
    FamilySay {
        #[serde(alias = "text")]
        message: String,
    },
    /// Head only: offer the head of another family to merge.
    #[serde(rename = "family_merge_propose", alias = "propose_family_merge")]
    FamilyMergePropose {
        #[serde(alias = "target", alias = "head_name", alias = "player")]
        head: String,
        keep_name: MergeKeep,
        keep_emblem: MergeKeep,
        keep_head: MergeKeep,
    },
    /// Head only: accept a pending merge offer — the oldest, or the named proposer's.
    #[serde(rename = "family_merge_accept", alias = "accept_family_merge")]
    FamilyMergeAccept {
        #[serde(default, alias = "target", alias = "player_name", alias = "proposer")]
        player: Option<String>,
    },
    #[serde(rename = "family_merge_decline", alias = "decline_family_merge")]
    FamilyMergeDecline {
        #[serde(default, alias = "target", alias = "player_name", alias = "proposer")]
        player: Option<String>,
    },
    /// Wear the family emblem on your cape, or your cape's own print.
    #[serde(rename = "family_cape_emblem", alias = "family_cape")]
    FamilyCapeEmblem { show: bool },
    /// Family chest acts walk up to the chest first: the named one, else the
    /// open one, else the nearest.
    #[serde(rename = "open_family_chest", alias = "open_family_storage")]
    OpenFamilyChest {
        #[serde(default, alias = "id", alias = "target")]
        chest_id: Option<i64>,
        sprint: Option<bool>,
    },
    #[serde(rename = "family_chest_deposit", alias = "deposit_family_chest")]
    FamilyChestDeposit {
        #[serde(default)]
        chest_id: Option<i64>,
        #[serde(alias = "item_def_id", alias = "item_id", alias = "name")]
        item: String,
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
        sprint: Option<bool>,
    },
    #[serde(rename = "family_chest_withdraw", alias = "withdraw_family_chest")]
    FamilyChestWithdraw {
        #[serde(default)]
        chest_id: Option<i64>,
        /// A chest item's id from the world state, or its name.
        #[serde(
            alias = "item_def_id",
            alias = "item_id",
            alias = "instance_id",
            alias = "name"
        )]
        item: PickupRef,
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
        sprint: Option<bool>,
    },
    #[serde(
        rename = "open_storage_chest",
        alias = "open_estate_chest",
        alias = "open_estate_storage",
        alias = "open_storage"
    )]
    OpenStorageChest {
        #[serde(default, alias = "id", alias = "target")]
        chest_id: Option<i64>,
        sprint: Option<bool>,
    },
    #[serde(
        rename = "storage_chest_deposit",
        alias = "deposit_storage_chest",
        alias = "estate_chest_deposit",
        alias = "deposit_estate_chest",
        alias = "deposit_storage"
    )]
    StorageChestDeposit {
        #[serde(default)]
        chest_id: Option<i64>,
        #[serde(alias = "item_def_id", alias = "item_id", alias = "name")]
        item: String,
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
        sprint: Option<bool>,
    },
    #[serde(
        rename = "storage_chest_withdraw",
        alias = "withdraw_storage_chest",
        alias = "estate_chest_withdraw",
        alias = "withdraw_estate_chest",
        alias = "withdraw_storage"
    )]
    StorageChestWithdraw {
        #[serde(default)]
        chest_id: Option<i64>,
        #[serde(
            alias = "item_def_id",
            alias = "item_id",
            alias = "instance_id",
            alias = "name"
        )]
        item: PickupRef,
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
        sprint: Option<bool>,
    },
    #[serde(rename = "dismount")]
    Dismount,
    /// Use an item from the bag: gear is equipped (or taken off if already
    /// worn), consumables are drunk, eaten or read. Mirrors the web quickslot.
    #[serde(rename = "use", alias = "use_item", alias = "equip", alias = "eat")]
    Use {
        #[serde(
            alias = "item_def_id",
            alias = "item_id",
            alias = "name",
            alias = "target"
        )]
        item: String,
        #[serde(default, alias = "destination", alias = "bookmark_id")]
        bookmark: Option<BookmarkRef>,
        /// The party member a summoning scroll calls, by name.
        #[serde(default, alias = "call", alias = "summon")]
        member: Option<String>,
    },
    #[serde(rename = "bookmark", alias = "save_bookmark")]
    Bookmark { name: String },
    #[serde(rename = "delete_bookmark", alias = "remove_bookmark")]
    DeleteBookmark {
        #[serde(alias = "bookmark", alias = "id", alias = "target")]
        name: BookmarkRef,
    },
    /// Pay the blesser beside us to bless plain teleport scrolls.
    #[serde(rename = "bless_scrolls", alias = "bless")]
    BlessScrolls {
        #[serde(default, alias = "amount", alias = "count", alias = "quantity")]
        qty: Option<u32>,
    },
    #[serde(rename = "open_bundle")]
    OpenBundle {
        #[serde(alias = "target", alias = "id")]
        bundle_id: u64,
        sprint: Option<bool>,
    },
    #[serde(rename = "take_from_bundle")]
    TakeFromBundle {
        #[serde(alias = "target", alias = "id")]
        bundle_id: u64,
        version: u64,
        items: Option<Vec<onlinerpg_shared::messages::BagLineItem>>,
        #[serde(default)]
        all: bool,
    },
    /// Walk to an item on the ground and pick it up into the bag. Mirrors
    /// the web client's click-to-pick-up. `item` is the instance id shown
    /// in the world state, or an item name (nearest match).
    #[serde(rename = "pickup", alias = "pick_up", alias = "loot", alias = "take")]
    Pickup {
        #[serde(
            alias = "item_def_id",
            alias = "item_id",
            alias = "instance_id",
            alias = "id",
            alias = "name",
            alias = "target"
        )]
        item: PickupRef,
        sprint: Option<bool>,
    },
    /// Sell one or more units of a bag item to a nearby merchant, walking up
    /// to them first. The server owns pricing, proximity and wallet checks.
    #[serde(rename = "sell", alias = "sell_item")]
    Sell {
        #[serde(alias = "item_def_id", alias = "item_id", alias = "name")]
        item: String,
        #[serde(
            default,
            alias = "npc",
            alias = "to",
            alias = "merchant_name",
            alias = "target"
        )]
        merchant: Option<String>,
        /// How many units to sell: a positive count, or "all". Defaults to 1
        /// when omitted.
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
        sprint: Option<bool>,
    },
    /// Buy one catalog item from a nearby merchant, walking up to them
    /// first. The server owns catalog, pricing and gold checks.
    #[serde(rename = "buy", alias = "buy_item", alias = "purchase")]
    Buy {
        #[serde(alias = "item_def_id", alias = "item_id", alias = "name")]
        item: String,
        #[serde(
            default,
            alias = "npc",
            alias = "from",
            alias = "merchant_name",
            alias = "target"
        )]
        merchant: Option<String>,
        sprint: Option<bool>,
    },
    /// Drop one or more units of a bag item on the ground where you stand.
    /// Stricter than the web client: worn gear must be taken off first.
    #[serde(rename = "drop", alias = "drop_item", alias = "discard")]
    Drop {
        #[serde(
            alias = "item_def_id",
            alias = "item_id",
            alias = "name",
            alias = "target"
        )]
        item: String,
        /// How many units to drop: a positive count, or "all". Defaults to 1
        /// when omitted.
        #[serde(default, alias = "amount", alias = "count")]
        qty: Option<Qty>,
    },
    /// Repurchase an item sold to this merchant this session, at the exact
    /// payout price. The server owns the entry list and gold checks.
    #[serde(rename = "buyback", alias = "buy_back", alias = "repurchase")]
    Buyback {
        #[serde(alias = "item_def_id", alias = "item_id", alias = "name")]
        item: String,
        #[serde(
            default,
            alias = "npc",
            alias = "from",
            alias = "merchant_name",
            alias = "target"
        )]
        merchant: Option<String>,
        sprint: Option<bool>,
    },
    /// Smash a breakable dungeon prop (barrel/crate) on the current floor,
    /// walking up to it first. The server validates floor and proximity.
    #[serde(rename = "break_prop", alias = "smash", alias = "break")]
    BreakProp {
        #[serde(alias = "id", alias = "prop", alias = "target")]
        prop_id: u32,
        sprint: Option<bool>,
    },
    /// Notice board acts walk up to the board first; the server checks reach.
    /// A village board is named by `board_id`, a family board by `family_board_id`.
    #[serde(rename = "open_board")]
    OpenBoard {
        board_id: Option<u32>,
        family_board_id: Option<i64>,
        sprint: Option<bool>,
    },
    #[serde(rename = "read_post")]
    ReadPost {
        board_id: Option<u32>,
        family_board_id: Option<i64>,
        post_id: i64,
        sprint: Option<bool>,
    },
    #[serde(rename = "write_post")]
    WritePost {
        board_id: Option<u32>,
        family_board_id: Option<i64>,
        title: String,
        body: String,
        sprint: Option<bool>,
    },
    #[serde(rename = "comment_post")]
    CommentPost {
        board_id: Option<u32>,
        family_board_id: Option<i64>,
        post_id: i64,
        body: String,
        sprint: Option<bool>,
    },
    #[serde(rename = "remove_post")]
    RemovePost {
        board_id: Option<u32>,
        family_board_id: Option<i64>,
        post_id: i64,
        sprint: Option<bool>,
    },
    /// Mail acts walk to the nearest mailbox first; every mailbox holds the same letters.
    #[serde(rename = "open_mailbox")]
    OpenMailbox { sprint: Option<bool> },
    #[serde(rename = "read_letter")]
    ReadLetter {
        #[serde(alias = "id")]
        letter_id: i64,
        sprint: Option<bool>,
    },
    #[serde(rename = "send_letter")]
    SendLetter {
        #[serde(alias = "to", alias = "target")]
        recipient: String,
        #[serde(alias = "text", alias = "message")]
        body: String,
        sprint: Option<bool>,
    },
    #[serde(rename = "delete_letter")]
    DeleteLetter {
        #[serde(alias = "id")]
        letter_id: i64,
        sprint: Option<bool>,
    },
    /// Open a chest standing in the agent's own room: the nearest one, or the
    /// great chest when `chest` asks for it. The server validates floor,
    /// proximity, prop kind, boss state and the per-player cooldown, and
    /// answers with loot or a rejection explaining why.
    #[serde(rename = "open_chest", alias = "open_dungeon_chest")]
    OpenChest {
        #[serde(default, alias = "target", alias = "which", alias = "name")]
        chest: Option<String>,
        sprint: Option<bool>,
    },
    /// Reroll starting stats. Only meaningful during character creation,
    /// where it is the agent's version of the web client's reroll button.
    #[serde(rename = "reroll", alias = "reroll_stats", alias = "roll_again")]
    Reroll,
    #[serde(rename = "wait", alias = "idle", alias = "observe", alias = "none")]
    Wait,
}

/// Which family a merge term keeps, from the proposer's side.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(in crate::driver) enum MergeKeep {
    #[serde(rename = "ours", alias = "mine", alias = "proposer")]
    Ours,
    #[serde(rename = "theirs", alias = "target")]
    Theirs,
}

impl MergeKeep {
    pub(in crate::driver) fn side(self) -> onlinerpg_shared::family::MergeSide {
        match self {
            Self::Ours => onlinerpg_shared::family::MergeSide::Proposer,
            Self::Theirs => onlinerpg_shared::family::MergeSide::Target,
        }
    }
}

#[derive(Debug, Deserialize)]
pub(in crate::driver) struct FenceEditArgs {
    pub x: i32,
    pub z: i32,
    #[serde(alias = "direction", alias = "dir")]
    pub axis: String,
    #[serde(default)]
    pub count: Option<u32>,
    #[serde(default)]
    pub end_x: Option<i32>,
    #[serde(default)]
    pub end_z: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub(in crate::driver) struct PaintLandscapeArgs {
    #[serde(alias = "layer", alias = "slot")]
    pub palette: PaletteRef,
    pub x: f32,
    pub z: f32,
    #[serde(default)]
    pub end_x: Option<f32>,
    #[serde(default)]
    pub end_z: Option<f32>,
    #[serde(default)]
    pub radius: Option<f32>,
    #[serde(default)]
    pub strength: Option<u8>,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(in crate::driver) enum PaletteRef {
    Slot(u8),
    Name(String),
}

const LANDSCAPING_PALETTES: [(&str, &[&str]); 9] = [
    (
        "grass",
        &[
            "meadow_grass",
            "meadow",
            "default",
            "rocky_terrain",
            "풀",
            "잔디",
        ],
    ),
    ("sand", &["sandy_gravel", "모래"]),
    (
        "red_soil",
        &[
            "red_laterite",
            "red_laterite_soil_stones",
            "붉은흙",
            "붉은_흙",
        ],
    ),
    ("snow", &["눈"]),
    ("gravel", &["gravel_road", "자갈"]),
    ("dirt", &["rocky_trail", "trail", "흙", "흙길"]),
    (
        "pebbles",
        &["river_pebbles", "ganges_river_pebbles", "조약돌"],
    ),
    ("stone_path", &["stone_pathway", "돌길"]),
    ("paving", &["patterned_paving", "포장돌", "바닥돌"]),
];

pub(in crate::driver) fn landscaping_palette_name(slot: u8) -> &'static str {
    LANDSCAPING_PALETTES
        .get(usize::from(slot))
        .map_or("unknown", |(name, _)| *name)
}

pub(in crate::driver) fn resolve_landscaping_palette(palette: &PaletteRef) -> Option<u8> {
    let max_slot = LANDSCAPING_PALETTES.len() as u8;
    match palette {
        PaletteRef::Slot(slot) => (*slot < max_slot).then_some(*slot),
        PaletteRef::Name(raw) => {
            let trimmed = raw.trim();
            if let Ok(slot) = trimmed.parse::<u8>() {
                return (slot < max_slot).then_some(slot);
            }
            let norm: std::borrow::Cow<'_, str> = if trimmed
                .bytes()
                .any(|b| b.is_ascii_uppercase() || b == b'-' || b.is_ascii_whitespace())
            {
                let mut out = String::with_capacity(trimmed.len());
                let mut prev_sep = false;
                for ch in trimmed.chars() {
                    if ch.is_whitespace() || ch == '-' {
                        if !out.is_empty() && !prev_sep {
                            out.push('_');
                            prev_sep = true;
                        }
                    } else {
                        for lc in ch.to_lowercase() {
                            out.push(lc);
                        }
                        prev_sep = false;
                    }
                }
                if out.ends_with('_') {
                    out.pop();
                }
                std::borrow::Cow::Owned(out)
            } else {
                std::borrow::Cow::Borrowed(trimmed)
            };
            if let Some(slot) = onlinerpg_shared::landscaping::palette_for_item(&norm) {
                return Some(slot);
            }
            let key = norm.strip_prefix("landscaping_palette_").unwrap_or(&norm);
            LANDSCAPING_PALETTES
                .iter()
                .position(|(name, aliases)| *name == key || aliases.contains(&key))
                .map(|idx| idx as u8)
        }
    }
}

/// How a sell/drop action names an amount: an explicit count, or the
/// literal "all" of whatever is currently owned — resolved against the live
/// bag at dispatch time (`Self::resolve`), not fixed when the LLM composed
/// the action.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub(in crate::driver) enum Qty {
    Count(u32),
    Named(String),
}

impl Qty {
    /// The concrete count this resolves to given `available` units actually
    /// owned, or `None` if it isn't a positive count or the word "all".
    pub(in crate::driver) fn resolve(&self, available: u32) -> Option<u32> {
        match self {
            Self::Count(n) if *n > 0 => Some(*n),
            Self::Named(s) if s.trim().eq_ignore_ascii_case("all") => Some(available),
            _ => None,
        }
    }
}

/// How a pickup names its target: the instance id from the world state
/// ("[id 6043]"), or an item name resolved to the nearest match. LLMs send
/// either, and the id may arrive as a number or a numeric string.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub(in crate::driver) enum PickupRef {
    Id(u64),
    Name(String),
}

impl PickupRef {
    /// The instance id the agent meant, however it was spelled.
    pub(in crate::driver) fn as_id(&self) -> Option<u64> {
        match self {
            Self::Id(id) => Some(*id),
            Self::Name(name) => name.trim().parse().ok(),
        }
    }
}

impl std::fmt::Display for PickupRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Id(id) => write!(f, "id {id}"),
            Self::Name(name) => f.write_str(name),
        }
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(untagged)]
pub(in crate::driver) enum BookmarkRef {
    Number(usize),
    Name(String),
}

impl std::fmt::Display for BookmarkRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Number(n) => write!(f, "#{n}"),
            Self::Name(name) => f.write_str(name),
        }
    }
}
