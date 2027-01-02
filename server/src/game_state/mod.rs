use crate::housing::HousingIO;
use crate::item_defs::ItemDefs;
use crate::monster_defs::MonsterDefs;
use crate::types::{CharacterAttributes, Player, PlayerId, ServerMessage};
use bytes::Bytes;
use onlinerpg_shared::door::DoorId;
use onlinerpg_shared::housing::{HouseData, RoomData, WallDirection};
use onlinerpg_shared::inventory::PlayerInventory;
use onlinerpg_shared::messages::BuybackEntry;
use onlinerpg_shared::schedule::{parse_conditions, resolve_active_schedule, ScheduleEntry};

/// A buyback entry plus the wall-clock deadline after which it is dropped.
/// The expiry is server-side only — `BuybackEntry` is the wire type.
#[derive(Debug, Clone)]
pub struct StoredBuyback {
    pub entry: BuybackEntry,
    pub expires_at_ms: u64,
}

impl StoredBuyback {
    pub fn is_live(&self, now_ms: u64) -> bool {
        self.expires_at_ms > now_ms
    }
}
use self::goal_movement::synchronization::{MovementRegions, MovementStates};
use onlinerpg_shared::serialize_server_msg;
use onlinerpg_shared::NoSpawnZone;
use onlinerpg_shared::Position;
use std::borrow::Borrow;
use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::sync::Arc;
use std::time::Instant;
use tokio::sync::{broadcast, mpsc, Mutex, RwLock};
use tracing::{error, warn};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct DoorKey {
    house_id: String,
    room_index: u32,
    wall_dir: WallDirection,
    segment_index: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct SpatialCell {
    x: i32,
    z: i32,
}

/// One grid for every spatial index — the player roster and the monster
/// registry both bucket by these cells and query them with the same radius.
const SPATIAL_CELL_SIZE: f32 = EVENT_DELIVERY_RADIUS;

impl SpatialCell {
    fn from_position(position: &Position) -> Self {
        Self {
            x: (position.x / SPATIAL_CELL_SIZE).floor() as i32,
            z: (position.z / SPATIAL_CELL_SIZE).floor() as i32,
        }
    }

    /// Candidate cells, including wrapped copies near the X seam.
    /// Callers still test the exact distance.
    fn within_radius(position: &Position, radius: f32) -> impl Iterator<Item = SpatialCell> + '_ {
        // A cell's own width past the radius: the translated query is rounded
        // out to cell boundaries, so reach is radius + one cell.
        let seam_reach = radius + SPATIAL_CELL_SIZE;
        let west = (position.x - onlinerpg_shared::WORLD_MIN_X < seam_reach)
            .then_some(onlinerpg_shared::WORLD_WIDTH_X);
        let east = (onlinerpg_shared::WORLD_MAX_X - position.x < seam_reach)
            .then_some(-onlinerpg_shared::WORLD_WIDTH_X);
        [Some(0.0), west, east]
            .into_iter()
            .flatten()
            .flat_map(move |shift_x| {
                let x = position.x + shift_x;
                Self::covering(
                    x - radius,
                    x + radius,
                    position.z - radius,
                    position.z + radius,
                )
            })
    }

    /// Every cell overlapping the given XZ box, by integer cell range —
    /// exact, unlike sampling. Callers split a seam-crossing X range into
    /// canonical segments first; the range itself does not wrap.
    fn covering(
        min_x: f32,
        max_x: f32,
        min_z: f32,
        max_z: f32,
    ) -> impl Iterator<Item = SpatialCell> {
        let cell = |v: f32| (v / SPATIAL_CELL_SIZE).floor() as i32;
        let (x0, x1) = (cell(min_x), cell(max_x));
        let (z0, z1) = (cell(min_z), cell(max_z));
        (x0..=x1).flat_map(move |x| (z0..=z1).map(move |z| SpatialCell { x, z }))
    }
}

/// Keys bucketed by the cell they stand in, so a proximity query walks only the
/// cells around a point instead of every key. The player roster and the monster
/// registry each keep one; dropping an emptied cell and skipping a move that
/// stays in one cell live here rather than once per index.
struct SpatialIndex<K> {
    cells: HashMap<SpatialCell, HashSet<K>>,
}

// Hand-written so an index of non-`Default` keys is still `Default`.
impl<K> Default for SpatialIndex<K> {
    fn default() -> Self {
        Self {
            cells: HashMap::new(),
        }
    }
}

impl<K: Eq + Hash> SpatialIndex<K> {
    fn insert(&mut self, key: K, position: &Position) {
        self.cells
            .entry(SpatialCell::from_position(position))
            .or_default()
            .insert(key);
    }

    fn remove<Q>(&mut self, key: &Q, position: &Position)
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ?Sized,
    {
        let cell = SpatialCell::from_position(position);
        let Some(keys) = self.cells.get_mut(&cell) else {
            return;
        };
        keys.remove(key);
        // An emptied cell is dropped, or a roaming population would leave a set
        // behind in every cell it ever crossed.
        if keys.is_empty() {
            self.cells.remove(&cell);
        }
    }

    fn moved<Q>(&mut self, key: &Q, old_position: &Position, new_position: &Position)
    where
        K: Borrow<Q>,
        Q: Eq + Hash + ToOwned<Owned = K> + ?Sized,
    {
        if SpatialCell::from_position(old_position) == SpatialCell::from_position(new_position) {
            return;
        }
        self.remove(key, old_position);
        self.insert(key.to_owned(), new_position);
    }

    /// The keys in every cell reachable from `position` — a conservative
    /// superset of the circle, so callers still test the exact distance.
    fn keys_near<'a>(
        &'a self,
        position: &'a Position,
        radius: f32,
    ) -> impl Iterator<Item = &'a K> + 'a {
        SpatialCell::within_radius(position, radius)
            .filter_map(|cell| self.cells.get(&cell))
            .flatten()
    }

    #[cfg(test)]
    fn matches(&self, other: &Self) -> bool {
        self.cells == other.cells
    }
}

#[derive(Debug, Clone)]
pub struct BroadcastMessage {
    pub bytes: Bytes,
}

pub type GameStateSender = broadcast::Sender<BroadcastMessage>;
pub type GameStateReceiver = broadcast::Receiver<BroadcastMessage>;

/// The one wire-encode path every outbound message shares; logs and returns
/// `None` on failure.
pub(crate) fn encode_server_msg(msg: &ServerMessage) -> Option<Bytes> {
    match serialize_server_msg(msg) {
        Ok(bytes) => Some(Bytes::from(bytes)),
        Err(e) => {
            error!("Failed to serialize server message: {}", e);
            None
        }
    }
}

