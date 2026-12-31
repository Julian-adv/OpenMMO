use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use agent_client::driver::{
    adventurer_actions, combat_stop_reason, execute_skill_reaction, format_event,
    next_threatening_skill, parse_attack_action, parse_move_then_attack, parse_skill_reactions,
    run_actions, tick_combat, try_auto_drink_potion, wait_for_combat_tick, walk_configured,
    AutoPotion, LostReason, ParsedAttackAction, ParsedMoveThenAttack, SkillReaction,
    SkillReactionOutcome, SkillReactions, WalkConfig, WalkTo, Walked,
};
use agent_client::dungeon::Dungeon;
use agent_client::google_auth::{
    home_dir, resolve_cache_path, DeviceSignIn, GoogleAuth, GoogleAuthConfig,
};
use agent_client::session::{self, AuthSource, Session, World};
use agent_client::state::SharedState;
use agent_client::ws::ClientIdentity;
use onlinerpg_shared::dungeon::cell_center;
use onlinerpg_shared::entity::ClientKind;
use onlinerpg_shared::messages::strip_command;
use onlinerpg_shared::{ClientMessage, Position, ServerMessage};
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

const LABEL: &str = "mcp";
const CLIENT: ClientIdentity = ClientIdentity {
    kind: ClientKind::Mcp,
    version: env!("CARGO_PKG_VERSION"),
};
const ENTRY_TIMEOUT: Duration = Duration::from_secs(10);
const INITIAL_SYNC_GRACE: Duration = Duration::from_millis(500);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const ATTACK_TURN: Duration = Duration::from_secs(20);
const DEFAULT_RETREAT_HP_PERCENT: u32 = 30;

#[derive(Default)]
struct LookHistory {
    previous: String,
    since_full: u32,
}

impl LookHistory {
    fn append_events(&self, out: &mut String, events: Vec<String>) {
        if events.is_empty() {
            return;
        }
        let shown = agent_client::view_delta::VisiblePlayers::new(&self.previous);
        let mut first = true;
        for event in events {
            if shown.covers(&event) {
                continue;
            }
            if first {
                out.push_str("\nSince your last look:\n");
                first = false;
            }
            let _ = writeln!(out, "{event}");
        }
    }

    fn needs_full(&self) -> bool {
        self.previous.is_empty() || self.since_full + 1 >= agent_client::view_delta::SNAPSHOT_TURNS
    }

    fn render(&mut self, view: String, full: bool) -> String {
        let current = view
            .lines()
            .filter(|line| !line.starts_with("Place:"))
            .collect::<Vec<_>>()
            .join("\n");
        let out = if full {
            self.since_full = 0;
            view
        } else {
            self.since_full += 1;
            let delta = agent_client::view_delta::world_changes(&self.previous, &current);
            if delta.is_empty() {
                "No state changes.".into()
            } else {
                delta
            }
        };
        self.previous = current;
        out
    }
}

/// Not confidential (RFC 8252 §8.5), but kept out of the repo.
const BAKED_CLIENT_SECRET: Option<&str> = option_env!("GOOGLE_CLI_CLIENT_SECRET");

fn normalize_profile(account: Option<&str>) -> anyhow::Result<Option<String>> {
    let Some(raw) = account.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if raw.eq_ignore_ascii_case("default") {
        return Ok(None);
    }
    anyhow::ensure!(
        raw.len() <= 32
            && raw
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
        "account profile name must be 1-32 ASCII letters, digits, '_' or '-'"
    );
    Ok(Some(raw.to_ascii_lowercase()))
}

fn profile_token_cache_from(base: Option<&str>, profile: Option<&str>) -> Option<String> {
    let Some(name) = profile else {
        return base.map(str::to_string);
    };
    let p = resolve_cache_path(base);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("google");
    let file = match p.extension().and_then(|s| s.to_str()) {
        Some(ext) => format!("{stem}-{name}.{ext}"),
        None => format!("{stem}-{name}"),
    };
    Some(p.with_file_name(file).to_string_lossy().into_owned())
}

fn profile_token_cache(profile: Option<&str>) -> Option<String> {
    let base = std::env::var("OPENMMO_GOOGLE_CACHE")
        .ok()
        .filter(|s| !s.is_empty());
    profile_token_cache_from(base.as_deref(), profile)
}

fn google_config(profile: Option<&str>) -> GoogleAuthConfig {
    GoogleAuthConfig {
        client_secret: std::env::var("GOOGLE_CLI_CLIENT_SECRET")
            .ok()
            .or_else(|| BAKED_CLIENT_SECRET.map(str::to_string)),
        token_cache: profile_token_cache(profile),
        ..Default::default()
    }
}

pub(crate) fn cache_dir() -> PathBuf {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    set("XDG_CACHE_HOME")
        .or_else(|| set("LOCALAPPDATA"))
        .map(PathBuf::from)
        .or_else(|| home_dir().map(|home| home.join(".cache")))
        .unwrap_or_else(|| PathBuf::from("data/cache"))
        .join("openmmo-mcp")
}

/// The chat commands any player may type. The rest are operator tools the
/// account may hold and the model must not.
const PLAYER_COMMANDS: [&str; 15] = [
    "/w",
    "/whisper",
    "/title",
    "/who",
    "/escape",
    "/emote",
    "/join_dance",
    "/play_instrument",
    "/play_music",
    "/recite",
    "/recite_quiet",
    "/light_campfire",
    "/lay_stall",
    "/pack_stall",
    "/pet",
];

fn may_say(message: &str) -> bool {
    !message.trim_start().starts_with('/')
        || PLAYER_COMMANDS
            .iter()
            .any(|command| strip_command(message, command).is_some())
}

fn parse_time_command(message: &str) -> Option<Result<(u8, u8), &'static str>> {
    let rest = strip_command(message, "/time")?;
    let trimmed = rest.trim();
    let (h_str, m_str) = match trimmed.split_once(':') {
        Some((h, m)) => (h, Some(m)),
        None => (trimmed, None),
    };
    let valid_part = |s: &str| (1..=2).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit());
    if !valid_part(h_str) || m_str.is_some_and(|m| !valid_part(m)) {
        return Some(Err("Usage: /time HH[:MM] (e.g. /time 9:30)"));
    }
    let hour = h_str.parse::<u8>().unwrap_or(23).min(23);
    let minute = m_str.map_or(0, |m| m.parse::<u8>().unwrap_or(59).min(59));
    Some(Ok((hour, minute)))
}

const TP_USAGE: &str =
    "Usage: /tp <x> <z> [y] | /tp <place|dungeon[-boss]> | /tp <dungeon> <floor>";
const SNOWPEAK_POS: Position = Position {
    x: -1078.0,
    y: 0.0,
    z: 5067.0,
};

static SPAWN_POS: LazyLock<Position> = LazyLock::new(|| {
    #[derive(serde::Deserialize)]
    struct WorldSpawn {
        #[serde(rename = "spawnPosition")]
        spawn_position: SpawnCoords,
    }
    #[derive(serde::Deserialize)]
    struct SpawnCoords {
        x: f32,
        z: f32,
    }
    let world: WorldSpawn =
        serde_json::from_str(include_str!("../../data-src/world.json")).expect("world.json");
    Position {
        x: world.spawn_position.x,
        y: 0.0,
        z: world.spawn_position.z,
    }
});

enum TpAction {
    List(String),
    Teleport { position: Position, label: String },
}

fn match_dungeons<'a>(token: &str, dungeons: &'a [Arc<Dungeon>]) -> Vec<&'a Arc<Dungeon>> {
    let lower = token.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('d') {
        if let Ok(index) = rest.parse::<usize>() {
            if let Some(d) = index.checked_sub(1).and_then(|i| dungeons.get(i)) {
                return vec![d];
            }
        }
    }
    let exact: Vec<_> = dungeons.iter().filter(|d| d.id == lower).collect();
    if !exact.is_empty() {
        return exact;
    }
    dungeons
        .iter()
        .filter(|d| d.id.split('_').any(|word| word == lower))
        .collect()
}

fn resolve_unique_dungeon<'a>(
    token: &str,
    dungeons: &'a [Arc<Dungeon>],
    kind: &str,
    shown: &str,
) -> Result<&'a Arc<Dungeon>, String> {
    let matches = match_dungeons(token, dungeons);
    if matches.len() == 1 {
        return Ok(matches[0]);
    }
    let ids = dungeons
        .iter()
        .map(|d| d.id.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    Err(format!("Unknown {kind} '{shown}'. Dungeons: {ids}"))
}

fn dungeon_short_names(dungeons: &[Arc<Dungeon>]) -> Vec<&str> {
    let lasts: Vec<&str> = dungeons
        .iter()
        .map(|d| d.id.rsplit('_').next().unwrap_or(d.id.as_str()))
        .collect();
    dungeons
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let shared = lasts
                .iter()
                .enumerate()
                .any(|(j, l)| j != i && *l == lasts[i]);
            if shared {
                d.id.split('_').next().unwrap_or(d.id.as_str())
            } else {
                lasts[i]
            }
        })
        .collect()
}

fn parse_tp_coords(parts: &[&str]) -> Option<Position> {
    if parts.len() != 2 && parts.len() != 3 {
        return None;
    }
    let x: f32 = parts[0].parse().ok()?;
    let z: f32 = parts[1].parse().ok()?;
    let y: f32 = parts.get(2).map_or(Ok(0.0), |s| s.parse()).ok()?;
    let pos = Position { x, y, z };
    pos.is_finite().then_some(pos)
}

fn resolve_tp_command(args: &str, dungeons: &[Arc<Dungeon>]) -> Result<TpAction, String> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        let shorts = dungeon_short_names(dungeons);
        let mut out = format!("{TP_USAGE}\nDestinations: spawn, snowpeak");
        for (i, (d, short)) in dungeons.iter().zip(&shorts).enumerate() {
            let _ = write!(out, ", {short}/d{} ({} floors)", i + 1, d.max_depth());
        }
        return Ok(TpAction::List(out));
    }

    let parts: Vec<&str> = trimmed.split_whitespace().collect();
    if let Some(position) = parse_tp_coords(&parts) {
        return Ok(TpAction::Teleport {
            position,
            label: format!("({:.1}, {:.1}, {:.1})", position.x, position.y, position.z),
        });
    }

    if parts.len() == 1 {
        let lower = parts[0].to_ascii_lowercase();
        if lower == "spawn" {
            return Ok(TpAction::Teleport {
                position: *SPAWN_POS,
                label: "spawn".to_string(),
            });
        }
        if lower == "snowpeak" {
            return Ok(TpAction::Teleport {
                position: SNOWPEAK_POS,
                label: "snowpeak".to_string(),
            });
        }
        let (base, boss) = match lower.strip_suffix("-boss") {
            Some(base) => (base, true),
            None => (lower.as_str(), false),
        };
        let d = resolve_unique_dungeon(base, dungeons, "destination", trimmed)?;
        if boss {
            let last = d
                .layouts()
                .last()
                .ok_or_else(|| format!("{} has no floors", d.id))?;
            let spawn = last
                .spawns
                .iter()
                .find(|s| s.is_boss)
                .ok_or_else(|| format!("{} has no boss room", d.id))?;
            let position = cell_center(&d.entrance, last.depth, (spawn.x, spawn.z));
            return Ok(TpAction::Teleport {
                position,
                label: format!("{} boss (floor {})", d.name, last.depth),
            });
        }
        let position = Position {
            x: d.entrance.x,
            y: 0.0,
            z: d.entrance.z,
        };
        return Ok(TpAction::Teleport {
            position,
            label: format!("{} entrance", d.name),
        });
    }

    if parts.len() == 2 && parts[0].parse::<f32>().is_err() {
        let d = resolve_unique_dungeon(parts[0], dungeons, "dungeon", parts[0])?;
        let bad_floor = || format!("{} has floors 1..={}", d.id, d.max_depth());
        let floor: u8 = parts[1].parse().map_err(|_| bad_floor())?;
        let position = d.arrival_position(floor).ok_or_else(bad_floor)?;
        return Ok(TpAction::Teleport {
            position,
            label: format!("{} floor {floor}", d.name),
        });
    }

    Err(TP_USAGE.to_string())
}

fn initial_state_ready(s: &SharedState) -> bool {
    let Some(player) = s.self_player.as_ref() else {
        return false;
    };
    s.self_gold.is_some() && (player.is_official_npc || s.bookmarks_synced)
}

fn position_line(s: &SharedState) -> String {
    s.self_player
        .as_ref()
        .map(|p| {
            let mount = p
                .mount
                .map_or("", onlinerpg_shared::mount::MountKind::status_tag);
            let pet = p
                .pet
                .as_ref()
                .map(|p| format!(" [pet: {} ({})]", p.name, p.kind.label()))
                .unwrap_or_default();
            format!(
                "You: HP {}/{} at ({:.1}, {:.1}, {:.1}){mount}{pet}",
                p.health, p.max_health, p.position.x, p.position.y, p.position.z
            )
        })
        .unwrap_or_default()
}

/// What a line reports on, for the kinds that are re-reported as distances change.
fn subject(line: &str) -> Option<&str> {
    if line.starts_with("[PlayerNearby] ") {
        return line.split(" Lv.").next();
    }
    if line.starts_with("[Sighted] ") {
        return line.split(" — ").next();
    }
    if line.starts_with("[MonsterSpawned] ") {
        return Some(line);
    }
    if line.starts_with("[AutoPotion] ") {
        return Some("[AutoPotion]");
    }
    None
}

