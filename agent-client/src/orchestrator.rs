//! Orchestrator: manages multiple NPC connections in parallel.
//!
//! Each NPC gets its own WebSocket connection and session loop, but they share
//! terrain data (HeightSampler) and world cache (PassabilityCache + houses).

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use onlinerpg_shared::{
    Character, CharacterAttributes, CharacterClass, ClientMessage, Gender, ServerMessage,
};
use serde::Deserialize;
use tokio::sync::Mutex;
use tracing::{error, info, warn};

use crate::claude::{self, ClaudeConfig};
use crate::codex::{self, CodexConfig};
use crate::driver;
use crate::llm_scheduler::{LlmPriority, LlmScheduler, TimeoutBackend};
use crate::minimax::{self, MiniMaxConfig};
use crate::openai::{self, OpenAiConfig};
use crate::openrouter::{self, OpenRouterConfig};
use crate::session::{self, enter_game, AuthSource, Session};
use crate::state::SharedState;
use crate::ws;
use crate::LlmType;

use onlinerpg_shared::schedule::{parse_conditions, ScheduleEntry};

/// Wrapper for deserializing a schedule file.
#[derive(Debug, Deserialize)]
struct ScheduleFile {
    schedule: Vec<ScheduleEntry>,
    /// Take down expired notices from boards in sight during the day.
    #[serde(default)]
    notice_rounds: bool,
}

/// Wrapper for deserializing a visit-spot file (sickroom.json, tables.json).
#[derive(Debug, Deserialize)]
struct SpotsFile {
    spots: Vec<driver::VisitSpot>,
}

/// Read and parse one optional JSON data file. A missing path yields None
/// silently; an unreadable or malformed file logs and yields None, so the
/// NPC still runs without it.
fn load_json_file<T: serde::de::DeserializeOwned>(path: Option<&str>, label: &str) -> Option<T> {
    let path = path?;
    match std::fs::read_to_string(path) {
        Ok(content) => match serde_json::from_str::<T>(&content) {
            Ok(v) => Some(v),
            Err(e) => {
                error!("[{label}] Failed to parse {path}: {e}");
                None
            }
        },
        Err(e) => {
            error!("[{label}] Failed to read {path}: {e}");
            None
        }
    }
}

/// Per-NPC configuration. Deployment-only values (account, llm backend,
/// timing) live here; everything describing *who the NPC is* comes from the
/// game-data registry via `id` and can merely be overridden here.
#[derive(Debug, Clone, Deserialize)]
pub struct NpcConfig {
    /// Registry id in `data-src/npcs.csv`. When set, `character_name`,
    /// `character_class`, the prompt files and the schedule are derived
    /// from the registry row and the `data/npcs/{id}/` directory
    /// convention (see `resolve_from_registry` in main.rs); the explicit
    /// fields below act as overrides.
    pub id: Option<String>,
    /// NPC account name; required for `npc_token` auth, ignored (and better
    /// omitted) under Google sign-in, where the token decides the account.
    pub account: Option<String>,
    #[serde(default)]
    pub llm: LlmType,
    #[serde(default = "super::default_min_interval_secs")]
    pub min_interval_secs: u64,
    /// Floor between prompts while an urgent event waits (player chat, a hit
    /// landing). Shorter than `min_interval_secs` so replies feel prompt.
    #[serde(default = "super::default_urgent_min_interval_secs")]
    pub urgent_min_interval_secs: u64,
    /// Floor between prompts woken only by routine events (arrivals, the
    /// clock, sightings) outside a live exchange; they batch until then.
    #[serde(default = "super::default_routine_min_interval_secs")]
    pub routine_min_interval_secs: u64,
    #[serde(default = "super::default_debounce_secs")]
    pub debounce_secs: u64,
    #[serde(default = "super::default_idle_interval_secs")]
    pub idle_interval_secs: u64,
    #[serde(default = "super::default_activity_window_secs")]
    pub activity_window_secs: u64,
    /// Keep thinking with no human player in sight. On for agents a player
    /// runs — those spend the runner's own LLM quota, so there is nothing for
    /// the project to save, and an agent that stops the moment it walks out of
    /// sight can never hunt a dungeon alone. Registry NPCs (`id = "..."`)
    /// default to off: they run on the operator's budget, and an NPC nobody
    /// can see has no one to act for. See `always_active()`.
    pub always_active: Option<bool>,
    /// Sprint on every walk while well fed. Off makes the agent walk
    /// everywhere, which costs it far less satiation. Registry NPCs
    /// (`id = "..."`) default to off: they are hunger-exempt, so nothing
    /// would ever price or gate their sprinting, and the whole town would
    /// visibly run everywhere for free. See `always_sprint()`.
    pub always_sprint: Option<bool>,
    #[serde(default)]
    pub claude: ClaudeConfig,
    #[serde(default)]
    pub openrouter: OpenRouterConfig,
    #[serde(default)]
    pub codex: CodexConfig,
    #[serde(default)]
    pub openai: OpenAiConfig,
    #[serde(default)]
    pub minimax: MiniMaxConfig,

    // --- Auto-provisioning ---
    /// Character name to create if no characters exist on this account.
    pub character_name: Option<String>,
    /// Character class for auto-creation (e.g. "merchant"). Defaults to "knight".
    pub character_class: Option<String>,
    /// Character gender for auto-creation. Defaults to male when omitted.
    pub gender: Option<Gender>,