mod admin_follow;
pub(crate) use admin_follow::ADMIN_FOLLOW_TICK;
pub(crate) mod ambient_spawn;
mod chat;
mod cooldowns;
mod dance;
pub(crate) mod watch;
mod wildlife;
pub(crate) use chat::{parse_admin_command, parse_notice_command, GOD_ON_MESSAGE};
mod auto_attack;
mod combat;
mod combat_audit;
mod combat_logout;
mod consent;
mod deals;
mod debuff;
mod door;
pub(crate) mod fishing;
pub(crate) use deals::band_invariant_holds;
/// Only the tests name the id from outside; the logic lives in debuff.rs.
#[cfg(test)]
pub(crate) use debuff::{COLD_DEBUFF_ID, WET_DEBUFF_ID};
mod abilities;
mod crystal;
mod dungeon;
mod dungeon_kills;
mod dungeon_layout;
mod estate_return;
mod estate_storage;
pub(crate) use estate_storage::EstateFurnitureMove;
mod battle_hymn;
mod bed_rest;
mod blessing;
mod bookmarks;
mod estate_defense;
mod fence;
pub(crate) use estate_defense::ESTATE_DEFENSE_TICK;
mod field_raid;
pub(crate) use field_raid::FIELD_RAID_TICK;
mod family;
mod friends;
mod furniture_shop;
mod goal_movement;
pub(crate) use goal_movement::MoveGoal;
pub(crate) mod guard_notices;
pub(crate) use guard_notices::StandingNotice;
mod healing_prayer;
mod house_building;
pub(crate) mod hunger;
mod instrument;
mod interest;
mod interest_dungeon;
mod interest_subjects;
mod inventory;
mod land;
mod landscaping;
mod lift;
mod localization;
mod mail;
mod mana;
mod metrics;
mod monster;
mod monster_ai;
mod mounts;
mod notice_board;
mod object_door;
mod party;
mod passability;
mod passability_snapshot;
mod path_search;
mod pawnshop;
mod pets;
mod player;
mod player_interaction;
mod player_trade;
mod pricing;
pub use pricing::TargetPath;
mod respawn_shelter;
mod road_patrol;
pub(crate) use player::restored_floor_level;
mod salary;
mod salon;
mod seasonal;
mod skills;
mod teleport_departure;
mod teleport_scroll;
pub(crate) use skills::skills_from_rows;
mod cart;
mod inn_bill;
mod inn_recovery;
mod maid;
mod meal;
mod mercenary;
mod mining;
mod stall;
mod statues;
pub(crate) mod time;
mod tip_hat;
mod titles;
mod trading;
mod valhalla_charge;
mod watch_shift;
pub mod weather;
pub use trading::BUYBACK_SWEEP_PERIOD;

// Visible crate-wide so tests outside this module (e.g. the login gate in
// `connection`) can reuse the temp-DB and game-state factories.
#[cfg(test)]
pub(crate) mod tests;

pub(crate) const EVENT_DELIVERY_RADIUS: f32 = onlinerpg_shared::EVENT_DELIVERY_RADIUS;

/// How long after the last hit a player still counts as in combat. Gates health
/// regeneration and `/escape` alike, so escaping can't cut a fight short.
pub(crate) const OUT_OF_COMBAT_MS: u64 = 10_000;

pub(crate) const COIN_PILE_ITEM_ID: &str = onlinerpg_shared::inventory::COIN_PILE_ITEM_ID;

/// Sum a client's batch lines by key, or `None` on overflow — repeating one
/// key is legal, and a wrapped total would validate as a quantity nobody
/// asked for.
fn checked_batch_quantities<K: Eq + Hash>(
    lines: impl IntoIterator<Item = (K, u32)>,
) -> Option<HashMap<K, u32>> {
    let mut by_key: HashMap<K, u32> = HashMap::new();
    for (key, qty) in lines {
        let total = by_key.entry(key).or_default();
        *total = total.checked_add(qty)?;
    }
    Some(by_key)
}

#[derive(Default)]
struct IdState {
    next_player_number: u32,
    player_numbers: HashMap<PlayerId, u32>,
}

struct AccountSession {
    id: u64,
    player_id: Option<PlayerId>,
    kick_tx: mpsc::UnboundedSender<KickNotice>,
    replaced_at: Option<tokio::time::Instant>,
}