/// Drop repeats and the lines a fuller line in the same batch already covers.
fn quiet(lines: Vec<String>, own_name: Option<&str>) -> Vec<String> {
    let covered = |index: usize, line: &str| {
        let rest = |prefix: &str| line.strip_prefix(prefix).map(str::trim);
        if let Some(monster) = rest("[MonsterSpawned] ").and_then(|r| r.split(' ').next()) {
            let tag = format!("[{monster}]");
            if lines
                .iter()
                .any(|l| l.starts_with("[Sighted]") && l.contains(&tag))
            {
                return true;
            }
        }
        if let Some(name) = rest("[PlayerAppeared] ") {
            let nearby = format!("[PlayerNearby] {name} ");
            return own_name == Some(name) || lines.iter().any(|l| l.starts_with(&nearby));
        }
        if let Some(subject) = subject(line) {
            return lines[index + 1..]
                .iter()
                .any(|l| self::subject(l) == Some(subject));
        }
        line.starts_with("[PlayerDisappeared] ")
            || own_name.is_some_and(|name| {
                line.strip_prefix("[Move] ")
                    .is_some_and(|r| r.starts_with(name) && r[name.len()..].starts_with(" ->"))
            })
    };
    lines
        .iter()
        .enumerate()
        .filter(|(index, line)| !covered(*index, line))
        .map(|(_, line)| line.clone())
        .collect()
}

enum CombatSplit {
    Attack(ParsedAttackAction),
    MoveThenAttack(ParsedMoveThenAttack),
}

fn parse_combat_splits(actions: &[serde_json::Value]) -> Result<Vec<Option<CombatSplit>>, String> {
    actions
        .iter()
        .map(|action| {
            if let Some(parsed) = parse_attack_action(action)? {
                Ok(Some(CombatSplit::Attack(parsed)))
            } else if let Some(parsed) = parse_move_then_attack(action) {
                Ok(Some(CombatSplit::MoveThenAttack(parsed)))
            } else {
                Ok(None)
            }
        })
        .collect()
}

struct Account {
    auth: AuthSource,
    name: Option<String>,
}

enum SignIn {
    Out,
    Pending {
        prompt: String,
        task: JoinHandle<anyhow::Result<GoogleAuth>>,
    },
    In(Arc<Account>),
}

#[derive(Default)]
struct Accounts {
    active: Option<String>,
    entries: HashMap<Option<String>, SignIn>,
}

#[derive(Default)]
pub struct AttackOptions {
    pub retreat_hp_percent: Option<u32>,
    pub continue_attackers: Option<bool>,
    pub sprint: Option<bool>,
    pub on_skill: Option<HashMap<String, SkillReaction>>,
    pub auto_potion: Option<AutoPotion>,
    pub hits: Option<std::num::NonZeroU32>,
}

#[derive(Default)]
pub struct WalkOptions {
    pub storey: Option<i32>,
    pub stop_on_attack: bool,
    pub stop_on_aggro: bool,
    pub sprint: Option<bool>,
    pub then_attack_nearest: bool,
    pub auto_potion: Option<AutoPotion>,
}

struct SkillGuardSpec {
    target: String,
    sprint: Option<bool>,
    retreat: u32,
    on_skill: SkillReactions,
    auto_potion: Option<AutoPotion>,
    handled_casts: HashSet<u64>,
    warned_no_potion: bool,
    waiting_cast: Option<u64>,
}

impl SkillGuardSpec {
    fn still_fighting_message(&self) -> String {
        format!(
            "Still fighting {}; call attack again to continue.",
            self.target
        )
    }
}

struct SkillGuardRuntime {
    in_flight_cast: Option<u64>,
    handled_casts: HashSet<u64>,
    warned_no_potion: bool,
}

struct SkillGuard {
    task: JoinHandle<()>,
    runtime: Arc<Mutex<SkillGuardRuntime>>,
    target: String,
    sprint: Option<bool>,
    retreat: u32,
    on_skill: SkillReactions,
    auto_potion: Option<AutoPotion>,
}

pub struct Game {
    server: String,
    world: World,
    accounts: Mutex<Accounts>,
    session: Mutex<Option<Session>>,
    shown: Mutex<LookHistory>,
    skill_guard: Mutex<Option<SkillGuard>>,
}

#[derive(Clone, Copy)]
struct HitLimit {
    max: std::num::NonZeroU32,
    use_recorded_baseline: bool,
}

struct FightRequest<'a> {
    monster_id: &'a str,
    sprint: Option<bool>,
    retreat_hp_percent: Option<u32>,
    continue_attackers: bool,
    on_skill: &'a SkillReactions,
    auto_potion: Option<&'a AutoPotion>,
    waiting_cast: Option<u64>,
    hit_limit: Option<HitLimit>,
    deadline: tokio::time::Instant,
}

enum FightOutcome {
    Cleared,
    HitsDone(u64),
    Stopped(String),
    TimedOut(SkillGuardSpec),
}

impl FightOutcome {
    fn into_parts(self) -> (String, Option<SkillGuardSpec>) {
        match self {
            Self::Cleared => ("The fight is over.".to_string(), None),
            Self::HitsDone(1) => ("Attacked 1 time and stopped.".to_string(), None),
            Self::HitsDone(n) => (format!("Attacked {n} times and stopped."), None),
            Self::Stopped(reason) => (reason, None),
            Self::TimedOut(spec) => (spec.still_fighting_message(), Some(spec)),
        }
    }

    #[cfg(test)]
    fn into_message(self) -> String {
        self.into_parts().0
    }
}

impl Game {
    pub fn new(server: String, terrain: &str) -> Self {
        let cache = cache_dir().join("height");
        let api_base_url = agent_client::ws::api_base_url(&server);
        Self {
            server,
            world: World::open(terrain, &cache.to_string_lossy(), api_base_url),
            accounts: Mutex::new(Accounts::default()),
            session: Mutex::new(None),
            shown: Mutex::new(LookHistory::default()),
            skill_guard: Mutex::new(None),
        }
    }

    async fn cancel_skill_guard(&self) -> Option<SkillGuardSpec> {
        let guard = self.skill_guard.lock().await.take()?;
        guard.task.abort();
        let _ = guard.task.await;
        let rt = guard.runtime.lock().await;
        Some(SkillGuardSpec {
            target: guard.target,
            sprint: guard.sprint,
            retreat: guard.retreat,
            on_skill: guard.on_skill,
            auto_potion: guard.auto_potion,
            handled_casts: rt.handled_casts.clone(),
            warned_no_potion: rt.warned_no_potion,
            waiting_cast: rt.in_flight_cast,
        })
    }

    async fn arm_skill_guard(&self, state: Arc<Mutex<SharedState>>, spec: SkillGuardSpec) {
        self.cancel_skill_guard().await;
        if spec.on_skill.is_empty() && spec.auto_potion.is_none() {
            return;
        }
        let runtime = Arc::new(Mutex::new(SkillGuardRuntime {
            in_flight_cast: spec.waiting_cast,
            handled_casts: spec.handled_casts.clone(),
            warned_no_potion: spec.warned_no_potion,
        }));
        let target = spec.target.clone();
        let sprint = spec.sprint;
        let retreat = spec.retreat;
        let on_skill = spec.on_skill.clone();
        let auto_potion = spec.auto_potion.clone();
        let task = tokio::spawn(Self::watch_skills_between_turns(
            state,
            spec,
            Arc::clone(&runtime),
        ));
        *self.skill_guard.lock().await = Some(SkillGuard {
            task,
            runtime,
            target,
            sprint,
            retreat,
            on_skill,
            auto_potion,
        });
    }

    async fn watch_skills_between_turns(
        state: Arc<Mutex<SharedState>>,
        spec: SkillGuardSpec,
        runtime: Arc<Mutex<SkillGuardRuntime>>,
    ) {
        let combat_notify = state.lock().await.combat_notify.clone();
        let mut waiting_cast = spec.waiting_cast;
        loop {
            let (pending_skill, hold_until, potion_wait) = {
                let mut s = state.lock().await;
                if !s.in_game
                    || !s.monster_alive(&spec.target)
                    || (waiting_cast.is_none() && !s.is_auto_attacking(&spec.target))
                {
                    return;
                }
                let mut rt = runtime.lock().await;
                let potion_wait = try_auto_drink_potion(
                    &mut s,
                    spec.auto_potion.as_ref(),
                    &mut rt.warned_no_potion,
                )
                .await;
                if combat_stop_reason(&s, spec.retreat).is_some() {
                    let _ = s.stop_auto_attack().await;
                    return;
                }
                let pending_skill =
                    next_threatening_skill(&s, &spec.target, &spec.on_skill, &rt.handled_casts);
                let hold_until = if pending_skill.is_some() {
                    waiting_cast = None;
                    rt.in_flight_cast = None;
                    None
                } else if let Some(cast_id) = waiting_cast {
                    match s.active_monster_skill(cast_id) {
                        Some(cast) => Some(cast.settle_at()),
                        None => {
                            waiting_cast = None;
                            rt.in_flight_cast = None;
                            None
                        }
                    }
                } else {
                    None
                };
                (pending_skill, hold_until, potion_wait)
            };
            if let Some((cast, reaction)) = pending_skill {
                let mut warned = {
                    let mut rt = runtime.lock().await;
                    rt.handled_casts.insert(cast.cast_id);
                    rt.in_flight_cast = Some(cast.cast_id);
                    rt.warned_no_potion
                };
                let outcome = execute_skill_reaction(
                    &state,
                    &cast,
                    reaction,
                    spec.sprint,
                    spec.retreat,
                    spec.auto_potion.as_ref(),
                    &mut warned,
                    cast.settle_at() + Duration::from_secs(1),
                )
                .await;
                {
                    let mut rt = runtime.lock().await;
                    rt.in_flight_cast = None;
                    rt.warned_no_potion = warned;
                }
                match outcome {
                    SkillReactionOutcome::Stop(reason) => {
                        state
                            .lock()
                            .await
                            .push_agent_event(format!("[SkillDodge] {reason}"));
                        return;
                    }
                    SkillReactionOutcome::Handled => {
                        if !tick_combat(&state, &spec.target, spec.sprint).await {
                            return;
                        }
                        continue;
                    }
                }
            }
            if let Some(settle_at) = hold_until {
                let cap = settle_at
                    .saturating_duration_since(tokio::time::Instant::now())
                    .min(Duration::from_millis(250));
                wait_for_combat_tick(&combat_notify, cap, potion_wait).await;
                continue;
            }
            if !state.lock().await.is_auto_attacking(&spec.target) {
                if !tick_combat(&state, &spec.target, spec.sprint).await {
                    return;
                }
                continue;
            }
            wait_for_combat_tick(&combat_notify, Duration::from_millis(500), potion_wait).await;
        }
    }

    async fn account(&self) -> anyhow::Result<Arc<Account>> {
        let mut accounts = self.accounts.lock().await;
        if let Some(SignIn::In(account)) = accounts.entries.get(&accounts.active) {
            return Ok(Arc::clone(account));
        }
        let profile = accounts.active.clone();
        let sign_in = accounts
            .entries
            .entry(profile.clone())
            .or_insert(SignIn::Out);
        let account = match sign_in {
            SignIn::In(account) => return Ok(Arc::clone(account)),
            SignIn::Pending { prompt, task } if !task.is_finished() => {
                anyhow::bail!("Still waiting for Google sign-in. {prompt}")
            }
            SignIn::Pending { .. } => {
                let SignIn::Pending { task, .. } = std::mem::replace(sign_in, SignIn::Out) else {
                    unreachable!()
                };
                Account {
                    auth: AuthSource::Google(task.await??),
                    name: None,
                }
            }
            SignIn::Out => {
                let config = google_config(profile.as_deref());
                let npc_account = profile
                    .clone()
                    .or_else(|| std::env::var("OPENMMO_ACCOUNT").ok());
                if let (Some(name), Ok(token)) = (npc_account, std::env::var("OPENMMO_NPC_TOKEN")) {
                    Account {
                        auth: AuthSource::NpcToken(token),
                        name: Some(name),
                    }
                } else if let Some(google) = GoogleAuth::cached(config.clone()).await {
                    Account {
                        auth: AuthSource::Google(google),
                        name: None,
                    }
                } else {
                    let pending = DeviceSignIn::begin(config).await?;
                    let prompt = format!(
                        "Ask the user to open {} and enter the code {} (valid for {} minutes), \
                         then call this tool again.",
                        pending.verification_url,
                        pending.user_code,
                        pending.expires_in_secs / 60
                    );
                    let message = format!("Google sign-in needed. {prompt}");
                    *sign_in = SignIn::Pending {
                        prompt,
                        task: tokio::spawn(pending.finish()),
                    };
                    anyhow::bail!(message)
                }
            }
        };
        let account = Arc::new(account);
        *sign_in = SignIn::In(Arc::clone(&account));
        Ok(account)
    }

    async fn lobby(&self) -> anyhow::Result<session::Lobby> {
        let login = async {
            let account = self.account().await?;
            session::login(
                &self.server,
                LABEL,
                &CLIENT,
                &account.auth,
                account.name.as_deref(),
            )
            .await
        };
        let lobby = tokio::time::timeout(CONNECT_TIMEOUT, login)
            .await
            .map_err(|_| anyhow::anyhow!("could not reach the game server at {}", self.server))?;
        match lobby {
            Err(err)
                if err
                    .chain()
                    .any(|e| e.is::<agent_client::ws::BuildRefused>()) =>
            {
                Err(refused_build().await)
            }
            other => other,
        }
    }