    // --- 3-tier prompt system ---
    /// Path to template prompt file (role-specific behavior rules).
    /// When set, overrides backend-specific system_prompt_file.
    pub template_prompt: Option<String>,
    /// Path to instance prompt file (individual NPC personality).
    pub instance_prompt: Option<String>,
    /// Path to memory file (accumulated experiences, auto-updated by LLM).
    pub memory_file: Option<String>,
    /// Path to favor file (per-player accumulated favor, auto-updated by LLM).
    pub favor_file: Option<String>,
    /// Path to schedule file (time-based positioning).
    pub schedule_file: Option<String>,
    /// Path to sick-room file (bedside spots for respawn greetings).
    pub sickroom_file: Option<String>,
    /// Walk over to guests who sit down on a nearby chair and take their
    /// order (the inn maid). Defaults to false.
    pub serve_tables: Option<bool>,
    /// Path to tables file (curated order-taking spots per chair).
    pub tables_file: Option<String>,
}

impl NpcConfig {
    /// Whether to prompt the LLM with no human player nearby. Defaults to
    /// true for anything but a registry NPC — see `always_active`.
    pub fn always_active(&self) -> bool {
        self.always_active.unwrap_or(self.id.is_none())
    }

    /// Whether walks sprint by default. True for anything but a registry
    /// NPC — see the field doc.
    pub fn always_sprint(&self) -> bool {
        self.always_sprint.unwrap_or(self.id.is_none())
    }

    pub fn serves_tables(&self) -> bool {
        self.serve_tables.unwrap_or(false)
    }

    /// What this agent's prompt may teach beyond the common actions.
    fn roles(&self) -> driver::Roles {
        let name = self.character_name.as_deref();
        driver::Roles {
            trader: name.is_some_and(crate::shop_info::trades),
            officiant: name == Some(onlinerpg_shared::family::MERGER_OFFICIANT),
            inn_staff: self.serves_tables(),
            bard: self.plays_music(),
            guard_captain: self.id.as_deref() == Some(onlinerpg_shared::schedule::GUARD_CAPTAIN),
            maid_manager: self.id.as_deref() == Some(onlinerpg_shared::maid::MAID_MANAGER),
            adventurer: self.id.is_none(),
        }
    }

    /// Log label: the account when there is one, else the character it plays.
    pub fn label(&self) -> &str {
        self.account
            .as_deref()
            .or(self.character_name.as_deref())
            .unwrap_or("agent")
    }

    /// Whether this agent busks. The one gate for everything bard: the
    /// songbook, tip and recite prompt sections, and the `[Tip]` events in
    /// state — so an agent is never instructed about tips it will not receive.
    pub fn plays_music(&self) -> bool {
        self.character_class.as_deref() == Some("bard")
            || self
                .template_prompt
                .as_deref()
                .is_some_and(|path| path.ends_with("bard.txt"))
    }
}

/// Resources shared across all NPC connections.
pub struct SharedResources {
    pub world: session::World,
    pub scheduler: LlmScheduler,
    pub codex_app_server: codex::CodexAppServer,
    /// One claim board for the process, so co-located NPCs (the two inn
    /// maids) don't both answer the same bedside or table call.
    pub claims: Arc<driver::VisitClaims>,
    /// Character names of the NPCs that wait tables: staff feed themselves,
    /// so they never count as anyone's guest.
    pub maid_names: HashSet<String>,
    /// `None` when `transcript_dir` is empty; the summary line is logged either way.
    pub transcript: Option<Arc<crate::transcript::Transcript>>,
    pub auth: AuthSource,
    /// `None` when the spectator panel is off, so nothing is recorded for it.
    pub watch: Option<Arc<crate::watch::WatchHub>>,
    pub auto_update: crate::update::AutoUpdate,
}

/// The character a `[[npcs]]` entry asks for; `None` fields are "don't care".
struct Desired {
    name: Option<String>,
    class: Option<CharacterClass>,
    gender: Option<Gender>,
}

impl Desired {
    fn differs_beyond_name(&self, c: &Character) -> bool {
        self.class.as_ref().is_some_and(|d| c.class != *d)
            || self.gender.is_some_and(|gender| c.gender != gender)
    }

    /// Split the account's characters into this entry's and the rest.
    ///
    /// Without deletion the name alone decides: names are globally unique
    /// server-side, so disowning a name match with the wrong class would leave
    /// the entry unable to either enter it or create a replacement.
    fn partition(
        &self,
        may_delete: bool,
        characters: Vec<Character>,
    ) -> (Vec<Character>, Vec<Character>) {
        characters.into_iter().partition(|c| {
            self.name.as_deref().is_none_or(|n| c.name == n)
                && !(may_delete && self.differs_beyond_name(c))
        })
    }
}

/// A refused create needs a config change, not a retry: the name is taken
/// server-wide, and the account's own characters are the usual fix.
fn create_refused(wanted: &str, reason: &str, owned: &[Character]) -> ws::AuthRejected {
    let hint = if owned.is_empty() {
        String::new()
    } else {
        let names: Vec<&str> = owned.iter().map(|c| c.name.as_str()).collect();
        format!(
            " — this account already has {}; set character_name to one of them, \
             or leave it empty to enter the first",
            names.join(", ")
        )
    };
    ws::AuthRejected(format!(
        "Could not create character '{wanted}': {reason}{hint}"
    ))
}

