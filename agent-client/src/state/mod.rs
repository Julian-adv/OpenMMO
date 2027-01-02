use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// Turns a merchant spends at the price meeting, the last one closing it.
pub const MEETING_TURNS: u32 = 5;

impl Drop for SharedState {
    fn drop(&mut self) {
        if let Some(reaction) = self.fishing_reaction.take() {
            reaction.abort();
        }
        if let Some(id) = self.self_player_id {
            if let Ok(mut world) = self.world_cache.write() {
                world.remove_fence_view(id);
                world.remove_estate_chest_view(id);
                world.remove_house_view(id);
                world.remove_dungeon_view(id);
            }
        }
    }
}

pub(crate) struct OpenBundle {
    pub id: u64,
    pub version: u64,
    pub items: Vec<onlinerpg_shared::inventory::BundleSlot>,
}

impl SharedState {
    pub fn enter_meeting(&mut self, host: bool) {
        self.meeting_turns = Some(0);
        self.meeting_host = host;
    }

    /// Still talking: before the closing turn.
    pub fn in_meeting_scene(&self) -> bool {
        self.meeting_turns.is_some_and(|t| t + 1 < MEETING_TURNS)
    }

    /// Scene played out; the meeting entry stops resolving.
    pub fn meeting_done(&self) -> bool {
        self.meeting_turns.is_some_and(|t| t >= MEETING_TURNS)
    }

    /// Counts an LLM turn at the meeting; true when this turn must close it.
    pub fn meeting_turn(&mut self) -> bool {
        let Some(t) = self.meeting_turns.as_mut() else {
            return false;
        };
        *t += 1;
        *t + 1 == MEETING_TURNS
    }
}

use crate::dungeon::Dungeon;
use onlinerpg_shared::ability::AbilityId;
use onlinerpg_shared::dungeon::{
    cell_center, dungeon_cache_key, passability_floor_for_level, path_max_nodes, set_floor_cells,
    world_to_cell, StairShaft,
};
use onlinerpg_shared::furniture::{self, FurniturePlacement};
use onlinerpg_shared::housing::{HouseData, WallDirection};
use onlinerpg_shared::inventory::GroundItem;
use onlinerpg_shared::pathfinding::{self, PassabilityCache, PathResult};
use onlinerpg_shared::Position;
use onlinerpg_shared::{
    Character, ClientMessage, Monster, MonsterState, Player, PlayerId, ServerMessage,
};
use onlinerpg_terrain::height::HeightSampler;
use rand::Rng;
use std::sync::Arc;
use tokio::sync::{mpsc, Notify};

pub(crate) use onlinerpg_shared::messages::MUSIC_EMOTE;

pub(crate) const DEFAULT_ATTACK_COOLDOWN: std::time::Duration =
    std::time::Duration::from_millis(1533);
pub(crate) const FISHING_RECAST_DELAY: std::time::Duration = std::time::Duration::from_secs(5);
pub(crate) const FISHING_CAST_ACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const TELEPORT_ACK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
pub(crate) const FISHING_ERROR_RETRY_DELAY: std::time::Duration =
    std::time::Duration::from_secs(30);

const MAX_EVENTS: usize = 200;
/// Separate caps for previous context and newly heard conversation.
const MAX_CHAT_HISTORY: usize = 30;
/// How many of our own recent song titles the world state lists, so a bard
/// can favor tunes it has not played lately.
const MAX_RECENT_SONGS: usize = 8;
const MAX_SICKBED_GUESTS: usize = 8;
const MAX_RECENT_SEATINGS: usize = 8;
/// The one furniture type the object catalog marks `interaction: "sit"`.
/// Emotes ride the same interaction field, hence the exact match.
pub(crate) const SIT_OBJECT_TYPE: &str = onlinerpg_shared::meal::CHAIR;

pub(crate) fn seated_chair(player: &Player) -> Option<u32> {
    player
        .object_id
        .filter(|_| player.object_type.as_deref() == Some(SIT_OBJECT_TYPE))
}

/// A chair or bed: where a served plate can reach its guest.
pub(crate) fn is_seat_type(object_type: &str) -> bool {
    object_type == SIT_OBJECT_TYPE || onlinerpg_shared::schedule::is_bed_type(object_type)
}
/// Accumulated favor a player can hold with this NPC, in either direction.
const FAVOR_MIN: i32 = -5;
const FAVOR_MAX: i32 = 5;
/// Favor at which a player counts as a regular: resident traders bring up
/// their wishlist, and keepsake offers, only around such players —
/// strangers get small talk, not personal business.
const TRADE_FAVOR_THRESHOLD: i32 = 3;

struct ActiveAutoAttack {
    monster_id: String,
    request_id: u32,
}