struct DeferredAccountSession {
    id: u64,
    kick_tx: mpsc::UnboundedSender<KickNotice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CharacterDeletionChange {
    Deleted,
    Scheduled(i64),
    Cancelled,
}

/// An account message, optionally ending the session.
#[derive(Debug)]
pub(crate) struct KickNotice {
    pub(crate) keep_open: bool,
    pub(crate) message: ServerMessage,
    /// Optional close code when ending the session.
    pub(crate) close_code: Option<u16>,
}

/// Anchor for the game clock: game time = `start_game_seconds` plus scaled
/// real time elapsed since `start_real`. Behind a std RwLock (not tokio)
/// because it is read from sync contexts; writes only happen on debug
/// time jumps.
pub(crate) struct GameClock {
    pub start_real: Instant,
    pub start_game_seconds: i64,
}

pub(crate) struct ServerGroundItem {
    pub item: onlinerpg_shared::inventory::GroundItem,
    pub spawned_at_ms: u64,
    pub despawn_at_ms: u64,
}

impl ServerGroundItem {
    /// Someone else's claim that keeps `player_id` waiting; `party` (the
    /// picker's party mates) shares the claim.
    fn claim_against(&self, player_id: &PlayerId, party: &[PlayerId]) -> Option<PlayerId> {
        self.item
            .claimed_by
            .filter(|owner| owner != player_id && !party.contains(owner))
    }
}

/// Lock order for guards held together, outermost first:
/// `character_session_lock` → `persistence_lock` → `lingering_bodies` → `players` →
/// `player_characters` → `xp_recovery` → `stalls`/`fences` → `player_gold` → `hunger` →
/// `field_raid` → `inventories` → `mana`. `families` and `maid_office` are
/// leaves: nothing else is taken while one is held. A player's movement lock comes before
/// `persistence_lock`, so never move a player while holding the latter. tokio's fair `RwLock` turns one inversion into
/// a server-wide stall.
#[derive(Clone, Copy)]
pub(super) struct LiveMonsterPose {
    pub(super) position: Position,
    pub(super) rotation: f32,
    pub(super) vx: f32,
    pub(super) vz: f32,
    pub(super) updated_at: std::time::Instant,
}

type MonsterPoses = Arc<std::sync::RwLock<HashMap<String, LiveMonsterPose>>>;

impl LiveMonsterPose {
    pub(super) fn extrapolated(&self, now: std::time::Instant) -> Position {
        let dt = now
            .saturating_duration_since(self.updated_at)
            .as_secs_f32()
            .min(0.25);
        Position {
            x: onlinerpg_shared::wrap_world_x(self.position.x + self.vx * dt),
            y: self.position.y,
            z: self.position.z + self.vz * dt,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct LiveVelocity {
    pub(super) vx: f32,
    pub(super) vz: f32,
    pub(super) updated_at: std::time::Instant,
}

#[derive(Clone)]
pub struct GameState {
    interest: Arc<std::sync::Mutex<interest::Interest>>,
    combat_audit: Arc<combat_audit::CombatAudit>,
    players: Arc<RwLock<HashMap<PlayerId, Player>>>,
    /// Lowercased name → online player id, updated by `add_player`/
    /// `remove_player` right after the roster under its own lock (never held
    /// together with another, so momentarily behind `players`). O(1)
    /// case-insensitive name lookups; callers re-validate the id against
    /// `players`.
    player_ids_by_name: Arc<RwLock<HashMap<String, PlayerId>>>,
    movement_regions: Arc<MovementRegions>,
    goal_moves: Arc<MovementStates>,
    player_action_versions: Arc<RwLock<HashMap<PlayerId, u64>>>,
    path_search: Arc<path_search::PathSearchPool>,
    last_player_attacks: Arc<RwLock<HashMap<PlayerId, u64>>>,
    /// Unix ms before which the player may not swing (Primal Roar's cast).
    player_attack_holds: Arc<RwLock<HashMap<PlayerId, u64>>>,
    auto_attacks: Arc<RwLock<HashMap<PlayerId, auto_attack::AttackSession>>>,
    attack_schedule: Arc<Mutex<auto_attack::AttackSchedule>>,
    attack_wakeup: Arc<tokio::sync::Notify>,
    last_dagger_skills: Arc<RwLock<HashMap<i64, u64>>>,
    player_spatial_cells: Arc<RwLock<SpatialIndex<PlayerId>>>,
    monsters: Arc<RwLock<monster::MonsterRegistry>>,
    /// Server-driven monster brains.
    monster_brains: Arc<Mutex<monster_ai::ServerBrains>>,
    chase_poses: MonsterPoses,
    player_velocities: Arc<std::sync::RwLock<HashMap<PlayerId, LiveVelocity>>>,
    /// player_id → (resolved track title, performance start). Source of the
    /// `elapsed_secs` sent to players entering earshot mid-performance;
    /// cleared with the `MUSIC_EMOTE` interaction.
    music_performances: Arc<RwLock<HashMap<PlayerId, (String, Instant)>>>,
    /// When each looping emote's beat started; a join copies the dancer's.
    dance_beats: Arc<RwLock<dance::DanceBeats>>,
    dance_join_limits: Arc<std::sync::Mutex<HashMap<PlayerId, crate::rate_limit::RateLimiter>>>,
    live_instrument_players: Arc<RwLock<HashSet<PlayerId>>>,
    /// Mirrors `live_instrument_players.len()` so move packets skip the lock.
    live_instruments_active: Arc<std::sync::atomic::AtomicUsize>,
    broadcast_tx: GameStateSender,
    server_notice: Arc<RwLock<Option<String>>>,
    game_clock: Arc<std::sync::RwLock<GameClock>>,
    weather: Arc<std::sync::RwLock<Option<weather::WeatherState>>>,
    /// NPC name → schedule.json copy; sleep resolves against this + game clock.
    npc_schedules: Arc<std::sync::RwLock<HashMap<String, Vec<ScheduleEntry>>>>,
    monster_defs: MonsterDefs,
    item_defs: ItemDefs,
    /// Global rare bonus-drop table shared by every loot source.
    world_drop_defs: crate::world_drop_defs::WorldDropDefs,
    id_state: Arc<RwLock<IdState>>,
    account_sessions: Arc<RwLock<HashMap<String, AccountSession>>>,
    deferred_account_sessions: Arc<std::sync::Mutex<HashMap<String, Vec<DeferredAccountSession>>>>,
    /// Characters left in the world after a disconnect mid-fight
    /// (doc/COMBAT_LOGOUT.md). Mutated only under `character_session_lock`.
    lingering_bodies: Arc<RwLock<HashMap<PlayerId, combat_logout::LingeringBody>>>,
    account_activities: Arc<RwLock<HashMap<PlayerId, crate::metrics::AccountActivity>>>,
    pending_weapon_enchant_failures: Arc<RwLock<Vec<crate::metrics::WeaponEnchantFailure>>>,
    pending_gold_sources:
        Arc<RwLock<HashMap<(i64, crate::metrics::GoldSource), crate::metrics::GoldSourceRecord>>>,
    pending_gold_sinks:
        Arc<RwLock<HashMap<(i64, crate::metrics::GoldSink), crate::metrics::GoldSinkRecord>>>,
    pending_loot_tally: Arc<std::sync::Mutex<crate::metrics::LootTally>>,
    pending_field_raid_events: Arc<std::sync::Mutex<Vec<crate::metrics::FieldRaidEvent>>>,
    pending_field_raid_records: Arc<std::sync::Mutex<Vec<crate::metrics::FieldRaidRecord>>>,
    statues: Arc<std::sync::Mutex<statues::StatueBook>>,
    next_account_session: Arc<std::sync::atomic::AtomicU64>,
    direct_channels: Arc<RwLock<HashMap<PlayerId, mpsc::UnboundedSender<Bytes>>>>,
    account_watches: Arc<std::sync::Mutex<HashMap<String, Arc<watch::AccountWatch>>>>,
    player_watches: Arc<std::sync::Mutex<HashMap<PlayerId, Arc<watch::AccountWatch>>>>,
    // player_id → (current_xp, attributes)
    player_characters: Arc<RwLock<HashMap<PlayerId, (u64, CharacterAttributes)>>>,
    /// Death loss and soup buffs (doc/INN_RECOVERY.md); players only.
    xp_recovery: Arc<RwLock<HashMap<PlayerId, inn_recovery::XpRecovery>>>,
    /// player_id → current gold (smallest currency unit). Kept out of the
    /// broadcast `Player` struct: gold is private to its owner.
    player_gold: Arc<RwLock<HashMap<PlayerId, i64>>>,
    /// Private learned skills, delivered via `SkillsUpdate`.
    player_skills: Arc<RwLock<HashMap<PlayerId, onlinerpg_shared::skills::Skills>>>,
    /// Players whose skills changed since the last periodic save.
    dirty_skills: Arc<RwLock<HashSet<PlayerId>>>,
    /// Live fishing sessions, one per player, advanced by `tick_fishing`.
    fishing_sessions: Arc<RwLock<HashMap<PlayerId, fishing::FishingSession>>>,
    /// Session count mirror, so the per-move cancel check costs one atomic
    /// load for the non-fishing majority instead of a lock.
    fishing_active: Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(test)]
    fishing_hook_roll: Arc<std::sync::Mutex<f32>>,
    /// Round-robin counter for the movement tick's water check (debuff.rs):
    /// each mover is sampled on one tick in `WATER_CHECK_TICKS`.
    water_check_tick: Arc<std::sync::atomic::AtomicU64>,
    /// Mints per-cast `session_id`s (fishing.rs re-verifies them in the tick).
    next_fishing_session: Arc<std::sync::atomic::AtomicU64>,
    /// Server-side terrain heights (tile-cached). Fishing's water check is
    /// its first gameplay consumer; sampled only in async handlers, never
    /// in ticks.
    height_sampler: Arc<onlinerpg_terrain::height::HeightSampler>,
    /// Server-side unified water surface (sea + rivers, tile-cached). Paired
    /// with `height_sampler` so fishing's water check covers rivers, whose
    /// beds sit above sea level, not just the ocean.
    water_sampler: Arc<onlinerpg_terrain::water::WaterSampler>,
    splat_sampler: Arc<onlinerpg_terrain::splat::SplatSampler>,
    tree_sampler: Arc<onlinerpg_terrain::trees::TreeSampler>,
    #[cfg(test)]
    wildlife_enabled: bool,
    #[cfg(test)]
    ambient_spawns_enabled: Arc<std::sync::atomic::AtomicBool>,
    /// Set by the pre-deploy notice; new characters cannot enter until restart.
    logins_paused: Arc<std::sync::atomic::AtomicBool>,
    housing_io: Arc<HousingIO>,
    terrain_io: Arc<onlinerpg_terrain::io::TerrainIO>,
    /// Uploaded cape textures: what a worn `cape_texture` is checked against
    /// and where reports land (doc/CAPE_CUSTOMIZATION.md).
    cape_textures: Arc<crate::cape_texture::CapeTextureStore>,
    /// Players whose state has changed since the last periodic save.
    dirty_players: Arc<RwLock<HashSet<PlayerId>>>,
    /// Players whose inventory has changed since the last periodic save.
    dirty_inventories: Arc<RwLock<HashSet<PlayerId>>>,
    /// Players who relocated (or whose party reshaped) since the last
    /// party-position push; the tick maps them to parties, so entries from
    /// partyless players just drop out there.
    party_position_dirty: Arc<RwLock<HashSet<PlayerId>>>,
    /// Players whose health changed since the last party-vitals push;
    /// `party_position_dirty`'s twin.
    party_vitals_dirty: Arc<RwLock<HashSet<PlayerId>>>,
    /// Serializes periodic and shutdown flushes against per-player logout saves.
    persistence_lock: Arc<Mutex<()>>,
    /// Serializes account replacement and character deletion with game entry.
    character_session_lock: Arc<Mutex<()>>,
    /// In-memory set of currently open doors.
    open_doors: Arc<RwLock<HashSet<DoorKey>>>,
    /// Shared-crate passability cache mirroring what clients build (houses,
    /// solid furniture, dungeons), used to collision-check simulated player
    /// movement. std RwLock: accesses are sync and short.
    passability: Arc<passability_snapshot::PassabilityStore>,
    /// Bridge decks by owning region, so wading checks can tell a crossing
    /// from a swim without trusting the client's Y.
    bridge_decks: Arc<std::sync::RwLock<passability::BridgeDeckIndex>>,
    rain_shelters: Arc<std::sync::RwLock<weather::RainShelterIndex>>,
    /// The configured respawn beds, refreshed with their region's objects.
    respawn_beds: Arc<std::sync::RwLock<Vec<onlinerpg_shared::furniture::FurniturePlacement>>>,
    beds: Arc<std::sync::RwLock<bed_rest::BedIndex>>,
    interaction_furniture: Arc<std::sync::RwLock<player_interaction::FurnitureIndex>>,
    /// Open `swingDoor` objects by (region x, region z, placement id). A leaf:
    /// never held across an await or together with another lock.
    open_object_doors: Arc<std::sync::RwLock<HashSet<object_door::DoorKey>>>,
    notice_cooldowns: Arc<std::sync::Mutex<cooldowns::Cooldowns<(i64, notice_board::Write)>>>,
    mail_cooldowns: Arc<std::sync::Mutex<cooldowns::Cooldowns<i64>>>,
    shout_cooldowns: Arc<std::sync::Mutex<cooldowns::Cooldowns<PlayerId>>>,
    crystal_cooldowns: Arc<std::sync::Mutex<cooldowns::Cooldowns<PlayerId>>>,
    notice_papers: Arc<std::sync::Mutex<notice_board::NoticePaperCache>>,
    /// The one altar-summoned raid allowed at a time; lost on restart.
    field_raid: Arc<tokio::sync::Mutex<Option<field_raid::FieldRaid>>>,
    field_boss_sites: Arc<std::sync::RwLock<Vec<field_raid::FieldBossSite>>>,
    /// Open war-horn defenses by estate id; lost on restart. A leaf: never
    /// held across an await.
    estate_defenses: Arc<std::sync::Mutex<HashMap<i64, estate_defense::EstateDefense>>>,
    /// Eligible defenders standing in an open defense's zone.
    estate_defenders: Arc<std::sync::RwLock<HashSet<PlayerId>>>,
    disgraces: Arc<std::sync::Mutex<estate_defense::DisgraceState>>,
    seasonal_props: Arc<std::sync::RwLock<seasonal::SeasonalProps>>,
    /// The stand-in placement whose boss is up; not solid meanwhile.
    woken_stand_in: Arc<std::sync::RwLock<Option<u32>>>,
    bed_rest_started: Arc<RwLock<HashMap<PlayerId, tokio::time::Instant>>>,
    /// Chairs and tables by region, so a served plate lands on a table top.
    dining: Arc<std::sync::RwLock<meal::DiningIndex>>,
    /// No-spawn zones (towns, safe areas) from region zone files.
    no_spawn_zones: Vec<NoSpawnZone>,
    /// Player inventories (bag + equipment), keyed by player_id.
    inventories: Arc<RwLock<HashMap<PlayerId, PlayerInventory>>>,
    pet_clock: Arc<std::sync::atomic::AtomicI64>,
    pet_weight_warnings: Arc<std::sync::Mutex<cooldowns::Cooldowns<PlayerId>>>,
    shelter_meals: Arc<Mutex<HashMap<pets::Diner, pets::ShelterMeal>>>,
    ground_items: Arc<RwLock<inventory::GroundStore>>,
    item_store: Arc<std::sync::OnceLock<crate::auth::AuthService>>,
    /// The next lasting item id (doc/ITEM_IDS.md).
    next_item_instance_id: Arc<RwLock<u64>>,
    /// Live haggled price modifiers granted by LLM NPCs (economy phase 2).
    deals: Arc<RwLock<HashMap<deals::DealKey, deals::DealEntry>>>,
    /// Daily haggling budgets and cooldowns.
    deal_ledgers: Arc<RwLock<deals::DealLedgers>>,
    /// Last game day NPC salaries were paid for; `None` until the first
    /// salary tick after boot.
    npc_salary_last_day: Arc<RwLock<Option<i64>>>,
    land_tax_last_month: Arc<tokio::sync::Mutex<Option<i64>>>,
    estate_chests: Arc<RwLock<estate_storage::EstateChestIndex>>,
    pending_estate_evictions: Arc<RwLock<HashSet<PlayerId>>>,
    /// Official maids of removed estates, sent home once `persistence_lock` is free.
    pending_maid_recalls: Arc<std::sync::Mutex<Vec<crate::auth::MaidContractRow>>>,
    fences: Arc<RwLock<fence::FenceIndex>>,
    roads: Arc<std::sync::OnceLock<crate::road_index::RoadIndex>>,
    guard_notices_checked: Arc<std::sync::atomic::AtomicI64>,
    road_snow: Arc<std::sync::Mutex<Vec<road_patrol::ShovelledStretch>>>,
    watch_roll: Arc<tokio::sync::OnceCell<watch_shift::WatchRoll>>,
    /// Maid contracts under way (doc/MAID_HIRE.md). A leaf lock.
    maid_office: Arc<tokio::sync::Mutex<maid::MaidOfficeState>>,
    /// Active mercenary contracts (doc/MERCENARY_HIRE.md). Leaf lock, never held across `.await`.
    mercenary_office: Arc<std::sync::RwLock<mercenary::MercenaryOfficeState>>,
    mercenary_office_loaded: Arc<std::sync::atomic::AtomicBool>,
    /// Admin → the player they `/follow`. Leaf lock, never held across an await.
    admin_follows: Arc<admin_follow::AdminFollows>,
    /// Price index + meeting bookkeeping (doc/PRICING.md), mirrored in DB.
    pricing: Arc<RwLock<crate::auth::PricingState>>,
    dungeon_reset: Arc<RwLock<dungeon::DungeonResetState>>,
    /// Dungeon entrance registry (data/dungeons.json).
    dungeon_defs: crate::dungeon_defs::DungeonDefs,
    /// Live dungeon runtimes, keyed by entrance id. Created lazily.
    dungeons: Arc<RwLock<HashMap<String, dungeon::DungeonRuntime>>>,
    /// Maze variant per `nightlyLayout` dungeon; absent = the fixed layout.
    /// Written only under the `dungeons` write lock.
    dungeon_variants: Arc<std::sync::RwLock<HashMap<String, u32>>>,
    /// monster_id → dungeon spawn slot, for respawn bookkeeping on death.
    dungeon_monsters: Arc<RwLock<HashMap<String, dungeon::DungeonMonsterRef>>>,
    /// merchant_player_id → (customer player_id → ticks of hold remaining). A
    /// trading NPC is held in place (its LLM movement is suppressed) while its
    /// entry is non-empty, so it doesn't wander off mid-trade. Each hold
    /// counts down on `tick_shop_holds` so a player can't pin an NPC forever
    /// by keeping the window open. See `register_shop_open`/`close_shop`.
    open_shops: Arc<RwLock<HashMap<PlayerId, HashMap<PlayerId, u8>>>>,
    /// Live parties and pending invites (in-memory; a disconnect is a leave).
    parties: Arc<RwLock<party::Parties>>,
    abilities: Arc<RwLock<abilities::Abilities>>,
    /// (character_id, merchant npc name) → units that character sold to
    /// that merchant, repurchasable at the recorded payout. Capped per pair (oldest dropped) and in-memory only.
    /// Entries expire after `BUYBACK_TTL_MS`; reads filter expiry inline and
    /// `tick_buyback_expiry` drops them along with pairs left empty, so the
    /// map stays bounded on a long uptime — nothing else ever removes a key.
    #[allow(clippy::type_complexity)]
    buybacks: Arc<RwLock<HashMap<(i64, String), Vec<StoredBuyback>>>>,
    /// player_id → character names whose chat/whispers this player never
    /// receives (`/block`). Loaded from the DB at login, dropped on logout.
    blocked_names: Arc<RwLock<HashMap<PlayerId, HashSet<String>>>>,
    /// Per-session friend snapshots (DB-backed) and pending friend requests
    /// (in-memory, both sides online). Seeded at login, dropped on logout.
    friends: Arc<RwLock<friends::Friends>>,
    /// Online members per family and pending invites (doc/FAMILY_SYSTEM.md);
    /// membership itself lives in the DB.
    families: Arc<RwLock<family::Families>>,
    /// player_id → the character name `/r` replies to (last whisper sent or
    /// received). In-memory only, dropped on logout.
    whisper_partners: Arc<RwLock<HashMap<PlayerId, String>>>,
    /// Lowercased character name → (canonical name, mute expiry). Keyed by
    /// name, not session, so a relog does not clear it; in-memory only, so a
    /// restart does. Expired entries are pruned on mute/unmute and on lookup.
    muted_until: Arc<RwLock<HashMap<String, (String, Instant)>>>,
    /// Per-character chest claims, restored at login and pruned at sunset.
    #[allow(clippy::type_complexity)]
    chest_opens: Arc<RwLock<HashMap<(i64, String), i64>>>,
    /// (character_id, key item id) → that character's last key find, one a
    /// night. Memory only; kept across logout so a relog cannot reroll.
    #[allow(clippy::type_complexity)]
    key_finds: Arc<RwLock<HashMap<(i64, String), i64>>>,
    /// Dungeon boss monster id → character id → damage dealt (doc/TITLES.md).
    boss_damage: Arc<RwLock<HashMap<String, HashMap<i64, u64>>>>,
    /// player_id → earned title ids in definition order; the shown one is
    /// `Player.title`.
    player_titles: Arc<RwLock<HashMap<PlayerId, Vec<String>>>>,
    /// player_id → dungeon entrance ids this character has discovered
    /// (world-map markers). Seeded from the DB at login, dropped on logout;
    /// new discoveries queue in `pending_discovery_saves`.
    dungeon_discoveries: Arc<RwLock<HashMap<PlayerId, HashSet<String>>>>,
    /// (character_id, entrance_id) discoveries awaiting the next
    /// `save_batch`; drained by the periodic flush and the shutdown
    /// snapshot, re-queued if the batch fails.
    pending_discovery_saves: Arc<RwLock<Vec<(i64, String)>>>,
    /// Kills toward dungeon titles, per player and entrance id.
    dungeon_kills: Arc<RwLock<HashMap<PlayerId, HashMap<String, u32>>>>,
    /// Counts changed since the last save.
    pending_dungeon_kills: Arc<RwLock<dungeon_kills::DungeonKillSaves>>,
    /// Cell → entrances whose discovery region overlaps it, built once at
    /// startup. `check_dungeon_discovery` looks up the mover's cell before
    /// taking any lock and then tests only the listed entrances, so the
    /// per-move cost stays O(1) however many entrances the registry grows to.
    #[allow(clippy::type_complexity)]
    dungeon_discovery_cells:
        Arc<HashMap<SpatialCell, Vec<&'static crate::dungeon_defs::DungeonEntranceDef>>>,
    /// player_id → satiation + active debuffs (doc/HUNGER.md, doc/DEBUFF.md).
    /// Owner-private like gold; official NPCs have no entry (the exemption).
    hunger: Arc<RwLock<HashMap<PlayerId, hunger::HungerData>>>,
    mana: Arc<RwLock<HashMap<PlayerId, mana::ManaData>>>,
    food_regeneration: Arc<RwLock<HashMap<PlayerId, hunger::FoodRegeneration>>>,
    /// Regen sweep counter: Hungry players heal on alternate sweeps (×0.5).
    regen_ticks: Arc<std::sync::atomic::AtomicU64>,
    /// Lit campfires keyed by id, expired by `tick_campfires`.
    campfires: Arc<RwLock<HashMap<u64, hunger::CampfireEntry>>>,
    /// One grill cast per player, resolved by `tick_grills`.
    grill_sessions: Arc<RwLock<HashMap<PlayerId, hunger::GrillSession>>>,
    /// One mining cast per player, resolved by `tick_mining`.
    mining_sessions: Arc<RwLock<HashMap<PlayerId, mining::MiningSession>>>,
    /// `mining_sessions.len()` mirror for the per-move cancel check.
    mining_active: Arc<std::sync::atomic::AtomicUsize>,
    /// Laid-out stalls keyed by owner: every owner move checks the leash, and
    /// one stall per owner is the rule anyway.
    stalls: Arc<RwLock<HashMap<PlayerId, stall::StallEntry>>>,
    /// Standing tip hats keyed by owner: every owner move checks the leash,
    /// so the lookup has to be O(1) rather than a scan.
    tip_hats: Arc<RwLock<HashMap<PlayerId, onlinerpg_shared::tip_hat::TipHat>>>,
    /// Served table meals keyed by id, expired by `tick_meals`.
    meals: Arc<RwLock<HashMap<u64, meal::MealEntry>>>,
    /// Live player-to-player trade sessions and pending requests
    /// (doc/TRADE.md). Ranked above `player_gold`/`inventories`.
    player_trades: Arc<RwLock<player_trade::PlayerTrades>>,
    teleport_departures: Arc<std::sync::Mutex<HashSet<PlayerId>>>,
}

impl GameState {
    /// The `OUT_OF_COMBAT_MS` clock shared by regen, /escape, and summons.
    pub(crate) fn in_combat(player: &Player) -> bool {
        Self::now_ms().saturating_sub(player.last_combat_at) < OUT_OF_COMBAT_MS
    }

    /// Movement, a landed attack, death and disconnect all break cast-type
    /// concentration (fishing, grilling, mining) at the same chokepoints.
    pub(crate) async fn cancel_concentration_if_active(&self, player_id: &PlayerId) {
        self.cancel_fishing_if_active(player_id).await;
        self.cancel_grill_if_active(player_id).await;
        self.cancel_mining_if_active(player_id).await;
        self.cancel_live_instrument_if_active(player_id).await;
    }

    /// Replace `npc_name`'s schedule, parsing each entry's `at` condition.
    /// Entries with an invalid condition never activate.
    pub fn set_npc_schedule(&self, npc_name: &str, mut entries: Vec<ScheduleEntry>) {
        for e in parse_conditions(&mut entries) {
            warn!("Schedule entry for {npc_name}: {e}");
        }
        self.npc_schedules
            .write()
            .expect("npc schedules lock poisoned")
            .insert(npc_name.to_string(), entries);
    }

    /// Store a schedule under the character name its directory id maps to.
    /// Ids outside the registry are ignored: such NPCs have no server-side
    /// rules keyed on schedules.
    pub fn set_npc_schedule_for_id(&self, npc_id: &str, entries: Vec<ScheduleEntry>) {
        match crate::npc_defs::npc_defs().npc_name_by_id(npc_id) {
            Some(npc_name) => self.set_npc_schedule(npc_name, entries),
            None => warn!("Schedule for unknown NPC id {npc_id} not tracked"),
        }
    }

    pub async fn load_npc_schedules(&self, npc_io: &crate::npc_schedule::NpcIO) {
        let names = match npc_io.list_npcs().await {
            Ok(names) => names,
            Err(e) => return warn!("Failed to list NPC schedules: {e}"),
        };
        for name in names {
            match npc_io.read_schedule(&name).await {
                Ok(file) => self.set_npc_schedule_for_id(&name, file.schedule),
                Err(e) => warn!("Failed to read schedule for {name}: {e}"),
            }
        }
    }

    /// Write `name`'s schedule file and refresh the in-memory copy, so sleep
    /// decisions never go stale against what's on disk.
    pub async fn update_npc_schedule(
        &self,
        npc_io: &crate::npc_schedule::NpcIO,
        name: &str,
        file: crate::npc_schedule::ScheduleFile,
    ) -> std::io::Result<()> {
        npc_io.write_schedule(name, &file).await?;
        self.set_npc_schedule_for_id(name, file.schedule);
        Ok(())
    }

    pub fn is_npc_asleep(&self, npc_name: &str) -> bool {
        self.with_active_npc_schedule(npc_name, ScheduleEntry::is_sleeping)
            .unwrap_or(false)
    }

    /// Whether the NPC's schedule has it using something (a seat, a bed)
    /// rather than standing at its post.
    pub fn is_npc_occupied(&self, npc_name: &str) -> bool {
        self.with_active_npc_schedule(npc_name, |entry| entry.action.is_some())
            .unwrap_or(false)
    }

    pub fn npc_login_schedule(&self, npc_name: &str) -> Option<ScheduleEntry> {
        let definition = crate::npc_defs::npc_defs().get_by_npc_name(npc_name)?;
        if !definition.spawn_at_schedule {
            return None;
        }
        self.with_active_npc_schedule(npc_name, ScheduleEntry::clone)
            .filter(|entry| {
                entry.pos.iter().all(|value| value.is_finite())
                    && entry.rotation.is_finite()
                    && i8::try_from(entry.floor_level).is_ok()
            })
    }

    pub(super) fn npc_respawn_schedule(&self, npc_name: &str) -> Option<ScheduleEntry> {
        let definition = crate::npc_defs::npc_defs().get_by_npc_name(npc_name)?;
        if !definition.respawn_at_spawn {
            return None;
        }
        self.npc_schedules
            .read()
            .expect("npc schedules lock poisoned")
            .get(npc_name)?
            .first()
            .filter(|entry| {
                entry.pos.iter().all(|value| value.is_finite())
                    && entry.rotation.is_finite()
                    && i8::try_from(entry.floor_level).is_ok()
            })
            .cloned()
    }

    fn with_active_npc_schedule<R>(
        &self,
        npc_name: &str,
        f: impl FnOnce(&ScheduleEntry) -> R,
    ) -> Option<R> {
        let datetime = self.current_game_datetime();
        let schedules = self
            .npc_schedules
            .read()
            .expect("npc schedules lock poisoned");
        let schedule = schedules.get(npc_name)?;
        let (active, _) = resolve_active_schedule(
            schedule,
            Some(onlinerpg_shared::schedule::schedule_period(&datetime)),
            Some(u32::from(datetime.hour)),
            Some(u32::from(datetime.minute)),
            Some(onlinerpg_shared::moon::is_serin_dark_day(
                onlinerpg_shared::moon::game_day_index(&datetime),
            )),
        );
        active.map(|i| f(&schedule[i]))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        monster_defs: MonsterDefs,
        item_defs: ItemDefs,
        world_drop_defs: crate::world_drop_defs::WorldDropDefs,
        initial_datetime: crate::types::GameDateTime,
        housing_io: Arc<HousingIO>,
        terrain_io: Arc<onlinerpg_terrain::io::TerrainIO>,
        no_spawn_zones: Vec<NoSpawnZone>,
        dungeon_defs: crate::dungeon_defs::DungeonDefs,
        height_sampler: Arc<onlinerpg_terrain::height::HeightSampler>,
        water_sampler: Arc<onlinerpg_terrain::water::WaterSampler>,
        splat_sampler: Arc<onlinerpg_terrain::splat::SplatSampler>,
        cape_textures: Arc<crate::cape_texture::CapeTextureStore>,
    ) -> Self {
        let (broadcast_tx, _) = broadcast::channel(1000);
        let dungeon_discovery_cells = Arc::new(dungeon::discovery_cells(&dungeon_defs));
        let interest = interest::Interest::default();
        let chase_poses = interest.chase_poses.clone();

        Self {
            terrain_io,
            combat_audit: Arc::new(combat_audit::CombatAudit::default()),
            interest: Arc::new(std::sync::Mutex::new(interest)),
            players: Arc::new(RwLock::new(HashMap::new())),
            player_ids_by_name: Arc::new(RwLock::new(HashMap::new())),
            movement_regions: Arc::default(),
            goal_moves: Arc::default(),
            player_action_versions: Arc::new(RwLock::new(HashMap::new())),
            path_search: Arc::new(path_search::PathSearchPool::default()),
            last_player_attacks: Arc::new(RwLock::new(HashMap::new())),
            player_attack_holds: Arc::new(RwLock::new(HashMap::new())),
            auto_attacks: Arc::new(RwLock::new(HashMap::new())),
            attack_schedule: Arc::default(),
            attack_wakeup: Arc::default(),
            last_dagger_skills: Arc::new(RwLock::new(HashMap::new())),
            player_spatial_cells: Arc::new(RwLock::new(SpatialIndex::default())),
            monsters: Arc::new(RwLock::new(monster::MonsterRegistry::default())),
            music_performances: Arc::new(RwLock::new(HashMap::new())),
            dance_beats: Arc::new(RwLock::new(Default::default())),
            dance_join_limits: Arc::new(std::sync::Mutex::new(HashMap::new())),
            live_instrument_players: Arc::new(RwLock::new(HashSet::new())),
            live_instruments_active: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            broadcast_tx,
            server_notice: Arc::new(RwLock::new(None)),
            game_clock: Arc::new(std::sync::RwLock::new(GameClock {
                start_real: Instant::now(),
                start_game_seconds: Self::datetime_to_total_game_seconds(&initial_datetime),
            })),
            weather: Arc::new(std::sync::RwLock::new(None)),
            npc_schedules: Arc::new(std::sync::RwLock::new(HashMap::new())),
            monster_defs,
            item_defs,
            world_drop_defs,
            id_state: Arc::new(RwLock::new(IdState::default())),
            account_sessions: Arc::new(RwLock::new(HashMap::new())),
            deferred_account_sessions: Arc::default(),
            lingering_bodies: Arc::new(RwLock::new(HashMap::new())),
            account_activities: Arc::new(RwLock::new(HashMap::new())),
            pending_gold_sources: Arc::new(RwLock::new(HashMap::new())),
            pending_weapon_enchant_failures: Arc::new(RwLock::new(Vec::new())),
            pending_gold_sinks: Arc::new(RwLock::new(HashMap::new())),
            pending_loot_tally: Arc::default(),
            pending_field_raid_events: Arc::default(),
            pending_field_raid_records: Arc::default(),
            statues: Arc::default(),
            next_account_session: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            direct_channels: Arc::new(RwLock::new(HashMap::new())),
            account_watches: Arc::default(),
            player_watches: Arc::default(),
            player_characters: Arc::new(RwLock::new(HashMap::new())),
            xp_recovery: Arc::new(RwLock::new(HashMap::new())),
            player_gold: Arc::new(RwLock::new(HashMap::new())),
            player_skills: Arc::new(RwLock::new(HashMap::new())),
            dirty_skills: Arc::new(RwLock::new(HashSet::new())),
            fishing_sessions: Arc::new(RwLock::new(HashMap::new())),
            fishing_active: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            #[cfg(test)]
            fishing_hook_roll: Arc::new(std::sync::Mutex::new(1.0)),
            water_check_tick: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            next_fishing_session: Arc::new(std::sync::atomic::AtomicU64::new(1)),
            height_sampler,
            water_sampler,
            splat_sampler,
            tree_sampler: Arc::default(),
            #[cfg(test)]
            wildlife_enabled: false,
            #[cfg(test)]
            ambient_spawns_enabled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            logins_paused: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            monster_brains: Arc::new(Mutex::new(monster_ai::ServerBrains::new())),
            chase_poses,
            player_velocities: Arc::default(),
            housing_io,
            cape_textures,
            dirty_players: Arc::new(RwLock::new(HashSet::new())),
            dirty_inventories: Arc::new(RwLock::new(HashSet::new())),
            party_position_dirty: Arc::new(RwLock::new(HashSet::new())),
            party_vitals_dirty: Arc::new(RwLock::new(HashSet::new())),
            persistence_lock: Arc::new(Mutex::new(())),
            character_session_lock: Arc::new(Mutex::new(())),
            open_doors: Arc::new(RwLock::new(HashSet::new())),
            passability: Arc::new(passability_snapshot::PassabilityStore::default()),
            bridge_decks: Arc::new(std::sync::RwLock::new(HashMap::new())),
            rain_shelters: Arc::new(std::sync::RwLock::new(HashMap::new())),
            respawn_beds: Arc::new(std::sync::RwLock::new(Vec::new())),
            beds: Arc::new(std::sync::RwLock::new(HashMap::new())),
            interaction_furniture: Arc::new(std::sync::RwLock::new(HashMap::new())),
            open_object_doors: Arc::new(std::sync::RwLock::new(HashSet::new())),
            notice_cooldowns: Arc::default(),
            mail_cooldowns: Arc::default(),
            shout_cooldowns: Arc::default(),
            crystal_cooldowns: Arc::default(),
            notice_papers: Arc::default(),
            field_raid: Arc::new(tokio::sync::Mutex::new(None)),
            field_boss_sites: Arc::new(std::sync::RwLock::new(Vec::new())),
            estate_defenses: Arc::default(),
            estate_defenders: Arc::default(),
            disgraces: Arc::default(),
            seasonal_props: Arc::default(),
            woken_stand_in: Arc::new(std::sync::RwLock::new(None)),
            bed_rest_started: Arc::new(RwLock::new(HashMap::new())),
            dining: Arc::new(std::sync::RwLock::new(HashMap::new())),
            no_spawn_zones,
            inventories: Arc::new(RwLock::new(HashMap::new())),
            pet_clock: Arc::new(std::sync::atomic::AtomicI64::new(-1)),
            pet_weight_warnings: Arc::default(),
            shelter_meals: Default::default(),
            ground_items: Default::default(),
            item_store: Default::default(),
            next_item_instance_id: Arc::new(RwLock::new(1)),
            deals: Arc::new(RwLock::new(HashMap::new())),
            deal_ledgers: Arc::new(RwLock::new(deals::DealLedgers::default())),
            npc_salary_last_day: Arc::new(RwLock::new(None)),
            land_tax_last_month: Arc::new(tokio::sync::Mutex::new(None)),
            estate_chests: Arc::new(RwLock::new(estate_storage::EstateChestIndex::default())),
            pending_estate_evictions: Arc::new(RwLock::new(HashSet::new())),
            pending_maid_recalls: Arc::default(),
            fences: Arc::new(RwLock::new(fence::FenceIndex::default())),
            roads: Arc::new(std::sync::OnceLock::new()),
            guard_notices_checked: Arc::default(),
            road_snow: Arc::default(),
            watch_roll: Arc::default(),
            maid_office: Arc::default(),
            mercenary_office: Arc::default(),
            mercenary_office_loaded: Arc::default(),
            admin_follows: Arc::default(),
            pricing: Arc::new(RwLock::new(Default::default())),
            dungeon_reset: Arc::new(RwLock::new(Default::default())),
            dungeon_defs,
            dungeons: Arc::new(RwLock::new(HashMap::new())),
            dungeon_variants: Arc::default(),
            dungeon_monsters: Arc::new(RwLock::new(HashMap::new())),
            open_shops: Arc::new(RwLock::new(HashMap::new())),
            parties: Arc::new(RwLock::new(party::Parties::default())),
            abilities: Arc::new(RwLock::new(abilities::Abilities::default())),
            buybacks: Arc::new(RwLock::new(HashMap::new())),
            blocked_names: Arc::new(RwLock::new(HashMap::new())),
            friends: Arc::new(RwLock::new(friends::Friends::default())),
            families: Arc::new(RwLock::new(family::Families::default())),
            whisper_partners: Arc::new(RwLock::new(HashMap::new())),
            muted_until: Arc::new(RwLock::new(HashMap::new())),
            chest_opens: Arc::new(RwLock::new(HashMap::new())),
            key_finds: Arc::new(RwLock::new(HashMap::new())),
            boss_damage: Arc::new(RwLock::new(HashMap::new())),
            player_titles: Arc::new(RwLock::new(HashMap::new())),
            dungeon_discoveries: Arc::new(RwLock::new(HashMap::new())),
            pending_discovery_saves: Arc::new(RwLock::new(Vec::new())),
            dungeon_kills: Arc::new(RwLock::new(HashMap::new())),
            pending_dungeon_kills: Arc::new(RwLock::new(HashMap::new())),
            dungeon_discovery_cells,
            hunger: Arc::new(RwLock::new(HashMap::new())),
            mana: Arc::new(RwLock::new(HashMap::new())),
            food_regeneration: Arc::new(RwLock::new(HashMap::new())),
            regen_ticks: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            campfires: Arc::new(RwLock::new(HashMap::new())),
            grill_sessions: Arc::new(RwLock::new(HashMap::new())),
            mining_sessions: Arc::new(RwLock::new(HashMap::new())),
            mining_active: Arc::new(std::sync::atomic::AtomicUsize::new(0)),
            stalls: Arc::new(RwLock::new(HashMap::new())),
            tip_hats: Arc::new(RwLock::new(HashMap::new())),
            meals: Arc::new(RwLock::new(HashMap::new())),
            player_trades: Arc::new(RwLock::new(player_trade::PlayerTrades::default())),
            teleport_departures: Arc::default(),
        }
    }

    /// Uploaded cape textures: session tokens, the blocklist and reports.
    pub fn cape_textures(&self) -> &crate::cape_texture::CapeTextureStore {
        &self.cape_textures
    }

    /// Flat distance from town — the spawn point, the same "town" respawn and
    /// return-to-town already use. A second settlement must be added here
    /// before it ships, or its surroundings count as deep frontier.
    pub(crate) fn town_distance(&self, position: &crate::types::Position) -> f32 {
        crate::world_config::world_config()
            .spawn_position
            .position()
            .dist_xz_sq(position)
            .sqrt()
    }

    /// Evict terrain tiles idle since the previous sweep from every sampler.
    pub async fn sweep_terrain_caches(&self) -> usize {
        self.height_sampler.sweep_stale_tiles().await
            + self.water_sampler.sweep_stale_tiles().await
            + self.splat_sampler.sweep_stale_tiles().await
            + self.tree_sampler.sweep_stale_tiles().await
    }

    pub fn subscribe(&self) -> GameStateReceiver {
        self.broadcast_tx.subscribe()
    }

    pub async fn server_notice(&self) -> Option<String> {
        self.server_notice.read().await.clone()
    }

    pub async fn set_server_notice(&self, message: Option<String>) {
        *self.server_notice.write().await = message.clone();
        self.broadcast(ServerMessage::ServerNotice { message });
    }

    pub(crate) fn broadcast(&self, msg: ServerMessage) {
        assert_eq!(
            msg.delivery_class(),
            onlinerpg_shared::messages::DeliveryClass::Global
        );
        if let Some(bytes) = encode_server_msg(&msg) {
            let _ = self.broadcast_tx.send(BroadcastMessage { bytes });
        }
    }

    /// Toggle a door's is_open state (in-memory only, no disk I/O).
    /// Validates that the player is within 1.5m (XZ) and on the same floor.
    pub async fn toggle_house_door(
        &self,
        player_id: &PlayerId,
        house_id: &str,
        room_index: u32,
        wall_dir: WallDirection,
        segment_index: u32,
    ) -> Option<bool> {
        let house = match self.housing_io.find_house(house_id).await {
            Ok(Some(h)) => h,
            _ => {
                warn!("toggle_house_door: house {} not found", house_id);
                return None;
            }
        };

        let keys = self.house_movement_regions(&house);
        let (movement, predictions) = self.settle_movement_near(&house.origin, &keys).await;
        let _edit = self.world_edit_guard().await;
        let house = self.housing_io.find_house(house_id).await.ok()??;
        if !self.house_movement_regions(&house).is_subset(&keys) {
            return None;
        }
        let result = async {
            let (player_pos, _, player_floor, _) = self.player_pose(player_id).await?;
            let room = house.rooms.get(room_index as usize)?;

            // Validate door exists
            let seg = room.wall(wall_dir).get(segment_index as usize)?;
            if !seg.variant.is_openable() {
                return None;
            }

            // Validate distance and floor
            if let Err(reason) = door_reach(
                room,
                &house.origin,
                wall_dir,
                segment_index,
                &player_pos,
                player_floor,
            ) {
                warn!(
                    "toggle_house_door refused: {} at ({:.1},{:.1},{:.1}) floor {} -> house {} room {} {:?} segment {}: {}",
                    self.player_name_of(player_id).await,
                    player_pos.x,
                    player_pos.y,
                    player_pos.z,
                    player_floor,
                    house_id,
                    room_index,
                    wall_dir,
                    segment_index,
                    reason
                );
                return None;
            }

            // Toggle in-memory state; both halves of a double door move together
            // (the partner may sit in the adjacent room's wall)
            let ri = room_index as usize;
            let si = segment_index as usize;
            let partner = onlinerpg_shared::housing::door_partner(&house.rooms, ri, wall_dir, si);
            let refs = [Some((ri, si)), partner];
            let mut key = DoorKey {
                house_id: house_id.to_string(),
                room_index,
                wall_dir,
                segment_index,
            };
            if self.open_doors.read().await.contains(&key) {
                let segments: Vec<_> = refs
                    .iter()
                    .flatten()
                    .map(|&(r, s)| {
                        let room = &house.rooms[r];
                        let ((x, z, _), (nx, nz, _)) =
                            onlinerpg_shared::pathfinding::door_cells(room, wall_dir, s);
                        let ox = house.origin.x.floor() + room.local_x as f32;
                        let oz = house.origin.z.floor() + room.local_z as f32;
                        if x != nx {
                            let edge = ox + (x + nx) as f32 * 0.5 + 0.5;
                            [edge, oz + z as f32, edge, oz + z as f32 + 1.0]
                        } else {
                            let edge = oz + (z + nz) as f32 * 0.5 + 0.5;
                            [ox + x as f32, edge, ox + x as f32 + 1.0, edge]
                        }
                    })
                    .collect();
                if self
                    .doorway_occupied(room.floor_level as i8, &segments)
                    .await
                {
                    return Some(true);
                }
            }
            let is_open = {
                let mut open_doors = self.open_doors.write().await;
                let was_open = open_doors.contains(&key);
                for (r, s) in refs.into_iter().flatten() {
                    key.room_index = r as u32;
                    key.segment_index = s as u32;
                    if was_open {
                        open_doors.remove(&key);
                    } else {
                        open_doors.insert(key.clone());
                    }
                }
                !was_open
            };

            {
                let mut cache = self.passability_write();
                for (r, s) in refs.into_iter().flatten() {
                    onlinerpg_shared::pathfinding::update_door_edge(
                        &mut cache,
                        house_id,
                        &house.rooms[r],
                        wall_dir,
                        s,
                        is_open,
                    );
                }
            }

            let changes = refs
                .into_iter()
                .flatten()
                .map(|(r, s)| {
                    DoorId::house(house_id, r as u32, wall_dir, s as u32).state(Some(is_open))
                })
                .collect();
            let mut houses = vec![house];
            self.apply_open_door_state(&mut houses).await;
            self.publish_house_change(&houses[0], changes);
            Some(is_open)
        }
        .await;
        drop(movement);
        drop(_edit);
        self.send_direction_predictions(predictions).await;
        result
    }

    /// Served house data carries the live door state, not the file's.
    pub async fn apply_open_door_state(&self, houses: &mut [HouseData]) {
        let open_doors = self.open_doors.read().await;
        for house in houses.iter_mut() {
            for room in house.rooms.iter_mut() {
                for wall_dir in WallDirection::ALL {
                    for seg in room.wall_mut(wall_dir) {
                        if seg.variant.is_openable() {
                            seg.is_open = false;
                        }
                    }
                }
            }
        }
        for key in open_doors.iter() {
            let Some(house) = houses.iter_mut().find(|h| h.id == key.house_id) else {
                continue;
            };
            let Some(room) = house.rooms.get_mut(key.room_index as usize) else {
                continue;
            };
            if let Some(seg) = room
                .wall_mut(key.wall_dir)
                .get_mut(key.segment_index as usize)
            {
                seg.is_open = seg.variant.is_openable();
            }
        }
    }

    /// Re-seed the house's live open-door set from its persisted `is_open` flags.
    pub(crate) async fn reset_open_doors_for_house(&self, house: &HouseData) {
        let mut open_doors = self.open_doors.write().await;
        open_doors.retain(|k| k.house_id != house.id);
        for (ri, room) in house.rooms.iter().enumerate() {
            for wall_dir in WallDirection::ALL {
                for (si, seg) in room.wall(wall_dir).iter().enumerate() {
                    if seg.variant.is_openable() && seg.is_open {
                        open_doors.insert(DoorKey {
                            house_id: house.id.clone(),
                            room_index: ri as u32,
                            wall_dir,
                            segment_index: si as u32,
                        });
                    }
                }
            }
        }
    }

    /// Forget open-door state for a removed house; stale keys must not
    /// outlive the segment layout.
    pub(crate) async fn clear_open_doors_for_house(&self, house_id: &str) {
        self.open_doors
            .write()
            .await
            .retain(|k| k.house_id != house_id);
    }
}

/// Run a small auth-DB op off the async runtime (rusqlite blocks).
pub(super) async fn auth_db<T, F>(op: F) -> Result<T, crate::auth::AuthError>
where
    F: FnOnce() -> Result<T, crate::auth::AuthError> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(op)
        .await
        .map_err(|e| crate::auth::AuthError::Database(e.to_string()))?
}

const MAX_DOOR_DISTANCE: f32 = 2.0;

/// Why the player cannot work a door: a different floor, or out of range.
fn door_reach(
    room: &RoomData,
    house_origin: &Position,
    wall_dir: WallDirection,
    segment_index: u32,
    player_pos: &Position,
    player_floor: i8,
) -> Result<(), String> {
    // Exact floor match. Clients report 0 outdoors (entering a ground
    // floor door is floor 0 on both sides); negative floors are dungeon
    // depths and never match house doors.
    if player_floor != room.floor_level as i8 {
        return Err(format!("wrong floor, door floor {}", room.floor_level));
    }

    let seg_center = segment_index as f32 + 0.5;
    let local_x = room.local_x as f32;
    let local_z = room.local_z as f32;
    let size_x = room.size_x as f32;
    let size_z = room.size_z as f32;

    // Door world position (center of 1m segment along the wall)
    let (door_x, door_z) = match wall_dir {
        WallDirection::North => (local_x + seg_center, local_z),
        WallDirection::South => (local_x + seg_center, local_z + size_z),
        WallDirection::East => (local_x + size_x, local_z + seg_center),
        WallDirection::West => (local_x, local_z + seg_center),
    };
    let world_x = house_origin.x + door_x;
    let world_z = house_origin.z + door_z;

    // XZ distance check
    let dx = onlinerpg_shared::shortest_world_delta_x(world_x, player_pos.x);
    let dz = player_pos.z - world_z;
    let dist_sq = dx * dx + dz * dz;
    if dist_sq > MAX_DOOR_DISTANCE * MAX_DOOR_DISTANCE {
        return Err(format!(
            "too far, door ({world_x:.1},{world_z:.1}) dist {:.2}",
            dist_sq.sqrt()
        ));
    }

    Ok(())
}
