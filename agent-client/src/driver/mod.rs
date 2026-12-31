//! NPC LLM driver: receive game events, prompt an LLM, parse the response,
//! and translate the chosen actions into game-server commands. The
//! top-level loop (`llm_driver`) owns timing — debounce, min-interval,
//! per-tick combat — and delegates the heavy lifting to submodules.
//!
//! Submodule layout:
//! - `action`: the JSON shape of an LLM response and conversion to
//!   `ClientMessage`.
//! - `prompt`: format server events and the active schedule context into
//!   the prompt string sent to the LLM.
//! - `combat`: face the monster and send the attack tick.
//! - `walk`: the one walker — A* to a place or a moving target, doors,
//!   position corrections, and the step pacing they all share.
//! - `movement`: schedule transitions and the housing-data prefetch that
//!   lets pathfinding avoid buildings.
//! - `execute`: parse a response and run each action; returns the
//!   monster_id of the final attack so the loop can take over chasing it.

#[cfg(test)]
mod ability_tests;
mod action;
mod backoff;
#[cfg(test)]
mod backoff_tests;
mod campfire_meal;
mod combat;
#[cfg(test)]
mod combat_timing_tests;
mod execute;
mod long_route;
mod movement;
mod outcome;
#[cfg(test)]
mod player_trade_tests;
mod posting;
mod prompt;
mod skill_dodge;
mod unload_catch;
mod walk;

pub(crate) use unload_catch::BUYER as CATCH_BUYER;

pub use combat::tick_combat;
pub use prompt::format_event;
pub(crate) use prompt::player_within_event_range;
pub use skill_dodge::{
    combat_stop_reason, execute_skill_reaction, next_threatening_skill, parse_skill_reactions,
    try_auto_drink_potion, wait_for_combat_tick, AutoPotion, SkillReaction, SkillReactionOutcome,
    SkillReactions,
};
pub use walk::{walk, walk_configured, LostReason, WalkConfig, WalkTo, Walked};

use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use tokio::sync::Mutex;
use tracing::{debug, error, info, warn};

use crate::llm_scheduler::{LlmPriority, LlmScheduler, RequestPriority};
use crate::state::ServeRequest;
use crate::state::SharedState;
use onlinerpg_shared::schedule::ScheduleEntry;
use onlinerpg_shared::ClientMessage;

pub(crate) use action::wants_reroll;
pub(crate) use action::Roles;
pub use action::{
    parse_attack_action, parse_move_then_attack, ParsedAttackAction, ParsedMoveThenAttack,
};
use backoff::PromptBackoff;
use combat::{defend_self, load_attack_cooldown};
use execute::{append_memory, handle_response};
use movement::{
    check_schedule_transition, coverage_positions, keep_post_facing, maintain_scheduled_fishing,
    resolve_due_schedule,
};
use prompt::build_prompt;

/// Run actions as a turn would, without the driver loop. Returns the monster
/// a final attack left to fight. `may_say` vets each chat message first.
pub async fn run_actions(
    state: &Arc<Mutex<SharedState>>,
    actions: &[serde_json::Value],
    may_say: impl Fn(&str) -> bool,
) -> Option<(String, Option<bool>)> {
    let turn = serde_json::json!({ "actions": actions }).to_string();
    let mut turn = action::parse_turn_tolerant(&turn).ok()?;
    let said = turn.actions.len();
    turn.actions
        .retain(|a| !matches!(a, action::AgentAction::Say { message } if !may_say(message)));
    if turn.actions.len() < said {
        turn.errors
            .push("action \"say\": that chat command is not available to you".into());
    }
    execute::run_turn(state, turn, &None, &None, false).await
}

pub struct ActionDoc {
    pub names: &'static [&'static str],
    pub doc: &'static str,
}

/// The actions a player's own adventurer is taught.
pub fn adventurer_actions() -> Vec<ActionDoc> {
    action::action_docs(&Roles {
        adventurer: true,
        ..Default::default()
    })
}

#[derive(Debug)]
pub(crate) struct PromptSections {
    pub world_end: usize,
    pub memory_end: usize,
    pub context_end: usize,
    pub fresh_start: usize,
    pub suppressed_facilities: String,
}

#[derive(Debug)]
pub struct LlmPrompt {
    pub(crate) text: String,
    pub(crate) sections: Option<PromptSections>,
}

impl LlmPrompt {
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            sections: None,
        }
    }
}

impl std::ops::Deref for LlmPrompt {
    type Target = str;
    fn deref(&self) -> &str {
        &self.text
    }
}

impl std::fmt::Display for LlmPrompt {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

pub(crate) fn valid_turn(text: &str) -> bool {
    action::parse_turn_tolerant(text).is_ok()
}

#[async_trait]
pub trait LlmBackend: Send + Sync {
    async fn send_message(&self, content: &str) -> anyhow::Result<String>;
    async fn send_prompt(&self, prompt: &LlmPrompt) -> anyhow::Result<String> {
        self.send_message(prompt).await
    }
}

/// Load a system prompt layer from file. A `{{ACTIONS}}` slot is filled with
/// the action reference rendered from the parser's own spec table
/// (`action::ACTION_SPECS`), so the documented actions cannot drift from what
/// the parser accepts.
pub(crate) fn load_system_prompt(path: &str, roles: &Roles) -> anyhow::Result<String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| anyhow::anyhow!("Failed to read system prompt from {path}: {e}"))?;
    Ok(text
        .replace("{{ACTIONS}}", &action::action_reference(roles))
        .replace("{{ROLE_ACTIONS}}", &action::role_action_reference(roles)))
}

/// Render the surface-terrain summary without holding the state lock: a tile
/// cache miss hits disk or HTTP, and the lock also gates the NPC's
/// message-processing loop. The brief relock only snapshots the inputs.
async fn rendered_terrain_summary(state: &Arc<Mutex<SharedState>>) -> Option<String> {
    let job = state.lock().await.terrain_summary_job();
    match job {
        Some(job) => Some(job.render().await),
        None => None,
    }
}

/// Empty working directory for CLI backends — prompts are untrusted, so the
/// spawned CLI must not see the shared temp dir or the repo. Removed on drop.
pub struct RunDir(std::path::PathBuf);

const RUN_DIR_PREFIX: &str = "agent-client-";