    pub async fn characters(&self, account: Option<&str>) -> anyhow::Result<String> {
        let profile = normalize_profile(account)?;
        let switched = {
            let mut accounts = self.accounts.lock().await;
            let changed = accounts.active != profile;
            accounts.active = profile;
            changed
        };
        if switched {
            self.leave().await;
            *self.shown.lock().await = LookHistory::default();
        }
        let lobby = self.lobby().await?;
        let out = if lobby.characters.is_empty() {
            "Signed in. This account has no characters; create one in the web client first."
                .to_string()
        } else {
            let mut out = String::from("Signed in. Characters:\n");
            for c in &lobby.characters {
                let _ = writeln!(out, "- {} (Lv.{} {:?})", c.name, c.level, c.class);
            }
            out
        };
        lobby.close().await;
        Ok(out)
    }

    pub async fn enter(&self, wanted: Option<&str>) -> anyhow::Result<String> {
        let started = Instant::now();
        self.cancel_skill_guard().await;
        let prev = self.session.lock().await.take();
        if let Some(prev) = prev {
            prev.close().await;
        }
        let mut lobby = self.lobby().await?;
        let buffered = async {
            let character = lobby
                .characters
                .iter()
                .find(|c| wanted.is_none_or(|name| c.name == name))
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("no matching character on this account"))?;
            let entering = session::enter_game(
                &mut lobby.tx,
                &mut lobby.rx,
                LABEL,
                character.id,
                &character.name,
                None,
            );
            tokio::time::timeout(ENTRY_TIMEOUT, entering)
                .await
                .map_err(|_| anyhow::anyhow!("the server did not answer the entry request"))?
        }
        .await;
        let buffered = match buffered {
            Ok(buffered) => buffered,
            Err(e) => {
                lobby.close().await;
                return Err(e);
            }
        };
        let session = Session::start(lobby, buffered, &self.world, LABEL, None, |s| {
            s.quote_player_text = true;
        })
        .await;
        let state = Arc::clone(&session.state);
        let replaced = self.session.lock().await.replace(session);
        if let Some(replaced) = replaced {
            replaced.close().await;
        }