#[derive(Debug)]
pub(crate) struct AutoAttackStop {
    pub monster_id: String,
    pub reason: Option<onlinerpg_shared::AttackRejectReason>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct BedGuest {
    pub player_id: PlayerId,
    pub name: String,
    pub bed_id: u32,
}

pub(crate) struct PendingSoup {
    pub player_id: PlayerId,
    pub bed_id: u32,
    pub dish: &'static str,
    pub confirmed: tokio::sync::oneshot::Sender<()>,
}

/// Dishes for one guest on one kitchen trip.
#[derive(Debug, Clone)]
pub struct ServeRequest {
    pub order_id: Option<u64>,
    pub guest_id: PlayerId,
    pub guest_name: String,
    pub chair_object_id: u32,
    pub dishes: Vec<String>,
}

#[derive(Debug)]
pub struct PendingLine {
    seated_speaker: Option<PlayerId>,
    text: String,
    deadline: Option<tokio::time::Instant>,
}

impl std::ops::Deref for PendingLine {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

/// Push onto a capped ring: the oldest entry falls off past `cap`.
fn push_capped<T>(q: &mut VecDeque<T>, item: T, cap: usize) {
    q.push_back(item);
    if q.len() > cap {
        q.pop_front();
    }
}
/// How far we may drift before our own performance counts as abandoned.
const MUSIC_STAY_PUT_RADIUS: f32 = 1.5;
/// Quiet spell between our own songs, so a busker is not one unbroken stream.
/// The web client's playlist rests 0-60s between tracks; this is the same
/// idea with a floor under it, since a performance is something people watch.
const MUSIC_REST_MIN_SECS: u64 = 15;
const MUSIC_REST_MAX_SECS: u64 = 45;
/// How close to us an item has to land to be a tip for the music — forgiving,
/// since a shy listener tosses their coins from the edge of the crowd.
const TIP_RADIUS: f32 = 6.0;
/// Cap on tips noticed per song, so a floor strewn with junk — dropped by
/// someone bored or malicious — can't grow the prompt without bound.
const MAX_TIPS_PER_SONG: usize = 5;
/// Distance threshold for "player appeared nearby" agent events (in game units).
/// How many ground items the world state lists before summarising the rest.
const MAX_LISTED_GROUND_ITEMS: usize = 10;
/// Real-time cooldown on the wishlist prompt section after the NPC buys
/// a wishlist item (see `trade_satiated_until`).
const WISHLIST_TRADE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(30 * 60);
/// How long trade pushes (open_trade/offer_deal) at a player stay blocked
/// after they wave off our trade window (`TradeDeclined`).
const TRADE_DECLINE_COOLDOWN: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// Cap on remembered party invites, matching the web client's toast queue.
const MAX_PENDING_PARTY_INVITES: usize = 3;
/// Same cap for friend requests. The server caps them per requester, not per
/// target, so without this any number of strangers can grow the prompt.
const MAX_PENDING_FRIEND_REQUESTS: usize = 3;
/// How long an NPC-pushed trade window stays answerable, mirroring the web
/// client's offer toast (`OFFER_TTL_MS` in `TradeOfferToast.svelte`). Both
/// wave the offer off once it lapses.
const TRADE_OFFER_TTL: std::time::Duration = std::time::Duration::from_secs(30);
/// From the shared crate so the server's invite TTL and the agent's pruning
/// are guaranteed equal.
use onlinerpg_shared::messages::{PARTY_INVITE_TTL, PARTY_SUMMON_TTL};
/// NPC sight distance for deciding which nearby human and monster activity
/// matters. Re-exported from the shared crate so the server's event-delivery
/// radius and the agent's perception radius are guaranteed equal.
pub(crate) use onlinerpg_shared::EVENT_DELIVERY_RADIUS;

pub(crate) const SMALL_TALK_RADIUS: f32 = 10.0;

/// Eight-way compass word for an offset from the player. North is -z, east
/// is +x; the diagonal band covers ±22.5° around each diagonal.
fn compass(dx: f32, dz: f32) -> &'static str {
    let ns = if dz < 0.0 { "north" } else { "south" };
    let ew = if dx < 0.0 { "west" } else { "east" };
    let (adx, adz) = (dx.abs(), dz.abs());
    // tan(67.5°) ≈ 2.414: beyond that the offset reads as a straight
    // cardinal, inside it as a diagonal.
    if adz > 2.414 * adx {
        ns
    } else if adx > 2.414 * adz {
        ew
    } else {
        match (dz < 0.0, dx < 0.0) {
            (true, false) => "northeast",
            (true, true) => "northwest",
            (false, false) => "southeast",
            (false, true) => "southwest",
        }
    }
}

mod commands;
mod dungeon;
mod events;
mod family;
mod family_chest;
mod fishing;
pub(crate) use family_chest::EstateChestKind;
mod inventory;
mod landmarks;
mod mail;
pub use mail::refusal_text as mail_refusal_text;
mod movement;
pub(crate) use movement::walkable_near;
mod music;
mod notice_board;
pub use notice_board::refusal_text as notice_board_refusal_text;
pub(crate) use notice_board::BOARD_SIGHT_M;
mod pawnshop;
mod perception;
mod player_trade;
mod skill_info;
mod social;
mod stall;
mod terrain_summary;
#[cfg(test)]
pub(crate) mod tests;
mod world_cache;
mod world_state;

pub use commands::{ActionProgress, AttackHitWatchGuard};
pub use events::EventUrgency;
pub use family::{merge_outcome, PendingFamilyInvite, PendingFamilyMerge};
pub use inventory::{Carried, CarriedBagCopies, SkippedBagUnits};
pub use movement::{MoveTarget, MoveTargetError};
pub(crate) use player_trade::{PlayerTradePrice, PlayerTradeTerms};
pub use social::{PendingFriendRequest, PendingPartyInvite, PendingPartySummon, PushedTrade};
pub use world_cache::WorldCache;
pub(crate) use world_state::{buff_ability, hp_text, storey_name, FLOOR_ZERO_HINT};

/// Shared state between WebSocket reader and Claude driver tasks.
/// Our own `/play_music` performance in flight. We have no audio to end it
/// for us, so the track's length from the registry is the clock, and walking
/// off the starting spot abandons it — as it does for a human player.
struct SelfPerformance {
    ends_at: std::time::Instant,
    from: Position,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct RespawnOptions {
    pub estate: bool,
    pub family_seat: bool,
    pub nearby: Option<onlinerpg_shared::respawn::NearbyShelter>,
    pub estate_maid: bool,
    pub family_seat_maid: bool,
    pub nearby_maid: bool,
}

/// Verses going out one `/recite` at a time. `until` starts as a short
/// grace (the recite lands before the song does) and follows the song's
/// clock once one is playing.
pub struct Recital {
    lines: Vec<String>,
    /// Verses sent so far: picks the next line, and the first time through
    /// (`sent < lines.len()`) goes to the chat log.
    sent: usize,
    next_at: std::time::Instant,
    until: std::time::Instant,
}

/// Whether a watch has called its recruits out, and then home.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum WatchCall {
    NotOut,
    Out,
    Home,
}

#[derive(Debug, Clone)]
pub(crate) struct PickupOutcome {
    pub instance_id: u64,
    pub taken: u32,
    pub remaining: u32,
}

pub const WATCH_MARKER_TTL: std::time::Duration = std::time::Duration::from_secs(120);
pub const RECENT_MONSTER_TTL: std::time::Duration = std::time::Duration::from_secs(60);
const MAX_RECENT_MONSTERS: usize = 64;
pub const DEFAULT_CAMERA_YAW: f32 = -std::f32::consts::FRAC_PI_4;

#[derive(Debug, Clone, Copy)]
struct RecentMonster {
    position: Position,
    floor_level: i8,
    seen_at: tokio::time::Instant,
}

impl RecentMonster {
    fn is_fresh(&self, now: tokio::time::Instant) -> bool {
        now.saturating_duration_since(self.seen_at) < RECENT_MONSTER_TTL
    }