/// Run the orchestrator: spawn all NPC sessions in parallel.
pub async fn run_orchestrator(
    server_url: String,
    npcs: Vec<NpcConfig>,
    shared: Arc<SharedResources>,
) -> anyhow::Result<()> {
    info!(
        "Orchestrator starting with {} NPC connection(s)",
        npcs.len()
    );

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        session::wait_for_termination().await;
        info!("Shutdown signal received; closing connections");
        let _ = shutdown_tx.send(true);
    });

    let mut handles = Vec::new();
    for (i, npc) in npcs.into_iter().enumerate() {
        let url = server_url.clone();
        let shared = Arc::clone(&shared);
        let shutdown = shutdown_rx.clone();
        let handle = tokio::spawn(async move {
            info!("[NPC {}] Starting session loop for '{}'", i, npc.label());
            run_npc_loop(&url, i, &npc, &shared, shutdown).await;
        });
        handles.push(handle);
    }

    for handle in handles {
        let _ = handle.await;
    }

    Ok(())
}

/// Reconnect loop for a single NPC. `index` is its position in the config,
/// which is how the spectator panel keys feeds — labels can collide.
async fn run_npc_loop(
    server_url: &str,
    index: usize,
    npc: &NpcConfig,
    shared: &SharedResources,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let label = npc.label();
    let watch = shared.watch.as_ref().and_then(|h| h.handle_at(index));
    let mut attempt = 0u32;
    loop {
        if *shutdown.borrow() {
            return;
        }
        match run_npc_session(server_url, npc, shared, watch.as_ref(), &mut shutdown).await {
            Ok(uptime) => {
                if *shutdown.borrow() {
                    info!("[{label}] Session closed for shutdown.");
                    return;
                }
                // A kicked session (duplicate login) ends "cleanly" seconds
                // after entry; resetting on it pins the delay at the base and
                // two clients on one account kick each other forever.
                if uptime >= ws::HEALTHY_SESSION {
                    attempt = 0;
                }
                info!("[{label}] Session ended cleanly.");
            }
            Err(e) => {
                if *shutdown.borrow() {
                    return;
                }
                // A refused login stays refused: reconnecting would just spin
                // and bury the reason (e.g. "protocol vN required, update").
                let refusal = e
                    .downcast_ref::<ws::BuildRefused>()
                    .map(|r| (r.0.as_str(), true))
                    .or_else(|| {
                        e.downcast_ref::<ws::AuthRejected>()
                            .map(|r| (r.0.as_str(), false))
                    });
                if let Some((reason, build_refused)) = refusal {
                    let waits =
                        build_refused && shared.auto_update == crate::update::AutoUpdate::Always;
                    let outcome = if waits {
                        "waiting for a release to install"
                    } else {
                        "giving up"
                    };
                    error!("[{label}] {reason} — {outcome}");
                    if let Some(w) = &watch {
                        w.push("system", format!("{reason} — {outcome}"));
                    }
                    if waits {
                        crate::update::install_after_refusal().await;
                    }
                    return;
                }
                warn!("[{label}] Session failed: {e}");
            }
        }
        let delay = ws::retry_delay(attempt);
        attempt = attempt.saturating_add(1);
        info!("[{label}] Reconnecting in {:.1}s...", delay.as_secs_f32());
        if let Some(w) = &watch {
            w.push(
                "system",
                format!(
                    "Connection lost — reconnecting in {:.1}s",
                    delay.as_secs_f32()
                ),
            );
        }
        tokio::select! {
            _ = tokio::time::sleep(delay) => {}
            _ = shutdown.wait_for(|v| *v) => return,
        }
    }
}