        let deadline = Instant::now() + ENTRY_TIMEOUT;
        let mut joined_at: Option<Instant> = None;
        loop {
            let now = Instant::now();
            {
                let mut s = state.lock().await;
                if s.self_player.is_some() {
                    let since = *joined_at.get_or_insert(now);
                    if initial_state_ready(&s)
                        || now.saturating_duration_since(since) >= INITIAL_SYNC_GRACE
                        || now >= deadline
                    {
                        let view = s.take_world_state(true);
                        let view = self.shown.lock().await.render(view, true);
                        return Ok(format!(
                            "Entered in {} ms.\n{view}",
                            started.elapsed().as_millis()
                        ));
                    }
                }
            }
            anyhow::ensure!(now < deadline, "entered, but no player state arrived");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    async fn state(&self) -> anyhow::Result<Arc<Mutex<SharedState>>> {
        match &*self.session.lock().await {
            Some(session) if !session.is_closed() => Ok(Arc::clone(&session.state)),
            Some(_) => anyhow::bail!("the connection was lost; call enter again"),
            None => anyhow::bail!("not in the game; call enter first"),
        }
    }

    fn take_events(s: &mut SharedState) -> String {
        Self::take_event_lines(s).join("\n")
    }

    fn take_event_lines(s: &mut SharedState) -> Vec<String> {
        let events = s.drain_events();
        let mut lines: Vec<String> = events
            .iter()
            .filter_map(|e| match e {
                ServerMessage::OperatorNotice { message } => {
                    Some(format!("[OperatorNotice] {message}"))
                }
                _ => format_event(s, e),
            })
            .collect();
        lines.extend(s.drain_agent_events());
        let own_name = s.self_player.as_ref().map(|p| p.name.as_str());
        quiet(lines, own_name)
    }

    pub async fn info(&self, topic: Option<&str>) -> anyhow::Result<String> {
        let state = self.state().await?;
        let s = state.lock().await;
        Ok(s.game_info(topic))
    }

    pub async fn look(&self, full: bool) -> anyhow::Result<String> {
        let state = self.state().await?;
        let water = SharedState::fishing_hint(&state).await;
        let with_water = |mut view: String| {
            if let Some(hint) = &water {
                let _ = write!(view, "\n{hint}");
            }
            view
        };
        let mut s = state.lock().await;
        let mut shown = self.shown.lock().await;
        let full = full || shown.needs_full();
        let view = with_water(s.take_world_state(full));
        let view_len = view.len();
        let mut out = shown.render(view, full);
        if !full && out.len() > view_len {
            out = shown.render(with_water(s.format_world_state()), true);
        }
        let events = Self::take_event_lines(&mut s);
        drop(s);
        shown.append_events(&mut out, events);
        Ok(out)
    }

    /// Returns when the fight ends, health runs low, a skill stops combat, or the turn runs out.
    #[cfg(test)]
    async fn fight(
        state: &Arc<Mutex<SharedState>>,
        monster_id: &str,
        sprint: Option<bool>,
        retreat_hp_percent: Option<u32>,
        continue_attackers: bool,
        on_skill: &SkillReactions,
    ) -> String {
        Self::fight_until(
            state,
            FightRequest {
                monster_id,
                sprint,
                retreat_hp_percent,
                continue_attackers,
                on_skill,
                auto_potion: None,
                waiting_cast: None,
                hit_limit: None,
                deadline: tokio::time::Instant::now() + ATTACK_TURN,
            },
            &mut HashSet::new(),
        )
        .await
        .into_message()
    }

    async fn fight_until(
        state: &Arc<Mutex<SharedState>>,
        req: FightRequest<'_>,
        cleared: &mut HashSet<String>,
    ) -> FightOutcome {
        let retreat = req
            .retreat_hp_percent
            .unwrap_or(DEFAULT_RETREAT_HP_PERCENT)
            .min(100);
        let mut target = req.monster_id.to_string();
        let mut prior_hits: u64 = 0;
        let (combat_notify, mut target_baseline, _hit_watch) = {
            let mut s = state.lock().await;
            let (baseline, watch) = match req.hit_limit {
                Some(limit) => {
                    let base = if limit.use_recorded_baseline {
                        s.take_attack_baseline(&target)
                    } else {
                        s.attack_hits_on(&target)
                    };
                    (base, Some(s.watch_attack_hits()))
                }
                None => (0, None),
            };
            (s.combat_notify.clone(), baseline, watch)
        };
        let mut waiting_cast = req.waiting_cast;
        let mut handled_casts = HashSet::new();
        let mut warned_no_potion = false;
        loop {
            let (pending_skill, hold_until, potion_wait) = {
                let mut s = state.lock().await;
                if let Some(limit) = req.hit_limit {
                    let done =
                        prior_hits + s.attack_hits_on(&target).saturating_sub(target_baseline);
                    if done >= u64::from(limit.max.get()) {
                        let _ = s.stop_auto_attack().await;
                        if !s.monster_alive(&target) {
                            cleared.insert(target);
                            return FightOutcome::Cleared;
                        }
                        return FightOutcome::HitsDone(done);
                    }
                }
                let potion_wait =
                    try_auto_drink_potion(&mut s, req.auto_potion, &mut warned_no_potion).await;
                if let Some(reason) = combat_stop_reason(&s, retreat) {
                    let _ = s.stop_auto_attack().await;
                    return FightOutcome::Stopped(reason.to_string());
                }
                let pending_skill =
                    next_threatening_skill(&s, &target, req.on_skill, &handled_casts);
                let hold_until = if pending_skill.is_some() {
                    waiting_cast = None;
                    None
                } else if let Some(cast_id) = waiting_cast {
                    match s.active_monster_skill(cast_id) {
                        Some(cast) => Some(cast.settle_at()),
                        None => {
                            waiting_cast = None;
                            None
                        }
                    }
                } else {
                    None
                };
                (pending_skill, hold_until, potion_wait)
            };
            if let Some((cast, reaction)) = pending_skill {
                handled_casts.insert(cast.cast_id);
                if let SkillReactionOutcome::Stop(reason) = execute_skill_reaction(
                    state,
                    &cast,
                    reaction,
                    req.sprint,
                    retreat,
                    req.auto_potion,
                    &mut warned_no_potion,
                    req.deadline,
                )
                .await
                {
                    return FightOutcome::Stopped(reason);
                }
                continue;
            }
            if let Some(settle_at) = hold_until {
                let now = tokio::time::Instant::now();
                if now >= req.deadline {
                    return Self::finish_fight_timeout(
                        state,
                        &req,
                        retreat,
                        target,
                        prior_hits,
                        target_baseline,
                        handled_casts,
                        warned_no_potion,
                    )
                    .await;
                }
                let cap = settle_at
                    .min(req.deadline)
                    .saturating_duration_since(now)
                    .min(Duration::from_millis(250));
                wait_for_combat_tick(&combat_notify, cap, potion_wait).await;
                continue;
            }
            if !tick_combat(state, &target, req.sprint).await {
                let mut s = state.lock().await;
                if s.monster_alive(&target) {
                    s.forget_combat(&target);
                } else {
                    cleared.insert(target.clone());
                    if req.continue_attackers {
                        if let Some(next_id) = s.next_attacker() {
                            if req.hit_limit.is_some() {
                                prior_hits +=
                                    s.attack_hits_on(&target).saturating_sub(target_baseline);
                                target_baseline = s.attack_hits_on(&next_id);
                            }
                            drop(s);
                            target = next_id;
                            continue;
                        }
                    }
                }
                return FightOutcome::Cleared;
            }
            let remaining = req
                .deadline
                .saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Self::finish_fight_timeout(
                    state,
                    &req,
                    retreat,
                    target,
                    prior_hits,
                    target_baseline,
                    handled_casts,
                    warned_no_potion,
                )
                .await;
            }
            wait_for_combat_tick(
                &combat_notify,
                remaining.min(Duration::from_secs(1)),
                potion_wait,
            )
            .await;
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn finish_fight_timeout(
        state: &Arc<Mutex<SharedState>>,
        req: &FightRequest<'_>,
        retreat: u32,
        target: String,
        prior_hits: u64,
        target_baseline: u64,
        handled_casts: HashSet<u64>,
        warned_no_potion: bool,
    ) -> FightOutcome {
        if let Some(limit) = req.hit_limit {
            let mut s = state.lock().await;
            let done = prior_hits + s.attack_hits_on(&target).saturating_sub(target_baseline);
            let _ = s.stop_auto_attack().await;
            return FightOutcome::Stopped(format!(
                "Stopped after {done}/{} attacks (turn timed out).",
                limit.max
            ));
        }
        FightOutcome::TimedOut(SkillGuardSpec {
            target,
            sprint: req.sprint,
            retreat,
            on_skill: req.on_skill.clone(),
            auto_potion: req.auto_potion.cloned(),
            handled_casts,
            warned_no_potion,
            waiting_cast: None,
        })
    }

    fn report_locked(s: &mut SharedState, outcome: &str) -> String {
        let events = Self::take_events(s);
        format!("{outcome}\n{}\n{events}", position_line(s))
            .trim()
            .to_string()
    }

    async fn report(state: &Arc<Mutex<SharedState>>, outcome: &str) -> String {
        let mut s = state.lock().await;
        Self::report_locked(&mut s, outcome)
    }

    pub async fn attack(&self, monster_id: &str, opts: AttackOptions) -> anyhow::Result<String> {
        let reactions = match opts.on_skill {
            Some(raw) => parse_skill_reactions(&raw).map_err(anyhow::Error::msg)?,
            None => HashMap::new(),
        };
        let state = self.state().await?;
        let waiting_cast = self
            .cancel_skill_guard()
            .await
            .and_then(|spec| spec.waiting_cast);
        let outcome = Self::fight_until(
            &state,
            FightRequest {
                monster_id,
                sprint: opts.sprint,
                retreat_hp_percent: opts.retreat_hp_percent,
                continue_attackers: opts.continue_attackers.unwrap_or(opts.hits.is_none()),
                on_skill: &reactions,
                auto_potion: opts.auto_potion.as_ref(),
                waiting_cast,
                hit_limit: opts.hits.map(|max| HitLimit {
                    max,
                    use_recorded_baseline: false,
                }),
                deadline: tokio::time::Instant::now() + ATTACK_TURN,
            },
            &mut HashSet::new(),
        )
        .await;
        let message = self.finish_fight_outcome(&state, outcome).await;
        Ok(Self::report(&state, &message).await)
    }

    async fn finish_fight_outcome(
        &self,
        state: &Arc<Mutex<SharedState>>,
        outcome: FightOutcome,
    ) -> String {
        let (message, guard) = outcome.into_parts();
        if let Some(spec) = guard {
            self.arm_skill_guard(Arc::clone(state), spec).await;
        }
        message
    }

    /// Attacks (and moves with `then_attack_nearest`) in an `act` batch run sequentially within one turn budget.
    pub async fn act(&self, actions: &[serde_json::Value]) -> anyhow::Result<String> {
        let parsed_combat = parse_combat_splits(actions).map_err(anyhow::Error::msg)?;
        let state = self.state().await?;
        let paused_guard = self.cancel_skill_guard().await;
        let waiting_cast = paused_guard.as_ref().and_then(|spec| spec.waiting_cast);
        let (outcome, guard) =
            Self::run_act_sequence_outcome(&state, actions, &parsed_combat, waiting_cast).await;
        if let Some(spec) = guard {
            self.arm_skill_guard(Arc::clone(&state), spec).await;
        } else if parsed_combat.iter().all(Option::is_none) {
            if let Some(prev_spec) = paused_guard {
                let keep_guard = {
                    let s = state.lock().await;
                    s.in_game
                        && s.monster_alive(&prev_spec.target)
                        && (prev_spec.waiting_cast.is_some()
                            || s.is_auto_attacking(&prev_spec.target))
                };
                if keep_guard {
                    self.arm_skill_guard(Arc::clone(&state), prev_spec).await;
                }
            }
        }
        Ok(Self::report(&state, &outcome).await)
    }

    #[cfg(test)]
    async fn run_act_sequence(
        state: &Arc<Mutex<SharedState>>,
        actions: &[serde_json::Value],
    ) -> String {
        let parsed = parse_combat_splits(actions).unwrap();
        Self::run_act_sequence_outcome(state, actions, &parsed, None)
            .await
            .0
    }

    async fn run_act_sequence_outcome(
        state: &Arc<Mutex<SharedState>>,
        actions: &[serde_json::Value],
        parsed_combat: &[Option<CombatSplit>],
        mut waiting_cast: Option<u64>,
    ) -> (String, Option<SkillGuardSpec>) {
        let empty_reactions = HashMap::new();
        let mut deadline: Option<tokio::time::Instant> = None;
        let mut cleared = HashSet::new();
        let mut outcome = String::new();
        let mut start = 0;
        while start < actions.len() {
            let (end, split) = parsed_combat[start..]
                .iter()
                .enumerate()
                .find_map(|(offset, parsed)| parsed.as_ref().map(|s| (start + offset + 1, Some(s))))
                .unwrap_or((actions.len(), None));
            let attack = match split {
                Some(CombatSplit::Attack(attack)) => Some(attack),
                _ => None,
            };
            let auto_potion = match split {
                Some(CombatSplit::Attack(attack)) => attack.auto_potion.as_ref(),
                Some(CombatSplit::MoveThenAttack(m)) => m.auto_potion.as_ref(),
                None => None,
            };
            let mut chunk = &actions[start..end];
            start = end;
            if attack
                .map(|a| a.target.as_str())
                .filter(|id| !id.eq_ignore_ascii_case("nearest"))
                .is_some_and(|id| cleared.contains(id))
            {
                chunk = &chunk[..chunk.len() - 1];
            }
            if chunk.is_empty() {
                continue;
            }
            if let Some((monster_id, sprint)) = run_actions(state, chunk, may_say).await {
                let limit =
                    *deadline.get_or_insert_with(|| tokio::time::Instant::now() + ATTACK_TURN);
                let hit_limit = attack.and_then(|a| a.hits).map(|max| HitLimit {
                    max,
                    use_recorded_baseline: true,
                });
                let res = Self::fight_until(
                    state,
                    FightRequest {
                        monster_id: &monster_id,
                        sprint,
                        retreat_hp_percent: attack.and_then(|a| a.retreat_hp_percent),
                        continue_attackers: hit_limit.is_none(),
                        on_skill: attack.map_or(&empty_reactions, |a| &a.reactions),
                        auto_potion,
                        waiting_cast: waiting_cast.take(),
                        hit_limit,
                        deadline: limit,
                    },
                    &mut cleared,
                )
                .await;
                let stop = matches!(res, FightOutcome::Stopped(_) | FightOutcome::TimedOut(_));
                let (msg, guard) = res.into_parts();
                if stop {
                    return (msg, guard);
                }
                outcome = msg;
            }
        }
        (outcome, None)
    }

    /// One line per action, or the full text of those mentioning `about`.
    pub fn actions(about: Option<&str>) -> String {
        let docs = adventurer_actions();
        let Some(about) = about.map(str::to_lowercase) else {
            return docs
                .iter()
                .map(|d| {
                    let summary = d.doc.lines().next().unwrap_or_default();
                    format!("{summary} [{}]", d.names.join(", "))
                })
                .collect::<Vec<_>>()
                .join("\n");
        };
        let found: Vec<&str> = docs
            .iter()
            .filter(|d| {
                d.names.iter().any(|name| name.contains(&about))
                    || d.doc.to_lowercase().contains(&about)
            })
            .map(|d| d.doc)
            .collect();
        if found.is_empty() {
            format!("No action mentions '{about}'.")
        } else {
            found.join("\n\n")
        }
    }

    pub async fn walk_to(&self, x: f32, z: f32, opts: WalkOptions) -> anyhow::Result<String> {
        let state = self.state().await?;
        self.cancel_skill_guard().await;
        let (x, z, floor) = state
            .lock()
            .await
            .resolve_goal(x, z, opts.storey)
            .map_err(|why| anyhow::anyhow!("you cannot go to ({x:.1}, {z:.1}): {why}"))?;
        let outcome = walk_configured(
            &state,
            &WalkTo::Place { x, z, floor },
            WalkConfig {
                sprint: opts.sprint,
                stop_on_attack: opts.stop_on_attack,
                stop_on_aggro: opts.stop_on_aggro,
                auto_potion: opts.auto_potion.as_ref(),
                ..Default::default()
            },
        )
        .await;
        if opts.then_attack_nearest
            && matches!(
                outcome,
                Walked::Arrived | Walked::Lost(LostReason::Attacked | LostReason::Aggroed)
            )
        {
            let target = state.lock().await.nearest_combat_target();
            if let Some(monster_id) = target {
                return self
                    .attack(
                        &monster_id,
                        AttackOptions {
                            sprint: opts.sprint,
                            auto_potion: opts.auto_potion,
                            ..Default::default()
                        },
                    )
                    .await;
            }
        }
        let mut s = state.lock().await;
        let summary: std::borrow::Cow<'static, str> = match outcome {
            Walked::Arrived => "Arrived.".into(),
            Walked::Lost(reason) => format!("Stopped: {}.", reason.clause_for(&s)).into(),
            Walked::Error => "Stopped: the move could not be sent.".into(),
        };
        Ok(Self::report_locked(&mut s, &summary))
    }

    async fn admin_command(
        &self,
        name: &str,
        cmd: ClientMessage,
        outcome: &str,
    ) -> anyhow::Result<String> {
        let state = self.state().await?;
        {
            let mut s = state.lock().await;
            anyhow::ensure!(s.self_is_admin, "only admin characters may use {name}");
            s.send_command(cmd).await?;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
        Ok(Self::report(&state, outcome).await)
    }

    pub async fn say(&self, message: String) -> anyhow::Result<String> {
        if let Some(parsed) = parse_time_command(&message) {
            let (hour, minute) = parsed.map_err(|usage| anyhow::anyhow!("{usage}"))?;
            return self
                .admin_command(
                    "/time",
                    ClientMessage::DebugSetTime { hour, minute },
                    &format!("Time set to {hour:02}:{minute:02}."),
                )
                .await;
        }
        if let Some(args) = strip_command(&message, "/tp") {
            let state = self.state().await?;
            let action = {
                let s = state.lock().await;
                anyhow::ensure!(s.self_is_admin, "only admin characters may use /tp");
                let wc = s.world_cache.read().unwrap();
                resolve_tp_command(args, wc.all_dungeons()).map_err(|e| anyhow::anyhow!("{e}"))?
            };
            return match action {
                TpAction::List(text) => Ok(text),
                TpAction::Teleport { position, label } => {
                    self.admin_command(
                        "/tp",
                        ClientMessage::DebugTeleport { position },
                        &format!("Teleported to {label}."),
                    )
                    .await
                }
            };
        }
        if let Some(rest) = strip_command(&message, "/god") {
            anyhow::ensure!(
                rest.is_empty(),
                "Usage: /god (toggles god mode; takes no arguments)"
            );
            return self
                .admin_command(
                    "/god",
                    ClientMessage::ChatMessage {
                        message: "/god".to_string(),
                    },
                    "Toggled god mode.",
                )
                .await;
        }
        for (command, usage, verb) in [
            ("/goto", "<character name>", "Teleporting to"),
            ("/give", "<item_id> [count]", "Gave"),
        ] {
            if let Some(args) = strip_command(&message, command) {
                anyhow::ensure!(!args.is_empty(), "Usage: {command} {usage}");
                return self
                    .admin_command(
                        command,
                        ClientMessage::ChatMessage {
                            message: format!("{command} {args}"),
                        },
                        &format!("{verb} {args}."),
                    )
                    .await;
            }
        }
        if let Some(name) = strip_command(&message, "/debug") {
            let outcome = if name.is_empty() {
                "Listed debug UI previews.".to_string()
            } else {
                format!("Debug UI: {name}.")
            };
            return self
                .admin_command(
                    "/debug",
                    ClientMessage::DebugPreviewUi {
                        name: name.to_string(),
                    },
                    &outcome,
                )
                .await;
        }
        anyhow::ensure!(
            may_say(&message),
            "that chat command is not available to you"
        );
        let state = self.state().await?;
        Ok(
            SharedState::send_chat(&state, ClientMessage::ChatMessage { message })
                .await?
                .unwrap_or_else(|| "Sent.".to_string()),
        )
    }

    pub async fn leave(&self) -> String {
        self.cancel_skill_guard().await;
        let session = self.session.lock().await.take();
        match session {
            Some(session) => {
                session.close().await;
                "Left the game.".to_string()
            }
            None => "Was not in the game.".to_string(),
        }
    }
}

/// The server no longer accepts this build: fetch the release that it does,
/// which the next start of the extension runs.
async fn refused_build() -> anyhow::Error {
    match crate::update::download_newer().await {
        Ok(Some(tag)) => anyhow::anyhow!(
            "The game server runs a newer version. {tag} has been downloaded; ask the user to restart the OpenMMO extension (or Claude) and try again."
        ),
        Ok(None) => anyhow::anyhow!(
            "The game server runs a newer version that has not been released yet. Try again later."
        ),
        Err(e) => anyhow::anyhow!(
            "The game server runs a newer version, and downloading it failed: {e:#}"
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{may_say, quiet};
    use std::collections::HashMap;

    #[test]
    fn only_player_chat_commands_pass() {
        for ok in [
            "hello",
            "!over here",
            "/w Ann hi",
            "/title 2",
            "/who",
            "/pet adopt puppy Bori",
        ] {
            assert!(may_say(ok), "{ok}");
        }
        for refused in ["/spawnmob slime", "/titlefoo", " /god", "/tp 0 0", "/pets"] {
            assert!(!may_say(refused), "{refused}");
        }
    }

    #[test]
    fn repeats_and_covered_lines_are_dropped() {
        let lines = [
            "[MonsterSpawned] m1 (Kobold)",
            "[MonsterSpawned] m2 (Kobold)",
            "[MonsterSpawned] m2 (Kobold)",
            "[PlayerAppeared] Wick",
            "[PlayerAppeared] jake3",
            "[PlayerDisappeared] 5",
            "[Move] jake3 -> (1.0, 2.0, 3.0)",
            "[Sighted] Kobold [m1] HP 5/5 — at (0, 0), 9m east.",
            "[PlayerNearby] Wick Lv.1 appeared 9.0m away at (0.0, 0.0, 0.0)",
            "[Sighted] Kobold [m1] HP 5/5 — at (0, 0), 3m east.",
            "[PlayerNearby] Wick Lv.1 appeared 2.0m away at (0.0, 0.0, 0.0)",
            "[Attack] jake3 -> m1: hit=false dmg=0 critical=false",
            "[Attack] jake3 -> m1: hit=false dmg=0 critical=false",
        ]
        .map(str::to_string)
        .to_vec();
        assert_eq!(
            quiet(lines, Some("jake3")),
            [
                "[MonsterSpawned] m2 (Kobold)",
                "[Sighted] Kobold [m1] HP 5/5 — at (0, 0), 3m east.",
                "[PlayerNearby] Wick Lv.1 appeared 2.0m away at (0.0, 0.0, 0.0)",
                "[Attack] jake3 -> m1: hit=false dmg=0 critical=false",
                "[Attack] jake3 -> m1: hit=false dmg=0 critical=false",
            ]
        );
    }

    #[test]
    fn account_profile_names_validate_and_map_cache_paths() {
        use super::{normalize_profile, profile_token_cache_from};
        assert_eq!(normalize_profile(None).unwrap(), None);
        assert_eq!(normalize_profile(Some("")).unwrap(), None);
        assert_eq!(normalize_profile(Some("default")).unwrap(), None);
        assert_eq!(
            normalize_profile(Some(" Jake_5 ")).unwrap(),
            Some("jake_5".into())
        );
        assert!(normalize_profile(Some("../etc")).is_err());
        assert!(normalize_profile(Some("a b")).is_err());
        let default_named = profile_token_cache_from(None, Some("jake")).unwrap();
        assert!(
            default_named.ends_with("google-jake.json"),
            "{default_named}"
        );
        let custom = profile_token_cache_from(Some("/tmp/tokens.json"), Some("jake")).unwrap();
        assert_eq!(custom, "/tmp/tokens-jake.json");
        assert_eq!(
            profile_token_cache_from(Some("/tmp/tokens.json"), None).as_deref(),
            Some("/tmp/tokens.json")
        );
    }

    #[test]
    fn time_command_parses_hours_and_minutes() {
        use super::parse_time_command;
        assert_eq!(parse_time_command("hello"), None);
        assert_eq!(parse_time_command("/time 6"), Some(Ok((6, 0))));
        assert_eq!(parse_time_command("/time 9:30"), Some(Ok((9, 30))));
        assert_eq!(parse_time_command("/time 25:99"), Some(Ok((23, 59))));
        assert!(matches!(parse_time_command("/time nope"), Some(Err(_))));
        assert!(matches!(parse_time_command("/time"), Some(Err(_))));
    }

    #[tokio::test]
    async fn tp_command_resolves_coords_places_and_dungeons() {
        use super::{resolve_tp_command, TpAction};

        let (state, _rx) = test_state();
        let wc = state.world_cache.read().unwrap();
        let dungeons = wc.all_dungeons();

        match resolve_tp_command("", dungeons).unwrap() {
            TpAction::List(text) => {
                assert!(text.contains("spawn"));
                assert!(text.contains("skeleton"));
            }
            TpAction::Teleport { .. } => panic!("expected destination list"),
        }

        match resolve_tp_command("-1064 4248", dungeons).unwrap() {
            TpAction::Teleport { position, .. } => {
                assert_eq!(position.x, -1064.0);
                assert_eq!(position.y, 0.0);
                assert_eq!(position.z, 4248.0);
            }
            TpAction::List(_) => panic!("expected teleport"),
        }

        match resolve_tp_command("10 20 -5.5", dungeons).unwrap() {
            TpAction::Teleport { position, .. } => {
                assert_eq!(position.x, 10.0);
                assert_eq!(position.y, -5.5);
                assert_eq!(position.z, 20.0);
            }
            TpAction::List(_) => panic!("expected teleport"),
        }

        match resolve_tp_command("spawn", dungeons).unwrap() {
            TpAction::Teleport { position, label } => {
                assert_eq!(label, "spawn");
                assert_eq!(position.x, -1475.2);
                assert_eq!(position.z, 4741.6);
            }
            TpAction::List(_) => panic!("expected teleport"),
        }

        match resolve_tp_command("skeleton 1", dungeons).unwrap() {
            TpAction::Teleport { position, label } => {
                assert!(label.contains("floor 1"));
                assert!(position.y < 0.0);
            }
            TpAction::List(_) => panic!("expected teleport"),
        }

        match resolve_tp_command("d4-boss", dungeons).unwrap() {
            TpAction::Teleport { position, label } => {
                assert!(label.contains("boss"));
                assert!(position.y < 0.0);
            }
            TpAction::List(_) => panic!("expected teleport"),
        }

        assert!(resolve_tp_command("skeleton 99", dungeons).is_err());
        assert!(resolve_tp_command("nowhere", dungeons).is_err());
        assert_eq!(
            resolve_tp_command("1e39 0", dungeons).err().as_deref(),
            Some(super::TP_USAGE)
        );
        assert_eq!(
            resolve_tp_command("100 abc", dungeons).err().as_deref(),
            Some(super::TP_USAGE)
        );
    }

    fn test_state() -> (
        agent_client::state::SharedState,
        tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
    ) {
        use agent_client::session::World;
        use agent_client::state::SharedState;
        use std::sync::Arc;
        use tokio::sync::mpsc;

        let dir = onlinerpg_test_support::unique_temp_dir("world");
        let dir = dir.to_str().unwrap();
        let world = World::open(dir, dir, "http://127.0.0.1:1".into());
        let (tx, rx) = mpsc::channel(16);
        let state = SharedState::new(
            Vec::new(),
            tx,
            Arc::clone(&world.height_sampler),
            Arc::clone(&world.water_sampler),
            Arc::clone(&world.splat_sampler),
            Arc::clone(&world.world_cache),
            None,
        );
        (state, rx)
    }

    fn test_player(hp: u32) -> onlinerpg_shared::Player {
        onlinerpg_shared::Player {
            id: 1.into(),
            name: "Hero".into(),
            position: onlinerpg_shared::Position {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            rotation: 0.0,
            level: 1,
            health: hp,
            max_health: hp,
            class: onlinerpg_shared::CharacterClass::Knight,
            gender: Default::default(),
            appearance: Default::default(),
            is_official_npc: false,
            radiance_on: false,
            raging: false,
            floor_level: 0,
            object_type: None,
            gear: Default::default(),
            object_id: None,
            last_combat_at: 0,
            drank_at: 0,
            client_kind: Default::default(),
            mount: None,
            pet: None,
            ready_at: 0,
            invulnerable: false,
            invisible: false,
            max_health_bonus: 0,
            max_health_per_level: 0,
            temp_health: 0,
            wet: false,
            petrified: false,
            title: None,
            family: None,
            rank: None,
        }
    }

    fn drain_commands(
        rx: &mut tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
    ) -> Vec<onlinerpg_shared::ClientMessage> {
        let mut cmds = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            cmds.push(msg);
        }
        cmds
    }

    fn stopped_attacks(
        rx: &mut tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
    ) -> Vec<u32> {
        drain_commands(rx)
            .into_iter()
            .filter_map(|msg| match msg {
                onlinerpg_shared::ClientMessage::StopPlayerAttack { request_id } => {
                    Some(request_id)
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn initial_state_waits_for_gold_and_bookmarks_for_humans() {
        use super::initial_state_ready;
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        let mut player = test_player(10);
        assert!(!initial_state_ready(&s));

        s.push_event(ServerMessage::JoinSuccess {
            player: player.clone(),
            is_admin: false,
        });
        assert!(!initial_state_ready(&s));

        s.push_event(ServerMessage::GoldUpdate { gold: 100 });
        assert!(!initial_state_ready(&s));

        s.push_event(ServerMessage::Bookmarks { bookmarks: vec![] });
        assert!(initial_state_ready(&s));

        player.is_official_npc = true;
        s.self_gold = None;
        s.push_event(ServerMessage::JoinSuccess {
            player,
            is_admin: false,
        });
        assert!(!initial_state_ready(&s));
        s.push_event(ServerMessage::GoldUpdate { gold: 100 });
        assert!(initial_state_ready(&s));
    }

    fn test_monster(id: &str, x: f32) -> onlinerpg_shared::Monster {
        onlinerpg_shared::Monster {
            id: id.into(),
            monster_type: "slime".into(),
            position: onlinerpg_shared::Position { x, y: 0.0, z: 0.0 },
            rotation: 0.0,
            health: 100,
            max_health: 100,
            state: onlinerpg_shared::MonsterState::Idle,
            floor_level: 0,
            level_override: None,
            aggressive: false,
            dormant: false,
            scale: None,
            lifecycle: Default::default(),
            last_attack_at: 0,
            siege: None,
        }
    }

    fn started_attacks(
        rx: &mut tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
    ) -> Vec<String> {
        drain_commands(rx)
            .into_iter()
            .filter_map(|msg| match msg {
                onlinerpg_shared::ClientMessage::StartPlayerAttack { monster_id, .. } => {
                    Some(monster_id)
                }
                _ => None,
            })
            .collect()
    }

    fn monster_attack(monster_id: &str, current_health: u32) -> onlinerpg_shared::ServerMessage {
        onlinerpg_shared::ServerMessage::MonsterAttackedPlayer {
            monster_id: monster_id.into(),
            player_id: 1.into(),
            hit: current_health < 100,
            roll: 14,
            damage: 100u32.saturating_sub(current_health),
            current_health,
            ranged: false,
        }
    }

    fn monster_dead(monster_id: &str) -> onlinerpg_shared::ServerMessage {
        onlinerpg_shared::ServerMessage::MonsterDead {
            monster_id: monster_id.into(),
            dropped_weapon_item_def_id: None,
        }
    }

    fn player_attack(monster_id: &str) -> onlinerpg_shared::ServerMessage {
        onlinerpg_shared::ServerMessage::PlayerAttacked {
            player_id: 1.into(),
            monster_id: monster_id.into(),
            hit: true,
            roll: 14,
            damage: 8,
            critical: false,
            ammo_item_def_id: None,
            dagger_strike: None,
            charge: false,
            effective: false,
        }
    }

    fn test_fight_request<'a>(
        monster_id: &'a str,
        on_skill: &'a agent_client::driver::SkillReactions,
    ) -> super::FightRequest<'a> {
        super::FightRequest {
            monster_id,
            sprint: None,
            retreat_hp_percent: Some(30),
            continue_attackers: false,
            on_skill,
            auto_potion: None,
            waiting_cast: None,
            hit_limit: None,
            deadline: tokio::time::Instant::now() + super::ATTACK_TURN,
        }
    }

    fn move_progress(
        request_id: u32,
        x: f32,
        z: f32,
        status: onlinerpg_shared::messages::MoveStatus,
    ) -> onlinerpg_shared::ServerMessage {
        onlinerpg_shared::ServerMessage::PlayerMoveProgress {
            request_id,
            position: onlinerpg_shared::Position { x, y: 0.0, z },
            rotation: 0.0,
            floor_level: 0,
            next_waypoint: 0,
            speed: 0.0,
            server_time_ms: 0,
            status,
        }
    }

    fn move_arrived(request_id: u32, x: f32, z: f32) -> onlinerpg_shared::ServerMessage {
        move_progress(
            request_id,
            x,
            z,
            onlinerpg_shared::messages::MoveStatus::Arrived,
        )
    }

    fn spawn_kills(
        state: &std::sync::Arc<tokio::sync::Mutex<agent_client::state::SharedState>>,
        monster_ids: &'static [&'static str],
    ) {
        let state = std::sync::Arc::clone(state);
        tokio::spawn(async move {
            for &id in monster_ids {
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                state.lock().await.push_event(monster_dead(id));
            }
        });
    }

    fn fight_test_state() -> (
        std::sync::Arc<tokio::sync::Mutex<agent_client::state::SharedState>>,
        tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
    ) {
        use onlinerpg_shared::ServerMessage;
        use std::sync::Arc;
        use tokio::sync::Mutex;

        let (mut s, rx) = test_state();
        s.push_event(ServerMessage::JoinSuccess {
            player: test_player(100),
            is_admin: false,
        });
        s.nearby_monsters
            .insert("m1".into(), test_monster("m1", 1.0));
        (Arc::new(Mutex::new(s)), rx)
    }

    #[tokio::test(start_paused = true)]
    async fn fight_keeps_auto_attack_running_on_turn_timeout() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;

        let (state, mut rx) = fight_test_state();
        let outcome = Game::fight(&state, "m1", None, None, true, &HashMap::new()).await;
        assert_eq!(outcome, "Still fighting m1; call attack again to continue.");

        let cmds = drain_commands(&mut rx);
        let starts = cmds
            .iter()
            .filter(|m| matches!(m, ClientMessage::StartPlayerAttack { monster_id, .. } if monster_id == "m1"))
            .count();
        let stops = cmds
            .iter()
            .filter(|m| matches!(m, ClientMessage::StopPlayerAttack { .. }))
            .count();
        assert_eq!(starts, 1);
        assert_eq!(stops, 0);
        assert!(state.lock().await.is_auto_attacking("m1"));
    }

    #[tokio::test(start_paused = true)]
    async fn fight_stops_auto_attack_on_retreat_hp() {
        use super::Game;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let hit_state = Arc::clone(&state);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            hit_state.lock().await.push_event(monster_attack("m1", 20));
        });

        let outcome = Game::fight(&state, "m1", None, Some(30), true, &HashMap::new()).await;
        assert_eq!(
            outcome,
            "Your health is below the retreat threshold; the attack stopped."
        );
        assert_eq!(stopped_attacks(&mut rx), [1]);
        assert!(!state.lock().await.is_auto_attacking("m1"));
    }

    #[tokio::test(start_paused = true)]
    async fn fight_ends_immediately_when_monster_dies() {
        use super::Game;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let started = tokio::time::Instant::now();
        spawn_kills(&state, &["m1"]);

        let outcome = Game::fight(&state, "m1", None, None, true, &HashMap::new()).await;
        assert_eq!(outcome, "The fight is over.");
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(stopped_attacks(&mut rx), [1]);
    }

    #[tokio::test(start_paused = true)]
    async fn fight_chains_nearby_attackers_and_ignores_passive_monsters() {
        use super::Game;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("m2".into(), test_monster("m2", 1.2));
            s.nearby_monsters
                .insert("m3".into(), test_monster("m3", 1.1));
            s.push_event(monster_attack("m2", 100));
            s.push_event(player_attack("m3"));
        }
        spawn_kills(&state, &["m1", "m2"]);

        let outcome = Game::fight(&state, "m1", None, None, true, &HashMap::new()).await;
        assert_eq!(outcome, "The fight is over.");
        assert_eq!(started_attacks(&mut rx), ["m1", "m2"]);
    }

    #[tokio::test(start_paused = true)]
    async fn fight_can_opt_out_of_chaining_attackers() {
        use super::Game;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("m2".into(), test_monster("m2", 1.2));
            s.push_event(monster_attack("m2", 95));
        }
        spawn_kills(&state, &["m1"]);

        let outcome = Game::fight(&state, "m1", None, None, false, &HashMap::new()).await;
        assert_eq!(outcome, "The fight is over.");
        assert_eq!(started_attacks(&mut rx), ["m1"]);
    }