    fn is_active(&self, floor_level: i8) -> bool {
        self.floor_level == floor_level && self.seen_at.elapsed() < RECENT_MONSTER_TTL
    }
}

const COMPASS_16: [&str; 16] = [
    "N", "NNE", "NE", "ENE", "E", "ESE", "SE", "SSE", "S", "SSW", "SW", "WSW", "W", "WNW", "NW",
    "NNW",
];

fn compass_16_index(bearing_deg: f32) -> usize {
    ((bearing_deg + 11.25) / 22.5).floor() as usize % 16
}

#[derive(Debug, Clone)]
pub struct ActiveMonsterSkill {
    pub cast_id: u64,
    pub monster_id: String,
    pub monster_type: String,
    pub skill: onlinerpg_shared::monster_ai::MonsterSkillId,
    pub origin: Position,
    pub floor_level: i8,
    pub rotation: f32,
    pub range: f32,
    pub spots: Vec<Position>,
    pub spot_radius: f32,
    pub strike_at: tokio::time::Instant,
}

impl ActiveMonsterSkill {
    pub const SETTLE_MARGIN: std::time::Duration = std::time::Duration::from_millis(250);

    pub fn settle_at(&self) -> tokio::time::Instant {
        self.strike_at + Self::SETTLE_MARGIN
    }
}

#[derive(Debug, Clone, Copy)]
pub struct WatchMarker {
    pub x: f32,
    pub z: f32,
    pub floor_level: i8,
    pub placed_at: tokio::time::Instant,
}

fn format_marker_floor(floor_level: i8) -> String {
    if floor_level < 0 {
        format!(
            "floor {floor_level} (dungeon depth {})",
            floor_level.unsigned_abs()
        )
    } else if floor_level > 0 {
        format!("floor {floor_level} (storey {floor_level})")
    } else {
        "floor 0".to_string()
    }
}

pub struct SharedState {
    pub(crate) open_bundle: Option<OpenBundle>,
    pub(crate) bundle_replies: u64,
    pub characters: Vec<Character>,
    pub in_game: bool,
    /// Our own player ID (set on JoinSuccess)
    pub self_player_id: Option<PlayerId>,
    /// Our own player state (updated from JoinSuccess, GameState, health updates, etc.)
    pub self_player: Option<Player>,
    pub self_is_admin: bool,
    /// Our own gold in the smallest unit (from GoldUpdate). NPC traders'
    /// wallets are real server-side gold (economy phase 3).
    pub self_gold: Option<i64>,
    pub self_mana: Option<(u32, u32)>,
    /// Primal Roar's shield from `TempHealthUpdate`.
    pub self_temp_health: u32,
    /// Earned title ids (doc/TITLES.md); the shown one rides `self_player.title`.
    pub self_titles: Vec<String>,
    /// Our kills toward a dungeon's title, by entrance id.
    pub dungeon_kills: HashMap<String, u32>,
    pub bookmarks: Vec<onlinerpg_shared::bookmark::Bookmark>,
    pub bookmarks_synced: bool,
    /// Our own hunger (satiation, band) from `HungerUpdate`; stays None for
    /// exempt NPCs.
    pub self_hunger: Option<(u32, onlinerpg_shared::hunger::HungerState)>,
    /// STR with the shown title's bonus, from `EffectiveStatsUpdated`.
    pub self_str: Option<u8>,
    /// Hunger's carry-limit multiplier from `HungerUpdate`.
    pub self_carry_mult: f32,
    /// What we dropped at our feet mid-cast: a catch too heavy for the bag.
    slipped_award: Option<String>,
    /// A catch slipped to the ground since the bag was last unloaded.
    pub catch_slipped: bool,
    /// Our own active debuff ids from `DebuffUpdate` (doc/DEBUFF.md).
    pub self_debuffs: Vec<String>,
    /// Burning campfires in our AOI, for the grill-your-catch decision.
    pub campfires: HashMap<u64, onlinerpg_shared::hunger::Campfire>,
    /// Laid-out stalls in our AOI, so a merchant knows its own is out.
    pub stalls: HashMap<u64, onlinerpg_shared::stall::Stall>,
    pub open_stall: Option<stall::StallPanel>,
    facilities: notice_board::Facilities,
    pub open_notice_board: Option<notice_board::NoticeBoardPanel>,
    pub open_mailbox: Option<mail::MailboxPanel>,
    /// Boards whose last peek showed an expired paper, for the registrar's notice round.
    pub boards_with_expired_notices: HashSet<u32>,
    /// Our own bag (from InventoryState/InventoryUpdated), so a trading
    /// NPC knows what it carries.
    pub self_bag: Vec<onlinerpg_shared::inventory::ItemInstance>,
    /// What we are wearing, so `use` knows whether to equip or take off.
    pub self_equipped:
        HashMap<onlinerpg_shared::inventory::EquipSlot, onlinerpg_shared::inventory::ItemInstance>,
    /// Until when the wishlist prompt section stays suppressed after a
    /// successful purchase — a satisfied shopper stops shopping for a
    /// while even if other wishes remain.
    pub trade_satiated_until: Option<std::time::Instant>,
    /// True while at least one player has our trade window open (server
    /// `TradeBusy`). We stay put and keep serving them — the LLM's movement
    /// actions are suppressed — until the trade ends.
    pub trade_busy: bool,
    player_trade: player_trade::PlayerTradeAutomation,
    /// Until when trade pushes at each player stay blocked after they waved
    /// off our trade window (`TradeDeclined` → `TRADE_DECLINE_COOLDOWN`).
    trade_declined_until: HashMap<PlayerId, std::time::Instant>,
    /// True between our own FishingCasted and FishingEnded. Suppresses LLM
    /// movement (like `trade_busy`) and adds a stay-put prompt line;
    /// `stop_fishing` stays the deliberate exit.
    pub self_fishing: bool,
    /// Waypoints behind us on the current lap; a lap broken off by a fight resumes there.
    pub patrol_reached: usize,
    /// The lap id of the patrol under way.
    pub patrol_lap_id: i64,
    pub patrol_call: WatchCall,
    /// The watch has walked its last lap and gone to wait out the entry.
    pub patrol_stood_down: bool,
    /// Answers to `PatrolRollCall`, and the recruits the latest one found missing.
    pub patrol_roll_calls: u64,
    pub patrol_missing: Vec<String>,
    /// Recruits back within the wait, and those back after losing roll calls.
    pub patrol_rejoined: Vec<String>,
    pub patrol_late: Vec<String>,
    /// Sergeant of the watch the guard captain last offered us.
    pub watch_offered: Option<String>,
    pub maid_offers: Vec<i64>,
    pub maid_roster: Vec<(i64, String)>,
    pub maid_contract: Option<i64>,
    pub mercenary_offers: Vec<i64>,
    pub mercenary_roster: Vec<(i64, String)>,
    pub mercenary_contract: Option<i64>,
    pub respawn_options: Option<RespawnOptions>,
    pub respawn_options_replies: u64,
    pub(crate) respawn_options_requested: bool,
    pub ability_replies: u64,
    /// The fence the last scout found, and how many scouts were answered.
    pub patrol_target: Option<onlinerpg_shared::Position>,
    pub patrol_scouts: u64,
    /// Answers to `PatrolShovel`, and whether the latest one cleared snow.
    pub patrol_shovels: u64,
    pub patrol_shovelled: bool,
    /// Stretches shovelled since the guard last heard about it.
    pub patrol_snow_bouts: u32,
    /// Break-outs answered, whether the last one freed us, and walks blocked
    /// in a row since anything last worked.
    pub patrol_breakouts: u64,
    pub patrol_broke_out: bool,
    pub patrol_blocked: u32,
    /// Keeps the weapon out while a fence is struck; lapses if the lap is cut short.
    pub patrol_strike_until: Option<tokio::time::Instant>,
    /// Pending cast acknowledgement or a pause between attempts.
    fishing_retry_at: Option<tokio::time::Instant>,
    /// A recital began this turn; the driver takes it to move tonight's
    /// tale along.
    pub recited_this_turn: bool,
    /// Last stance the fight reflex committed to, so each `FishingFight` beat
    /// only reacts on change.
    fishing_stance: Option<onlinerpg_shared::fishing::FishingAction>,
    /// The in-flight reaction; one answer at a time, so beats arriving while
    /// it runs are missed exactly as a person misses them.
    fishing_reaction: Option<tokio::task::JoinHandle<()>>,
    /// Unanswered party invites, oldest first (capped; a flood can't swap
    /// the invite out from under an in-flight `party_accept`). Expired
    /// invites are pruned on mutation and skipped on read, so a dead invite
    /// stops prompting the model.
    pub pending_party_invites: Vec<PendingPartyInvite>,
    /// Unanswered summons, same queue discipline as invites.
    pub pending_party_summons: Vec<PendingPartySummon>,
    /// Unanswered friend requests, same queue discipline as invites.
    pub pending_friend_requests: Vec<PendingFriendRequest>,
    /// Friend roster from `FriendList`, re-sent by the server on any change.
    /// Maps the character ids in `FriendsOnline` back to names.
    pub friends: Vec<onlinerpg_shared::messages::FriendEntry>,
    /// Tip hats in our AOI, so the agent can drop coins in one.
    pub tip_hats: HashMap<u64, onlinerpg_shared::tip_hat::TipHat>,
    /// Served plates in our AOI: ours to eat when seated, or to clear.
    pub meals: HashMap<u64, onlinerpg_shared::meal::Meal>,
    /// `serve` actions waiting for the driver's kitchen round trip — a meal
    /// and a drink ordered together ride one trip.
    pub pending_serve: Vec<ServeRequest>,
    /// An NPC-pushed trade window not yet acted on (`ShopState` arrives
    /// unrequested — the agent never sends `OpenShop`). `decline_trade`
    /// answers it, buying or selling clears it, and an untouched one lapses
    /// after `TRADE_OFFER_TTL` so a new offer still reads as new.
    pub pushed_trade: Option<PushedTrade>,
    /// Current party roster from `PartyState`; empty = not in a party.
    pub party_members: Vec<onlinerpg_shared::messages::PartyMember>,
    pub party_leader: Option<PlayerId>,
    /// Our family from `FamilyState`; `None` outside one.
    pub family: Option<onlinerpg_shared::family::FamilyInfo>,
    /// Unanswered family invites, same queue discipline as party invites.
    pub pending_family_invites: Vec<PendingFamilyInvite>,
    /// Unanswered merge offers (heads only), one per proposer.
    pub pending_family_merges: Vec<PendingFamilyMerge>,
    pub open_family_chest: Option<family_chest::FamilyChestPanel>,
    pub(crate) last_estate_chest_kind: Option<EstateChestKind>,
    /// Counts chest contents received, so a transfer can wait for its refresh.
    pub family_chest_updates: u64,
    /// Counts every chest answer, refusals included, so an open can wait for it.
    pub family_chest_replies: u64,
    /// Known nearby players
    pub nearby_players: HashMap<PlayerId, Player>,
    /// Per-merchant list of units we sold this session, repurchasable at the
    /// recorded payout (fed by BuybackUpdated/ShopState).
    pub merchant_buyback: HashMap<PlayerId, Vec<onlinerpg_shared::messages::BuybackEntry>>,
    /// Known nearby monsters
    pub nearby_monsters: HashMap<String, Monster>,
    /// Items lying on the ground, keyed by instance id (from the join
    /// snapshot plus GroundItemSpawned/Appeared/Removed).
    ground_items: HashMap<u64, GroundItem>,
    /// From `NpcConfig::always_sprint`; the hunger gate still applies —
    /// see [`Self::sprint_allowed`].
    pub always_sprint: bool,
    /// Whether this agent busks, from `NpcConfig::plays_music` — the same
    /// gate that put the songbook and tip rules into its prompt, so it is
    /// never instructed about tips it will not receive.
    pub plays_music: bool,
    /// Def ids this NPC could offer as keepsakes (`NpcRow::
    /// offerable_keepsake_ids`) — what `take_up_instrument` keeps out of
    /// its hands, since an offer only reaches items in the bag.
    pub keepsake_ids: Vec<String>,
    events: Vec<(Option<tokio::time::Instant>, ServerMessage)>,
    /// Previously consumed conversation context.
    chat_history: VecDeque<String>,
    pending_chat: VecDeque<PendingLine>,
    seated_speakers: HashSet<PlayerId>,
    pub queued_llm_priority: Option<crate::llm_scheduler::RequestPriority>,
    /// Titles of our own recent performances, oldest first (`MAX_RECENT_SONGS`).
    recent_songs: VecDeque<String>,
    /// Accumulated per-player favor, keyed by canonical display name. Fed by
    /// the LLM's `favor` response field, clamped to FAVOR_MIN..=FAVOR_MAX,
    /// persisted to the NPC's favor file. Gates keepsake offers structurally.
    pub favor: BTreeMap<String, i32>,
    /// Latest position per monster -- deduplicates high-frequency MonsterMoved events
    latest_monster_moves: HashMap<String, ServerMessage>,
    /// Latest position per player -- deduplicates high-frequency PlayerMoved events
    latest_player_moves: HashMap<PlayerId, ServerMessage>,
    sickbed_guests: VecDeque<BedGuest>,
    pub(crate) estate_cot_guests: VecDeque<BedGuest>,
    pub(crate) awaiting_soup: Option<PendingSoup>,
    /// The estate post of a hired official maid; replaces her schedule.
    pub maid_posting: Option<onlinerpg_shared::maid::MaidPosting>,
    /// Active assignment of a hired official mercenary; replaces office schedule.
    pub mercenary_posting: Option<onlinerpg_shared::mercenary::MercenaryPosting>,
    pub(crate) employer_floor_notify: Arc<Notify>,
    /// Latest party member locations pushed by `ServerMessage::PartyPositions`.
    pub party_positions: HashMap<PlayerId, (Position, i8)>,
    /// Players seen sitting down on a chair nearby. Drained by the driver's
    /// table-service visits; capped like respawns. Ids only — unlike a
    /// respawn, a seating only matters while the player is still nearby,
    /// so the name is looked up at drain time.
    recent_seatings: VecDeque<PlayerId>,
    /// Seated players whose look changed since they sat down.
    restyled: HashSet<PlayerId>,
    /// Players seen getting up from a chair, and whether their look changed while seated. Capped like seatings.
    recent_risings: VecDeque<(PlayerId, bool)>,
    /// Latest game time -- only the most recent matters
    latest_time: Option<ServerMessage>,
    /// Players we've already seen within NEARBY_PLAYER_RADIUS -- prevents duplicate events
    seen_nearby_players: HashSet<PlayerId>,
    /// Who is playing what right now, so the end of a tune is an event too.
    music_performers: HashMap<PlayerId, String>,
    /// Our own running performance (`check_music_finished` is its clock).
    self_performance: Option<SelfPerformance>,
    /// Songs we have started this session; paces the tales.
    pub self_songs_started: usize,
    recital: Option<Recital>,
    /// Until when the square stays quiet after our own song (`MUSIC_REST_*`).
    self_music_rest_until: Option<std::time::Instant>,
    song_requests: VecDeque<(String, String)>,
    song_request_sent_at: Option<std::time::Instant>,
    /// Tips left while we were still playing, as (instance id, event line).
    /// Held until the song ends: the thanks belong in the quiet spell, and
    /// walking over mid-song would abandon the performance.
    pending_tips: Vec<(u64, String)>,
    /// Tips noticed since the current song started (`MAX_TIPS_PER_SONG`).
    tips_noticed: usize,
    /// An invented song title already woke the driver; the next one waits for
    /// the ordinary prompt, so a model that keeps guessing cannot spin.
    bad_song_title_refused: bool,
    /// POIs currently inside EVENT_DELIVERY_RADIUS (monsters, loot, dungeon
    /// entrances), keyed by a typed id. Entry fires a [Sighted] event so the
    /// LLM reacts mid-walk instead of at the next scheduled turn.
    sighted_pois: HashSet<String>,
    combat_monsters: HashMap<String, (tokio::time::Instant, bool)>,
    monster_chasing: HashMap<String, PlayerId>,
    self_attacked_count: u64,
    last_attacker_id: Option<String>,
    self_aggroed_count: u64,
    last_aggro_id: Option<String>,
    /// Synthetic agent-side events (e.g. "player appeared nearby")
    agent_events: Vec<PendingLine>,
    /// Quote what other players and NPCs wrote (see `player_words`).
    pub quote_player_text: bool,
    /// Counts server echoes of our own pose, so sit and stand can wait for theirs.
    pub self_pose_echoes: u64,
    pub(crate) mount_replies: u64,
    pub(crate) system_message_replies: u64,
    pub(crate) last_pickup: Option<PickupOutcome>,
    pub(crate) inventory_replies: u64,
    pub(crate) gold_replies: u64,
    pub(crate) health_replies: u64,
    pub(crate) trade_error_replies: u64,
    pub(crate) fence_edit_replies: u64,
    pub(crate) last_fence_edit_failed: bool,
    pub(crate) landscape_edit_replies: u64,
    pub(crate) landscaping_mode_replies: u64,
    pub(crate) landscaping_palette_replies: u64,
    pub(crate) furniture_replies: u64,
    pub(crate) maid_replies: u64,
    pub(crate) land_account_replies: u64,
    pub(crate) appearance_replies: u64,
    pub(crate) board_replies: u64,
    pub(crate) mail_replies: u64,
    pub(crate) fishing_replies: u64,
    pub(crate) interaction_replies: u64,
    pub(crate) bookmark_replies: u64,
    pub(crate) bless_replies: u64,
    pub(crate) stall_replies: u64,
    pub(crate) pawnshop_replies: u64,
    pub(crate) pawnshop_refusals: u64,
    pawnshop_state_follows: bool,
    pub(crate) social_replies: u64,
    chat_reply: Option<social::ChatReply>,
    pub(crate) door_opened_seq: u64,
    /// Commands an agent action put on the wire, ever. Read only as a
    /// difference, so background traffic must stay out of it — see
    /// [`Self::send_background_command`].
    action_commands_sent: u64,
    /// Agent events an action's own handler pushed, ever. Read only as a
    /// difference; ambient pushes (clock ticks, sightings, tips) stay out —
    /// see [`Self::push_ambient_event`].
    action_events_pushed: u64,
    /// An action's own result is waiting for the next prompt.
    action_result_deadline: Option<tokio::time::Instant>,
    /// Terrain height sampler (shared across NPC connections)
    pub height_sampler: Arc<HeightSampler>,
    water_sampler: Arc<onlinerpg_terrain::water::WaterSampler>,
    pub splat_sampler: Arc<crate::splat::SplatSampler>,
    /// Shared world cache: passability + houses (shared across NPC connections)
    pub world_cache: Arc<std::sync::RwLock<WorldCache>>,
    pub world_view: onlinerpg_shared::interest::WorldView,
    pub pending_terrain: Vec<crate::terrain_snapshots::PendingTerrain>,
    pub terrain_notify: Arc<tokio::sync::Notify>,
    /// Current game time: is_night flag from server
    pub is_night: Option<bool>,
    pub schedule_period: Option<onlinerpg_shared::schedule::SchedulePeriod>,
    pub weather: crate::weather::Weather,
    /// Serin's dark day (the merchants' meeting night), from the game date.
    pub is_serin_dark_day: Option<bool>,
    /// LLM turns taken at the price meeting; None when not attending.
    pub meeting_turns: Option<u32>,
    /// We chair the meeting and announce the decision at its close.
    pub meeting_host: bool,
    /// Latest market picture (doc/PRICING.md), merchants' roleplay context.
    pub pricing: Option<onlinerpg_shared::pricing::PricingNotice>,
    /// Current game hour (0-23)
    pub game_hour: Option<u32>,
    /// Current game minute (0-59)
    pub game_minute: Option<u32>,
    /// Our own wire `floor_level`: 0 = overworld, 1..3 housing floors,
    /// negative = dungeon depth. Kept in the protocol's encoding rather than
    /// the passability cache's so it can be put straight into move packets;
    /// `passability_floor()` converts for path queries.
    pub self_floor_level: i8,
    pub watch_marker: Option<WatchMarker>,
    pub watch_camera_yaw: f32,
    /// Invalidates walks when a teleport starts or the server relocates us.
    pub relocations: u32,
    teleport_pending_until: Option<tokio::time::Instant>,
    pub move_request_id: u32,
    pub move_status: Option<onlinerpg_shared::messages::MoveStatus>,
    /// The chest we last asked the server to open, until it answers. Opening a
    /// clutter prop is recorded before the answer arrives (an already-claimed
    /// prop is a silent no-op, and without the record we would target it
    /// forever), so a rejection has to take that record back.
    pending_chest_open: Option<(String, u8, crate::dungeon::ChestKind)>,
    /// Dungeons whose treasure chest we have already emptied. The server
    /// refuses the next open until nightfall, so the world state says so
    /// rather than sending us back to a chest that has nothing for us.
    treasure_chests_spent: HashSet<String>,
    cmd_tx: mpsc::Sender<ClientMessage>,
    pub attack_cooldown: std::time::Duration,
    last_player_attack_at: Option<tokio::time::Instant>,
    attack_hit_counts: HashMap<String, u64>,
    attack_start_hits: Option<(String, u64)>,
    watch_attack_hits: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) last_potion_sent_at: Option<tokio::time::Instant>,
    attack_request_id: u32,
    active_auto_attack: Option<ActiveAutoAttack>,
    last_attack_rejected: Option<(String, onlinerpg_shared::AttackRejectReason)>,
    last_auto_attack_stop: Option<AutoAttackStop>,
    out_of_range_retries: Option<(String, u8)>,
    last_face_rotation: Option<f32>,
    pub combat_notify: Arc<Notify>,
    active_monster_skills: HashMap<String, ActiveMonsterSkill>,
    next_skill_cast_id: u64,
    recent_monsters: HashMap<String, RecentMonster>,
    dead_monster_ids: hashlink::LruCache<String, ()>,
    ability_ready_at: HashMap<AbilityId, tokio::time::Instant>,
    buff_expires_at: HashMap<AbilityId, tokio::time::Instant>,
    /// Notified when an urgent event arrives
    pub urgent_notify: Arc<Notify>,
    /// Commands queued while processing server events.
    pending_commands: Vec<ClientMessage>,
    /// Spectator panel handle; feeds it chat/combat/system lines
    watch: Option<Arc<crate::watch::NpcWatch>>,
    /// Running follow loop: (target name, task handle). Anything that takes
    /// the body over aborts it; losing the target ends it with an event.
    pub follow_task: Option<(String, tokio::task::JoinHandle<()>)>,
    /// Most urgent reason the driver has been woken for since it last looked.
    wake_urgency: EventUrgency,
    /// A live exchange happened since the driver last looked; see `is_live`.
    live_wake: bool,
}