/// Run a single game session for one NPC: connect, authenticate, enter game,
/// run until disconnected. Returns the in-game uptime — time spent connecting
/// or authenticating (with their own retries) doesn't count as session health.
async fn run_npc_session(
    server_url: &str,
    npc: &NpcConfig,
    shared: &SharedResources,
    watch: Option<&Arc<crate::watch::NpcWatch>>,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> anyhow::Result<Duration> {
    let label = npc.label();
    let watch = watch.cloned();
    let mut lobby = tokio::select! {
        res = session::login(
            server_url,
            label,
            &ws::ClientIdentity::AGENT_CLIENT,
            &shared.auth,
            npc.account.as_deref(),
        ) => res?,
        _ = shutdown.wait_for(|v| *v) => return Ok(Duration::ZERO),
    };

    let prepared = tokio::select! {
        res = prepare_lobby(&mut lobby, npc, shared, watch.clone()) => Some(res),
        _ = shutdown.wait_for(|v| *v) => None,
    };
    let buffered = match prepared {
        Some(Ok(buffered)) => buffered,
        Some(Err(e)) => {
            lobby.close().await;
            return Err(e);
        }
        None => {
            lobby.close().await;
            return Ok(Duration::ZERO);
        }
    };

    let llm_enabled = npc.llm != LlmType::None;
    let mut session = Session::start(lobby, buffered, &shared.world, label, watch.clone(), |s| {
        s.always_sprint = npc.always_sprint();
        s.plays_music = npc.plays_music();
        s.keepsake_ids = npc
            .id
            .as_deref()
            .and_then(crate::shop_info::npc_by_id)
            .map(|row| row.offerable_keepsake_ids().map(String::from).collect())
            .unwrap_or_default();
    })
    .await;

    if let Some(task) = spawn_llm_task(npc, &session.state, shared, server_url, watch.clone()) {
        session.attach(task);
    }

    if llm_enabled {
        info!("[{}] Running in LLM-driven mode", label);
    } else {
        info!("[{}] Running in direct mode", label);
    }

    Ok(session.closed_or_shutdown(shutdown).await)
}

async fn prepare_lobby(
    lobby: &mut session::Lobby,
    npc: &NpcConfig,
    shared: &SharedResources,
    watch: Option<Arc<crate::watch::NpcWatch>>,
) -> anyhow::Result<Vec<ServerMessage>> {
    let label = npc.label();
    let ws_tx = &mut lobby.tx;
    let ws_rx = &mut lobby.rx;
    let characters = std::mem::take(&mut lobby.characters);

    let desired = Desired {
        name: npc.character_name.clone(),
        class: npc
            .character_class
            .as_deref()
            .map(|c| {
                c.parse::<CharacterClass>().map_err(|_| {
                    anyhow::anyhow!("invalid character_class {c:?} in config for [{}]", label)
                })
            })
            .transpose()?,
        gender: npc.gender,
    };

    let may_delete = shared.auth.may_delete_mismatches();
    let (mut characters, others) = desired.partition(may_delete, characters);

    let others = if may_delete {
        for c in &others {
            info!(
                "[{}] Deleting character '{}' (id={}, {:?}, {:?}) — mismatch (want name={:?}, class={:?}, gender={:?})",
                label, c.name, c.id, c.class, c.gender, desired.name, desired.class, desired.gender
            );
            ws::send(
                ws_tx,
                &ClientMessage::DeleteCharacter {
                    character_id: c.id,
                    confirm_name: c.name.clone(),
                },
            )
            .await?;
            let response = ws::wait_for_msg(ws_rx, label, "CharacterDeleted", |msg| {
                matches!(
                    msg,
                    ServerMessage::CharacterDeleted { character_id }
                        | ServerMessage::CharacterDeletionScheduled { character_id, .. }
                        if *character_id == c.id
                ) || matches!(msg, ServerMessage::CharacterError { .. })
            })
            .await?;
            match response {
                ServerMessage::CharacterDeleted { .. } => {}
                ServerMessage::CharacterDeletionScheduled {
                    deletion_due_at, ..
                } => {
                    return Err(ws::AuthRejected(format!(
                        "Character '{}' is awaiting deletion until Unix time {deletion_due_at}; retry after deletion completes",
                        c.name
                    )).into());
                }
                ServerMessage::CharacterError { message } => {
                    return Err(ws::AuthRejected(message).into());
                }
                _ => unreachable!(),
            }
        }
        Vec::new()
    } else {
        if !others.is_empty() {
            info!(
                "[{}] Leaving {} other character(s) on this account untouched",
                label,
                others.len()
            );
        }
        if let Some(c) = characters
            .first()
            .filter(|c| desired.differs_beyond_name(c))
        {
            warn!(
                "[{}] '{}' is {:?}/{:?} but config wants {:?}/{:?} — entering as-is",
                label, c.name, c.class, c.gender, desired.class, desired.gender
            );
        }
        others
    };

    if characters.is_empty() {
        if let Some(ref char_name) = npc.character_name {
            let class = desired.class.unwrap_or(CharacterClass::Knight);
            let gender = desired.gender.unwrap_or_default();

            info!(
                "[{}] No characters found. Creating '{}' ({:?}, {:?})...",
                label, char_name, class, gender
            );

            let agent = npc
                .id
                .is_none()
                .then(|| build_llm_backend(npc, watch.clone(), shared))
                .flatten();
            roll_stats_with_agent(
                ws_tx,
                ws_rx,
                label,
                &class,
                gender,
                agent.as_ref(),
                &shared.scheduler,
            )
            .await?;

            ws::send(
                ws_tx,
                &ClientMessage::CreateCharacter {
                    character_name: char_name.clone(),
                    character_class: class,
                    gender,
                    appearance: Default::default(),
                },
            )
            .await?;
            let created = ws::wait_for_msg(ws_rx, label, "CharacterCreated", |msg| {
                matches!(
                    msg,
                    ServerMessage::CharacterCreated { .. } | ServerMessage::CharacterError { .. }
                )
            })
            .await?;
            match created {
                ServerMessage::CharacterCreated { character } => {
                    info!(
                        "[{}] Created character '{}' (id={}, {:?}, {:?})",
                        label, character.name, character.id, character.class, character.gender
                    );
                    characters.push(character);
                }
                ServerMessage::CharacterError { message } => {
                    return Err(create_refused(char_name, &message, &others).into());
                }
                _ => unreachable!(),
            }
        }
    }

    let llm_enabled = npc.llm != LlmType::None;
    let entering = llm_enabled
        .then(|| characters.first())
        .flatten()
        .map(|c| (c.id, c.name.clone()));

    let buffered = match entering {
        Some((char_id, name)) => {
            enter_game(
                ws_tx,
                ws_rx,
                label,
                char_id,
                &name,
                npc.character_name.as_deref(),
            )
            .await?
        }
        None => Vec::new(),
    };

    lobby.characters = characters;
    Ok(buffered)
}

impl NpcConfig {
    /// Get the backend-specific system_prompt_file path.
    fn system_prompt_file(&self) -> Option<&str> {
        match &self.llm {
            LlmType::Claude => Some(&self.claude.system_prompt_file),
            LlmType::Openrouter => Some(&self.openrouter.system_prompt_file),
            LlmType::Codex => Some(&self.codex.system_prompt_file),
            LlmType::Openai => Some(&self.openai.system_prompt_file),
            LlmType::Minimax => Some(&self.minimax.system_prompt_file),
            LlmType::None => None,
        }
    }
}

/// Ceiling on stat rolls at character creation. A backstop against a prompt
/// that never says yes — how picky to be is the agent's own business, and
/// belongs in its prompt.
const MAX_STAT_ROLLS: u32 = 20;

/// Roll starting stats, letting the agent accept or reroll each result the
/// way a human works the web client's reroll button. Whatever is on the table
/// when it accepts — or when the rolls run out — is what it plays. Without an
/// LLM a fixed class heuristic does the accepting instead.
///
/// The decisions go through the scheduler like any other call, so a fleet
/// starting up with fresh accounts still honours `max_concurrent`.
async fn roll_stats_with_agent(
    ws_tx: &mut ws::WsTx,
    ws_rx: &mut ws::WsRx,
    label: &str,
    class: &CharacterClass,
    gender: Gender,
    agent: Option<&Arc<dyn driver::LlmBackend>>,
    scheduler: &LlmScheduler,
) -> anyhow::Result<()> {
    for attempt in 1..=MAX_STAT_ROLLS {
        ws::send(
            ws_tx,
            &ClientMessage::RollCharacterStats {
                character_class: class.clone(),
                gender,
            },
        )
        .await?;
        let rolled = ws::wait_for_msg(ws_rx, label, "CharacterStatsRolled", |msg| {
            matches!(msg, ServerMessage::CharacterStatsRolled { .. })
        })
        .await?;
        let ServerMessage::CharacterStatsRolled {
            attributes: a,
            max_hp,
        } = rolled
        else {
            unreachable!("wait_for_msg only returns CharacterStatsRolled here");
        };
        info!(
            "[{label}] Roll {attempt}/{MAX_STAT_ROLLS}: STR {} DEX {} CON {} INT {} WIS {} CHA {} \
             guard {} HP {max_hp}",
            a.r#str, a.dex, a.con, a.int, a.wis, a.cha, a.guard
        );

        // Agentless: the loop bound keeps the last roll if none ever fits.
        let Some(agent) = agent else {
            if roll_fits_class(&a, class, gender) {
                return Ok(());
            }
            continue;
        };
        let left = MAX_STAT_ROLLS - attempt;
        if left == 0 {
            warn!("[{label}] Out of rerolls — keeping this roll");
            return Ok(());
        }

        let question = format!(
            "[CharacterCreation] You are rolling up your {class:?}, before entering the world \
             for the first time. This roll: STR {} DEX {} CON {} INT {} WIS {} CHA {}, \
             guard {}, max HP {max_hp}. The six stats always sum to 72, and once you enter \
             the world they are fixed for good. Decide what to do with this roll; you may \
             be offered {left} more.",
            a.r#str, a.dex, a.con, a.int, a.wis, a.cha, a.guard
        );
        let decision = scheduler
            .submit(label, LlmPriority::Routine, question, Arc::clone(agent))
            .await;
        match decision {
            Ok(reply) if driver::wants_reroll(&reply) => continue,
            Ok(_) => {
                info!("[{label}] Agent accepted roll {attempt}");
                return Ok(());
            }
            Err(e) => {
                warn!("[{label}] Could not ask about the roll ({e}) — keeping it");
                return Ok(());
            }
        }
    }
    Ok(())
}

/// The agentless acceptance bar: every attribute the class favours (positive
/// stat adjustment) reached 14. A guard rerolls until STR and CON can carry
/// a fight; a class with no favourites takes the first roll.
fn roll_fits_class(a: &CharacterAttributes, class: &CharacterClass, gender: Gender) -> bool {
    const KEY_STAT_MIN: u8 = 14;
    let values = [a.r#str, a.dex, a.con, a.int, a.wis, a.cha];
    class
        .stat_adjustments(gender)
        .iter()
        .zip(values)
        .filter(|(adj, _)| **adj > 0)
        .all(|(_, value)| value >= KEY_STAT_MIN)
}

/// Role prompt for agents with no class template — the plain player agent's
/// own layer, mirroring `data/templates/{class}.txt` for registry NPCs.
/// Optional: agents run fine on the shared prompt alone.
const USER_PROMPT_FILE: &str = "data/user_prompt.txt";

/// Who the registry NPCs are to each other; players' agents never get it.
const TOWNSFOLK_FILE: &str = "data/townsfolk.txt";

/// The songs a bard may call up, straight from the registry so the prompt
/// cannot drift from what `/play_music` will resolve.
fn songbook_prompt() -> String {
    let mut section = String::from(
        "## Your Songbook\nEvery tune you know. Use a title exactly as written here:\n",
    );
    for title in crate::bgm_defs::songbook() {
        section.push_str(&format!("- {title}\n"));
    }
    section
}

/// Combine base instructions, role, personality and shop knowledge.
fn build_system_prompt(npc: &NpcConfig) -> anyhow::Result<String> {
    let dialogue_only = npc
        .character_name
        .as_deref()
        .is_some_and(crate::shop_info::dialogue_only);
    let (base, role) = if dialogue_only {
        (Some("data/resident_system_prompt.txt"), None)
    } else {
        let role = npc.template_prompt.as_deref().or_else(|| {
            std::path::Path::new(USER_PROMPT_FILE)
                .exists()
                .then_some(USER_PROMPT_FILE)
        });
        (npc.system_prompt_file(), role)
    };
    let roles = npc.roles();
    let files: Vec<&str> = base
        .into_iter()
        .chain(role)
        .chain(npc.instance_prompt.as_deref())
        .collect();

    let mut parts = files
        .iter()
        .map(|path| driver::load_system_prompt(path, &roles))
        .collect::<anyhow::Result<Vec<_>>>()?;

    parts.push(crate::lore::summary().to_owned());
    if npc
        .character_name
        .as_deref()
        .is_some_and(crate::shop_info::is_townsperson)
    {
        parts.push(
            driver::load_system_prompt(TOWNSFOLK_FILE, &roles)?
                .replace("{{PEOPLE}}", crate::lore::people()),
        );
    }

    // Resident wishlists are added per turn.
    if let Some(shop) = npc
        .character_name
        .as_deref()
        .and_then(crate::shop_info::merchant_prompt_for)
    {
        parts.push(shop);
    }
    if !dialogue_only && npc.plays_music() {
        parts.push(songbook_prompt());
    }
    info!("[{}] Prompt layers: {}", npc.label(), files.join(" + "));
    Ok(parts.join("\n\n"))
}

/// Build the configured LLM backend, already carrying the layered system
/// prompt. `None` when the agent runs without an LLM, or when the provider
/// could not be set up.
fn build_llm_backend(
    npc: &NpcConfig,
    watch: Option<Arc<crate::watch::NpcWatch>>,
    shared: &SharedResources,
) -> Option<Arc<dyn driver::LlmBackend>> {
    let label = npc.label();
    let system_prompt = match build_system_prompt(npc) {
        Ok(p) => p,
        Err(e) => {
            error!("[{label}] Failed to build system prompt: {e}");
            return None;
        }
    };

    let (provider, model, invoker) = match npc.llm {
        LlmType::Claude => (
            "Claude CLI",
            &npc.claude.model,
            claude::ClaudeInvoker::new(&npc.claude, system_prompt)
                .map(|i| Arc::new(i) as Arc<dyn driver::LlmBackend>),
        ),
        LlmType::Openrouter => (
            "OpenRouter API",
            &npc.openrouter.model,
            openrouter::invoker(&npc.openrouter, system_prompt)
                .map(|i| Arc::new(i) as Arc<dyn driver::LlmBackend>),
        ),
        LlmType::Codex => (
            "Codex app-server",
            &npc.codex.model,
            codex::CodexInvoker::new(
                &npc.codex,
                system_prompt,
                shared.codex_app_server.clone(),
                label,
            )
            .map(|i| Arc::new(i) as Arc<dyn driver::LlmBackend>),
        ),
        LlmType::Openai => (
            "OpenAI-compatible API",
            &npc.openai.model,
            npc.openai.endpoint().map(|ep| {
                Arc::new(openai::OpenAiInvoker::new(ep, system_prompt))
                    as Arc<dyn driver::LlmBackend>
            }),
        ),
        LlmType::Minimax => (
            "MiniMax API",
            &npc.minimax.model,
            minimax::MiniMaxInvoker::new(&npc.minimax, system_prompt)
                .map(|i| Arc::new(i) as Arc<dyn driver::LlmBackend>),
        ),
        LlmType::None => return None,
    };

    match invoker {
        Ok(inv) => {
            info!("[{label}] {provider} integration enabled (model={model})");
            // Timeout under the watcher, so a giving-up call still lands on the
            // panel as an error instead of a prompt with no answer.
            let inv = TimeoutBackend::wrap(inv, shared.scheduler.request_timeout());
            let inv =
                crate::transcript::TranscriptBackend::wrap(inv, shared.transcript.clone(), label);
            Some(crate::watch::WatchedBackend::wrap(inv, watch))
        }
        Err(e) => {
            error!("[{label}] Failed to create {provider} invoker: {e}");
            None
        }
    }
}

/// Spawn the appropriate LLM driver task based on NPC config.
fn spawn_llm_task(
    npc: &NpcConfig,
    state: &Arc<Mutex<SharedState>>,
    shared: &SharedResources,
    server_url: &str,
    watch: Option<Arc<crate::watch::NpcWatch>>,
) -> Option<tokio::task::JoinHandle<()>> {
    let scheduler = &shared.scheduler;
    let label = npc.label();
    let min_interval = Duration::from_secs(npc.min_interval_secs);
    let urgent_min_interval = Duration::from_secs(npc.urgent_min_interval_secs);
    let routine_min_interval = Duration::from_secs(npc.routine_min_interval_secs);
    let debounce = Duration::from_secs(npc.debounce_secs);
    let idle_interval = Duration::from_secs(npc.idle_interval_secs);
    let activity_window = Duration::from_secs(npc.activity_window_secs);

    let invoker = build_llm_backend(npc, watch, shared)?;

    let state = Arc::clone(state);
    let scheduler = scheduler.clone();
    let schedule_file = load_json_file::<ScheduleFile>(npc.schedule_file.as_deref(), label);
    let notice_rounds = schedule_file.as_ref().is_some_and(|f| f.notice_rounds);
    let schedule = schedule_file
        .map(|mut f| {
            let errors = parse_conditions(&mut f.schedule);
            for e in &errors {
                error!("[{label}] Schedule entry error: {e}");
            }
            if errors.is_empty() {
                info!("[{label}] Loaded {} schedule entries", f.schedule.len());
                f.schedule
            } else {
                Vec::new()
            }
        })
        .unwrap_or_default();

    let sickroom = load_json_file::<SpotsFile>(npc.sickroom_file.as_deref(), label)
        .map(|f| f.spots)
        .unwrap_or_default();

    let tables = load_json_file::<SpotsFile>(npc.tables_file.as_deref(), label)
        .map(|f| f.spots)
        .unwrap_or_default();

    let api_base_url = ws::api_base_url(server_url);

    let driver_config = driver::DriverConfig {
        label: label.to_string(),
        memory_file: npc.memory_file.clone(),
        favor_file: npc.favor_file.clone(),
        min_interval,
        urgent_min_interval,
        routine_min_interval,
        debounce,
        idle_interval,
        activity_window,
        always_active: npc.always_active(),
        schedule,
        sickroom,
        serve_tables: npc.serves_tables(),
        salon: npc.id.as_deref() == Some(onlinerpg_shared::salon::HAIRDRESSER),
        notice_rounds,
        maid_names: shared.maid_names.clone(),
        tables,
        claims: Arc::clone(&shared.claims),
        api_base_url,
    };
    Some(tokio::spawn(async move {
        driver::llm_driver(state, invoker, scheduler, driver_config).await;
    }))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use onlinerpg_shared::CharacterAttributes;

    fn resident_prompt(id: &str) -> String {
        let row = crate::shop_info::npc_by_id(id).unwrap();
        let mut npc: NpcConfig = toml::from_str(&format!("id = '{id}'")).unwrap();
        npc.character_name = Some(row.npc_name.clone());
        npc.instance_prompt = Some(format!("data/npcs/{id}/instance.txt"));
        npc.template_prompt = Some(format!("data/templates/{}.txt", row.class));
        build_system_prompt(&npc).unwrap()
    }

    #[test]
    fn maelis_is_taught_the_pledge_and_no_trade_window() {
        let prompt = resident_prompt("maelis");
        assert!(prompt.contains(r#""type": "offer_pledge""#), "{prompt}");
        assert!(!prompt.contains("open_trade") && !prompt.contains("offer_deal"));
        assert!(!prompt.contains("{{"), "{prompt}");
    }

    #[test]
    fn only_registry_npcs_are_introduced_to_the_townsfolk() {
        for id in ["cocoly", "maelis"] {
            let prompt = resident_prompt(id);
            assert!(prompt.contains(crate::lore::summary()));
            assert!(prompt.contains(crate::lore::people()));
            assert!(prompt.contains("## The People of Aldermark"), "{id}");
        }
        let npc = toml::from_str("character_name = 'Jake'").unwrap();
        let prompt = build_system_prompt(&npc).unwrap();
        assert!(!prompt.contains("## The People of Aldermark"));
        assert!(!prompt.contains("## Local stories"));
    }

    #[test]
    fn western_customs_are_public_but_valins_notes_belong_to_ysolde() {
        let world = crate::lore::info("world").unwrap();
        assert!(world.contains("길밭") && world.contains("축일"));
        assert!(!world.contains("셈돌"));

        for id in [
            "rica", "karl", "maelis", "ysolde", "chef", "clothier", "fenna", "miriel", "signe",
            "steward", "tobin", "wick",
        ] {
            let prompt = resident_prompt(id);
            assert!(
                prompt.contains("길밭") && prompt.contains("## Local stories"),
                "{id}"
            );
            assert_eq!(prompt.contains("셈돌"), id == "ysolde", "{id}");
            let name = &crate::shop_info::npc_by_id(id).unwrap().npc_name;
            assert!(!crate::lore::info(name).unwrap().contains("셈돌"), "{name}");
        }
    }

    #[test]
    fn ysolde_dialogue_prompt_contains_research_and_exchange_instructions() {
        let prompt = resident_prompt("ysolde");
        assert!(prompt.contains("Terraclash") && prompt.contains("Barkan"));
        assert!(prompt.contains("open_trade") && prompt.contains("offer_deal"));
        for excluded in ["monster", "flee", "warn visitors", "combat", "gnoll"] {
            assert!(
                !prompt.to_lowercase().contains(excluded),
                "{excluded}: {prompt}"
            );
        }
    }

    fn schedule(at: &str) -> ScheduleEntry {
        ScheduleEntry {
            at: at.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn schedule_times_stay_within_clock_bounds() {
        for value in ["0:00", "23:59", "*:00", "*:59", "day", "night"] {
            let mut entry = schedule(value);
            assert!(entry.parse_condition().is_ok(), "{value} should be valid");
            assert!(entry.condition.is_some());
        }

        for value in ["24:00", "25:30", "12:60", "*:60", "*:99"] {
            let mut entry = schedule(value);
            assert!(
                entry.parse_condition().is_err(),
                "{value} should be rejected"
            );
            assert!(entry.condition.is_none());
        }
    }

    #[test]
    fn create_refused_names_the_owned_characters_and_the_fix() {
        let owned = [character("안녕", CharacterClass::Knight, Gender::default())];
        let msg = create_refused("안녕2", "Character name already exists", &owned).to_string();
        assert!(msg.contains("'안녕2'"));
        assert!(msg.contains("already has 안녕;"));
        assert!(msg.contains("character_name"));
    }

    #[test]
    fn create_refused_stays_terse_without_owned_characters() {
        let msg = create_refused("x", "reason", &[]).to_string();
        assert_eq!(msg, "Could not create character 'x': reason");
    }

    pub(crate) fn character(name: &str, class: CharacterClass, gender: Gender) -> Character {
        Character {
            id: 1,
            deletion_due_at: None,
            name: name.to_string(),
            created_at: 0,
            level: 1,
            xp: 0,
            max_hp: 10,
            attributes: CharacterAttributes {
                r#str: 10,
                dex: 10,
                con: 10,
                int: 10,
                wis: 10,
                cha: 10,
                guard: 0,
            },
            class,
            gender,
            appearance: Default::default(),
            equipment: Default::default(),
            titles: Vec::new(),
            active_title: None,
            family: None,
            family_rank: None,
        }
    }

    fn desired(name: &str, class: CharacterClass) -> Desired {
        Desired {
            name: Some(name.to_string()),
            class: Some(class),
            gender: None,
        }
    }

    #[test]
    fn a_guard_rerolls_until_str_and_con_carry_a_fight() {
        let attrs = |str_: u8, con: u8| CharacterAttributes {
            r#str: str_,
            dex: 10,
            con,
            int: 10,
            wis: 10,
            cha: 10,
            guard: 10,
        };
        let class = CharacterClass::Guard;
        assert!(roll_fits_class(&attrs(14, 14), &class, Gender::Male));
        assert!(!roll_fits_class(&attrs(15, 13), &class, Gender::Male));
        assert!(!roll_fits_class(&attrs(11, 16), &class, Gender::Male));
    }

    #[test]
    fn npc_token_deletes_every_mismatch() {
        let chars = vec![
            character("Delver", CharacterClass::Rogue, Gender::Male),
            character("Someone", CharacterClass::Rogue, Gender::Male),
            character("Delver", CharacterClass::Knight, Gender::Male),
        ];
        let (mine, others) = desired("Delver", CharacterClass::Rogue).partition(true, chars);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].class, CharacterClass::Rogue);
        assert_eq!(others.len(), 2);
    }

    #[test]
    fn without_deletion_the_name_decides() {
        let chars = vec![
            character("Ryulamg", CharacterClass::Rogue, Gender::Male),
            character("RyuK", CharacterClass::Ranger, Gender::Male),
        ];
        let (mine, others) = desired("Ryulamg", CharacterClass::Rogue).partition(false, chars);
        assert_eq!(mine.len(), 1);
        assert_eq!(mine[0].name, "Ryulamg");
        assert_eq!(others.len(), 1);
    }

    /// The name is globally unique, so a wrong class must not send the agent
    /// into a create-fails-forever loop.
    #[test]
    fn a_name_match_with_the_wrong_class_is_still_mine() {
        let want = desired("Ryulamg", CharacterClass::Knight);
        let chars = vec![character("Ryulamg", CharacterClass::Rogue, Gender::Male)];
        let (mine, others) = want.partition(false, chars);
        assert_eq!(mine.len(), 1);
        assert!(others.is_empty());
        assert!(want.differs_beyond_name(&mine[0]));
    }

    #[test]
    fn nothing_of_mine_means_create_one() {
        let chars = vec![character("Someone", CharacterClass::Rogue, Gender::Male)];
        let (mine, others) = desired("Ryulamg", CharacterClass::Rogue).partition(false, chars);
        assert!(mine.is_empty());
        assert_eq!(others.len(), 1);
    }

    #[test]
    fn npc_token_may_delete() {
        assert!(AuthSource::NpcToken("t".to_string()).may_delete_mismatches());
    }

    #[test]
    fn direct_ws_url_bumps_the_port() {
        assert_eq!(
            ws::api_base_url("ws://127.0.0.1:10006"),
            "http://127.0.0.1:10007"
        );
    }

    #[test]
    fn proxied_wss_url_keeps_the_origin_and_drops_the_path() {
        assert_eq!(
            ws::api_base_url("wss://openmmo.example/ws"),
            "https://openmmo.example"
        );
    }

    #[test]
    fn wss_url_with_port_and_path_bumps_the_port() {
        assert_eq!(
            ws::api_base_url("wss://openmmo.example:10006/ws"),
            "https://openmmo.example:10007"
        );
    }
}