    #[tokio::test(start_paused = true)]
    async fn fight_reports_switched_target_on_turn_timeout() {
        use super::Game;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("m2".into(), test_monster("m2", 1.2));
            s.push_event(monster_attack("m2", 100));
        }
        spawn_kills(&state, &["m1"]);

        let outcome = Game::fight(&state, "m1", None, None, true, &HashMap::new()).await;
        assert_eq!(outcome, "Still fighting m2; call attack again to continue.");
        assert_eq!(started_attacks(&mut rx), ["m1", "m2"]);
        assert!(state.lock().await.is_auto_attacking("m2"));
    }

    #[tokio::test]
    async fn watch_marker_appears_in_world_state_and_events() {
        use super::Game;
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        s.self_player_id = Some(1.into());
        s.self_player = Some(test_player(1));
        s.self_floor_level = -2;
        s.push_event(ServerMessage::WatchMarker {
            x: 3.0,
            y: -10.0,
            z: 4.0,
            floor_level: -2,
        });

        let view = s.format_world_state();
        assert!(
            view.contains("[Marker] (3.0, 4.0) floor -2 (dungeon depth 2) (5.0m away)"),
            "{view}"
        );
        let events = Game::take_events(&mut s);
        assert!(
            events.contains(
                "[Marker] director marked (3.0, 4.0) floor -2 (dungeon depth 2) (5.0m away)"
            ),
            "{events}"
        );
    }

    #[tokio::test]
    async fn watch_camera_updates_compass_line_in_world_state() {
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        let mut p = test_player(1);
        p.rotation = std::f32::consts::FRAC_PI_2;
        s.self_player_id = Some(1.into());
        s.self_player = Some(p);

        let before = s.format_world_state();
        assert!(
            before.contains("Facing: E (90°) | Screen: up=NE, right=SE, down=SW, left=NW"),
            "{before}"
        );

        s.push_event(ServerMessage::WatchCamera { yaw: 0.0 });
        let after = s.format_world_state();
        assert!(
            after.contains("Facing: E (90°) | Screen: up=N, right=E, down=S, left=W"),
            "{after}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn act_runs_multiple_attacks_sequentially() {
        use super::Game;

        let (state, mut rx) = fight_test_state();
        state
            .lock()
            .await
            .nearby_monsters
            .insert("m2".into(), test_monster("m2", 1.2));
        spawn_kills(&state, &["m1", "m2"]);

        let actions = [
            serde_json::json!({"type": "attack", "target": "m1"}),
            serde_json::json!({"type": "attack", "target": "m2"}),
        ];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        assert_eq!(outcome, "The fight is over.");
        assert_eq!(started_attacks(&mut rx), ["m1", "m2"]);
    }

    #[tokio::test]
    async fn hunger_sync_steps_update_state_without_event_spam() {
        use super::Game;
        use onlinerpg_shared::hunger::HungerState;
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        s.self_player_id = Some(1.into());
        s.self_player = Some(test_player(1));
        let hunger_msg = |satiation: u32, state: HungerState| ServerMessage::HungerUpdate {
            satiation,
            state,
            move_mult: 1.0,
            attack_mult: 1.0,
            carry_mult: 1.0,
        };

        s.push_event(hunger_msg(420, HungerState::Normal));
        let _ = Game::take_events(&mut s);

        // 420 -> 410 is a routine HUD sync tick: updates state silently.
        s.push_event(hunger_msg(410, HungerState::Normal));
        assert_eq!(s.self_hunger, Some((410, HungerState::Normal)));
        assert!(Game::take_events(&mut s).is_empty());

        // 410 -> 400 crosses SPRINT_WARN_SATIATION: warns once.
        s.push_event(hunger_msg(400, HungerState::Normal));
        assert!(Game::take_events(&mut s).contains("Satiation is getting low (400/1000)"));

        // 400 -> 390 stays quiet until 300.
        s.push_event(hunger_msg(390, HungerState::Normal));
        assert!(Game::take_events(&mut s).is_empty());

        // 390 -> 300 transitions to Hungry: warns again.
        s.push_event(hunger_msg(300, HungerState::Hungry));
        assert!(Game::take_events(&mut s).contains("getting hungry (300/1000)"));
    }

    #[test]
    fn look_reports_only_the_latest_position_and_unlisted_arrivals() {
        let mut history = super::LookHistory::default();
        let initial =
            "Player: Osric (NPC) [townsperson, sergeant] Lv.50 alive (HP hidden) at (1, 2, 3)";
        history.render(initial.into(), true);
        let moved = initial.replace("(1, 2, 3)", "(4, 5, 6)");
        let mut out = history.render(moved.clone(), false);
        history.append_events(
            &mut out,
            [
                "[Move] Osric -> (2, 3, 4)",
                "[Move] Osric -> (4, 5, 6)",
                "[PlayerNearby] Osric Lv.50 appeared 9m away at (1, 2, 3)",
                "[PlayerNearby] Osric Jr Lv.1 appeared 20m away at (4, 5, 6)",
                "[Time] 07:15",
            ]
            .map(String::from)
            .into(),
        );
        assert_eq!(out, "[Move] Osric -> (4, 5, 6)\n\nSince your last look:\n[PlayerNearby] Osric Jr Lv.1 appeared 20m away at (4, 5, 6)\n[Time] 07:15\n");
        assert_eq!(history.render(moved.clone(), false), "No state changes.");
        let changed = moved.replace("alive", "dead");
        assert_eq!(
            history.render(changed.clone(), false),
            format!("- {moved}\n+ {changed}\n")
        );
    }

    #[test]
    fn incremental_look_reports_removals_and_periodically_resets() {
        let mut history = super::LookHistory::default();
        let initial = "You: Hero\nPlayer: Alice\nPlace: Shop";
        assert!(history.needs_full());
        assert_eq!(history.render(initial.into(), true), initial);
        let next = "You: Hero\nDungeon: Old Crypt\nPlace: Shop";
        assert_eq!(
            history.render(next.into(), false),
            "- Player: Alice\n+ Dungeon: Old Crypt\n"
        );
        for _ in 1..agent_client::view_delta::SNAPSHOT_TURNS - 1 {
            assert!(!history.needs_full());
            assert_eq!(history.render(next.into(), false), "No state changes.");
        }
        assert!(history.needs_full());
        assert_eq!(history.render(next.into(), true), next);
        assert!(!history.needs_full());
    }

    fn rune_slash_started(monster_id: &str) -> onlinerpg_shared::ServerMessage {
        onlinerpg_shared::ServerMessage::MonsterSkillStarted {
            monster_id: monster_id.into(),
            skill: onlinerpg_shared::monster_ai::MonsterSkillId::RuneSlash,
            rotation: -std::f32::consts::FRAC_PI_2,
            range: 4.0,
            half_angle: std::f32::consts::FRAC_PI_4,
            spots: vec![],
            spot_radius: 0.0,
        }
    }

    async fn pump_dodge_and_resume(
        state: &std::sync::Arc<tokio::sync::Mutex<agent_client::state::SharedState>>,
        rx: &mut tokio::sync::mpsc::Receiver<onlinerpg_shared::ClientMessage>,
        kill_on_resume: bool,
    ) -> (bool, bool) {
        use onlinerpg_shared::ClientMessage;

        let mut moved_behind = false;
        let mut resumed_attack = false;
        for _ in 0..40 {
            let Some(cmd) = rx.recv().await else {
                break;
            };
            match cmd {
                ClientMessage::PlayerMoveGoal {
                    request_id, x, z, ..
                } => {
                    if x > 1.0 {
                        moved_behind = true;
                    }
                    state
                        .lock()
                        .await
                        .push_event(move_arrived(request_id, x, z));
                }
                ClientMessage::StartPlayerAttack { monster_id, .. } if moved_behind => {
                    assert_eq!(monster_id, "m1");
                    resumed_attack = true;
                    if kill_on_resume {
                        state.lock().await.push_event(monster_dead("m1"));
                    }
                    break;
                }
                _ => {}
            }
        }
        (moved_behind, resumed_attack)
    }

    fn bag_item(id: u64, def: &str, qty: u32) -> onlinerpg_shared::inventory::ItemInstance {
        onlinerpg_shared::inventory::ItemInstance {
            instance_id: id,
            item_def_id: def.into(),
            quantity: qty,
            enchant: 0,
            cape_color: None,
            cape_texture: None,
            locked: false,
            lent: false,
        }
    }

    fn test_guard_spec(on_skill: agent_client::driver::SkillReactions) -> super::SkillGuardSpec {
        super::SkillGuardSpec {
            target: "m1".into(),
            sprint: None,
            retreat: 30,
            on_skill,
            auto_potion: None,
            handled_casts: std::collections::HashSet::new(),
            warned_no_potion: false,
            waiting_cast: None,
        }
    }

    fn test_guard_runtime() -> std::sync::Arc<tokio::sync::Mutex<super::SkillGuardRuntime>> {
        std::sync::Arc::new(tokio::sync::Mutex::new(super::SkillGuardRuntime {
            in_flight_cast: None,
            handled_casts: std::collections::HashSet::new(),
            warned_no_potion: false,
        }))
    }

    #[tokio::test(start_paused = true)]
    async fn fight_stops_immediately_on_declared_stop_skill_reaction() {
        use super::Game;
        use agent_client::driver::SkillReaction;
        use onlinerpg_shared::monster_ai::MonsterSkillId;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let cast_state = Arc::clone(&state);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cast_state.lock().await.push_event(rune_slash_started("m1"));
        });

        let started = tokio::time::Instant::now();
        let on_skill = HashMap::from([(MonsterSkillId::RuneSlash, SkillReaction::Stop)]);
        let outcome = Game::fight(&state, "m1", None, None, true, &on_skill).await;
        assert!(
            outcome.contains("Stopped: m1 is winding up RuneSlash"),
            "{outcome}"
        );
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(stopped_attacks(&mut rx), [1]);
    }

    #[tokio::test(start_paused = true)]
    async fn fight_dodges_behind_on_declared_skill_and_resumes_after_strike() {
        use super::Game;
        use agent_client::driver::SkillReaction;
        use onlinerpg_shared::monster_ai::MonsterSkillId;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            sim_state.lock().await.push_event(rune_slash_started("m1"));
            pump_dodge_and_resume(&sim_state, &mut rx, true).await
        });

        let on_skill = HashMap::from([(MonsterSkillId::RuneSlash, SkillReaction::Behind)]);
        let outcome = Game::fight(&state, "m1", None, None, true, &on_skill).await;
        let (moved_behind, resumed_attack) = sim.await.unwrap();
        assert_eq!(outcome, "The fight is over.");
        assert!(moved_behind, "expected move goal behind caster (+x)");
        assert!(
            resumed_attack,
            "expected auto-attack to resume after strike settled"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn fight_without_on_skill_does_not_auto_dodge() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let cast_state = Arc::clone(&state);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cast_state.lock().await.push_event(rune_slash_started("m1"));
        });

        let outcome = Game::fight(&state, "m1", None, None, true, &HashMap::new()).await;
        assert_eq!(outcome, "Still fighting m1; call attack again to continue.");
        let cmds = drain_commands(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, ClientMessage::PlayerMoveGoal { .. })),
            "unexpected dodge move without on_skill: {cmds:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn act_honors_on_skill_on_attack_action() {
        use super::Game;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, _rx) = fight_test_state();
        let cast_state = Arc::clone(&state);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(100)).await;
            cast_state.lock().await.push_event(rune_slash_started("m1"));
        });

        let actions = [serde_json::json!({
            "type": "attack",
            "target": "m1",
            "on_skill": { "rune_slash": "stop" }
        })];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        assert!(
            outcome.contains("Stopped: m1 is winding up RuneSlash"),
            "{outcome}"
        );
    }

    #[test]
    fn act_rejects_invalid_on_skill_reaction_value() {
        let bad = serde_json::json!({
            "type": "attack",
            "target": "m1",
            "on_skill": { "rune_slash": "backflip" }
        });
        assert!(agent_client::driver::parse_attack_action(&bad).is_err());
    }

    #[tokio::test(start_paused = true)]
    async fn skill_guard_dodges_between_turns_and_resumes_auto_attack() {
        use super::Game;
        use agent_client::driver::{tick_combat, SkillReaction};
        use onlinerpg_shared::monster_ai::MonsterSkillId;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        assert!(tick_combat(&state, "m1", None).await);
        let _ = drain_commands(&mut rx);

        let on_skill = HashMap::from([(MonsterSkillId::RuneSlash, SkillReaction::Behind)]);
        let guard = tokio::spawn(Game::watch_skills_between_turns(
            Arc::clone(&state),
            test_guard_spec(on_skill),
            test_guard_runtime(),
        ));

        tokio::time::sleep(Duration::from_millis(100)).await;
        state.lock().await.push_event(rune_slash_started("m1"));

        let (moved_behind, resumed_attack) = pump_dodge_and_resume(&state, &mut rx, false).await;
        guard.abort();
        assert!(
            moved_behind,
            "expected between-turn dodge move behind caster"
        );
        assert!(
            resumed_attack,
            "expected between-turn guard to resume auto-attack after strike"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn skill_guard_stop_reaction_ends_auto_attack_and_records_event() {
        use super::Game;
        use agent_client::driver::{tick_combat, SkillReaction};
        use onlinerpg_shared::monster_ai::MonsterSkillId;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        assert!(tick_combat(&state, "m1", None).await);
        let _ = drain_commands(&mut rx);

        let on_skill = HashMap::from([(MonsterSkillId::RuneSlash, SkillReaction::Stop)]);
        let guard = tokio::spawn(Game::watch_skills_between_turns(
            Arc::clone(&state),
            test_guard_spec(on_skill),
            test_guard_runtime(),
        ));

        tokio::time::sleep(Duration::from_millis(100)).await;
        state.lock().await.push_event(rune_slash_started("m1"));

        guard.await.unwrap();
        assert!(!state.lock().await.is_auto_attacking("m1"));
        assert_eq!(stopped_attacks(&mut rx), [1]);
        let events = Game::take_events(&mut *state.lock().await);
        assert!(
            events.contains("[SkillDodge] Stopped: m1 is winding up RuneSlash"),
            "{events}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn fight_sprints_while_chasing_by_default_and_honors_sprint_false() {
        use super::Game;
        use onlinerpg_shared::hunger::HungerState;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;

        for (sprint_arg, satiation, expected_sprint) in [
            (None, 700, true),
            (Some(true), 700, true),
            (Some(false), 700, false),
            (None, 300, false),
        ] {
            let (state, mut rx) = fight_test_state();
            {
                let mut s = state.lock().await;
                s.self_hunger = Some((satiation, HungerState::Normal));
                s.nearby_monsters
                    .insert("far".into(), test_monster("far", 10.0));
            }
            let sim_state = Arc::clone(&state);
            let sim = tokio::spawn(async move {
                while let Some(cmd) = rx.recv().await {
                    if let ClientMessage::PlayerMoveGoal {
                        request_id,
                        x,
                        z,
                        sprinting,
                        ..
                    } = cmd
                    {
                        let mut s = sim_state.lock().await;
                        s.push_event(move_arrived(request_id, x, z));
                        s.push_event(monster_dead("far"));
                        return Some(sprinting);
                    }
                }
                None
            });

            let outcome =
                Game::fight(&state, "far", sprint_arg, None, false, &HashMap::new()).await;
            assert_eq!(outcome, "The fight is over.");
            assert_eq!(
                sim.await.unwrap(),
                Some(expected_sprint),
                "sprint_arg={sprint_arg:?}, satiation={satiation}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn fight_walks_to_last_seen_spot_and_reacquires_monster_removed_at_sight_edge() {
        use super::Game;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("edge".into(), test_monster("edge", 32.0));
            s.push_event(ServerMessage::MonsterRemoved {
                monster_id: "edge".into(),
            });
            assert!(!s.monster_alive("edge"));
            assert!(s.recent_monster("edge").is_some());
        }

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut reacquired = false;
            let mut attacked = false;
            for _ in 0..20 {
                let Some(cmd) = rx.recv().await else {
                    break;
                };
                match cmd {
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        let mut s = sim_state.lock().await;
                        s.push_event(move_arrived(request_id, x, z));
                        if !reacquired {
                            reacquired = true;
                            s.push_event(ServerMessage::MonsterSpawned {
                                monster: test_monster("edge", 33.0),
                            });
                        }
                    }
                    ClientMessage::StartPlayerAttack { monster_id, .. } => {
                        assert_eq!(monster_id, "edge");
                        attacked = true;
                        sim_state.lock().await.push_event(monster_dead("edge"));
                        break;
                    }
                    _ => {}
                }
            }
            (reacquired, attacked)
        });

        let outcome = Game::fight(&state, "edge", None, None, false, &HashMap::new()).await;
        let (reacquired, attacked) = sim.await.unwrap();
        assert_eq!(outcome, "The fight is over.");
        assert!(reacquired, "expected walk toward last-seen position");
        assert!(attacked, "expected attack after reacquiring monster");
    }

    #[tokio::test(start_paused = true)]
    async fn fight_ends_as_gone_when_last_seen_monster_is_absent_on_arrival() {
        use super::Game;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("gone".into(), test_monster("gone", 10.0));
            s.push_event(ServerMessage::MonsterRemoved {
                monster_id: "gone".into(),
            });
        }

        let walked = Arc::new(AtomicBool::new(false));
        let attacked = Arc::new(AtomicBool::new(false));
        let sim_state = Arc::clone(&state);
        let sim_walked = Arc::clone(&walked);
        let sim_attacked = Arc::clone(&attacked);
        let sim = tokio::spawn(async move {
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        sim_walked.store(true, Ordering::Relaxed);
                        sim_state
                            .lock()
                            .await
                            .push_event(move_arrived(request_id, x, z));
                    }
                    ClientMessage::StartPlayerAttack { .. } => {
                        sim_attacked.store(true, Ordering::Relaxed);
                    }
                    _ => {}
                }
            }
        });

        let outcome = Game::fight(&state, "gone", None, None, false, &HashMap::new()).await;
        sim.abort();
        assert_eq!(outcome, "The fight is over.");
        assert!(walked.load(Ordering::Relaxed));
        assert!(!attacked.load(Ordering::Relaxed));
        assert!(state.lock().await.recent_monster("gone").is_none());
        let events = Game::take_events(&mut *state.lock().await);
        assert!(events.contains("gone is no longer there"), "{events}");
    }

    #[tokio::test(start_paused = true)]
    async fn dead_monster_does_not_reappear_from_a_late_snapshot() {
        use super::Game;
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        let spawn = |id| ServerMessage::MonsterSpawned {
            monster: test_monster(id, 3.0),
        };
        s.push_event(spawn("m21"));
        Game::take_events(&mut s);
        s.push_event(monster_dead("m21"));
        assert!(Game::take_events(&mut s).contains("[MonsterDead] m21"));
        s.push_event(ServerMessage::MonsterRemoved {
            monster_id: "m21".into(),
        });
        tokio::time::advance(std::time::Duration::from_secs(240)).await;
        s.push_event(spawn("m21"));
        s.push_event(spawn("m22"));
        let events = Game::take_events(&mut s);
        assert!(!events.contains("[MonsterSpawned] m21 "), "{events}");
        assert!(!s.nearby_monsters.contains_key("m21"));
        assert!(events.contains("[MonsterSpawned] m22 "), "{events}");
    }

    #[tokio::test]
    async fn death_supersedes_buffered_spawn_and_sighting() {
        use super::Game;
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        s.self_player = Some(test_player(100));
        let mut monster = test_monster("m21", 3.0);
        monster.aggressive = true;
        s.push_event(ServerMessage::MonsterSpawned { monster });
        s.push_event(monster_dead("m21"));
        let events = Game::take_events(&mut s);
        assert_eq!(events, "[MonsterDead] m21");
    }

    #[tokio::test]
    async fn corpse_snapshot_supersedes_a_buffered_spawn_without_a_death_event() {
        use onlinerpg_shared::ServerMessage;

        let (mut s, _rx) = test_state();
        let mut monster = test_monster("m21", 3.0);
        s.push_event(ServerMessage::MonsterSpawned {
            monster: monster.clone(),
        });
        monster.health = 0;
        s.push_event(ServerMessage::MonsterSpawned { monster });
        assert!(super::Game::take_events(&mut s).is_empty());
        assert!(s.nearby_monsters["m21"].is_dead());
        assert!(!s.monster_alive("m21"));
    }

    #[tokio::test(start_paused = true)]
    async fn fight_does_not_chase_dead_monster_after_removal() {
        use super::Game;
        use onlinerpg_shared::{ClientMessage, ServerMessage};

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("dead".into(), test_monster("dead", 10.0));
            s.push_event(monster_dead("dead"));
            s.push_event(ServerMessage::MonsterRemoved {
                monster_id: "dead".into(),
            });
        }

        let outcome = Game::fight(&state, "dead", None, None, false, &HashMap::new()).await;
        assert_eq!(outcome, "The fight is over.");
        let cmds = drain_commands(&mut rx);
        assert!(
            !cmds
                .iter()
                .any(|c| matches!(c, ClientMessage::PlayerMoveGoal { .. })),
            "unexpected move toward dead monster: {cmds:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn chat_actions_report_each_server_echo_once() {
        use super::Game;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use serde_json::json;

        let (state, mut rx) = fight_test_state();
        state.lock().await.quote_player_text = true;
        let actions = [
            json!({"type":"say","message":"hello"}),
            json!({"type":"say","message":"/w arya ready?"}),
            json!({"type":"party_say","message":"go"}),
            json!({"type":"say","message":"!wait"}),
        ];
        let server = async {
            for _ in &actions {
                let echo = match rx.recv().await.unwrap() {
                    ClientMessage::ChatMessage { message } if message == "/w arya ready?" => {
                        ServerMessage::WhisperMessage {
                            from: "Hero".into(),
                            to: "Arya".into(),
                            message: "ready?".into(),
                            from_family: None,
                            to_family: None,
                        }
                    }
                    ClientMessage::ChatMessage { message } if message == "!wait" => {
                        ServerMessage::ShoutMessage {
                            player_id: 1.into(),
                            from: "Hero".into(),
                            from_family: None,
                            message: "wait".into(),
                        }
                    }
                    ClientMessage::ChatMessage { message } => ServerMessage::ChatMessage {
                        player_id: 1.into(),
                        message,
                    },
                    ClientMessage::PartyChat { message } => ServerMessage::PartyChatMessage {
                        from: "Hero".into(),
                        from_family: None,
                        message,
                    },
                    other => panic!("unexpected command {other:?}"),
                };
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                state.lock().await.push_event(echo);
            }
        };
        let act = async {
            let outcome = Game::run_act_sequence(&state, &actions).await;
            Game::report(&state, &outcome).await
        };
        let (report, ()) = tokio::join!(act, server);
        let next = Game::report(&state, "").await;
        for line in [
            r#"[Chat] Hero: "hello""#,
            r#"[Whisper] Hero → Arya: "ready?""#,
            r#"[Party] Hero: "go""#,
            r#"[Shout] Hero: "wait""#,
        ] {
            assert_eq!(report.matches(line).count(), 1, "{report}");
            assert!(!next.contains(line), "{next}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn family_say_reports_only_confirmed_messages_once() {
        use super::Game;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        state.lock().await.quote_player_text = true;
        let actions = [serde_json::json!({"type":"family_say", "message":"hunt?"})];
        let act = || async {
            let outcome = Game::run_act_sequence(&state, &actions).await;
            Game::report(&state, &outcome).await
        };
        let server = async {
            let Some(ClientMessage::FamilyChat { message }) = rx.recv().await else {
                panic!("expected family chat");
            };
            assert_eq!(message, "hunt?");
            state.lock().await.push_event(ServerMessage::SystemMessage {
                message: "Family: the family is now called Ironwood.".into(),
                localization: None,
            });
            for from in ["Arya", "Hero"] {
                tokio::time::sleep(Duration::from_millis(150)).await;
                state
                    .lock()
                    .await
                    .push_event(ServerMessage::FamilyChatMessage {
                        from: from.into(),
                        message: message.clone(),
                    });
            }
        };
        let (report, ()) = tokio::join!(act(), server);
        assert!(report.contains(r#"[Family] Arya: "hunt?""#), "{report}");
        assert_eq!(
            report.matches(r#"[Family] Hero: "hunt?""#).count(),
            1,
            "{report}"
        );
        assert!(!Game::report(&state, "").await.contains("[Family]"));

        let refusal = async {
            assert!(matches!(
                rx.recv().await,
                Some(ClientMessage::FamilyChat { .. })
            ));
            tokio::time::sleep(Duration::from_millis(150)).await;
            state.lock().await.push_event(ServerMessage::SystemMessage {
                message: "Family: you do not belong to a family.".into(),
                localization: None,
            });
        };
        let (report, ()) = tokio::join!(act(), refusal);
        assert!(report.contains("[System] Family:"), "{report}");
        assert!(!report.contains("[Family]"), "{report}");
    }

    #[tokio::test(start_paused = true)]
    async fn repeated_guardian_ward_reports_one_cast_and_skips_the_retry() {
        use super::Game;
        use onlinerpg_shared::ability::{AbilityId, AbilityTimer};
        use onlinerpg_shared::inventory::{EquipSlot, ItemInstance};
        use onlinerpg_shared::{CharacterClass, ClientMessage, Position, ServerMessage};
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let self_id = {
            let mut s = state.lock().await;
            let player = s.self_player.as_mut().unwrap();
            player.class = CharacterClass::Knight;
            let id = player.id;
            s.self_mana = Some((10, 10));
            s.self_equipped.insert(
                EquipSlot::MainHand,
                ItemInstance {
                    instance_id: 1,
                    item_def_id: "iron_sword".into(),
                    quantity: 1,
                    enchant: 0,
                    cape_color: None,
                    cape_texture: None,
                    locked: false,
                    lent: false,
                },
            );
            s.self_equipped.insert(
                EquipSlot::OffHand,
                ItemInstance {
                    instance_id: 2,
                    item_def_id: "raven_shield".into(),
                    quantity: 1,
                    enchant: 0,
                    cape_color: None,
                    cape_texture: None,
                    locked: false,
                    lent: false,
                },
            );
            id
        };

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            while let Some(cmd) = rx.recv().await {
                if let ClientMessage::UseAbility {
                    ability: AbilityId::GuardianWard,
                    ..
                } = cmd
                {
                    tokio::time::sleep(Duration::from_millis(60)).await;
                    let mut s = sim_state.lock().await;
                    s.push_event(ServerMessage::AbilityCooldowns {
                        cooldowns: vec![AbilityTimer {
                            ability: AbilityId::GuardianWard,
                            remaining_ms: 45_000,
                        }],
                    });
                    s.push_event(ServerMessage::BuffUpdate {
                        buffs: vec![AbilityTimer {
                            ability: AbilityId::GuardianWard,
                            remaining_ms: 60_000,
                        }],
                    });
                    s.push_event(ServerMessage::AbilityUsed {
                        ability: AbilityId::GuardianWard,
                        player_id: self_id,
                        position: Position {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        floor_level: 0,
                        targets: vec![self_id],
                    });
                    break;
                }
            }
        });

        let ward = serde_json::json!({
            "type": "use_ability",
            "ability": "guardian_ward"
        });
        let outcome = Game::run_act_sequence(&state, &[ward.clone(), ward]).await;
        sim.await.unwrap();
        let report = Game::report(&state, &outcome).await;
        assert_eq!(report.matches("[GuardianWard]").count(), 1, "{report}");
        assert!(report.contains("[GuardianWardSkipped]"), "{report}");
        assert!(!report.contains("Failed"), "{report}");
        let world = state.lock().await.format_world_state();
        assert!(
            world.contains("Your ward: active for"),
            "expected active ward status immediately after act: {world}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn move_with_then_attack_nearest_engages_closest_monster_on_arrival() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters.clear();
            s.nearby_monsters
                .insert("far".into(), test_monster("far", 20.0));
            s.nearby_monsters
                .insert("near".into(), test_monster("near", 6.0));
        }

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut attacked = None;
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        sim_state
                            .lock()
                            .await
                            .push_event(move_arrived(request_id, x, z));
                    }
                    ClientMessage::StartPlayerAttack { monster_id, .. } => {
                        attacked = Some(monster_id.clone());
                        sim_state.lock().await.push_event(monster_dead(&monster_id));
                        break;
                    }
                    _ => {}
                }
            }
            attacked
        });

        let actions = [serde_json::json!({
            "type": "move",
            "x": 5.0,
            "z": 0.0,
            "then_attack_nearest": true
        })];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        let attacked = sim.await.unwrap();
        assert_eq!(outcome, "The fight is over.");
        assert_eq!(attacked.as_deref(), Some("near"));
    }

    #[tokio::test(start_paused = true)]
    async fn attack_nearest_engages_closest_monster_in_act_sequence() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters.clear();
            s.nearby_monsters
                .insert("far".into(), test_monster("far", 15.0));
            s.nearby_monsters
                .insert("near".into(), test_monster("near", 1.5));
        }

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut attacked = None;
            while let Some(cmd) = rx.recv().await {
                if let ClientMessage::StartPlayerAttack { monster_id, .. } = cmd {
                    attacked = Some(monster_id.clone());
                    sim_state.lock().await.push_event(monster_dead(&monster_id));
                    break;
                }
            }
            attacked
        });

        let actions = [serde_json::json!({
            "type": "attack",
            "target": "nearest"
        })];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        let attacked = sim.await.unwrap();
        assert_eq!(outcome, "The fight is over.");
        assert_eq!(attacked.as_deref(), Some("near"));
    }

    #[tokio::test(start_paused = true)]
    async fn fight_drinks_auto_potion_mid_fight_without_stopping_auto_attack() {
        use super::{FightRequest, Game};
        use agent_client::driver::AutoPotion;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use std::collections::HashSet;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        state
            .lock()
            .await
            .self_bag
            .push(bag_item(77, "greater_healing_potion", 3));

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut potion_drinks = 0u32;
            let mut saw_stop = false;
            let mut hit_sent = false;
            loop {
                tokio::select! {
                    Some(cmd) = rx.recv() => {
                        match cmd {
                            ClientMessage::StartPlayerAttack { .. } if !hit_sent => {
                                hit_sent = true;
                                sim_state.lock().await.push_event(monster_attack("m1", 45));
                            }
                            ClientMessage::UseItem { instance_id: 77 } => {
                                potion_drinks += 1;
                                let mut s = sim_state.lock().await;
                                if potion_drinks == 1 {
                                    // Still below 60% after first drink -> triggers a second drink after 1.05s cooldown.
                                    s.push_event(ServerMessage::PlayerHealthUpdate {
                                        player_id: 1.into(),
                                        health: 55,
                                        max_health: 100,
                                    });
                                } else {
                                    s.push_event(ServerMessage::PlayerHealthUpdate {
                                        player_id: 1.into(),
                                        health: 85,
                                        max_health: 100,
                                    });
                                    s.push_event(monster_dead("m1"));
                                    break;
                                }
                            }
                            ClientMessage::StopPlayerAttack { .. } if potion_drinks < 2 => {
                                saw_stop = true;
                            }
                            _ => {}
                        }
                    }
                    else => break,
                }
            }
            (potion_drinks, saw_stop)
        });

        let auto_potion = AutoPotion::new(Some(60), None);
        let empty = HashMap::new();
        let outcome = Game::fight_until(
            &state,
            FightRequest {
                auto_potion: auto_potion.as_ref(),
                ..test_fight_request("m1", &empty)
            },
            &mut HashSet::new(),
        )
        .await
        .into_message();
        assert_eq!(outcome, "The fight is over.");
        drop(state);
        let (potion_drinks, saw_stop) = sim.await.unwrap();
        assert_eq!(potion_drinks, 2);
        assert!(
            !saw_stop,
            "drinking auto-potion must not interrupt auto-attack"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn act_attack_honors_potion_hp_percent_and_warns_once_when_empty() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        let sim_state = Arc::clone(&state);
        tokio::spawn(async move {
            while let Some(cmd) = rx.recv().await {
                if let ClientMessage::StartPlayerAttack { .. } = cmd {
                    sim_state.lock().await.push_event(monster_attack("m1", 50));
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    sim_state.lock().await.push_event(monster_attack("m1", 40));
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    sim_state.lock().await.push_event(monster_dead("m1"));
                    break;
                }
            }
        });

        let actions = [serde_json::json!({
            "type": "attack",
            "target": "m1",
            "potion_hp_percent": 70
        })];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        assert_eq!(outcome, "The fight is over.");
        let events = Game::take_events(&mut *state.lock().await);
        let warnings = events
            .lines()
            .filter(|l| l.starts_with("[AutoPotion]") && l.contains("no healing potion"))
            .count();
        assert_eq!(
            warnings, 1,
            "expected exactly one empty-potion warning: {events}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn skill_guard_drinks_auto_potion_between_turns() {
        use super::Game;
        use agent_client::driver::{tick_combat, AutoPotion};
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        state
            .lock()
            .await
            .self_bag
            .push(bag_item(88, "healing_potion", 2));
        assert!(tick_combat(&state, "m1", None).await);
        let _ = drain_commands(&mut rx);

        let mut spec = test_guard_spec(HashMap::new());
        spec.auto_potion = AutoPotion::new(Some(60), None);
        let guard = tokio::spawn(Game::watch_skills_between_turns(
            Arc::clone(&state),
            spec,
            test_guard_runtime(),
        ));

        tokio::time::sleep(Duration::from_millis(50)).await;
        state.lock().await.push_event(monster_attack("m1", 50));
        let cmd = tokio::time::timeout(Duration::from_secs(1), rx.recv())
            .await
            .expect("expected potion command")
            .expect("channel open");
        guard.abort();
        assert!(matches!(cmd, ClientMessage::UseItem { instance_id: 88 }));
        assert!(state.lock().await.is_auto_attacking("m1"));
    }

    #[tokio::test(start_paused = true)]
    async fn fight_hits_stops_after_requested_swings_and_cancels_auto_attack() {
        use super::{FightRequest, Game, HitLimit};
        use onlinerpg_shared::ClientMessage;
        use std::collections::HashSet;
        use std::num::NonZeroU32;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut saw_stop = false;
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::StartPlayerAttack { monster_id, .. } => {
                        sim_state
                            .lock()
                            .await
                            .push_event(player_attack(&monster_id));
                    }
                    ClientMessage::StopPlayerAttack { .. } => {
                        saw_stop = true;
                        break;
                    }
                    _ => {}
                }
            }
            saw_stop
        });

        let empty = HashMap::new();
        let outcome = Game::fight_until(
            &state,
            FightRequest {
                hit_limit: Some(HitLimit {
                    max: NonZeroU32::new(1).unwrap(),
                    use_recorded_baseline: false,
                }),
                ..test_fight_request("m1", &empty)
            },
            &mut HashSet::new(),
        )
        .await
        .into_message();
        assert_eq!(outcome, "Attacked 1 time and stopped.");
        assert!(!state.lock().await.is_auto_attacking("m1"));
        drop(state);
        assert!(sim.await.unwrap(), "expected StopPlayerAttack after 1 hit");
    }

    #[tokio::test(start_paused = true)]
    async fn act_attack_with_hits_runs_following_retreat_move() {
        use super::Game;
        use onlinerpg_shared::ClientMessage;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut saw_stop = false;
            let mut saw_retreat_move = false;
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::StartPlayerAttack { monster_id, .. } => {
                        sim_state
                            .lock()
                            .await
                            .push_event(player_attack(&monster_id));
                    }
                    ClientMessage::StopPlayerAttack { .. } => {
                        saw_stop = true;
                    }
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        saw_retreat_move = (x - -6.0).abs() < 0.1 && z.abs() < 0.1;
                        sim_state
                            .lock()
                            .await
                            .push_event(move_arrived(request_id, x, z));
                        break;
                    }
                    _ => {}
                }
            }
            (saw_stop, saw_retreat_move)
        });

        let actions = [
            serde_json::json!({
                "type": "attack",
                "target": "m1",
                "hits": 1
            }),
            serde_json::json!({
                "type": "move",
                "x": -6.0,
                "z": 0.0
            }),
        ];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        assert_eq!(outcome, "Attacked 1 time and stopped.");
        let pos = state.lock().await.self_player.as_ref().unwrap().position;
        assert!(
            (pos.x - -6.0).abs() < 0.1,
            "expected retreat move to x=-6, got {pos:?}"
        );
        drop(state);
        let (saw_stop, saw_retreat_move) = sim.await.unwrap();
        assert!(saw_stop, "expected StopPlayerAttack after hits=1");
        assert!(
            saw_retreat_move,
            "expected trailing move to execute after hits=1"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn fight_hits_does_not_chain_when_target_dies_on_final_hit() {
        use super::{FightRequest, Game, HitLimit};
        use onlinerpg_shared::ClientMessage;
        use std::collections::HashSet;
        use std::num::NonZeroU32;
        use std::sync::Arc;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.nearby_monsters
                .insert("m2".into(), test_monster("m2", 1.0));
            s.push_event(monster_attack("m2", 90));
        }
        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut attacked = Vec::new();
            while let Some(cmd) = rx.recv().await {
                if let ClientMessage::StartPlayerAttack { monster_id, .. } = cmd {
                    attacked.push(monster_id.clone());
                    let mut s = sim_state.lock().await;
                    s.push_event(player_attack(&monster_id));
                    s.push_event(monster_dead(&monster_id));
                    break;
                }
            }
            attacked
        });

        let empty = HashMap::new();
        let outcome = Game::fight_until(
            &state,
            FightRequest {
                continue_attackers: true,
                hit_limit: Some(HitLimit {
                    max: NonZeroU32::new(1).unwrap(),
                    use_recorded_baseline: false,
                }),
                ..test_fight_request("m1", &empty)
            },
            &mut HashSet::new(),
        )
        .await
        .into_message();
        assert_eq!(outcome, "The fight is over.");
        drop(state);
        assert_eq!(sim.await.unwrap(), vec!["m1".to_string()]);
    }

    #[tokio::test(start_paused = true)]
    async fn fight_hits_timeout_stops_auto_attack_instead_of_leaving_it_uncapped() {
        use super::{FightRequest, Game, HitLimit};
        use onlinerpg_shared::ClientMessage;
        use std::collections::HashSet;
        use std::num::NonZeroU32;

        let (state, mut rx) = fight_test_state();
        let empty = HashMap::new();
        let outcome = Game::fight_until(
            &state,
            FightRequest {
                hit_limit: Some(HitLimit {
                    max: NonZeroU32::new(3).unwrap(),
                    use_recorded_baseline: false,
                }),
                ..test_fight_request("m1", &empty)
            },
            &mut HashSet::new(),
        )
        .await
        .into_message();
        assert_eq!(outcome, "Stopped after 0/3 attacks (turn timed out).");
        assert!(!state.lock().await.is_auto_attacking("m1"));
        let cmds = drain_commands(&mut rx);
        assert!(
            cmds.iter()
                .any(|c| matches!(c, ClientMessage::StopPlayerAttack { .. })),
            "expected StopPlayerAttack on hit-limited timeout, got {cmds:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn act_move_drinks_auto_potion_during_walk_and_forwards_to_then_attack_nearest() {
        use super::Game;
        use onlinerpg_shared::messages::MoveStatus;
        use onlinerpg_shared::{ClientMessage, ServerMessage};
        use std::sync::Arc;
        use std::time::Duration;

        let (state, mut rx) = fight_test_state();
        {
            let mut s = state.lock().await;
            s.self_bag.push(bag_item(77, "healing_potion", 5));
        }

        let sim_state = Arc::clone(&state);
        let sim = tokio::spawn(async move {
            let mut drank_during_walk = 0usize;
            let mut drank_during_fight = 0usize;
            let mut in_fight = false;
            let mut hit_sent = false;
            while let Some(cmd) = rx.recv().await {
                match cmd {
                    ClientMessage::PlayerMoveGoal {
                        request_id, x, z, ..
                    } => {
                        {
                            let mut s = sim_state.lock().await;
                            s.push_event(move_progress(request_id, 5.0, 0.0, MoveStatus::Moving));
                            s.self_player.as_mut().unwrap().health = 45;
                        }
                        let st = Arc::clone(&sim_state);
                        tokio::spawn(async move {
                            tokio::time::sleep(Duration::from_millis(120)).await;
                            st.lock().await.push_event(move_arrived(request_id, x, z));
                        });
                    }
                    ClientMessage::UseItem { instance_id: 77 } => {
                        let mut s = sim_state.lock().await;
                        s.push_event(ServerMessage::PlayerHealthUpdate {
                            player_id: 1.into(),
                            health: 95,
                            max_health: 100,
                        });
                        if in_fight {
                            drank_during_fight += 1;
                            s.push_event(monster_dead("m1"));
                            break;
                        }
                        drank_during_walk += 1;
                    }
                    ClientMessage::StartPlayerAttack { .. } if !hit_sent => {
                        in_fight = true;
                        hit_sent = true;
                        sim_state.lock().await.push_event(monster_attack("m1", 50));
                    }
                    _ => {}
                }
            }
            (drank_during_walk, drank_during_fight)
        });

        let actions = [serde_json::json!({
            "type": "move",
            "x": 1.0,
            "z": 0.0,
            "then_attack_nearest": true,
            "potion_hp_percent": 60
        })];
        let outcome = Game::run_act_sequence(&state, &actions).await;
        assert_eq!(outcome, "The fight is over.");
        drop(state);
        let (drank_during_walk, drank_during_fight) = sim.await.unwrap();
        assert_eq!(drank_during_walk, 1, "expected auto-potion during walk");
        assert_eq!(
            drank_during_fight, 1,
            "expected auto-potion forwarded to then_attack_nearest fight"
        );
    }
}