impl SharedState {
    /// Text another player or NPC wrote. With `quote_player_text` it becomes
    /// one flattened JSON string (stored letters keep line breaks), so it
    /// reads as quoted data and cannot open a line that looks like the
    /// game's own; NPC prompts keep the bare text.
    pub fn player_words(&self, text: &str) -> String {
        if self.quote_player_text {
            let line = onlinerpg_shared::text::one_line(text, usize::MAX);
            serde_json::to_string(&line).unwrap_or_default()
        } else {
            text.to_string()
        }
    }

    pub fn new(
        characters: Vec<Character>,
        cmd_tx: mpsc::Sender<ClientMessage>,
        height_sampler: Arc<HeightSampler>,
        water_sampler: Arc<onlinerpg_terrain::water::WaterSampler>,
        splat_sampler: Arc<crate::splat::SplatSampler>,
        world_cache: Arc<std::sync::RwLock<WorldCache>>,
        watch: Option<Arc<crate::watch::NpcWatch>>,
    ) -> Self {
        Self {
            characters,
            in_game: false,
            self_player_id: None,
            self_player: None,
            self_is_admin: false,
            self_gold: None,
            self_mana: None,
            self_temp_health: 0,
            self_titles: Vec::new(),
            dungeon_kills: HashMap::new(),
            bookmarks: Vec::new(),
            bookmarks_synced: false,
            self_hunger: None,
            self_str: None,
            self_carry_mult: 1.0,
            slipped_award: None,
            catch_slipped: false,
            self_debuffs: Vec::new(),
            campfires: HashMap::new(),
            stalls: HashMap::new(),
            open_stall: None,
            facilities: Default::default(),
            open_notice_board: None,
            open_mailbox: None,
            boards_with_expired_notices: HashSet::new(),
            self_bag: Vec::new(),
            self_equipped: HashMap::new(),
            trade_satiated_until: None,
            trade_busy: false,
            player_trade: Default::default(),
            trade_declined_until: HashMap::new(),
            self_fishing: false,
            patrol_reached: 0,
            patrol_lap_id: 0,
            patrol_call: WatchCall::NotOut,
            patrol_stood_down: false,
            patrol_roll_calls: 0,
            patrol_missing: Vec::new(),
            patrol_rejoined: Vec::new(),
            patrol_late: Vec::new(),
            watch_offered: None,
            maid_offers: Vec::new(),
            maid_roster: Vec::new(),
            maid_contract: None,
            mercenary_offers: Vec::new(),
            mercenary_roster: Vec::new(),
            mercenary_contract: None,
            respawn_options: None,
            respawn_options_replies: 0,
            respawn_options_requested: false,
            ability_replies: 0,
            patrol_target: None,
            patrol_scouts: 0,
            patrol_shovels: 0,
            patrol_shovelled: false,
            patrol_snow_bouts: 0,
            patrol_breakouts: 0,
            patrol_broke_out: false,
            patrol_blocked: 0,
            patrol_strike_until: None,
            fishing_retry_at: None,
            recited_this_turn: false,
            fishing_stance: None,
            fishing_reaction: None,
            pending_party_invites: Vec::new(),
            pending_party_summons: Vec::new(),
            pending_friend_requests: Vec::new(),
            friends: Vec::new(),
            tip_hats: HashMap::new(),
            meals: HashMap::new(),
            pending_serve: Vec::new(),
            pushed_trade: None,
            party_members: Vec::new(),
            party_leader: None,
            family: None,
            pending_family_invites: Vec::new(),
            pending_family_merges: Vec::new(),
            open_family_chest: None,
            last_estate_chest_kind: None,
            family_chest_updates: 0,
            family_chest_replies: 0,
            nearby_players: HashMap::new(),
            merchant_buyback: HashMap::new(),
            nearby_monsters: HashMap::new(),
            ground_items: HashMap::new(),
            open_bundle: None,
            bundle_replies: 0,
            always_sprint: true,
            plays_music: false,
            keepsake_ids: Vec::new(),
            events: Vec::new(),
            chat_history: VecDeque::new(),
            pending_chat: VecDeque::new(),
            seated_speakers: HashSet::new(),
            queued_llm_priority: None,
            recent_songs: VecDeque::new(),
            favor: BTreeMap::new(),
            latest_monster_moves: HashMap::new(),
            latest_player_moves: HashMap::new(),
            sickbed_guests: VecDeque::new(),
            estate_cot_guests: VecDeque::new(),
            awaiting_soup: None,
            maid_posting: None,
            mercenary_posting: None,
            employer_floor_notify: Arc::new(Notify::new()),
            party_positions: HashMap::new(),
            recent_seatings: VecDeque::new(),
            restyled: HashSet::new(),
            recent_risings: VecDeque::new(),
            latest_time: None,
            seen_nearby_players: HashSet::new(),
            music_performers: HashMap::new(),
            self_performance: None,
            self_songs_started: 0,
            recital: None,
            self_music_rest_until: None,
            song_requests: VecDeque::new(),
            song_request_sent_at: None,
            pending_tips: Vec::new(),
            tips_noticed: 0,
            bad_song_title_refused: false,
            sighted_pois: HashSet::new(),
            combat_monsters: HashMap::new(),
            monster_chasing: HashMap::new(),
            self_attacked_count: 0,
            last_attacker_id: None,
            self_aggroed_count: 0,
            last_aggro_id: None,
            agent_events: Vec::new(),
            quote_player_text: false,
            self_pose_echoes: 0,
            mount_replies: 0,
            system_message_replies: 0,
            last_pickup: None,
            inventory_replies: 0,
            gold_replies: 0,
            health_replies: 0,
            trade_error_replies: 0,
            fence_edit_replies: 0,
            last_fence_edit_failed: false,
            landscape_edit_replies: 0,
            landscaping_mode_replies: 0,
            landscaping_palette_replies: 0,
            furniture_replies: 0,
            maid_replies: 0,
            land_account_replies: 0,
            appearance_replies: 0,
            board_replies: 0,
            mail_replies: 0,
            fishing_replies: 0,
            interaction_replies: 0,
            bookmark_replies: 0,
            bless_replies: 0,
            stall_replies: 0,
            pawnshop_replies: 0,
            pawnshop_refusals: 0,
            pawnshop_state_follows: false,
            social_replies: 0,
            chat_reply: None,
            door_opened_seq: 0,
            action_commands_sent: 0,
            action_events_pushed: 0,
            action_result_deadline: None,
            height_sampler,
            water_sampler,
            splat_sampler,
            world_cache,
            world_view: Default::default(),
            pending_terrain: Vec::new(),
            terrain_notify: Arc::default(),
            is_night: None,
            schedule_period: None,
            weather: crate::weather::Weather::default(),
            is_serin_dark_day: None,
            meeting_turns: None,
            meeting_host: false,
            pricing: None,
            game_hour: None,
            game_minute: None,
            self_floor_level: 0,
            watch_marker: None,
            watch_camera_yaw: DEFAULT_CAMERA_YAW,
            relocations: 0,
            teleport_pending_until: None,
            move_request_id: 0,
            move_status: None,
            pending_chest_open: None,
            treasure_chests_spent: HashSet::new(),
            cmd_tx,
            attack_cooldown: DEFAULT_ATTACK_COOLDOWN,
            last_player_attack_at: None,
            attack_hit_counts: HashMap::new(),
            attack_start_hits: None,
            watch_attack_hits: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            last_potion_sent_at: None,
            attack_request_id: 0,
            active_auto_attack: None,
            last_attack_rejected: None,
            last_auto_attack_stop: None,
            out_of_range_retries: None,
            last_face_rotation: None,
            combat_notify: Arc::new(Notify::new()),
            active_monster_skills: HashMap::new(),
            next_skill_cast_id: 0,
            recent_monsters: HashMap::new(),
            dead_monster_ids: hashlink::LruCache::new(MAX_EVENTS),
            ability_ready_at: HashMap::new(),
            buff_expires_at: HashMap::new(),
            urgent_notify: Arc::new(Notify::new()),
            pending_commands: Vec::new(),
            watch,
            follow_task: None,
            wake_urgency: EventUrgency::Noise,
            live_wake: false,
        }
    }