impl RunDir {
    pub fn create() -> anyhow::Result<Self> {
        let dir = std::env::temp_dir().join(format!(
            "{RUN_DIR_PREFIX}{}-{}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir(&dir)
            .map_err(|e| anyhow::anyhow!("Failed to create run dir {}: {e}", dir.display()))?;
        Ok(Self(dir))
    }

    pub fn path(&self) -> &std::path::Path {
        &self.0
    }

    /// No live owner: the dir is gone, or the process that made it is.
    pub fn abandoned(path: &std::path::Path) -> bool {
        if !path.exists() {
            return true;
        }
        path.file_name()
            .and_then(|name| {
                name.to_str()?
                    .strip_prefix(RUN_DIR_PREFIX)?
                    .split('-')
                    .next()
            })
            .and_then(|pid| pid.parse::<u32>().ok())
            .is_some_and(|pid| pid != std::process::id() && !process_alive(pid))
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    // Signal 0 only checks; EPERM still means the process exists.
    let alive = unsafe { libc::kill(pid as libc::pid_t, 0) } == 0;
    alive || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(not(unix))]
fn process_alive(_pid: u32) -> bool {
    true
}

impl Drop for RunDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A curated standing spot beside one furniture piece — a sick-room bed, a
/// dining chair — keyed by the piece's placement id (arrives as `object_id`
/// on the respawn / sitting broadcast).
#[derive(Debug, Clone, serde::Deserialize)]
pub struct VisitSpot {
    #[serde(alias = "bed_object_id", alias = "chair_object_id")]
    pub object_id: u32,
    pub pos: [f32; 3],
    #[serde(default)]
    pub rotation: f32,
    #[serde(default)]
    pub floor_level: u8,
}

/// One answerable call: a sick-room bed or a seated guest.
#[derive(PartialEq, Eq, Hash)]
pub enum ClaimKey {
    Bed(u32),
    Guest(onlinerpg_shared::PlayerId),
    Meal(u64),
    /// Chair id and position bits.
    Seat(u32, u32, u32),
}

/// Process-wide claim board so two maids sharing an inn don't answer the
/// same call — the first to claim a bedside or a seated guest wins, the
/// other falls through to the next pending event. Best effort: a lost
/// race sending both is acceptable.
#[derive(Default)]
pub struct VisitClaims(std::sync::Mutex<std::collections::HashMap<ClaimKey, (String, Instant)>>);

impl VisitClaims {
    /// True when `who` may hold `key` for `ttl`: unclaimed, expired, or
    /// already theirs (which refreshes the hold).
    pub fn try_claim(&self, key: ClaimKey, who: &str, ttl: Duration) -> bool {
        let now = Instant::now();
        let mut m = self.0.lock().unwrap();
        m.retain(|_, (_, until)| now < *until);
        match m.get(&key) {
            Some((owner, _)) if owner != who => false,
            _ => {
                m.insert(key, (who.to_string(), now + ttl));
                true
            }
        }
    }

    /// Give `key` up if `who` holds it, so the next call can go elsewhere.
    pub fn release(&self, key: &ClaimKey, who: &str) {
        let mut m = self.0.lock().unwrap();
        if m.get(key).is_some_and(|(owner, _)| owner == who) {
            m.remove(key);
        }
    }

    /// Honours the TTL, unlike `release`, so an expired hold reads as free.
    pub fn holder(&self, key: &ClaimKey) -> Option<String> {
        let now = Instant::now();
        let m = self.0.lock().unwrap();
        m.get(key)
            .filter(|(_, until)| now < *until)
            .map(|(owner, _)| owner.clone())
    }
}

/// Configuration for the LLM driver loop.
pub struct DriverConfig {
    pub label: String,
    pub memory_file: Option<String>,
    /// JSON map of player name -> accumulated favor, loaded at startup and
    /// rewritten whenever the LLM's `favor` deltas change it.
    pub favor_file: Option<String>,
    pub min_interval: Duration,
    /// Floor between prompts once an urgent event is pending — a player
    /// talking to us shouldn't wait out the routine cadence.
    pub urgent_min_interval: Duration,
    /// Floor for prompts that only routine events woke, outside a live
    /// exchange.
    pub routine_min_interval: Duration,
    pub debounce: Duration,
    pub idle_interval: Duration,
    pub activity_window: Duration,
    /// Think even with nobody watching. Off only for operator-run registry
    /// NPCs, whose LLM calls come out of the project's budget.
    pub always_active: bool,
    pub schedule: Vec<ScheduleEntry>,
    /// Bedside spots in the inn's sick room; a respawn in one of these beds
    /// sends the NPC to stand at the matching spot and greet the woken.
    pub sickroom: Vec<VisitSpot>,
    /// Walk over to guests who sit down on a chair nearby and take their
    /// order. For NPCs that wait tables (the inn maid).
    pub serve_tables: bool,
    /// Stand behind a customer who sits down nearby and ask what they would like changed (the hairdresser).
    pub salon: bool,
    /// Take down expired notices from boards in sight during the day.
    pub notice_rounds: bool,
    /// Character names of every table-waiting NPC: never anyone's guest.
    pub maid_names: HashSet<String>,
    /// Curated order-taking spots for known chairs.
    pub tables: Vec<VisitSpot>,
    /// Shared with the process's other NPCs so only one answers each call.
    pub claims: Arc<VisitClaims>,
    /// HTTP base URL for the game server API (e.g. "http://127.0.0.1:10007").
    pub api_base_url: String,
}

/// Synthetic schedule entry for a visit — reuses the schedule walk
/// (waypointless, exact final rotation, cross-floor force move).
fn visit_entry(spot: &VisitSpot, label: &str) -> ScheduleEntry {
    ScheduleEntry {
        pos: spot.pos,
        rotation: spot.rotation,
        floor_level: spot.floor_level,
        label: Some(label.to_string()),
        ..Default::default()
    }
}

async fn fetch_meal(state: &Arc<Mutex<SharedState>>) {
    let kitchen = {
        let s = state.lock().await;
        if let Some(post) = &s.maid_posting {
            let Some(entry) = posting::soup_pot(post) else {
                return;
            };
            entry
        } else {
            ScheduleEntry {
                pos: [-1446.5, 1.316, 4745.5],
                rotation: -90.0,
                label: Some("the inn kitchen prep table".into()),
                ..Default::default()
            }
        }
    };
    movement::execute_schedule_move(state, &kitchen).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
}

fn is_staff(
    s: &SharedState,
    pid: &onlinerpg_shared::PlayerId,
    maid_names: &HashSet<String>,
) -> bool {
    s.nearby_players
        .get(pid)
        .is_some_and(|p| maid_names.contains(&p.name))
}

/// A meal seat just reached needs a cue: nothing else wakes an NPC at the
/// table, and the idle poll is an hour away.
async fn announce_seat(
    state: &Arc<Mutex<SharedState>>,
    schedule: &[ScheduleEntry],
    active: Option<usize>,
    serve_tables: bool,
) {
    let Some(entry) = active.map(|i| &schedule[i]) else {
        return;
    };
    if entry.action.as_deref() != Some(crate::state::SIT_OBJECT_TYPE)
        || entry.seat_only
        || entry.home_meal.is_some()
    {
        return;
    }
    if entry.condition == Some(onlinerpg_shared::schedule::ScheduleCondition::Rain) {
        state.lock().await.push_ambient_event(
            "[Schedule] You are resting inside the inn until the rain clears. Relax, listen to \
             the rain, or chat quietly; keep your stall and instruments packed away."
                .to_string(),
        );
        return;
    }
    if entry.seeks_seat() && state.lock().await.own_chair().is_none() {
        return;
    }
    state
        .lock()
        .await
        .push_ambient_event(prompt::dining_arrival_event(
            entry.display_label(),
            serve_tables,
        ));
}

/// Chair x, z and rotation.
type SeatPose = (f32, f32, Option<f32>);

/// A guest seated on a chair on our floor within `reach` of us, and that chair's position and rotation.
/// The broadcast position is where the guest stood when they clicked the chair (the sit never re-sends
/// a move), so the chair comes from its placement where one is known.
fn seated_guest<'a>(
    s: &'a SharedState,
    guest_id: &onlinerpg_shared::PlayerId,
    reach: f32,
) -> Option<(&'a onlinerpg_shared::Player, SeatPose)> {
    let me = s.self_player.as_ref()?;
    let p = s.nearby_players.get(guest_id)?;
    if p.object_type.as_deref() != Some(crate::state::SIT_OBJECT_TYPE)
        || p.floor_level != me.floor_level
        || p.floor_level < 0
    {
        return None;
    }
    let seat = p
        .object_id
        .and_then(|id| {
            s.furniture_pose(
                crate::state::SIT_OBJECT_TYPE,
                id,
                p.position.x,
                p.position.z,
            )
        })
        .map_or((p.position.x, p.position.z, None), |(x, z, rotation)| {
            (x, z, Some(rotation))
        });
    (crate::geom::PlanarDelta::to_xz(&me.position, seat.0, seat.1).dist <= reach)
        .then_some((p, seat))
}

/// The seated guest's name and a schedule entry standing beside them,
/// facing the seat. `None` when the guest is gone, off their chair, on
/// another floor, or beyond serving range.
fn table_entry(
    s: &SharedState,
    guest_id: &onlinerpg_shared::PlayerId,
    tables: &[VisitSpot],
) -> Option<(String, ScheduleEntry)> {
    let (p, (seat_x, seat_z, _)) = seated_guest(s, guest_id, TABLE_SERVICE_RADIUS)?;
    let label = "the guest's table";
    // A curated spot for this chair wins over the computed one.
    if let Some(t) = tables.iter().find(|t| p.object_id == Some(t.object_id)) {
        return Some((p.name.clone(), visit_entry(t, label)));
    }
    let entry = chair_flank_entry(s, seat_x, seat_z, p.floor_level as u8, p.position.y, label);
    Some((p.name.clone(), entry))
}

/// How far behind a salon chair the hairdresser stands, and how near a chair must be to count as hers.
const SALON_STAND_BEHIND: f32 = 0.8;
const SALON_CHAIR_RANGE: f32 = 6.0;

/// The seated customer's name and a schedule entry standing behind their chair, facing the way they face.
fn salon_entry(
    s: &SharedState,
    guest_id: &onlinerpg_shared::PlayerId,
) -> Option<(String, ScheduleEntry)> {
    let (p, (x, z, rotation)) = seated_guest(s, guest_id, SALON_CHAIR_RANGE)?;
    let rotation = rotation?;
    // A chair turned 0° faces +Z.
    let (sin, cos) = rotation.to_radians().sin_cos();
    Some((
        p.name.clone(),
        ScheduleEntry {
            pos: [
                x - sin * SALON_STAND_BEHIND,
                s.self_player.as_ref()?.position.y,
                z - cos * SALON_STAND_BEHIND,
            ],
            rotation,
            floor_level: p.floor_level as u8,
            label: Some("behind the customer's chair".to_string()),
            ..Default::default()
        },
    ))
}

/// What the hairdresser is told as each customer near her gets up: a compliment for a changed look,
/// a light send-off otherwise.
fn salon_farewells(s: &mut SharedState) {
    for (id, restyled) in s.drain_recent_risings() {
        let Some(name) = s.self_player.as_ref().and_then(|me| {
            let p = s.nearby_players.get(&id).filter(|p| !p.is_official_npc)?;
            let near = crate::geom::PlanarDelta::to_xz(&me.position, p.position.x, p.position.z);
            (near.dist <= SALON_CHAIR_RANGE).then(|| p.name.clone())
        }) else {
            continue;
        };
        s.push_ambient_event(if restyled {
            format!(
                "[Salon] {name} has just had their look changed in your salon and is getting up \
                 from the chair. Tell them in one short, warm line of your own how well the new \
                 look suits them."
            )
        } else {
            format!(
                "[Salon] {name} is getting up from your salon chair without changing anything. \
                 Tell them in one short, easy line of your own that they are welcome back \
                 whenever they change their mind."
            )
        });
    }
}

/// A standing spot beside the chair at `(seat_x, seat_z)`, facing it: the
/// nearest open cell of the four flanking it — solid neighbours (the table,
/// sibling chairs) are sealed and drop out.
fn chair_flank_entry(
    s: &SharedState,
    seat_x: f32,
    seat_z: f32,
    floor: u8,
    y: f32,
    label: &str,
) -> ScheduleEntry {
    let (mx, mz) = s
        .self_player
        .as_ref()
        .map_or((seat_x, seat_z), |p| (p.position.x, p.position.z));
    let (ccx, ccz) = (seat_x.floor() + 0.5, seat_z.floor() + 0.5);
    let d2 = |(x, z): (f32, f32)| (x - mx).powi(2) + (z - mz).powi(2);
    let (x, z) = onlinerpg_shared::pathfinding::DIRS
        .iter()
        .map(|&(dx, dz)| (ccx + dx as f32, ccz + dz as f32))
        .filter(|&(x, z)| s.cell_open(x, z, floor))
        .min_by(|&a, &b| d2(a).total_cmp(&d2(b)))
        // Every flank is solid: the nearest open neighbour of the seat.
        .unwrap_or_else(|| s.walkable_near(seat_x, seat_z, floor));
    let rotation = crate::geom::PlanarDelta::xz(x, z, seat_x, seat_z)
        .rotation()
        .to_degrees();
    ScheduleEntry {
        pos: [x, y, z],
        rotation,
        floor_level: floor,
        label: Some(label.to_string()),
        ..Default::default()
    }
}

/// Plates within serving range whose guest is no longer on the chair they
/// were served to (stood up, walked off, or logged out). Our own plate is
/// never ours to clear.
fn abandoned_plates(s: &SharedState) -> Vec<&onlinerpg_shared::meal::Meal> {
    let Some(me) = s.self_player.as_ref() else {
        return Vec::new();
    };
    s.meals
        .values()
        .filter(|m| m.floor_level == me.floor_level && Some(m.for_player) != s.self_player_id)
        .filter(|m| {
            crate::geom::PlanarDelta::to_xz(&me.position, m.position.x, m.position.z).dist
                <= TABLE_SERVICE_RADIUS
        })
        .filter(|m| {
            s.nearby_players.get(&m.for_player).is_none_or(|p| {
                !p.object_type
                    .as_deref()
                    .is_some_and(crate::state::is_seat_type)
                    || p.object_id != Some(m.seat_object_id)
            })
        })
        .collect()
}

/// The standing spot to clear `meal` from: beside its chair.
fn clear_entry(s: &SharedState, meal: &onlinerpg_shared::meal::Meal) -> Option<ScheduleEntry> {
    let me = s.self_player.as_ref()?;
    let floor = u8::try_from(me.floor_level).ok()?;
    let (sx, sz) = s
        .furniture_position(
            crate::state::SIT_OBJECT_TYPE,
            meal.seat_object_id,
            meal.position.x,
            meal.position.z,
        )
        .unwrap_or((meal.position.x, meal.position.z));
    Some(chair_flank_entry(
        s,
        sx,
        sz,
        floor,
        me.position.y,
        "the emptied table",
    ))
}

const NOTICE_ROUND_EVERY: Duration = Duration::from_secs(300);
/// Walk to the board, take the papers down, then the schedule walks back.
const NOTICE_ERRAND_DWELL: Duration = Duration::from_secs(20);

/// During the day shift: peeks every board in sight, and returns a walk to
/// the first one whose last peek showed an expired paper, with its id.
async fn notice_round_errand(state: &Arc<Mutex<SharedState>>) -> Option<(ScheduleEntry, u32)> {
    let mut s = state.lock().await;
    let on_duty = s.time_context().0 == Some(onlinerpg_shared::schedule::SchedulePeriod::Day);
    if !on_duty || s.player_trade_in_progress() || s.trade_busy {
        return None;
    }
    let me = s.self_player.clone()?;
    let boards = s
        .world_cache
        .read()
        .unwrap()
        .notice_boards_near(&me.position, crate::state::BOARD_SIGHT_M);
    let due = boards
        .iter()
        .map(|(_, b)| b)
        .find(|b| s.boards_with_expired_notices.contains(&b.id))
        .cloned();
    for (_, board) in &boards {
        let cmd = onlinerpg_shared::ClientMessage::PeekNoticeBoard {
            board: onlinerpg_shared::notice_board::NoticeBoardRef::Village {
                object_id: board.id,
            },
        };
        if let Err(e) = s.send_command(cmd).await {
            error!("Failed to peek notice board: {e}");
        }
    }
    let board = due?;
    s.boards_with_expired_notices.remove(&board.id);
    let entry = chair_flank_entry(
        &s,
        board.x,
        board.z,
        board.floor_level,
        board.y,
        "the notice board",
    );
    Some((entry, board.id))
}

const PATROL_LAP_PAUSE: Duration = Duration::from_secs(20);

/// A task the driver started. Dropping it aborts it, so it cannot outlive
/// the session the driver belongs to.
struct Spawned<T>(tokio::task::JoinHandle<T>);

impl<T: Send + 'static> Spawned<T> {
    fn spawn(task: impl std::future::Future<Output = T> + Send + 'static) -> Self {
        Self(tokio::spawn(task))
    }

    fn is_finished(&self) -> bool {
        self.0.is_finished()
    }
}

impl<T> Drop for Spawned<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

const POST_CHECK_EVERY: Duration = Duration::from_secs(5);
const SEAT_RETRY_EVERY: Duration = Duration::from_secs(20);

fn running(task: &Option<Spawned<()>>) -> bool {
    task.as_ref().is_some_and(|t| !t.is_finished())
}

/// The main LLM agent driver loop. Runs as a tokio task.
///
/// Ticks every ATTACK_COOLDOWN to send attack packets when there's an active
/// target. LLM calls are submitted to the shared scheduler so they don't block
/// combat and respect the global concurrency limit.
pub async fn llm_driver(
    state: Arc<Mutex<SharedState>>,
    invoker: Arc<dyn LlmBackend>,
    scheduler: LlmScheduler,
    config: DriverConfig,
) {
    let DriverConfig {
        label,
        memory_file,
        favor_file,
        min_interval,
        urgent_min_interval,
        routine_min_interval,
        debounce,
        idle_interval,
        activity_window,
        always_active,
        schedule: home_schedule,
        sickroom,
        serve_tables,
        salon,
        notice_rounds,
        maid_names,
        tables,
        claims,
        api_base_url,
    } = config;
    let (urgent_notify, combat_notify, employer_floor_notify) = {
        let s = state.lock().await;
        (
            s.urgent_notify.clone(),
            s.combat_notify.clone(),
            s.employer_floor_notify.clone(),
        )
    };

    // Wait until we're in the game
    loop {
        {
            let s = state.lock().await;
            if s.in_game {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    info!("[{label}] LLM driver: in game, ready.");
    // A hired official maid works her estate post instead (doc/MAID_HIRE.md).
    let mut schedule = home_schedule.clone();
    let mut posted: Option<(i64, Option<i64>)> = None;
    let shelters_from_rain = schedule.iter().any(|e| e.shelter_from_rain);

    // Operator announcements — what a web player reads once on the login
    // screen. Delivered as one-shot events for the same reason: the next
    // prompt carries them, then they drain away instead of riding every
    // world state.
    {
        let notices = fetch_announcements(&api_base_url).await;
        if !notices.is_empty() {
            info!("[{label}] {} server announcement(s) loaded", notices.len());
            let mut s = state.lock().await;
            for notice in notices {
                s.push_agent_event_quiet(format!("[Notice] {notice}"));
            }
        }
    }

    // Favor persists across sessions; the map feeds prompt rendering and
    // the keepsake gate from the first turn.
    if let Some(path) = &favor_file {
        match std::fs::read_to_string(path) {
            Ok(txt) if !txt.trim().is_empty() => match serde_json::from_str(&txt) {
                Ok(map) => state.lock().await.favor = map,
                Err(e) => warn!("[{label}] Ignoring unreadable favor file {path}: {e}"),
            },
            _ => {}
        }
    }

    state.lock().await.attack_cooldown = load_attack_cooldown();

    // Stagger idle polls: random offset so NPCs don't all poll at the same time
    let idle_stagger = {
        use rand::Rng;
        let secs = idle_interval.as_secs().max(1);
        Duration::from_secs(rand::thread_rng().gen_range(0..secs))
    };
    let mut last_prompt_at = Instant::now() - idle_stagger;
    let mut prompt_backoff = PromptBackoff::default();
    // The relocation count at targeting time; a teleport since drops the target.
    let mut attack_target: Option<(String, Option<bool>, u32)> = None;
    let mut llm_in_flight: Option<Spawned<Option<anyhow::Result<String>>>> = None;
    let mut prompt_pending_since: Option<Instant> = None;
    // Track last chat/combat activity to decide polling interval
    let mut last_activity_at = Instant::now() - idle_interval;
    // Track the highest urgency since the last prompt
    let mut pending_urgency = LlmPriority::Idle;
    let mut active_schedule: (Option<usize>, Option<u32>) = (None, None);
    let mut last_fishing_check = Instant::now();
    let mut campfire_meal: Option<(usize, campfire_meal::ScheduledCampfire)> = None;
    // A trip to sell the catch; it owns the body until it finishes.
    let mut unload_trip: Option<Spawned<()>> = None;
    let mut unload_retry_at: Option<Instant> = None;
    let mut tales = crate::tales::SetTales::default();
    // Our song count when the pending prompt offered a tale, so the gap is
    // measured from the offer rather than from whenever the reply lands.
    let mut tale_offered_at: Option<usize> = None;
    // Deadline for the LLM's wrap-up turn before a due schedule move; the
    // bool marks that a prompt containing the wrap-up notice was submitted.
    let mut wrapup: Option<(Instant, bool)> = None;
    let mut dead_since: Option<Instant> = None;
    // Visit (bedside or guest's table) in progress: when to give the spot
    // up and resume the schedule.
    let mut visit_until: Option<Instant> = None;
    // Guest prompts bypass debounce, normal pacing and audience checks, but honor error backoff.
    let mut force_prompt = false;
    // A table walk runs as a background task so the [Guest] prompt's LLM
    // round trip overlaps the walk instead of waiting for arrival.
    let mut visit_walk: Option<Spawned<()>> = None;
    let mut post_check_at = Instant::now() + POST_CHECK_EVERY;
    let mut seat_check_at = Instant::now();
    let mut seatless_noted = false;
    // A road-patrol lap walks in the background so the guard can talk on the way.
    let mut patrol_walk: Option<Spawned<()>> = None;
    // An off-duty wander, one pause and one walk at a time.
    let mut roam_walk: Option<Spawned<()>> = None;
    let mut weapon_checked_at = Instant::now();
    let mut next_lap_at = Instant::now();
    let mut next_notice_round = Instant::now() + NOTICE_ROUND_EVERY;
    // When each abandoned plate was first seen, so the maid gives the guest
    // a moment before clearing; plates served to us and when we ate them.
    let mut abandoned_since: std::collections::HashMap<u64, Instant> =
        std::collections::HashMap::new();
    // Plates served to us: `Some(since)` while waiting to eat, `None` once
    // the eat is sent and the `MealEaten` echo is awaited.
    let mut my_plates: std::collections::HashMap<u64, Option<Instant>> =
        std::collections::HashMap::new();
    // Guests this maid holds the claim on; released the moment they leave
    // the chair so a returning guest can be anyone's.
    let mut my_guests: std::collections::HashSet<onlinerpg_shared::PlayerId> =
        std::collections::HashSet::new();

    // The session keeps furniture around us fetched; a schedule's route reaches further.
    if !schedule.is_empty() {
        let world_cache = Arc::clone(&state.lock().await.world_cache);
        let route = coverage_positions(&schedule);
        crate::session::fetch_furniture_around(&world_cache, &route, &api_base_url, &label).await;
    }

    // A hired official maid or mercenary post arrives with the login snapshot.
    let (init_maid, mut merc_posted) = {
        let s = state.lock().await;
        (
            s.maid_posting.clone(),
            s.mercenary_posting.as_ref().map(|p| p.contract_id),
        )
    };
    if let Some(post) = init_maid {
        schedule = posting::schedule(&post);
        posted = Some((post.contract_id, post.pot.as_ref().map(|pot| pot.id)));
    }
    if merc_posted.is_some() {
        schedule = Vec::new();
    }
    let mut last_merc_ability_at: Option<Instant> = None;
    let merc_door_wait = Arc::new(std::sync::Mutex::new(MercDoorWait::default()));

    // Execute initial schedule move (go to correct position for current time)
    if !schedule.is_empty() {
        // Wait for first GameTimeSync to arrive (up to 10s)
        for _ in 0..20 {
            let has_time = { state.lock().await.schedule_period.is_some() };
            if has_time {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        if shelters_from_rain {
            crate::weather::refresh_sectors(&state, &api_base_url, &label).await;
        }
        let due = resolve_due_schedule(&state, &schedule).await;
        active_schedule =
            check_schedule_transition(&state, &schedule, active_schedule, due, &label).await;
        sync_tales(&mut tales, &schedule, active_schedule.0, &label);
        announce_seat(&state, &schedule, active_schedule.0, serve_tables).await;
    }

    // Send initial world state unless the NPC is asleep, or it only thinks
    // with an audience and has none.
    let is_sleeping = active_schedule.0.is_some_and(|i| schedule[i].is_sleeping());
    {
        let mut s = state.lock().await;
        if is_sleeping {
            discard_turn(&mut s);
            info!("[{label}] LLM driver: NPC is sleeping, skipping initial prompt");
        } else if always_active || s.has_nearby_human_players() {
            let priority = RequestPriority::new(LlmPriority::Routine);
            if let Some(urgency) = s.pending_event_urgency() {
                priority.promote(urgency.into());
            }
            s.queued_llm_priority = Some(priority.clone());
            let tale = tale_for(
                &tales,
                &schedule,
                active_schedule.0,
                &s,
                &mut tale_offered_at,
            );
            drop(s);
            info!("[{label}] LLM driver: queuing initial world state");
            let result = scheduler
                .submit_deferred(
                    &label,
                    priority,
                    run_prompt(
                        Arc::clone(&state),
                        Arc::clone(&invoker),
                        schedule.clone(),
                        active_schedule.0,
                        memory_file.clone(),
                        tale,
                        label.clone(),
                    ),
                )
                .await;
            if result.is_none() {
                finish_queue_wait(&mut *state.lock().await);
            }
            if let Some(response) = llm_response(result, &label, &mut prompt_backoff) {
                let has_action = active_schedule
                    .0
                    .is_some_and(|i| schedule[i].action.is_some());
                let skip_movement = {
                    let s = state.lock().await;
                    has_action || s.trade_busy || s.self_fishing || s.schedule_combat_active()
                };
                let target =
                    handle_response(&state, &response, &memory_file, &favor_file, skip_movement)
                        .await;
                let relocations = state.lock().await.relocations;
                attack_target = target.map(|(id, sprint)| (id, sprint, relocations));
                advance_tale_if_sung(&state, &mut tales, &mut tale_offered_at).await;
            }
            last_prompt_at = Instant::now();
        } else {
            discard_turn(&mut s);
            info!("[{label}] LLM driver: no human players nearby, skipping initial prompt");
        }
    }

    loop {
        {
            let (posting, merc_post) = {
                let s = state.lock().await;
                (s.maid_posting.clone(), s.mercenary_posting.clone())
            };
            let key = posting
                .as_ref()
                .map(|post| (post.contract_id, post.pot.as_ref().map(|pot| pot.id)));
            if key != posted {
                posted = key;
                schedule = match &posting {
                    Some(post) => posting::schedule(post),
                    None => home_schedule.clone(),
                };
                info!(
                    "[{label}] Maid post {}: {} schedule entries",
                    posting
                        .as_ref()
                        .map_or("ended", |post| post.estate_name.as_str()),
                    schedule.len()
                );
                active_schedule = (None, None);
            }
            let merc_key = merc_post.as_ref().map(|p| p.contract_id);
            if merc_key != merc_posted {
                merc_posted = merc_key;
                merc_door_wait.lock().unwrap().clear_all();
                if let Some(post) = &merc_post {
                    movement::stop_current_entry(&state, &schedule, active_schedule.0, &label)
                        .await;
                    schedule = Vec::new();
                    active_schedule = (None, None);
                    info!(
                        "[{label}] Mercenary post started for {}",
                        post.employer_name
                    );
                } else {
                    state.lock().await.cancel_follow();
                    schedule = home_schedule.clone();
                    active_schedule = (None, None);
                    info!("[{label}] Mercenary post ended; restoring home schedule");
                }
            }
        }
        decline_lapsed_trade(&state, &label).await;
        if shelters_from_rain {
            crate::weather::refresh_sectors(&state, &api_base_url, &label).await;
        }

        tokio::select! {
            _ = urgent_notify.notified() => {
                // Sets both the rate-limit floor below and the queue priority.
                let woken_by = LlmPriority::from(state.lock().await.take_wake_urgency());
                debug!("[{label}] LLM driver: woken by a {woken_by:?} event");
                // Player-run agents stay on the short cadence.
                if always_active {
                    last_activity_at = Instant::now();
                }
                pending_urgency = pending_urgency.min(woken_by);
                // Start the debounce window now, even mid-call: it then runs
                // alongside the in-flight prompt instead of only starting once
                // that one lands. Double-submission is already ruled out below.
                if prompt_pending_since.is_none() {
                    prompt_pending_since = Some(Instant::now());
                }
            }
            _ = combat_notify.notified(), if attack_target.is_some() => {}
            _ = employer_floor_notify.notified(), if merc_posted.is_some() => {}
            _ = tokio::time::sleep(Duration::from_secs(1)) => {}
        }

        // === Auto-respawn ===
        // Respawn as an LLM action needs a turn, and turns are skipped with
        // no audience — a dead NPC would otherwise stay dead forever. The
        // driver revives itself after a short delay.
        let self_dead = {
            let s = state.lock().await;
            s.in_game && s.self_player.as_ref().is_some_and(|p| p.health == 0)
        };
        if self_dead && dead_since.is_none() {
            info!(
                "[{label}] LLM driver: agent is dead, auto-respawn in {}s",
                RESPAWN_DELAY.as_secs()
            );
        }
        if respawn_due(self_dead, &mut dead_since, Instant::now()) {
            request_respawn(&state, &memory_file, &label).await;
        }
        if self_dead {
            let _ = state.lock().await.stop_auto_attack().await;
            attack_target = None;
            continue;
        }

        // === Combat tick ===
        if let Some((monster_id, sprint, targeted_at)) = attack_target.as_ref() {
            let relocated = state.lock().await.relocations != *targeted_at;
            if relocated || !tick_combat(&state, monster_id, *sprint).await {
                let mut s = state.lock().await;
                let _ = s.stop_auto_attack().await;
                s.forget_combat(monster_id);
                attack_target = None;
            }
        } else {
            defend_self(&state).await;
            let target = state.lock().await.assist_target();
            if let Some(monster_id) = target {
                info!("[{label}] Joining the fight against {monster_id}");
                let relocations = {
                    let mut s = state.lock().await;
                    s.cancel_follow();
                    s.relocations
                };
                attack_target = Some((monster_id, Some(true), relocations));
                patrol_walk = None;
            }
        }
        if merc_posted.is_some() {
            if let Some(notice) = tick_mercenary_duty(
                &state,
                attack_target.is_some(),
                &mut last_merc_ability_at,
                &merc_door_wait,
            )
            .await
            {
                state.lock().await.push_urgent_event_quiet(notice);
                prompt_pending_since = Some(Instant::now());
                pending_urgency = LlmPriority::Urgent;
                force_prompt = true;
                last_activity_at = Instant::now();
            }
        }
        // Protectors and self-defenders walk unarmed and draw for a fight.
        if weapon_checked_at.elapsed() >= Duration::from_secs(2) {
            weapon_checked_at = Instant::now();
            let mut s = state.lock().await;
            let striking = s
                .patrol_strike_until
                .is_some_and(|until| until > tokio::time::Instant::now());
            let armed = attack_target.is_some() || s.schedule_combat_active() || striking;
            if let Some(cmd) = s.stows_weapon().then(|| s.weapon_command(armed)).flatten() {
                if let Err(e) = s.send_background_command(cmd).await {
                    error!("[{label}] Failed to change weapon: {e}");
                }
            }
        }

        let sleeping_now = active_schedule.0.is_some_and(|i| schedule[i].is_sleeping());

        // === Visits: sick-room bedsides and guest tables ===
        // Both queue the same shape: the ambient event goes out before the
        // walk, the walk runs in the background, and the prompt is forced
        // out at once — the LLM round trip overlaps the walk, so the
        // greeting lands around arrival instead of a full round trip after.
        let mut visit: Option<Visit> = None;
        let estate_woken = if attack_target.is_none() {
            let mut s = state.lock().await;
            if s.maid_posting.is_some() {
                let guests = s.drain_estate_cot_guests();
                if visit_until.is_some() {
                    None
                } else {
                    s.maid_posting.as_ref().and_then(|post| {
                        guests.into_iter().rev().find_map(|(name, cot_id)| {
                            post.cots
                                .iter()
                                .find(|cot| cot.id == i64::from(cot_id))
                                .map(|cot| {
                                    (
                                        name,
                                        cot_id,
                                        cot.clone(),
                                        post.estate_name.clone(),
                                        post.pot.as_ref().map(|pot| pot.id),
                                    )
                                })
                        })
                    })
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((name, cot_id, cot, estate_name, pot_id)) = estate_woken {
            let (status, tail, soup) = if pot_id.is_some() {
                (
                    "bringing soup",
                    "they fell somewhere and are badly hurt. You ladle a bowl of \
                     hearty soup from the pot and bring it to them; no move action \
                     needed. Tell them in your own words that something hot is coming.",
                    Some((cot_id, name.clone())),
                )
            } else {
                (
                    "no soup pot placed",
                    "they fell and need warm soup soon to recover, but there is no \
                     soup pot on this estate so you have nothing to cook or serve. You \
                     step up to their bedside; no move action needed. Fret warmly in your \
                     own words about having no soup pot when they need something to eat to \
                     recover, and gently suggest the inn's soup or having the owner place \
                     a soup pot.",
                    None,
                )
            };
            info!("[{label}] {name} is on an aid cot at {estate_name} — {status}");
            visit = Some(Visit {
                event: format!(
                    "[Estate] {name} just woke on an aid cot at {estate_name}, the estate you work at — {tail}"
                ),
                entry: posting::beside(&cot, 1.0, "the aid cot"),
                soup,
                pot: pot_id,
            });
        }
        if visit.is_none() && !sickroom.is_empty() && attack_target.is_none() {
            // Drain even while asleep or busy so stale notices don't pile
            // up; the server repeats the call while the soup is still owed.
            let guests = { state.lock().await.drain_sickbed_guests() };
            // Claiming while asleep would leave the bed unanswered, and a new
            // run must not cut short the one already under way.
            let woken = if sleeping_now || visit_until.is_some() {
                None
            } else {
                guests.into_iter().rev().find_map(|(name, bed_id)| {
                    sickroom
                        .iter()
                        .find(|s| s.object_id == bed_id)
                        .filter(|_| claims.try_claim(ClaimKey::Bed(bed_id), &label, SOUP_DWELL))
                        .map(|s| (name, s.clone()))
                })
            };
            if let Some((name, spot)) = woken {
                info!("[{label}] {name} is in a sick-room bed — bringing soup");
                visit = Some(Visit {
                    event: format!(
                        "[SickRoom] {name} is lying in a sick-room bed — most likely \
                         they fell out there and were carried up. You are fetching \
                         a bowl of hearty soup from the kitchen and bringing it to \
                         their bedside; no move action needed. Tell them in your own \
                         words that something hot is on its way. If they have \
                         already left the room, let them go — don't shout after them."
                    ),
                    entry: visit_entry(&spot, "the sick-room bedside"),
                    soup: Some((spot.object_id, name)),
                    pot: None,
                });
            }
        }
        if (serve_tables || salon) && attack_target.is_none() {
            // Drain every tick so stale seatings don't pile up. A bedside
            // visit outranks table service; an ongoing visit keeps its spot.
            let seated = {
                let mut s = state.lock().await;
                let seatings = s.drain_recent_seatings();
                if visit.is_some() || sleeping_now || visit_until.is_some() {
                    None
                } else {
                    let mut won = None;
                    for pid in seatings.into_iter().rev() {
                        if is_staff(&s, &pid, &maid_names) {
                            continue;
                        }
                        let found = if salon {
                            salon_entry(&s, &pid)
                        } else {
                            table_entry(&s, &pid, &tables)
                        };
                        let Some((name, entry)) = found else {
                            continue;
                        };
                        if claims.try_claim(ClaimKey::Guest(pid), &label, GUEST_CLAIM_TTL) {
                            my_guests.insert(pid);
                            won = Some((name, entry));
                            break;
                        }
                        // The other maid has them: hearing the order later must
                        // not turn into a second greeting and a second plate.
                        if let Some(holder) = claims.holder(&ClaimKey::Guest(pid)) {
                            s.push_ambient_event_quiet(format!(
                                "[Guest] {name} took a seat, but {holder} is looking after \
                                 them — leave their table and their orders to her; don't \
                                 answer what they ask her for."
                            ));
                        }
                    }
                    won
                }
            };
            if let Some((name, entry)) = seated {
                let event = if salon {
                    info!(
                        "[{label}] {name} sat down in the salon — going to stand behind the chair"
                    );
                    format!(
                        "[Salon] {name} just sat down in one of your salon chairs and you are \
                         on your way to stand behind it — no move action needed. Ask them once, \
                         in your own words and in the language they speak, how they would like \
                         their look changed. The salon window that opened for them handles the \
                         choices and the payment. If they have already left the chair, let it go."
                    )
                } else {
                    info!("[{label}] {name} took a seat nearby — going over for the order");
                    format!(
                        "[Guest] {name} just sat down. You are walking over. Greet them and \
                         ask what they would like. Only accept an explicit new order from \
                         {name} in NEW CONVERSATION. Ignore orders from earlier visits."
                    )
                };
                visit = Some(Visit {
                    event,
                    entry,
                    soup: None,
                    pot: None,
                });
            }
        }
        if salon {
            salon_farewells(&mut *state.lock().await);
        }
        if let Some(Visit {
            event,
            entry,
            soup,
            pot,
        }) = visit
        {
            // Any routine walk still in flight would fight this one for the body.
            drop(visit_walk.take());
            unload_trip = None;
            patrol_walk = None;
            // The same leave-taking a schedule transition does: a visit
            // must not walk off mid-follow or leave a stall behind.
            movement::stop_current_entry(&state, &schedule, active_schedule.0, &label).await;
            state.lock().await.push_urgent_event_quiet(event);
            // One event, not a burst: no debounce, no pacing floor.
            prompt_pending_since = Some(Instant::now());
            pending_urgency = LlmPriority::Urgent;
            force_prompt = true;
            last_activity_at = Instant::now();
            let dwell = if soup.is_some() {
                SOUP_DWELL
            } else {
                VISIT_DWELL
            };
            let walk_state = Arc::clone(&state);
            visit_walk = Some(Spawned::spawn(async move {
                if soup.is_some() {
                    fetch_meal(&walk_state).await;
                }
                if let Some(furniture_id) = pot {
                    let cmd = onlinerpg_shared::ClientMessage::TakeMaidSoup { furniture_id };
                    if let Err(e) = walk_state.lock().await.send_command(cmd).await {
                        error!("Failed to ladle soup: {e}");
                    }
                }
                movement::execute_schedule_move(&walk_state, &entry).await;
                let Some((bed_id, guest)) = soup else {
                    return;
                };
                let mut s = walk_state.lock().await;
                let dish = if pot.is_some() {
                    onlinerpg_shared::maid::MAID_SOUP
                } else {
                    onlinerpg_shared::xp::INN_SOUP
                };
                let cmd = onlinerpg_shared::ClientMessage::ServeMeal {
                    seat_object_id: bed_id,
                    item_def_id: dish.to_string(),
                };
                if let Err(e) = s.send_command(cmd).await {
                    error!("Failed to send bedside soup: {e}");
                }
                s.push_ambient_event(format!(
                    "[Served] You set a bowl of hearty soup down by {guest}'s bed. A \
                     warm word to them in your own voice, then let them eat and rest."
                ));
            }));
            visit_until = Some(Instant::now() + dwell);
        }

        // === Serving: taken orders, walked as one kitchen round trip ===
        // Drained whoever we are, so a non-maid's stray `serve` is answered
        // instead of sitting queued behind a gate that never opens.
        if attack_target.is_none() && !running(&visit_walk) {
            let mut own_plates: Vec<(u32, Vec<String>)> = Vec::new();
            let trips: Vec<(ServeRequest, ScheduleEntry)> = {
                let mut s = state.lock().await;
                let pending = std::mem::take(&mut s.pending_serve);
                let mut trips = Vec::new();
                for req in pending {
                    let order = req.dishes.join(" and ");
                    let own = s.self_player_id == Some(req.guest_id);
                    if !serve_tables {
                        s.push_agent_event(format!(
                            "[ServeFailed] You don't serve tables here — {} will have to buy \
                             the {order} or ask the inn staff.",
                            req.guest_name
                        ));
                    } else if own {
                        // Already at the table: the plate lands where we sit.
                        match s.own_chair() {
                            Some(chair) => own_plates.push((chair, req.dishes)),
                            None => s.push_agent_event(
                                "[ServeFailed] Sit down at a table first, then serve yourself."
                                    .to_string(),
                            ),
                        }
                    } else if is_staff(&s, &req.guest_id, &maid_names) {
                        s.push_agent_event(format!(
                            "[ServeFailed] {} is staff, not a guest — she feeds herself.",
                            req.guest_name
                        ));
                    } else if req.order_id.is_none()
                        && !claims.try_claim(ClaimKey::Guest(req.guest_id), &label, GUEST_CLAIM_TTL)
                    {
                        let holder = claims
                            .holder(&ClaimKey::Guest(req.guest_id))
                            .unwrap_or_else(|| "the other maid".to_string());
                        s.push_agent_event(format!(
                            "[ServeFailed] {} is {holder}'s guest — she brings their order. \
                             Stay out of it; nothing was served.",
                            req.guest_name
                        ));
                    } else if let Some((_, entry)) = table_entry(&s, &req.guest_id, &tables) {
                        my_guests.insert(req.guest_id);
                        trips.push((req, entry));
                    } else {
                        s.push_agent_event(format!(
                            "[ServeFailed] {} left the seat before the {order} was ready.",
                            req.guest_name
                        ));
                    }
                }
                trips
            };
            if !own_plates.is_empty() {
                let mut s = state.lock().await;
                for (seat_object_id, dishes) in own_plates {
                    for dish in dishes {
                        let cmd = onlinerpg_shared::ClientMessage::ServeMeal {
                            seat_object_id,
                            item_def_id: dish,
                        };
                        if let Err(e) = s.send_command(cmd).await {
                            error!("Failed to send serve: {e}");
                        }
                    }
                }
            }
            if !trips.is_empty() {
                drop(visit_walk.take());
                unload_trip = None;
                movement::stop_current_entry(&state, &schedule, active_schedule.0, &label).await;
                let walk_state = Arc::clone(&state);
                let log_label = label.clone();
                visit_walk = Some(Spawned::spawn(async move {
                    fetch_meal(&walk_state).await;
                    for (req, table) in trips {
                        let order = req.dishes.join(" and ");
                        info!("[{log_label}] bringing {order} to {}", req.guest_name);
                        movement::execute_schedule_move(&walk_state, &table).await;
                        let mut s = walk_state.lock().await;
                        if let Some(order_id) = req.order_id {
                            let cmd = onlinerpg_shared::ClientMessage::DeliverInnMeal {
                                guest_id: req.guest_id,
                                order_id,
                            };
                            if let Err(e) = s.send_command(cmd).await {
                                error!("Failed to deliver inn order: {e}");
                            }
                            continue;
                        }
                        let mut includes_special = false;
                        for dish in &req.dishes {
                            if onlinerpg_shared::meal::is_inn_special(dish) {
                                includes_special = true;
                                if s.nearby_players
                                    .get(&req.guest_id)
                                    .and_then(crate::state::seated_chair)
                                    != Some(req.chair_object_id)
                                {
                                    continue;
                                }
                            }
                            let cmd = onlinerpg_shared::ClientMessage::ServeMeal {
                                seat_object_id: req.chair_object_id,
                                item_def_id: dish.clone(),
                            };
                            if let Err(e) = s.send_command(cmd).await {
                                error!("Failed to send serve: {e}");
                            }
                        }
                        if includes_special {
                            continue;
                        }
                        s.push_ambient_event(format!(
                            "[Served] You set the {order} down in front of {}. A word to them \
                             in your own voice, then leave them to eat.",
                            req.guest_name
                        ));
                    }
                }));
                visit_until = Some(Instant::now() + SERVE_DWELL);
            }
        }

        // === Guests who left their chair are nobody's now ===
        if !my_guests.is_empty() {
            let s = state.lock().await;
            my_guests.retain(|pid| {
                let seated = s.nearby_players.get(pid).is_some_and(|p| {
                    p.object_type.as_deref() == Some(crate::state::SIT_OBJECT_TYPE)
                });
                if !seated {
                    claims.release(&ClaimKey::Guest(*pid), &label);
                }
                seated
            });
        }

        // === Clearing: a plate whose guest has left, after a moment ===
        if serve_tables && attack_target.is_none() && visit_until.is_none() && !sleeping_now {
            let now = Instant::now();
            let clear = {
                let s = state.lock().await;
                let plates = abandoned_plates(&s);
                abandoned_since.retain(|id, _| plates.iter().any(|m| m.id == *id));
                plates.into_iter().find_map(|m| {
                    let since = *abandoned_since.entry(m.id).or_insert(now);
                    (now.duration_since(since) >= CLEAR_DELAY
                        && claims.try_claim(ClaimKey::Meal(m.id), &label, CLEAR_DWELL))
                    .then(|| clear_entry(&s, m).map(|e| (m.id, m.item_def_id.clone(), e)))
                    .flatten()
                })
            };
            if let Some((meal_id, dish, entry)) = clear {
                info!("[{label}] clearing the {dish} plate {meal_id}");
                drop(visit_walk.take());
                unload_trip = None;
                movement::stop_current_entry(&state, &schedule, active_schedule.0, &label).await;
                let walk_state = Arc::clone(&state);
                visit_walk = Some(Spawned::spawn(async move {
                    movement::execute_schedule_move(&walk_state, &entry).await;
                    let mut s = walk_state.lock().await;
                    let cmd = onlinerpg_shared::ClientMessage::ClearMeal { meal_id };
                    if let Err(e) = s.send_command(cmd).await {
                        error!("Failed to send clear: {e}");
                    }
                    s.push_ambient_event_quiet(format!(
                        "[Cleared] You took the {dish} plate away."
                    ));
                }));
                visit_until = Some(Instant::now() + CLEAR_DWELL);
            }
        }

        // === A plate served to us: eat it once settled in the chair or bed ===
        {
            let mut s = state.lock().await;
            let mine = s.own_seat().and_then(|seat| {
                s.meals
                    .values()
                    .find(|m| {
                        Some(m.for_player) == s.self_player_id
                            && m.seat_object_id == seat
                            && !m.eaten
                    })
                    .map(|m| (m.id, m.item_def_id.clone()))
            });
            my_plates.retain(|id, _| s.meals.contains_key(id));
            if let Some((meal_id, dish)) = mine {
                match my_plates.get(&meal_id) {
                    None => {
                        // The second plate of one order needs no second thank-you.
                        let first = my_plates.is_empty();
                        my_plates.insert(meal_id, Some(Instant::now()));
                        if first {
                            s.push_ambient_event(format!(
                                "[Meal] A plate of {dish} was set in front of you; you eat it by \
                                 yourself in a moment — no action needed. If someone brought \
                                 it, thank them in your own words."
                            ));
                        } else {
                            s.push_ambient_event_quiet(format!(
                                "[Meal] A plate of {dish} joins it — no action needed."
                            ));
                        }
                    }
                    Some(Some(since)) if since.elapsed() >= EAT_DELAY => {
                        my_plates.insert(meal_id, None);
                        let cmd = onlinerpg_shared::ClientMessage::EatMeal { meal_id };
                        if let Err(e) = s.send_command(cmd).await {
                            error!("Failed to send eat: {e}");
                        }
                    }
                    _ => {}
                }
            }
        }

        if visit_until.is_some_and(|until| Instant::now() >= until) {
            // Visit over: forget the active entry so the schedule walks
            // us back to our regular post.
            visit_until = None;
            visit_walk = None;
            active_schedule = (None, None);
        }

        // === Notice round: the registrar takes down expired papers ===
        if notice_rounds
            && Instant::now() >= next_notice_round
            && attack_target.is_none()
            && visit_until.is_none()
            && !running(&visit_walk)
            && !running(&unload_trip)
        {
            next_notice_round = Instant::now() + NOTICE_ROUND_EVERY;
            if let Some((walk, board_id)) = notice_round_errand(&state).await {
                info!("[{label}] taking down expired notices");
                movement::stop_current_entry(&state, &schedule, active_schedule.0, &label).await;
                let walk_state = Arc::clone(&state);
                visit_walk = Some(Spawned::spawn(async move {
                    movement::execute_schedule_move(&walk_state, &walk).await;
                    let cmd = onlinerpg_shared::ClientMessage::TakeDownNotices {
                        object_id: board_id,
                    };
                    if let Err(e) = walk_state.lock().await.send_command(cmd).await {
                        error!("Failed to send take-down: {e}");
                    }
                }));
                visit_until = Some(Instant::now() + NOTICE_ERRAND_DWELL);
            }
        }

        // === Check schedule transitions ===
        // A lap in flight finishes before the next entry takes the body.
        if !schedule.is_empty()
            && attack_target.is_none()
            && visit_until.is_none()
            && !running(&patrol_walk)
        {
            let due = resolve_due_schedule(&state, &schedule).await;
            if due == active_schedule {
                wrapup = None;
            } else {
                // Allow one wrap-up turn before departure; recurring entries move immediately.
                let transition_now = match (wrapup, due.0) {
                    _ if due.0 == active_schedule.0 => true,
                    (_, None) => true,
                    (_, Some(i)) if schedule[i].is_campfire() => true,
                    (Some((deadline, prompted)), _) => {
                        (prompted && llm_in_flight.is_none()) || Instant::now() >= deadline
                    }
                    (None, Some(i)) => {
                        let automatic_departure = active_schedule.0.is_some_and(|j| {
                            schedule[j].is_sleeping() || schedule[j].is_campfire()
                        });
                        let mut start_now = true;
                        if !automatic_departure {
                            let mut s = state.lock().await;
                            if always_active || s.has_nearby_human_players() {
                                s.push_ambient_event(format!(
                                    "[Schedule] Your next routine is {}. Travel and scheduled \
                                     interactions are automatic; do not issue move actions for \
                                     this transition. Only wrap up what you are doing now \
                                     (pack up, finish your tune, say goodbye).",
                                    schedule[i].display_label()
                                ));
                                wrapup = Some((Instant::now() + SCHEDULE_WRAPUP_GRACE, false));
                                start_now = false;
                            }
                        }
                        start_now
                    }
                };
                if transition_now {
                    wrapup = None;
                    unload_trip = None;
                    roam_walk = None;
                    movement::call_watch_home(&state).await;
                    {
                        let mut s = state.lock().await;
                        s.patrol_reached = 0;
                        s.patrol_call = crate::state::WatchCall::NotOut;
                        s.patrol_stood_down = false;
                    }
                    active_schedule =
                        check_schedule_transition(&state, &schedule, active_schedule, due, &label)
                            .await;
                    seat_check_at = Instant::now();
                    seatless_noted = false;
                    sync_tales(&mut tales, &schedule, active_schedule.0, &label);
                    announce_seat(&state, &schedule, active_schedule.0, serve_tables).await;
                }
            }
        }
        // === Road patrol: start the next lap ===
        if patrol_walk.as_ref().is_some_and(Spawned::is_finished) {
            patrol_walk = None;
            next_lap_at = Instant::now() + PATROL_LAP_PAUSE;
        }
        if patrol_walk.is_none()
            && attack_target.is_none()
            && visit_until.is_none()
            && Instant::now() >= next_lap_at
        {
            if let Some(entry) = active_schedule
                .0
                .map(|i| &schedule[i])
                .filter(|entry| entry.patrol.is_some())
            {
                // `None` while dead or before the clock is known.
                let fits = {
                    let s = state.lock().await;
                    let (_, hour, minute, _) = s.time_context();
                    let room = hour
                        .zip(minute)
                        .map(|(h, m)| s.patrol_reached > 0 || entry.patrol_lap_fits(h, m));
                    room.filter(|_| !s.is_dead())
                };
                match fits {
                    Some(true) => {
                        info!("[{label}] Road patrol: starting a lap");
                        patrol_walk = Some(Spawned::spawn(movement::run_patrol_lap(
                            Arc::clone(&state),
                            entry.clone(),
                        )));
                    }
                    Some(false) => {
                        movement::call_watch_home(&state).await;
                        let first =
                            !std::mem::replace(&mut state.lock().await.patrol_stood_down, true);
                        if first {
                            info!("[{label}] Road patrol: last lap walked, standing down");
                            patrol_walk = Some(Spawned::spawn(movement::stand_down(
                                Arc::clone(&state),
                                entry.clone(),
                            )));
                        }
                    }
                    None => {}
                }
            }
        }

        // === Off duty: wander the town ===
        // A watch that has reported home early is off duty too.
        let stood_down = !running(&patrol_walk) && state.lock().await.patrol_stood_down;
        let roaming = active_schedule
            .0
            .map(|i| &schedule[i])
            .and_then(|entry| match entry.patrol {
                Some(_) if stood_down => schedule.iter().find(|other| other.roam),
                _ => Some(entry),
            })
            .filter(|entry| entry.roam && !entry.waypoints.is_empty())
            .filter(|_| attack_target.is_none() && visit_until.is_none());
        match roaming {
            Some(entry) if !running(&roam_walk) => {
                roam_walk = Some(Spawned::spawn(movement::roam_once(
                    Arc::clone(&state),
                    entry.clone(),
                )));
            }
            Some(_) => {}
            None => roam_walk = None,
        }

        let is_sleeping = active_schedule.0.is_some_and(|i| schedule[i].is_sleeping());
        let has_scheduled_action = active_schedule
            .0
            .is_some_and(|i| schedule[i].action.is_some());

        let meal_entry = active_schedule.0.filter(|&i| schedule[i].is_campfire());
        if meal_entry != campfire_meal.as_ref().map(|(i, _)| *i) {
            campfire_meal = meal_entry.map(|i| (i, campfire_meal::ScheduledCampfire::default()));
        }
        if attack_target.is_none() && visit_until.is_none() {
            if let Some((i, meal)) = &mut campfire_meal {
                let mut s = state.lock().await;
                if let Err(error) = meal.tick(&mut s, &schedule[*i]).await {
                    warn!("[{label}] Campfire meal failed: {error}");
                }
            }
        }

        if attack_target.is_none()
            && visit_until.is_none()
            && last_fishing_check.elapsed() >= Duration::from_secs(5)
        {
            last_fishing_check = Instant::now();
            if let Some(entry) = active_schedule
                .0
                .map(|i| &schedule[i])
                .filter(|entry| entry.is_fishing())
            {
                if !running(&unload_trip) {
                    if unload_retry_at.is_none_or(|at| Instant::now() >= at)
                        && unload_catch::is_due(&*state.lock().await)
                    {
                        unload_retry_at = Some(Instant::now() + unload_catch::RETRY);
                        unload_trip = Some(Spawned::spawn(unload_catch::run(
                            Arc::clone(&state),
                            label.to_string(),
                        )));
                    } else {
                        maintain_scheduled_fishing(&state, entry).await;
                    }
                }
            }
        }

        // === Standing post: keep the scheduled facing ===
        if Instant::now() >= post_check_at {
            post_check_at = Instant::now() + POST_CHECK_EVERY;
            if let Some(entry) = active_schedule.0.map(|i| &schedule[i]).filter(|entry| {
                !entry.roam
                    && !running(&visit_walk)
                    && !running(&unload_trip)
                    && !running(&patrol_walk)
            }) {
                keep_post_facing(&state, entry, &label).await;
            }
        }

        // === Meal with no chair named: take a free seat ===
        if Instant::now() >= seat_check_at {
            seat_check_at = Instant::now() + POST_CHECK_EVERY;
            let entry = active_schedule.0.map(|i| &schedule[i]).filter(|_| {
                attack_target.is_none() && visit_until.is_none() && !running(&visit_walk)
            });
            if let Some(entry) = entry {
                if movement::awaits_seat(&*state.lock().await, entry) {
                    if movement::take_free_seat(&state, entry, &claims, &label).await {
                        if entry.condition
                            != Some(onlinerpg_shared::schedule::ScheduleCondition::Rain)
                        {
                            announce_seat(&state, &schedule, active_schedule.0, serve_tables).await;
                        }
                    } else {
                        seat_check_at = Instant::now() + SEAT_RETRY_EVERY;
                        if !seatless_noted {
                            seatless_noted = true;
                            warn!("[{label}] No free seat for {}", entry.display_label());
                        }
                    }
                }
            }
        }

        // === Check if LLM response arrived ===
        if llm_in_flight.as_ref().is_some_and(Spawned::is_finished) {
            let mut handle = llm_in_flight.take().unwrap();
            let result = (&mut handle.0)
                .await
                .unwrap_or_else(|e| Some(Err(e.into())));
            last_prompt_at = Instant::now();
            {
                let mut s = state.lock().await;
                if result.is_none() {
                    finish_queue_wait(&mut s);
                }
                pending_urgency = s
                    .pending_event_urgency()
                    .map(LlmPriority::from)
                    .unwrap_or(LlmPriority::Idle)
                    .min(s.take_wake_urgency().into());
            }
            if let Some(response) = llm_response(result, &label, &mut prompt_backoff) {
                // A live visit walk or catch trip owns the body; the LLM turn
                // may talk but not move.
                let routine_walk =
                    running(&visit_walk) || running(&unload_trip) || running(&patrol_walk);
                let skip_movement = {
                    let s = state.lock().await;
                    has_scheduled_action
                        || s.trade_busy
                        || s.self_fishing
                        || routine_walk
                        || s.schedule_combat_active()
                };
                let new_target =
                    handle_response(&state, &response, &memory_file, &favor_file, skip_movement)
                        .await;
                advance_tale_if_sung(&state, &mut tales, &mut tale_offered_at).await;
                if let Some((id, sprint)) = new_target {
                    attack_target = Some((id, sprint, state.lock().await.relocations));
                }
            }
        }

        // === Maybe start a new LLM prompt ===
        if llm_in_flight.is_some() {
            if let Some(priority) = &state.lock().await.queued_llm_priority {
                priority.promote(pending_urgency);
            }
            continue;
        }

        if !prompt_backoff.ready() {
            continue;
        }

        let action_result_pending = {
            let mut s = state.lock().await;
            if s.take_live_wake() {
                last_activity_at = Instant::now();
            }
            s.action_result_pending()
        };
        // Periodic prompt — use short interval only when recently active (chat/combat)
        let active = attack_target.is_some() || last_activity_at.elapsed() < activity_window;
        // A pending urgent event (a player talking to us, a hit landing) gets
        // a shorter floor, so a reply isn't held back by the routine cadence.
        // Outside a live exchange, routine wakes batch at the routine floor;
        // the result of our own action still comes back at the normal one.
        let floor = if pending_urgency == LlmPriority::Urgent {
            urgent_min_interval
        } else if active || action_result_pending {
            min_interval
        } else {
            routine_min_interval
        };
        let effective_interval = if active { floor } else { idle_interval };
        let periodic_due = last_prompt_at.elapsed() >= effective_interval;
        if prompt_pending_since.is_none() && periodic_due {
            prompt_pending_since = Some(Instant::now());
            if pending_urgency == LlmPriority::Idle && active {
                pending_urgency = LlmPriority::Routine;
            }
        }

        // Debounce: wait at least `debounce` after the trigger before actually prompting
        let ready_to_prompt =
            prompt_pending_since.is_some_and(|t| force_prompt || t.elapsed() >= debounce);

        if !ready_to_prompt {
            continue;
        }

        // Also ensure the floor since last prompt (keep pending state so we retry next tick)
        if !force_prompt && last_prompt_at.elapsed() < floor {
            continue;
        }
        prompt_pending_since = None;
        let forced = std::mem::take(&mut force_prompt);

        let (priority, tale) = {
            let mut s = state.lock().await;
            if is_sleeping || !(always_active || forced || s.has_nearby_human_players()) {
                discard_turn(&mut s);
                pending_urgency = LlmPriority::Idle;
                continue;
            }
            s.expire_routine_events();
            let event_urgency = s.pending_event_urgency();
            if event_urgency.is_none() && !periodic_due {
                pending_urgency = LlmPriority::Idle;
                continue;
            }
            let priority = RequestPriority::new(
                pending_urgency.min(
                    event_urgency
                        .map(LlmPriority::from)
                        .unwrap_or(LlmPriority::Idle),
                ),
            );
            s.queued_llm_priority = Some(priority.clone());
            let tale = tale_for(
                &tales,
                &schedule,
                active_schedule.0,
                &s,
                &mut tale_offered_at,
            );
            (priority, tale)
        };
        pending_urgency = LlmPriority::Idle;

        let sched = scheduler.clone();
        let run = run_prompt(
            Arc::clone(&state),
            Arc::clone(&invoker),
            schedule.clone(),
            active_schedule.0,
            memory_file.clone(),
            tale,
            label.clone(),
        );
        let lbl = label.clone();
        llm_in_flight = Some(Spawned::spawn(async move {
            sched.submit_deferred(&lbl, priority, run).await
        }));
        if let Some((_, prompted)) = &mut wrapup {
            *prompted = true;
        }
    }
}

async fn run_prompt(
    state: Arc<Mutex<SharedState>>,
    invoker: Arc<dyn LlmBackend>,
    schedule: Vec<ScheduleEntry>,
    active_schedule: Option<usize>,
    memory_file: Option<String>,
    tale: Option<String>,
    label: String,
) -> anyhow::Result<String> {
    let terrain = rendered_terrain_summary(&state).await;
    let memory = load_memory_tail(&memory_file);
    let prompt = {
        let mut s = state.lock().await;
        finish_queue_wait(&mut s);
        s.take_wake_urgency();
        let events = s.drain_events();
        let mut agent_events = s.drain_agent_events();
        if s.meeting_turn() {
            agent_events.push(prompt::meeting_closing_event(
                s.meeting_host,
                s.pricing.as_ref().map_or(0, |p| p.last_change_pct),
            ));
        }
        let prompt = build_prompt(
            &mut s,
            &events,
            &agent_events,
            &schedule,
            active_schedule,
            memory.as_deref(),
            terrain.as_deref(),
            tale,
        );
        s.finish_conversation();
        prompt
    };
    info!(
        "[{label}] LLM driver: sending current prompt ({} bytes)",
        prompt.len()
    );
    let reply = invoker.send_prompt(&prompt).await?;
    // A malformed reply would discard the whole turn; one more try on the
    // same prompt usually comes back well formed.
    let Err(e) = action::parse_turn_tolerant(&reply) else {
        return Ok(reply);
    };
    warn!("[{label}] Unparseable reply ({e}); retrying the same prompt");
    warn!("[{label}] Raw response: {reply}");
    invoker.send_prompt(&prompt).await
}

/// Keep the tale set in step with the schedule: draw it when a `tales`
/// entry begins, keep it through visits (no entry), drop it on any other
/// entry so the next performance draws afresh. An agent restarted mid-set
/// draws on its first transition, like any other.
fn sync_tales(
    tales: &mut crate::tales::SetTales,
    schedule: &[ScheduleEntry],
    active: Option<usize>,
    label: &str,
) {
    let Some(i) = active else {
        return;
    };
    if !schedule[i].tales {
        *tales = crate::tales::SetTales::default();
        return;
    }
    if tales.current().is_some() {
        return;
    }
    let ledger = crate::tales::load_ledger(crate::tales::LEDGER_PATH);
    *tales = crate::tales::SetTales::draw(
        &ledger,
        crate::tales::PICKS_PER_SET,
        &mut rand::thread_rng(),
    );
    info!(
        "[{label}] Performance tales: {} of {} ledger lines",
        tales.len(),
        ledger.len()
    );
}

/// Hand the LLM the current deed throughout a performance so a direct request
/// can override the automatic two-song gap.
fn tale_for(
    tales: &crate::tales::SetTales,
    schedule: &[ScheduleEntry],
    active: Option<usize>,
    state: &SharedState,
    offered_at: &mut Option<usize>,
) -> Option<String> {
    *offered_at = None;
    let deed = tales.current()?;
    active.filter(|&i| schedule[i].tales)?;
    *offered_at = Some(state.self_songs_started);
    let self_name = state.self_player.as_ref().map_or("", |p| p.name.as_str());
    let room = crate::tales::audience_lang(state.chat_history(), self_name);
    let lang = crate::tales::tale_lang(room, tales.sung());
    let automatic_due = tales.is_due(state.self_songs_started);
    Some(crate::tales::prompt_section(deed, lang, automatic_due))
}

/// A recital in the turn that offered a tale is it being sung: move on.
async fn advance_tale_if_sung(
    state: &Arc<Mutex<SharedState>>,
    tales: &mut crate::tales::SetTales,
    offered_at: &mut Option<usize>,
) {
    let recited = std::mem::take(&mut state.lock().await.recited_this_turn);
    if let Some(at) = offered_at.take().filter(|_| recited) {
        tales.advance(at);
    }
}

const MERC_DOOR_BACKOFF_BASE: Duration = Duration::from_secs(10);
const MERC_DOOR_BACKOFF_MAX: Duration = Duration::from_secs(60);
const MERC_DOOR_ASK_COOLDOWN: Duration = Duration::from_secs(180);

struct MercDoorBlock {
    self_floor: i8,
    emp_floor: i8,
    door_opened_seq: u64,
    attempts: u32,
    retry_at: Instant,
}

#[derive(Default)]
struct MercDoorWait {
    active: Option<MercDoorBlock>,
    last_notified: Option<(i8, Instant)>,
    pending_notice: Option<String>,
}

impl MercDoorWait {
    fn clear_all(&mut self) {
        *self = Self::default();
    }

    fn clear_active(&mut self) {
        self.active = None;
    }

    fn is_holding(
        &mut self,
        self_floor: i8,
        emp_floor: i8,
        door_opened_seq: u64,
        now: Instant,
    ) -> bool {
        let Some(b) = &self.active else {
            return false;
        };
        if door_opened_seq != b.door_opened_seq
            || self_floor != b.self_floor
            || b.emp_floor.cmp(&b.self_floor) != emp_floor.cmp(&self_floor)
        {
            if self_floor != b.self_floor {
                self.last_notified = None;
            }
            self.active = None;
            return false;
        }
        now < b.retry_at
    }

    fn record_block(
        &mut self,
        self_floor: i8,
        emp_floor: i8,
        door_opened_seq: u64,
        employer: &str,
        dungeon: Option<&str>,
        now: Instant,
    ) -> Duration {
        let attempts = match &self.active {
            Some(prev) if prev.self_floor == self_floor => prev.attempts.saturating_add(1),
            _ => 1,
        };
        let shift = attempts.saturating_sub(1).min(4);
        let delay = MERC_DOOR_BACKOFF_BASE
            .saturating_mul(1u32 << shift)
            .min(MERC_DOOR_BACKOFF_MAX);
        self.active = Some(MercDoorBlock {
            self_floor,
            emp_floor,
            door_opened_seq,
            attempts,
            retry_at: now + delay,
        });
        let should_notify = match self.last_notified {
            Some((floor, at)) if floor == self_floor => {
                now.saturating_duration_since(at) >= MERC_DOOR_ASK_COOLDOWN
            }
            _ => true,
        };
        if should_notify {
            self.last_notified = Some((self_floor, now));
            self.pending_notice = Some(merc_locked_door_notice(employer, dungeon, self_floor));
        }
        delay
    }

    fn take_notice(&mut self) -> Option<String> {
        self.pending_notice.take()
    }
}

fn merc_locked_door_notice(employer: &str, dungeon: Option<&str>, self_floor: i8) -> String {
    let place = match (dungeon, self_floor < 0) {
        (Some(name), true) => format!("on floor {} of {name}", self_floor.unsigned_abs()),
        (None, true) => format!("on floor {}", self_floor.unsigned_abs()),
        (Some(name), false) => format!("at {name}"),
        (None, false) => "ahead".to_string(),
    };
    format!(
        "[Mercenary] A locked door {place} blocks you from following {employer} (you hold no \
         dungeon key). Send one short party_say message in {employer}'s language asking them to \
         open the locked door — do not issue a move action."
    )
}

async fn record_merc_locked_door(
    state: &Arc<Mutex<SharedState>>,
    wait: &Arc<std::sync::Mutex<MercDoorWait>>,
    employer_name: &str,
    dungeon_name: Option<&str>,
) {
    let (self_floor, emp_floor, door_opened_seq, fallback_dungeon) = {
        let s = state.lock().await;
        let emp_floor = s
            .mercenary_employer_location()
            .map(|(_, f)| f)
            .unwrap_or(s.self_floor_level);
        let fallback_dungeon = dungeon_name
            .is_none()
            .then(|| s.dungeon_here().map(|d| d.name.clone()))
            .flatten();
        (
            s.self_floor_level,
            emp_floor,
            s.door_opened_seq,
            fallback_dungeon,
        )
    };
    let dungeon = dungeon_name.or(fallback_dungeon.as_deref());
    let delay = wait.lock().unwrap().record_block(
        self_floor,
        emp_floor,
        door_opened_seq,
        employer_name,
        dungeon,
        Instant::now(),
    );
    warn!(
        "Mercenary escort for {employer_name} blocked by locked door on floor {self_floor}; \
         retrying in {}s",
        delay.as_secs()
    );
}

async fn tick_mercenary_duty(
    state: &Arc<Mutex<SharedState>>,
    in_combat: bool,
    last_ability_at: &mut Option<Instant>,
    door_wait: &Arc<std::sync::Mutex<MercDoorWait>>,
) -> Option<String> {
    enum MercFollow {
        Employer(onlinerpg_shared::PlayerId),
        DungeonFloor {
            depth: i32,
            goal_xz: Option<(f32, f32)>,
            dungeon_id: Option<String>,
        },
        RemoteSurface {
            x: f32,
            z: f32,
            floor: u8,
        },
    }

    let can_cast = last_ability_at.is_none_or(|t| t.elapsed() >= Duration::from_secs(1));
    let mut pending_notice = None;
    let mut checked_door_wait = false;
    let (ability, follow) = {
        let s = state.lock().await;
        let ability = can_cast.then(|| s.mercenary_ability(in_combat)).flatten();
        let follow = if !in_combat {
            s.mercenary_posting.as_ref().and_then(|post| {
                let running = s
                    .follow_task
                    .as_ref()
                    .is_some_and(|(_, handle)| !handle.is_finished());
                if running {
                    return None;
                }
                let (emp_pos, emp_floor) = s.mercenary_employer_location()?;
                {
                    let mut wait = door_wait.lock().unwrap();
                    checked_door_wait = true;
                    pending_notice = wait.take_notice();
                    if wait.is_holding(
                        s.self_floor_level,
                        emp_floor,
                        s.door_opened_seq,
                        Instant::now(),
                    ) {
                        return None;
                    }
                }
                let kind = if emp_floor == s.self_floor_level
                    && (emp_floor < 0 || s.nearby_players.contains_key(&post.employer_id))
                {
                    if emp_floor < 0 && !s.dungeon_here()?.footprint_contains(emp_pos.x, emp_pos.z)
                    {
                        return None;
                    }
                    MercFollow::Employer(post.employer_id)
                } else if emp_floor < 0 {
                    let dungeon_id = s
                        .world_cache
                        .read()
                        .unwrap()
                        .dungeon_at(emp_pos.x, emp_pos.z)
                        .map(|d| d.id.clone());
                    MercFollow::DungeonFloor {
                        depth: i32::from(emp_floor.unsigned_abs()),
                        goal_xz: Some((emp_pos.x, emp_pos.z)),
                        dungeon_id,
                    }
                } else if emp_floor >= 0 && s.self_floor_level < 0 {
                    MercFollow::DungeonFloor {
                        depth: 0,
                        goal_xz: None,
                        dungeon_id: None,
                    }
                } else {
                    MercFollow::RemoteSurface {
                        x: emp_pos.x,
                        z: emp_pos.z,
                        floor: onlinerpg_shared::dungeon::passability_floor_for_level(emp_floor),
                    }
                };
                Some((post.employer_name.clone(), kind))
            })
        } else {
            None
        };
        (ability, follow)
    };

    if let Some((ability, target_player_id)) = ability {
        *last_ability_at = Some(Instant::now());
        let cmd = onlinerpg_shared::ClientMessage::UseAbility {
            ability,
            monster_id: None,
            target_player_id,
        };
        let _ = state.lock().await.send_background_command(cmd).await;
    }

    if !checked_door_wait {
        pending_notice = door_wait.lock().unwrap().take_notice();
    }
    let Some((employer_name, kind)) = follow else {
        return pending_notice;
    };

    let task_state = Arc::clone(state);
    let handle = match kind {
        MercFollow::Employer(employer_id) => {
            let task_wait = Arc::clone(door_wait);
            let task_employer = employer_name.clone();
            tokio::spawn(async move {
                loop {
                    let still_hired = task_state
                        .lock()
                        .await
                        .mercenary_posting
                        .as_ref()
                        .is_some_and(|p| p.employer_id == employer_id);
                    if !still_hired {
                        break;
                    }
                    match walk::walk(&task_state, &walk::WalkTo::Employer, true, Some(true)).await {
                        walk::Walked::Arrived => {
                            task_wait.lock().unwrap().clear_active();
                            tokio::time::sleep(Duration::from_millis(1000)).await;
                        }
                        walk::Walked::Lost(walk::LostReason::LockedDoor) => {
                            record_merc_locked_door(&task_state, &task_wait, &task_employer, None)
                                .await;
                            break;
                        }
                        walk::Walked::Lost(_) | walk::Walked::Error => {
                            tokio::time::sleep(Duration::from_millis(1000)).await;
                            break;
                        }
                    }
                }
            })
        }
        MercFollow::DungeonFloor {
            depth,
            goal_xz,
            dungeon_id,
        } => {
            let task_wait = Arc::clone(door_wait);
            let task_employer = employer_name.clone();
            tokio::spawn(async move {
                let (res, dungeon_name) = execute::escort_to_dungeon_floor(
                    &task_state,
                    depth,
                    goal_xz,
                    dungeon_id.as_deref(),
                    Some(true),
                )
                .await;
                match res {
                    movement::MoveResult::Arrived => {
                        task_wait.lock().unwrap().clear_all();
                        tokio::time::sleep(Duration::from_millis(800)).await;
                    }
                    movement::MoveResult::Blocked(walk::LostReason::LockedDoor) => {
                        record_merc_locked_door(
                            &task_state,
                            &task_wait,
                            &task_employer,
                            dungeon_name.as_deref(),
                        )
                        .await;
                    }
                    _ => {
                        tokio::time::sleep(Duration::from_millis(800)).await;
                    }
                }
            })
        }
        MercFollow::RemoteSurface { x, z, floor } => tokio::spawn(async move {
            let _ = movement::execute_move(&task_state, x, z, floor, Some(true), None).await;
            tokio::time::sleep(Duration::from_millis(800)).await;
        }),
    };
    state.lock().await.follow_task = Some((employer_name, handle));
    pending_notice
}

/// Grace period between noticing our own death and requesting respawn.
const RESPAWN_DELAY: Duration = Duration::from_secs(5);

/// How long a due schedule move waits for the LLM's wrap-up turn. Covers the
/// prompt debounce plus one LLM round trip; the move starts as soon as that
/// turn lands, so the full grace is only spent when the LLM stays silent.
/// 30 real seconds ≈ 4 game minutes.
const SCHEDULE_WRAPUP_GRACE: Duration = Duration::from_secs(30);

/// How long a visit (sick-room bedside, guest's table) holds the NPC there
/// before the regular schedule pulls it back.
const VISIT_DWELL: Duration = Duration::from_secs(90);

/// A guest sitting down within this range of the NPC counts as one of its
/// tables. Same floor only.
const TABLE_SERVICE_RADIUS: f32 = 10.0;

/// One maid keeps a guest — greeting, order, plate — while they stay seated
/// (released when they stand); this is only the fallback expiry.
const GUEST_CLAIM_TTL: Duration = Duration::from_secs(5 * 60);
/// How long a serving keeps the maid at the table after the round trip
/// before the schedule pulls her back to her post.
const SERVE_DWELL: Duration = Duration::from_secs(60);

/// A bedside or table visit; a sick-room visit also brings soup to
/// `(bed id, guest name)`.
struct Visit {
    event: String,
    entry: ScheduleEntry,
    soup: Option<(u32, String)>,
    /// A dispatched maid ladles the soup from her estate's pot on the way.
    pot: Option<i64>,
}
/// Kitchen, stairs and bedside: a soup run takes longer than a table.
const SOUP_DWELL: Duration = Duration::from_secs(120);
/// The moment a guest gets after standing before their plate is cleared.
const CLEAR_DELAY: Duration = Duration::from_secs(8);
/// How long clearing holds the maid off her post (also the claim's TTL).
const CLEAR_DWELL: Duration = Duration::from_secs(30);
/// A seated NPC guest eats its plate this long after it lands.
const EAT_DELAY: Duration = Duration::from_secs(6);

/// Death watch: fires once `dead` has held for RESPAWN_DELAY, then re-arms
/// so a lost request is retried after another delay. Revival clears it.
fn respawn_due(dead: bool, dead_since: &mut Option<Instant>, now: Instant) -> bool {
    if !dead {
        *dead_since = None;
        return false;
    }
    match *dead_since {
        None => {
            *dead_since = Some(now);
            false
        }
        Some(t) if now.duration_since(t) >= RESPAWN_DELAY => {
            *dead_since = None;
            true
        }
        Some(_) => false,
    }
}

/// Ask the server to revive us (heal + teleport to spawn + hunger reset)
/// and note the death in memory so the LLM learns it died even though it
/// never got a turn while dead.
async fn request_respawn(
    state: &Arc<Mutex<SharedState>>,
    memory_file: &Option<String>,
    label: &str,
) {
    info!("[{label}] LLM driver: requesting respawn");
    if let Some(path) = memory_file {
        append_memory(path, "I was killed and woke up back at the spawn point.");
    }
    let mut s = state.lock().await;
    if let Err(e) = s
        .send_command(ClientMessage::RequestRespawn {
            place: Default::default(),
        })
        .await
    {
        error!("[{label}] Respawn request failed: {e}");
    }
}

/// Wave off a trade offer nobody answered, like the web client's toast timing
/// out, so the merchant stops pushing windows at us.
async fn decline_lapsed_trade(state: &Arc<Mutex<SharedState>>, label: &str) {
    let mut s = state.lock().await;
    if let Some(offer) = s.pushed_trade.take_if(|t| !t.is_live()) {
        let cmd = ClientMessage::DeclineTrade {
            merchant_player_id: offer.merchant_id,
        };
        if let Err(e) = s.send_command(cmd).await {
            error!("[{label}] Failed to decline a lapsed trade offer: {e}");
        }
    }
}

/// Drop a turn without prompting: events drain (so they cannot pile up)
/// but what was said still lands in the conversation history.
fn discard_turn(s: &mut SharedState) {
    s.drain_events();
    s.finish_conversation();
    s.drain_agent_events();
}

/// Cap on memory.txt and on the per-prompt MEMORIES tail: `append_memory`
/// rewrites the file to its newest lines, and `load_memory_tail` guards
/// against legacy files still longer than the cap.
const MEMORY_LINES: usize = 50;

/// Tail of the NPC's memory file. Re-read per prompt — the file is tiny —
/// so notes written this session reach a stateless backend without a
/// restart (the file used to be baked into the system prompt at startup).
fn load_memory_tail(memory_file: &Option<String>) -> Option<String> {
    let path = memory_file.as_ref()?;
    let content = std::fs::read_to_string(path).ok()?;
    let lines: Vec<&str> = content.lines().filter(|l| !l.trim().is_empty()).collect();
    if lines.is_empty() {
        return None;
    }
    let start = lines.len().saturating_sub(MEMORY_LINES);
    Some(lines[start..].join("\n"))
}

fn finish_queue_wait(s: &mut SharedState) {
    s.queued_llm_priority = None;
    s.expire_routine_events();
}

fn llm_response(
    result: Option<anyhow::Result<String>>,
    label: &str,
    backoff: &mut PromptBackoff,
) -> Option<String> {
    let result = result?;
    backoff.record_result(&result, label);
    match result {
        Ok(response) => Some(response),
        Err(e) => {
            error!("[{label}] LLM prompt failed: {e}");
            None
        }
    }
}

/// Fetch the operator announcements a web player reads on the login screen.
/// Best-effort: served notices are login-screen content, so a failure means
/// an empty list, not an error the driver should stall on.
async fn fetch_announcements(api_base_url: &str) -> Vec<String> {
    let url = format!("{api_base_url}/api/announcements");
    let client = match reqwest::Client::builder()
        .timeout(Duration::from_secs(10))
        .build()
    {
        Ok(client) => client,
        Err(_) => return Vec::new(),
    };
    let resp = match client.get(&url).send().await {
        Ok(resp) if resp.status().is_success() => resp,
        _ => return Vec::new(),
    };
    let Ok(list) = resp.json::<Vec<serde_json::Value>>().await else {
        return Vec::new();
    };
    list.iter()
        .take(3)
        .filter_map(|a| {
            let date = a.get("date").and_then(|d| d.as_str()).unwrap_or("");
            let translations = a.get("translations")?;
            // Prefer Korean (the server's default locale), fall back to any.
            let t = translations
                .get("ko")
                .or_else(|| translations.as_object()?.values().next())?;
            let title = t.get("title").and_then(|s| s.as_str())?;
            let body = t.get("body").and_then(|s| s.as_str()).unwrap_or("");
            let mut line = format!("[{date}] {title}");
            let body = body.trim();
            if !body.is_empty() {
                let short: String = body.chars().take(200).collect();
                line.push_str(" — ");
                line.push_str(&short);
                if body.chars().count() > 200 {
                    line.push('…');
                }
            }
            Some(line)
        })
        .collect()
}

#[cfg(test)]
mod tests {

    use super::*;
    use crate::state::tests::{progress_at, test_player, test_state};
    use onlinerpg_shared::messages::MoveStatus;

    pub(super) fn test_driver_config(label: &str) -> DriverConfig {
        DriverConfig {
            label: label.to_string(),
            memory_file: None,
            favor_file: None,
            min_interval: Duration::ZERO,
            urgent_min_interval: Duration::ZERO,
            routine_min_interval: Duration::ZERO,
            debounce: Duration::ZERO,
            idle_interval: Duration::ZERO,
            activity_window: Duration::ZERO,
            always_active: false,
            schedule: Vec::new(),
            sickroom: Vec::new(),
            serve_tables: false,
            salon: false,
            notice_rounds: false,
            maid_names: HashSet::new(),
            tables: Vec::new(),
            claims: Arc::default(),
            api_base_url: "http://127.0.0.1:9".to_string(),
        }
    }

    #[tokio::test]
    async fn a_rain_seat_invites_rest_instead_of_ordering_a_meal() {
        let (s, _rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        let mut entry = ScheduleEntry {
            at: "rain".into(),
            action: Some("chair".into()),
            ..Default::default()
        };
        entry.parse_condition().unwrap();
        announce_seat(&state, &[entry], Some(0), false).await;
        let events = state.lock().await.drain_agent_events();
        assert!(events.iter().any(|e| e.contains("resting inside the inn")));
        assert!(!events
            .iter()
            .any(|e| e.contains("menu") || e.contains("maid")));
    }

    #[test]
    fn a_tale_stays_available_during_the_automatic_song_gap() {
        use rand::{rngs::StdRng, SeedableRng};

        let ledger = crate::tales::parse_ledger(
            "2026-09-02 | Alder | Alder slew the Ogre Warlord. Celebrate the victory.",
        );
        let mut tales = crate::tales::SetTales::draw(
            &ledger,
            crate::tales::PICKS_PER_SET,
            &mut StdRng::seed_from_u64(1),
        );
        let schedule = vec![ScheduleEntry {
            tales: true,
            ..Default::default()
        }];
        let (mut state, _rx) = test_state();
        let mut offered_at = None;

        let due = tale_for(&tales, &schedule, Some(0), &state, &mut offered_at).unwrap();
        assert!(due.contains("Automatic rotation: DUE"), "{due}");

        tales.advance(0);
        state.self_songs_started = 1;
        let waiting = tale_for(&tales, &schedule, Some(0), &state, &mut offered_at).unwrap();
        assert!(waiting.contains("Automatic rotation: WAITING"), "{waiting}");
    }

    /// A visit forces its prompt out at once, so the driver consumes the
    /// ambient event into a real prompt — the backend captures prompts for
    /// the tests to scan.
    struct Capture(Arc<std::sync::Mutex<Vec<String>>>);
    #[async_trait]
    impl LlmBackend for Capture {
        async fn send_message(&self, p: &str) -> anyhow::Result<String> {
            self.0.lock().unwrap().push(p.to_string());
            Ok(r#"{"actions":[{"type":"wait"}]}"#.to_string())
        }
    }

    struct Replies(std::sync::Mutex<Vec<(String, &'static str)>>);
    #[async_trait]
    impl LlmBackend for Replies {
        async fn send_message(&self, p: &str) -> anyhow::Result<String> {
            let mut sent = self.0.lock().unwrap();
            let reply = [
                "{\"actions\":[{\"type\":\"wait\"},\"x\":1}",
                "{\"actions\":[]}",
            ][sent.len().min(1)];
            sent.push((p.to_string(), reply));
            Ok(reply.to_string())
        }
    }

    #[tokio::test]
    async fn an_unparseable_reply_is_retried_on_the_same_prompt() {
        let (s, _rx) = test_state();
        let state = Arc::new(Mutex::new(s));
        let backend = Arc::new(Replies(Default::default()));
        let reply = run_prompt(
            state,
            Arc::clone(&backend) as Arc<dyn LlmBackend>,
            Vec::new(),
            None,
            None,
            None,
            "npc".into(),
        )
        .await
        .unwrap();
        assert_eq!(reply, "{\"actions\":[]}");
        let sent = backend.0.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].0, sent[1].0);
    }

    #[tokio::test]
    async fn a_queued_prompt_uses_new_chat_and_marks_only_the_response_trigger() {
        use onlinerpg_shared::{PlayerId, ServerMessage};

        let (mut s, _rx) = test_state();
        let mut me = test_player(0.0, 0.0);
        me.name = "Miriel".into();
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        let mut guest = test_player(2.0, 0.0);
        guest.id = PlayerId::from(2);
        guest.name = "Guest".into();
        s.nearby_players.insert(guest.id, guest);
        let chat = |message: &str| ServerMessage::ChatMessage {
            player_id: PlayerId::from(2),
            message: message.into(),
        };
        s.push_event(chat("Where can I buy food?"));
        let priority = RequestPriority::new(LlmPriority::Routine);
        s.queued_llm_priority = Some(priority.clone());
        let state = Arc::new(Mutex::new(s));
        let prompts = Arc::new(std::sync::Mutex::new(Vec::new()));
        let backend: Arc<dyn LlmBackend> = Arc::new(Capture(Arc::clone(&prompts)));
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        let call = scheduler.submit_deferred(
            "Miriel",
            priority,
            run_prompt(
                Arc::clone(&state),
                Arc::clone(&backend),
                Vec::new(),
                None,
                None,
                None,
                "Miriel".into(),
            ),
        );
        tokio::pin!(call);
        assert!(futures_util::poll!(&mut call).is_pending());
        assert!(prompts.lock().unwrap().is_empty());
        {
            let mut s = state.lock().await;
            s.push_event(chat("미리엘, 빵 두 개 주세요"));
            s.push_event(chat("Actually, three please"));
        }
        call.await.unwrap().unwrap();
        let first = prompts.lock().unwrap()[0].clone();
        assert!(first.contains("Where can I buy food?"));
        assert!(first.contains("Actually, three please"));
        assert!(first.contains("[Urgent] [Chat] Guest: 미리엘, 빵 두 개 주세요"));
        assert!(!first.contains("[Urgent] [Chat] Guest: Where"));
        assert!(state.lock().await.pending_chat().is_empty());
        assert_eq!(
            state.lock().await.take_wake_urgency(),
            crate::state::EventUrgency::Noise
        );
        state.lock().await.push_event(chat("Miriel, thank you"));
        run_prompt(
            Arc::clone(&state),
            backend,
            Vec::new(),
            None,
            None,
            None,
            "Miriel".into(),
        )
        .await
        .unwrap();
        let second = prompts.lock().unwrap()[1].clone();
        let events = second.split("=== EVENTS ===").nth(1).unwrap();
        assert!(second.contains("Where can I buy food?"));
        assert!(!events.contains("빵 두 개"));
        assert!(events.contains("Miriel, thank you"));
    }

    /// Wait until `marker` shows up in a captured prompt — or in the event
    /// queue, covering the race where this loop drains the event before the
    /// driver does.
    async fn await_marker(
        state: &Arc<Mutex<SharedState>>,
        prompts: &Arc<std::sync::Mutex<Vec<String>>>,
        marker: &str,
    ) {
        tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let drained = state.lock().await.drain_agent_events();
                if drained.iter().any(|e| e.contains(marker))
                    || prompts.lock().unwrap().iter().any(|p| p.contains(marker))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the visit never surfaced the {marker} event"));
    }

    #[test]
    fn respawn_fires_only_after_the_delay_and_rearms_while_still_dead() {
        let mut since = None;
        let t0 = Instant::now();
        assert!(!respawn_due(true, &mut since, t0));
        assert!(!respawn_due(true, &mut since, t0 + RESPAWN_DELAY / 2));
        assert!(respawn_due(true, &mut since, t0 + RESPAWN_DELAY));
        assert!(!respawn_due(true, &mut since, t0 + RESPAWN_DELAY));
        assert!(respawn_due(true, &mut since, t0 + RESPAWN_DELAY * 2));
        assert!(!respawn_due(false, &mut since, t0 + RESPAWN_DELAY * 2));
        assert!(since.is_none());
    }

    #[tokio::test]
    async fn request_respawn_sends_the_request_and_notes_the_death() {
        let (mut s, mut rx) = test_state();
        let mut me = test_player(0.0, 0.0);
        me.health = 0;
        s.self_player = Some(me);
        let state = Arc::new(Mutex::new(s));
        let dir = RunDir::create().unwrap();
        let memory = dir.path().join("memory.txt").to_str().unwrap().to_string();

        request_respawn(&state, &Some(memory.clone()), "test").await;

        assert!(matches!(
            rx.try_recv(),
            Ok(ClientMessage::RequestRespawn { .. })
        ));
        assert!(std::fs::read_to_string(&memory)
            .unwrap()
            .contains("I was killed"));
    }

    #[tokio::test]
    async fn idle_poll_calls_the_llm_without_new_events() {
        check_idle_driver(false).await;
    }

    #[tokio::test]
    async fn a_spawned_task_stops_when_dropped() {
        let alive = Arc::new(());
        let held = Arc::clone(&alive);
        let task = Spawned::spawn(async move {
            let _held = held;
            std::future::pending::<()>().await;
        });
        assert!(!task.is_finished());
        drop(task);
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert_eq!(Arc::strong_count(&alive), 1);
    }

    #[tokio::test]
    async fn ordinary_chat_wakes_an_idle_driver_without_a_name_mention() {
        check_idle_driver(true).await;
    }

    async fn check_idle_driver(send_chat: bool) {
        let (mut s, _rx) = test_state();
        let me = test_player(0.0, 0.0);
        s.in_game = true;
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        let state = Arc::new(Mutex::new(s));
        let prompts: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let config = DriverConfig {
            min_interval: Duration::from_secs(1),
            urgent_min_interval: Duration::from_secs(1),
            routine_min_interval: Duration::from_secs(1),
            idle_interval: Duration::from_secs(if send_chat { 3600 } else { 1 }),
            activity_window: Duration::from_secs(if send_chat { 30 } else { 0 }),
            always_active: true,
            ..test_driver_config("idle_test")
        };
        let driver = tokio::spawn(llm_driver(
            Arc::clone(&state),
            Arc::new(Capture(Arc::clone(&prompts))),
            LlmScheduler::new(1, Duration::from_secs(5)),
            config,
        ));
        let result = tokio::time::timeout(Duration::from_secs(5), async {
            if send_chat {
                while prompts.lock().unwrap().is_empty() {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
                let mut s = state.lock().await;
                let player_id = guest(&mut s);
                s.push_event(onlinerpg_shared::ServerMessage::ChatMessage {
                    player_id,
                    message: "Can I buy some bread?".into(),
                });
            }
            while prompts.lock().unwrap().len() < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        driver.abort();
        result.expect("the idle driver must make a second call");
        if send_chat {
            let captured = prompts.lock().unwrap();
            assert!(captured[1].contains("[Chat] Guest: Can I buy some bread?"));
            assert!(!captured[1].contains("[Urgent] [Chat] Guest:"));
        }
        assert!(state.lock().await.pending_event_urgency().is_none());
    }

    fn guest(s: &mut SharedState) -> onlinerpg_shared::PlayerId {
        let mut guest = test_player(2.0, 0.0);
        guest.id = 2.into();
        guest.name = "Guest".into();
        let id = guest.id;
        s.nearby_players.insert(id, guest);
        id
    }

    #[tokio::test]
    async fn routine_wakes_wait_for_the_routine_floor_but_chat_does_not() {
        let (mut s, _rx) = test_state();
        let me = test_player(0.0, 0.0);
        s.in_game = true;
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        let player_id = guest(&mut s);
        let state = Arc::new(Mutex::new(s));
        let prompts: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let config = DriverConfig {
            min_interval: Duration::from_secs(1),
            urgent_min_interval: Duration::from_secs(1),
            routine_min_interval: Duration::from_secs(3600),
            idle_interval: Duration::from_secs(3600),
            activity_window: Duration::from_secs(30),
            always_active: false,
            ..test_driver_config("routine_floor_test")
        };
        let driver = tokio::spawn(llm_driver(
            Arc::clone(&state),
            Arc::new(Capture(Arc::clone(&prompts))),
            LlmScheduler::new(1, Duration::from_secs(5)),
            config,
        ));
        let count = || prompts.lock().unwrap().len();
        let result = tokio::time::timeout(Duration::from_secs(8), async {
            while count() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            state
                .lock()
                .await
                .push_ambient_event("[Schedule] The bell rings.".into());
            tokio::time::sleep(Duration::from_millis(2500)).await;
            assert_eq!(count(), 1, "a routine wake must wait for the routine floor");
            state
                .lock()
                .await
                .push_event(onlinerpg_shared::ServerMessage::ChatMessage {
                    player_id,
                    message: "Hello there".into(),
                });
            while count() < 2 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await;
        driver.abort();
        result.expect("chat nearby must be answered at the normal floor");
        let captured = prompts.lock().unwrap();
        assert!(captured[1].contains("[Schedule] The bell rings."));
        assert!(captured[1].contains("Hello there"));
    }

    fn night_maid() -> (SharedState, tokio::sync::mpsc::Receiver<ClientMessage>) {
        let (mut s, rx) = test_state();
        let me = test_player(-1443.9, 4748.9);
        s.in_game = true;
        s.is_night = Some(true);
        s.schedule_period = Some(onlinerpg_shared::schedule::SchedulePeriod::Night);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);
        (s, rx)
    }

    async fn run_maid_until(
        s: SharedState,
        mut rx: tokio::sync::mpsc::Receiver<ClientMessage>,
        config: DriverConfig,
        marker: &str,
    ) {
        let state = Arc::new(Mutex::new(s));
        // Keep the outgoing command channel drained so walking can't block.
        tokio::spawn(async move { while rx.recv().await.is_some() {} });
        let prompts: Arc<std::sync::Mutex<Vec<String>>> = Arc::default();
        let never = Duration::from_secs(3600);
        let config = DriverConfig {
            min_interval: never,
            urgent_min_interval: never,
            routine_min_interval: never,
            debounce: never,
            idle_interval: never,
            activity_window: never,
            ..config
        };
        let scheduler = LlmScheduler::new(1, Duration::from_secs(5));
        let driver = tokio::spawn(llm_driver(
            Arc::clone(&state),
            Arc::new(Capture(Arc::clone(&prompts))),
            scheduler,
            config,
        ));

        await_marker(&state, &prompts, marker).await;
        driver.abort();
    }

    #[tokio::test]
    async fn a_sickbed_guest_sends_the_npc_to_the_bedside() {
        let (mut s, rx) = night_maid();

        // A downstairs maid receives the notice before the driver starts.
        s.push_event(onlinerpg_shared::ServerMessage::SickBedGuest {
            player_id: onlinerpg_shared::PlayerId::from(7),
            name: "Hero".to_string(),
            bed_id: 52,
            estate_id: None,
        });

        // The visit interrupts the maid's serving schedule.
        let mut entry = ScheduleEntry {
            at: "night".to_string(),
            pos: [-1443.9, 1.3, 4748.9],
            rotation: -40.9,
            floor_level: 0,
            label: Some("serving tables".to_string()),
            ..Default::default()
        };
        entry.parse_condition().unwrap();

        let config = DriverConfig {
            schedule: vec![entry],
            sickroom: vec![VisitSpot {
                object_id: 52,
                pos: [-1450.3, 4.4, 4754.7],
                rotation: -104.6,
                floor_level: 1,
            }],
            ..test_driver_config("test_maid")
        };
        run_maid_until(s, rx, config, "[SickRoom]").await;
    }

    #[test]
    fn first_claimant_holds_a_visit_claim() {
        let c = VisitClaims::default();
        assert!(c.try_claim(ClaimKey::Bed(52), "miriel", VISIT_DWELL));
        assert!(!c.try_claim(ClaimKey::Bed(52), "cocoly", VISIT_DWELL));
        assert!(c.try_claim(ClaimKey::Bed(52), "miriel", VISIT_DWELL));
        assert!(c.try_claim(ClaimKey::Bed(53), "cocoly", VISIT_DWELL));
    }

    #[tokio::test]
    async fn inn_menu_order_runs_the_delivery_without_chat() {
        let (mut s, mut rx) = night_maid();
        let mut guest = test_player(-1443.9, 4748.9);
        guest.id = 8.into();
        guest.name = "Jake".into();
        guest.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_owned());
        guest.object_id = Some(46);
        let guest_id = guest.id;
        s.nearby_players.insert(guest_id, guest);
        s.push_event(onlinerpg_shared::ServerMessage::InnMealOrdered {
            item_def_id: "hunters_roast".into(),
            guest_id,
            guest_name: "Jake".into(),
            seat_object_id: 46,
            order_id: 33,
        });
        let config = DriverConfig {
            serve_tables: true,
            tables: vec![VisitSpot {
                object_id: 46,
                pos: [-1443.9, 1.3, 4748.9],
                rotation: 0.,
                floor_level: 0,
            }],
            ..test_driver_config("test_maid")
        };
        let state = Arc::new(Mutex::new(s));
        let driver = tokio::spawn(llm_driver(
            Arc::clone(&state),
            Arc::new(Capture(Arc::default())),
            LlmScheduler::new(1, Duration::from_secs(5)),
            config,
        ));
        let delivery = tokio::time::timeout(Duration::from_secs(6), async {
            let mut stops = Vec::new();
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        stops.push((x, z));
                        state.lock().await.push_event(progress_at(
                            request_id,
                            x,
                            z,
                            MoveStatus::Arrived,
                        ));
                    }
                    ClientMessage::DeliverInnMeal { guest_id, order_id } => {
                        assert_eq!(stops, [(-1446.5, 4745.5), (-1443.9, 4748.9)]);
                        return (guest_id, order_id);
                    }
                    _ => {}
                }
            }
            panic!("maid disconnected")
        })
        .await;
        driver.abort();
        assert_eq!(delivery.unwrap(), (guest_id, 33));
    }

    #[tokio::test]
    async fn a_seated_guest_sends_the_npc_to_the_table() {
        let (mut s, rx) = night_maid();

        // A guest in sight sits down before the driver starts: the seating
        // buffer must survive startup like the respawn one does.
        let mut guest = test_player(-1447.0, 4750.5);
        guest.id = onlinerpg_shared::PlayerId::from(8);
        guest.name = "Jake".to_string();
        let guest_id = guest.id;
        let guest_position = guest.position;
        s.nearby_players.insert(guest_id, guest);
        s.push_event(onlinerpg_shared::ServerMessage::PlayerInteractionChanged {
            position: guest_position,
            rotation: 0.0,
            floor_level: 0,
            player_id: guest_id,
            object_type: Some(crate::state::SIT_OBJECT_TYPE.to_string()),
            object_id: Some(46),
        });

        let config = DriverConfig {
            serve_tables: true,
            ..test_driver_config("test_maid")
        };
        run_maid_until(s, rx, config, "[Guest] Jake").await;
    }

    #[tokio::test]
    async fn a_curated_table_spot_wins_over_the_computed_one() {
        let (mut s, _rx) = test_state();
        let me = test_player(-1443.9, 4748.9);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);

        let mut guest = test_player(-1446.75, 4751.75);
        guest.id = onlinerpg_shared::PlayerId::from(8);
        guest.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
        guest.object_id = Some(46);
        let guest_id = guest.id;
        s.nearby_players.insert(guest_id, guest);

        let tables = vec![VisitSpot {
            object_id: 46,
            pos: [-1446.4, 1.3, 4752.5],
            rotation: 145.9,
            floor_level: 0,
        }];
        let (name, entry) = table_entry(&s, &guest_id, &tables).expect("guest is seated in range");
        assert_eq!(name, "Me");
        assert_eq!(entry.pos, [-1446.4, 1.3, 4752.5]);
        assert_eq!(entry.rotation, 145.9);

        // A seat away from every curated chair falls back to a computed spot.
        let (_, entry) = table_entry(&s, &guest_id, &[]).expect("fallback still serves");
        assert_ne!(entry.pos, [-1446.4, 1.3, 4752.5]);
    }

    #[tokio::test]
    async fn the_computed_spot_flanks_the_chair_placement_not_the_stale_position() {
        let (mut s, _rx) = test_state();
        let me = test_player(-1443.9, 4748.9);
        s.self_player_id = Some(me.id);
        s.self_player = Some(me);

        // The guest's broadcast position is where they stood when they
        // clicked the chair — one cell east of it.
        let mut guest = test_player(-1449.3, 4749.4);
        guest.id = onlinerpg_shared::PlayerId::from(8);
        guest.object_type = Some(crate::state::SIT_OBJECT_TYPE.to_string());
        guest.object_id = Some(39);
        let guest_id = guest.id;
        s.nearby_players.insert(guest_id, guest);

        let chair = onlinerpg_shared::furniture::FurniturePlacement {
            id: 39,
            type_id: "chair".to_string(),
            x: -1450.3,
            y: 1.3,
            z: 4749.05,
            rotation_deg: 0.0,
            floor_level: 0,
            open_doors: 0,
        };
        s.world_cache
            .write()
            .unwrap()
            .sync_furniture(-2, 4, vec![chair]);

        let (_, entry) = table_entry(&s, &guest_id, &[]).expect("guest is seated in range");
        // The chair cell's east flank — not the standing cell's.
        assert_eq!(entry.pos[0], -1449.5);
        assert_eq!(entry.pos[2], 4749.5);
    }
}

#[cfg(test)]
mod run_actions_tests {
    use super::*;

    #[tokio::test]
    async fn a_refused_chat_message_is_reported_and_not_sent() {
        let (s, mut rx) = crate::state::tests::test_state();
        let state = Arc::new(Mutex::new(s));
        let actions = [serde_json::json!({"type": "chat", "message": "/god"})];
        run_actions(&state, &actions, |message| !message.starts_with('/')).await;
        assert!(rx.try_recv().is_err());
        let events = state.lock().await.drain_agent_events();
        assert!(
            events.iter().any(|e| e.contains("not available")),
            "{events:?}"
        );
    }
}

#[cfg(test)]
mod merc_door_wait_tests {
    use super::*;

    #[test]
    fn backs_off_exponentially_and_rate_limits_employer_notice() {
        let mut wait = MercDoorWait::default();
        let t0 = Instant::now();

        let d1 = wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t0);
        assert_eq!(d1, Duration::from_secs(10));
        let notice = wait.take_notice().expect("first block notifies employer");
        assert!(notice.contains("floor 10 of Sundered Bastion"));
        assert!(notice.contains("기사왕"));
        assert!(notice.contains("party_say"));
        assert!(wait.is_holding(-10, -11, 5, t0 + Duration::from_secs(9)));
        assert!(!wait.is_holding(-10, -11, 5, t0 + Duration::from_secs(10)));

        let t1 = t0 + Duration::from_secs(10);
        let d2 = wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t1);
        assert_eq!(d2, Duration::from_secs(20));
        assert!(wait.take_notice().is_none());

        let t2 = t1 + Duration::from_secs(20);
        let d3 = wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t2);
        assert_eq!(d3, Duration::from_secs(40));
        assert!(wait.take_notice().is_none());

        let t3 = t2 + Duration::from_secs(40);
        let d4 = wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t3);
        assert_eq!(d4, Duration::from_secs(60));
        assert!(wait.take_notice().is_none());

        let t4 = t0 + MERC_DOOR_ASK_COOLDOWN;
        let d5 = wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t4);
        assert_eq!(d5, Duration::from_secs(60));
        assert!(wait.take_notice().is_some());
    }

    #[test]
    fn door_open_wakes_immediately_without_re_notifying_same_floor() {
        let mut wait = MercDoorWait::default();
        let t0 = Instant::now();

        wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t0);
        assert!(wait.take_notice().is_some());

        assert!(wait.is_holding(-10, -12, 5, t0 + Duration::from_secs(2)));
        assert!(!wait.is_holding(-10, -11, 6, t0 + Duration::from_secs(2)));

        let d = wait.record_block(
            -10,
            -11,
            6,
            "기사왕",
            Some("Sundered Bastion"),
            t0 + Duration::from_secs(3),
        );
        assert_eq!(d, Duration::from_secs(10));
        assert!(wait.take_notice().is_none());
    }

    #[test]
    fn leaving_the_floor_ends_a_same_floor_door_wait_in_either_direction() {
        let t0 = Instant::now();
        for floor in [-9, -11] {
            let mut wait = MercDoorWait::default();
            wait.record_block(-10, -10, 5, "Employer", None, t0);
            assert!(wait.is_holding(-10, -10, 5, t0));
            assert!(!wait.is_holding(-10, floor, 5, t0));
        }
    }

    #[test]
    fn employer_return_or_floor_change_clears_wait_and_resets_notice_for_new_floor() {
        let mut wait = MercDoorWait::default();
        let t0 = Instant::now();

        wait.record_block(-10, -11, 5, "기사왕", Some("Sundered Bastion"), t0);
        assert!(wait.take_notice().is_some());
        assert!(!wait.is_holding(-10, -10, 5, t0 + Duration::from_secs(1)));

        wait.record_block(
            -10,
            -11,
            5,
            "기사왕",
            Some("Sundered Bastion"),
            t0 + Duration::from_secs(2),
        );
        assert!(!wait.is_holding(-15, -16, 5, t0 + Duration::from_secs(3)));
        wait.record_block(
            -15,
            -16,
            5,
            "기사왕",
            Some("Sundered Bastion"),
            t0 + Duration::from_secs(4),
        );
        assert!(wait.take_notice().is_some());
    }

    #[test]
    fn door_state_open_increments_door_opened_seq() {
        let (mut s, _rx) = crate::state::tests::test_state();
        assert_eq!(s.door_opened_seq, 0);
        s.push_event(onlinerpg_shared::ServerMessage::DoorState {
            door: "dungeon:sundered_bastion:10:1".to_string(),
            is_open: Some(false),
        });
        assert_eq!(s.door_opened_seq, 0);
        s.push_event(onlinerpg_shared::ServerMessage::DoorState {
            door: "dungeon:sundered_bastion:10:1".to_string(),
            is_open: Some(true),
        });
        assert_eq!(s.door_opened_seq, 1);
    }
}