    pub fn active_monster_skill_for(&self, monster_id: &str) -> Option<&ActiveMonsterSkill> {
        let now = tokio::time::Instant::now();
        self.active_monster_skills
            .get(monster_id)
            .filter(|cast| cast.floor_level == self.self_floor_level && now < cast.settle_at())
    }

    pub fn active_monster_skills_on_floor(&self) -> impl Iterator<Item = &ActiveMonsterSkill> {
        let now = tokio::time::Instant::now();
        let floor = self.self_floor_level;
        self.active_monster_skills
            .values()
            .filter(move |cast| cast.floor_level == floor && now < cast.settle_at())
    }

    pub fn active_monster_skill(&self, cast_id: u64) -> Option<&ActiveMonsterSkill> {
        let now = tokio::time::Instant::now();
        self.active_monster_skills
            .values()
            .find(|cast| cast.cast_id == cast_id && now < cast.settle_at())
    }

    pub(super) fn remember_recent_monster(&mut self, monster_id: String, monster: Monster) {
        if monster.is_dead() || monster.floor_level != self.self_floor_level {
            return;
        }
        let now = tokio::time::Instant::now();
        let entry = RecentMonster {
            position: monster.position,
            floor_level: monster.floor_level,
            seen_at: now,
        };
        if let Some(slot) = self.recent_monsters.get_mut(&monster_id) {
            *slot = entry;
            return;
        }
        if self.recent_monsters.len() >= MAX_RECENT_MONSTERS {
            self.recent_monsters.retain(|_, r| r.is_fresh(now));
            if self.recent_monsters.len() >= MAX_RECENT_MONSTERS {
                if let Some(oldest) = self
                    .recent_monsters
                    .iter()
                    .min_by_key(|(_, r)| r.seen_at)
                    .map(|(k, _)| k.clone())
                {
                    self.recent_monsters.remove(&oldest);
                }
            }
        }
        self.recent_monsters.insert(monster_id, entry);
    }

    pub fn recent_monster(&self, monster_id: &str) -> Option<(Position, i8)> {
        self.recent_monsters
            .get(monster_id)
            .filter(|r| r.is_active(self.self_floor_level))
            .map(|r| (r.position, r.floor_level))
    }

    pub fn chase_monster_location(&self, monster_id: &str) -> Option<(Position, i8, bool)> {
        if let Some(m) = self.live_monster(monster_id) {
            return Some((self.monster_reach_point(m), m.floor_level, true));
        }
        self.recent_monster(monster_id)
            .map(|(pos, floor)| (pos, floor, false))
    }

    pub fn recent_monster_id_ci(&self, asked: &str) -> Option<String> {
        self.recent_monsters
            .iter()
            .find(|(id, r)| id.eq_ignore_ascii_case(asked) && r.is_active(self.self_floor_level))
            .map(|(id, _)| id.clone())
    }

    pub fn forget_recent_monster(&mut self, monster_id: &str) {
        self.recent_monsters.remove(monster_id);
    }

    pub fn active_watch_marker(&self) -> Option<&WatchMarker> {
        self.watch_marker
            .as_ref()
            .filter(|m| m.placed_at.elapsed() < WATCH_MARKER_TTL)
    }

    pub fn format_marker_location(&self, x: f32, z: f32, floor_level: i8) -> String {
        let floor = format_marker_floor(floor_level);
        if let Some(p) = &self.self_player {
            if self.self_floor_level == floor_level {
                let dist = p.position.dist_xz_sq(&Position { x, y: 0.0, z }).sqrt();
                return format!("({x:.1}, {z:.1}) {floor} ({dist:.1}m away)");
            }
        }
        format!("({x:.1}, {z:.1}) {floor}")
    }

    pub fn format_compass_line(&self, rotation: f32) -> String {
        let rot = if rotation.is_finite() { rotation } else { 0.0 };
        let facing_deg = (180.0 - rot.to_degrees()).rem_euclid(360.0);
        let facing = COMPASS_16[compass_16_index(facing_deg)];
        let facing_round = facing_deg.round() as u32 % 360;
        let up_deg = (-self.watch_camera_yaw.to_degrees()).rem_euclid(360.0);
        let up_idx = compass_16_index(up_deg);
        format!(
            "Facing: {facing} ({facing_round}°) | Screen: up={}, right={}, down={}, left={}",
            COMPASS_16[up_idx],
            COMPASS_16[(up_idx + 4) % 16],
            COMPASS_16[(up_idx + 8) % 16],
            COMPASS_16[(up_idx + 12) % 16],
        )
    }
}
