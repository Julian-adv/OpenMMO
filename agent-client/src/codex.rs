use std::collections::HashMap;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, oneshot, Mutex as AsyncMutex, Notify};
use tokio::time::Instant;
use tracing::{debug, info, warn};

use crate::driver::{LlmBackend, LlmPrompt, RunDir};
use crate::process_group::GroupKill;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct CodexConfig {
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default = "default_system_prompt_file")]
    pub system_prompt_file: String,
    #[serde(default = "default_reasoning_effort")]
    pub reasoning_effort: String,
    /// Raced against `model` once it reports overload or stays silent for
    /// `fallback_after_secs`; "" turns the fallback off.
    #[serde(default = "default_fallback_model")]
    pub fallback_model: String,
    #[serde(default = "default_fallback_after_secs")]
    pub fallback_after_secs: u64,
    /// After the fallback answers, every turn leads with it for this long.
    #[serde(default = "default_fallback_cooldown_secs")]
    pub fallback_cooldown_secs: u64,
    #[serde(default = "default_context_turns")]
    pub context_turns: u32,
    #[serde(default = "default_context_tokens")]
    pub context_tokens: u64,
}

fn default_context_turns() -> u32 {
    crate::view_delta::SNAPSHOT_TURNS
}
fn default_context_tokens() -> u64 {
    32_000
}

fn default_model() -> String {
    "gpt-6-luna".to_string()
}

fn default_reasoning_effort() -> String {
    "medium".to_string()
}

fn default_fallback_model() -> String {
    "gpt-5.6-luna".to_string()
}

fn default_fallback_after_secs() -> u64 {
    30
}

fn default_fallback_cooldown_secs() -> u64 {
    600
}

fn default_system_prompt_file() -> String {
    "data/system_prompt.txt".to_string()
}

impl Default for CodexConfig {
    fn default() -> Self {
        Self {
            model: default_model(),
            system_prompt_file: default_system_prompt_file(),
            reasoning_effort: default_reasoning_effort(),
            fallback_model: default_fallback_model(),
            fallback_after_secs: default_fallback_after_secs(),
            fallback_cooldown_secs: default_fallback_cooldown_secs(),
            context_turns: default_context_turns(),
            context_tokens: default_context_tokens(),
        }
    }
}

impl CodexConfig {
    /// The fallback model, unless it is off or the same as `model`.
    fn fallback(&self) -> Option<&str> {
        Some(self.fallback_model.trim()).filter(|model| !model.is_empty() && *model != self.model)
    }
}

#[derive(Clone, Default)]
pub struct CodexAppServer {
    session: Arc<AsyncMutex<Option<Arc<AppServerSession>>>>,
    fallback: FallbackWindow,
}

const RECOVERY_PROBES_REQUIRED: u32 = 3;
const MAX_COOLDOWN_MULTIPLIER: u32 = 3;

#[derive(Default)]
struct FallbackState {
    until: Option<Instant>,
    probe_successes: u32,
    streak: u32,
    last_closed: Option<Instant>,
}

/// Shared by every NPC: one slow turn moves them all to the fallback.
#[derive(Clone, Default)]
struct FallbackWindow(Arc<Mutex<FallbackState>>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Window {
    Closed,
    Open,
    Expired,
}

#[derive(Debug, PartialEq, Eq)]
enum ProbeOutcome {
    Confirming(u32),
    Closed,
}

impl FallbackWindow {
    #[cfg(test)]
    fn state(&self) -> Window {
        match lock(&self.0).until {
            None => Window::Closed,
            Some(until) if Instant::now() < until => Window::Open,
            Some(_) => Window::Expired,
        }
    }

    /// Once expired, one caller probes the primary while others stay on the
    /// fallback for `probe`.
    fn route(&self, probe: Duration) -> Window {
        let mut state = lock(&self.0);
        let Some(until) = state.until else {
            return Window::Closed;
        };
        let now = Instant::now();
        if now < until {
            Window::Open
        } else {
            state.until = Some(now + probe);
            Window::Expired
        }
    }

    fn open(&self, base: Duration, route: Window) -> Duration {
        let now = Instant::now();
        let mut state = lock(&self.0);
        if route == Window::Closed && state.until.is_some() {
            return base.saturating_mul(state.streak.max(1));
        }
        let recent_close = state
            .last_closed
            .is_some_and(|closed| now.saturating_duration_since(closed) < base);
        if route == Window::Expired || recent_close {
            state.streak = (state.streak + 1).min(MAX_COOLDOWN_MULTIPLIER);
        } else {
            state.streak = 1;
        }
        state.probe_successes = 0;
        let cooldown = base.saturating_mul(state.streak);
        state.until = Some(now + cooldown);
        cooldown
    }

    fn reset_probe_progress(&self) {
        lock(&self.0).probe_successes = 0;
    }

    fn record_probe_success(&self) -> Option<ProbeOutcome> {
        let now = Instant::now();
        let mut state = lock(&self.0);
        state.until?;
        state.probe_successes += 1;
        if state.probe_successes >= RECOVERY_PROBES_REQUIRED {
            state.until = None;
            state.probe_successes = 0;
            state.last_closed = Some(now);
            Some(ProbeOutcome::Closed)
        } else {
            state.until = Some(now);
            Some(ProbeOutcome::Confirming(state.probe_successes))
        }
    }

    fn close(&self) {
        *lock(&self.0) = FallbackState::default();
    }
}

#[derive(Clone, Copy)]
struct TurnSpec<'a> {
    config: &'a CodexConfig,
    model: &'a str,
    cwd: &'a std::path::Path,
    label: &'a str,
    instructions: &'a str,
}

impl<'a> TurnSpec<'a> {
    fn on(self, model: &'a str) -> Self {
        Self { model, ..self }
    }

    fn thread_key(&self) -> ThreadKey {
        self.cwd.to_path_buf()
    }
}

type ThreadKey = std::path::PathBuf;

const CLIENT_NAME: &str = "openmmo-agent-client";

struct IdleThread {
    id: String,
    model: String,
    turns: u32,
    world: String,
    memory: String,
    context: String,
}

impl IdleThread {
    fn next_input(&self, prompt: &LlmPrompt) -> String {
        let crate::driver::PromptSections {
            world_end,
            memory_end,
            ref suppressed_facilities,
            context_end,
            fresh_start,
        } = *prompt.sections.as_ref().expect("game turn");
        let mut text = crate::view_delta::world_changes(&self.world, &prompt[..world_end]);
        if !text.is_empty() {
            text.insert_str(0, "=== STATE CHANGES (- remove, + add) ===\n");
        }
        if text.len() > world_end + suppressed_facilities.len() {
            text.clear();
            text.push_str(&prompt[..world_end]);
            text.push_str(suppressed_facilities);
        }
        let memory =
            crate::view_delta::memory_changes(&self.memory, &prompt[world_end..memory_end]);
        if !memory.is_empty() {
            text.push_str("=== MEMORY CHANGES (- remove, + add) ===\n");
            text.push_str(&memory);
        }
        let context = &prompt[memory_end..context_end];
        if context != self.context {
            text.push_str("=== REPLACE PREVIOUS ROUTINE CONTEXT ===\n");
            text.push_str(if context.trim().is_empty() {
                "(none)"
            } else {
                context
            });
            text.push('\n');
        }
        if text.is_empty() && prompt[fresh_start..].trim() == "What do you do?" {
            text.push_str("No changes.");
        }
        text.push_str(&prompt[fresh_start..]);
        text
    }
}

/// What the guard does with its thread once the turn is over.
enum Release {
    Interrupt,
    Delete,
    Kept,
}

/// A turn that finished unsuccessfully, with the app-server's error class.
#[derive(Debug)]
struct TurnFailed {
    status: String,
    kind: Option<String>,
    message: String,
}

impl std::fmt::Display for TurnFailed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Codex turn {}: {}", self.status, self.message)
    }
}

impl std::error::Error for TurnFailed {}

/// `codexErrorInfo` is a bare string or a single-key object.
fn error_kind(info: Option<&Value>) -> Option<String> {
    match info? {
        Value::String(kind) => Some(kind.clone()),
        Value::Object(map) => map.keys().next().cloned(),
        _ => None,
    }
}

fn is_overload(kind: Option<&str>, message: &str) -> bool {
    matches!(
        kind,
        Some("serverOverloaded" | "responseTooManyFailedAttempts")
    ) || message.contains("at capacity")
}

fn failed_from_overload(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<TurnFailed>()
        .is_some_and(|failed| is_overload(failed.kind.as_deref(), &failed.message))
}

/// Run on `model`, racing `fallback_model` once the primary reports overload
/// or passes `fallback_after_secs`; the first answer wins and the other turn
/// is interrupted.
async fn send_with_fallback(
    session: &Arc<AppServerSession>,
    window: &FallbackWindow,
    spec: TurnSpec<'_>,
    prompt: &LlmPrompt,
) -> anyhow::Result<String> {
    let config = spec.config;
    let primary_model = config.model.as_str();
    let Some(fallback_model) = config.fallback() else {
        return session.run_turn(spec, prompt, None).await;
    };
    let after = Duration::from_secs(config.fallback_after_secs);
    let route = window.route(after);
    if route == Window::Open {
        return send_pinned(session, window, spec, prompt, fallback_model, after).await;
    }
    let (overload_tx, mut overloads) = mpsc::unbounded_channel();
    let primary = session.run_turn(spec, prompt, Some(overload_tx));
    tokio::pin!(primary);
    let (primary_error, reason) = tokio::select! {
        result = &mut primary => match result {
            Ok(text) => {
                if route == Window::Expired {
                    match window.record_probe_success() {
                        Some(ProbeOutcome::Closed) => info!(
                            "[{}] Codex {primary_model} answered {RECOVERY_PROBES_REQUIRED} times in a row; fallback closed",
                            spec.label
                        ),
                        Some(ProbeOutcome::Confirming(succeeded)) => info!(
                            "[{}] Codex {primary_model} probe {succeeded}/{RECOVERY_PROBES_REQUIRED} succeeded; verifying recovery",
                            spec.label
                        ),
                        None => {}
                    }
                }
                return Ok(text);
            }
            Err(error) if failed_from_overload(&error) => {
                (Some(error), "failed with overload".to_string())
            }
            Err(error) => return Err(error),
        },
        Some(reason) = overloads.recv() => (None, reason),
        _ = tokio::time::sleep(after) => (None, format!("gave no answer in {}s", after.as_secs())),
    };
    if route == Window::Expired {
        window.reset_probe_progress();
    }
    info!(
        "[{}] Codex {primary_model} {reason}; racing {fallback_model}",
        spec.label
    );

    let fallback_done = |result: anyhow::Result<String>| {
        match &result {
            Ok(_) => {
                let cooldown =
                    window.open(Duration::from_secs(config.fallback_cooldown_secs), route);
                warn!(
                    "[{}] Codex {primary_model} {reason}; {fallback_model} answered, so every turn uses it for {}s",
                    spec.label,
                    cooldown.as_secs()
                );
            }
            Err(error) => warn!(
                "[{}] Codex fallback {fallback_model} failed: {error:#}",
                spec.label
            ),
        }
        result
    };
    let backup = session.run_turn(spec.on(fallback_model), prompt, None);
    tokio::pin!(backup);
    if let Some(error) = primary_error {
        return fallback_done(backup.await).map_err(|_| error);
    }
    tokio::select! {
        result = &mut primary => match result {
            Ok(text) => Ok(text),
            Err(error) => fallback_done(backup.await).map_err(|_| error),
        },
        result = &mut backup => match fallback_done(result) {
            Ok(text) => Ok(text),
            Err(_) => primary.await,
        },
    }
}

/// Inside the window: run on the fallback, racing the primary once the
/// fallback passes `after`; a primary answer closes the window.
async fn send_pinned(
    session: &Arc<AppServerSession>,
    window: &FallbackWindow,
    spec: TurnSpec<'_>,
    prompt: &LlmPrompt,
    fallback_model: &str,
    after: Duration,
) -> anyhow::Result<String> {
    let primary_model = spec.config.model.as_str();
    let fallback_won = |text: String| {
        info!("[{}] Codex turn answered by {fallback_model}", spec.label);
        text
    };
    let fallback_failed = |error: &anyhow::Error| {
        warn!(
            "[{}] Codex fallback {fallback_model} failed; back to {primary_model}: {error:#}",
            spec.label
        );
        window.close();
    };

    let pinned = session.run_turn(spec.on(fallback_model), prompt, None);
    tokio::pin!(pinned);
    if let Ok(result) = tokio::time::timeout(after, &mut pinned).await {
        return match result {
            Ok(text) => Ok(fallback_won(text)),
            Err(error) => {
                fallback_failed(&error);
                session.run_turn(spec, prompt, None).await
            }
        };
    }
    info!(
        "[{}] Codex {fallback_model} gave no answer in {}s; racing {primary_model}",
        spec.label,
        after.as_secs()
    );

    let primary = session.run_turn(spec, prompt, None);
    tokio::pin!(primary);
    tokio::select! {
        result = &mut primary => match result {
            Ok(text) => {
                window.close();
                info!(
                    "[{}] Codex {primary_model} beat the slow {fallback_model}; fallback closed",
                    spec.label
                );
                Ok(text)
            }
            Err(_) => pinned.await.map(fallback_won).inspect_err(fallback_failed),
        },
        result = &mut pinned => match result {
            Ok(text) => Ok(fallback_won(text)),
            Err(error) => {
                fallback_failed(&error);
                primary.await
            }
        },
    }
}

impl CodexAppServer {
    pub fn new() -> Self {
        Self::default()
    }

    async fn session(&self) -> anyhow::Result<Arc<AppServerSession>> {
        let mut slot = self.session.lock().await;
        if let Some(session) = slot.as_ref().filter(|session| !session.is_dead()) {
            return Ok(Arc::clone(session));
        }

        let session = AppServerSession::spawn().await?;
        *slot = Some(Arc::clone(&session));
        Ok(session)
    }

    async fn send_turn(
        &self,
        config: &CodexConfig,
        cwd: &std::path::Path,
        label: &str,
        instructions: &str,
        prompt: &LlmPrompt,
    ) -> anyhow::Result<String> {
        let session = self.session().await?;
        let spec = TurnSpec {
            config,
            model: &config.model,
            cwd,
            label,
            instructions,
        };
        send_with_fallback(&session, &self.fallback, spec, prompt).await
    }
}

type RpcReply = std::result::Result<Value, String>;
type AppServerInput = Box<dyn AsyncWrite + Unpin + Send>;

struct AppServerSession {
    input: AsyncMutex<AppServerInput>,
    pending: Mutex<HashMap<u64, oneshot::Sender<RpcReply>>>,
    turns: Mutex<HashMap<String, Arc<TurnRoute>>>,
    idle: Mutex<HashMap<ThreadKey, IdleThread>>,
    /// Last logged usage per limit id, so only changes are logged.
    rate_limits: Mutex<HashMap<String, String>>,
    next_id: AtomicU64,
    dead: AtomicBool,
    process: Mutex<Option<(Child, GroupKill)>>,
    _run_dir: Option<RunDir>,
}

impl AppServerSession {
    async fn spawn() -> anyhow::Result<Arc<Self>> {
        let run_dir = RunDir::create()?;
        let mut command = codex_command();
        command
            .arg("app-server")
            .current_dir(run_dir.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let (mut child, group) =
            crate::process_group::spawn_in_group(&mut command, "codex app-server")?;
        let input = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture codex app-server stdin"))?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture codex app-server stdout"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow::anyhow!("Failed to capture codex app-server stderr"))?;

        let session = Arc::new(Self {
            input: AsyncMutex::new(Box::new(input)),
            pending: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
            idle: Mutex::new(HashMap::new()),
            rate_limits: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            dead: AtomicBool::new(false),
            process: Mutex::new(Some((child, group))),
            _run_dir: Some(run_dir),
        });

        tokio::spawn(read_stdout(Arc::downgrade(&session), output));
        tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                debug!(target: "codex_stderr", "{line}");
            }
        });

        session
            .request(
                "initialize",
                json!({
                    "clientInfo": {
                        "name": CLIENT_NAME,
                        "title": "OpenMMO Agent Client",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                }),
            )
            .await
            .map_err(|error| anyhow::anyhow!("Failed to initialize codex app-server: {error}"))?;
        session.notify("initialized").await?;
        info!("Shared Codex app-server ready");
        tokio::spawn(Arc::clone(&session).delete_stale_threads());
        Ok(session)
    }

    fn is_dead(&self) -> bool {
        self.dead.load(Ordering::Acquire)
    }

    async fn request(self: &Arc<Self>, method: &str, params: Value) -> anyhow::Result<Value> {
        if self.is_dead() {
            return Err(anyhow::anyhow!("Codex app-server is not running"));
        }

        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (sender, receiver) = oneshot::channel();
        lock(&self.pending).insert(id, sender);
        let _guard = PendingRequest {
            session: Arc::downgrade(self),
            id,
        };

        self.write_json(&json!({
            "method": method,
            "id": id,
            "params": params
        }))
        .await?;

        receiver
            .await
            .map_err(|_| anyhow::anyhow!("Codex app-server closed the {method} request"))?
            .map_err(|error| anyhow::anyhow!("Codex app-server {method} failed: {error}"))
    }

    async fn notify(&self, method: &str) -> anyhow::Result<()> {
        self.write_json(&json!({ "method": method })).await
    }

    async fn write_json(&self, value: &Value) -> anyhow::Result<()> {
        let mut line = serde_json::to_vec(value)?;
        line.push(b'\n');
        let result = {
            let mut input = self.input.lock().await;
            input.write_all(&line).await
        };
        if let Err(error) = result {
            self.fail(format!("Codex app-server stdin failed: {error}"));
            return Err(error.into());
        }
        Ok(())
    }

    fn fail(&self, reason: String) {
        if self.dead.swap(true, Ordering::AcqRel) {
            return;
        }

        warn!("{reason}");
        for (_, sender) in lock(&self.pending).drain() {
            let _ = sender.send(Err(reason.clone()));
        }
        for (_, route) in lock(&self.turns).drain() {
            let _ = route.events.send(TurnEvent::Disconnected(reason.clone()));
        }

        if let Some((mut child, mut group)) = lock(&self.process).take() {
            if let Ok(Some(status)) = child.try_wait() {
                group.disarm();
                warn!("Codex app-server exited with status {status}");
            }
        }
    }

    fn route(&self, thread_id: &str) -> Option<Arc<TurnRoute>> {
        lock(&self.turns).get(thread_id).cloned()
    }

    async fn delete_thread(self: &Arc<Self>, thread_id: &str) {
        if self.is_dead() {
            return;
        }
        if let Err(error) = self
            .request("thread/delete", json!({ "threadId": thread_id }))
            .await
        {
            warn!("Codex app-server kept thread {thread_id}: {error}");
        }
    }

    /// Threads an earlier run of this client left behind: pooled threads when it
    /// stopped, or a turn cut off mid-flight.
    async fn delete_stale_threads(self: Arc<Self>) {
        let mut stale = Vec::new();
        let mut cursor = Value::Null;
        loop {
            let params = json!({
                "sourceKinds": ["vscode", "appServer"],
                "limit": 100,
                "cursor": cursor,
                "useStateDbOnly": true
            });
            let page = match self.request("thread/list", params).await {
                Ok(page) => page,
                Err(error) => {
                    debug!("Codex thread/list failed: {error}");
                    return;
                }
            };
            stale.extend(
                page["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|thread| {
                        thread["originator"] == CLIENT_NAME
                            && thread["cwd"]
                                .as_str()
                                .is_some_and(|cwd| RunDir::abandoned(std::path::Path::new(cwd)))
                    })
                    .filter_map(|thread| thread["id"].as_str().map(str::to_string)),
            );
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        futures_util::future::join_all(stale.iter().map(|id| self.delete_thread(id))).await;
        if !stale.is_empty() {
            info!("Deleted {} Codex threads left by earlier runs", stale.len());
        }
    }

    fn remove_route(&self, thread_id: &str) {
        lock(&self.turns).remove(thread_id);
    }

    fn handle_message(self: &Arc<Self>, mut message: Value) {
        let Some(message) = message.as_object_mut() else {
            return;
        };
        if let Some(Value::String(method)) = message.remove("method") {
            if let Some(id) = message.remove("id") {
                self.reject_server_request(id, method);
            } else {
                self.handle_notification(&method, message.remove("params"));
            }
            return;
        }

        let Some(id) = message.get("id").and_then(Value::as_u64) else {
            return;
        };
        let Some(sender) = lock(&self.pending).remove(&id) else {
            return;
        };
        let reply = match message.remove("error") {
            Some(error) => Err(rpc_error(&error)),
            None => Ok(message.remove("result").unwrap_or(Value::Null)),
        };
        let _ = sender.send(reply);
    }

    fn reject_server_request(self: &Arc<Self>, id: Value, method: String) {
        let session = Arc::clone(self);
        tokio::spawn(async move {
            let _ = session
                .write_json(&json!({
                    "id": id,
                    "error": {
                        "code": -32601,
                        "message": format!("Unsupported server request: {method}")
                    }
                }))
                .await;
        });
    }

    fn handle_notification(self: &Arc<Self>, method: &str, params: Option<Value>) {
        if method == "account/rateLimits/updated" {
            if let Some(params) = params {
                self.log_rate_limits(&params);
            }
            return;
        }
        if !matches!(
            method,
            "turn/started"
                | "item/completed"
                | "turn/completed"
                | "error"
                | "thread/tokenUsage/updated"
        ) {
            return;
        }
        let Some(params) = params else {
            return;
        };
        let Some(thread_id) = params
            .get("threadId")
            .and_then(Value::as_str)
            .map(str::to_string)
        else {
            return;
        };
        let Some(route) = self.route(&thread_id) else {
            return;
        };

        if method == "turn/started" {
            if let Some(turn_id) = params.pointer("/turn/id").and_then(Value::as_str) {
                route.set_turn_id(turn_id);
            }
            return;
        }

        let event = match method {
            "item/completed" => TurnEvent::Item(params),
            "thread/tokenUsage/updated" => TurnEvent::Usage(params),
            "turn/completed" => TurnEvent::Completed(params),
            "error" => TurnEvent::Error(params),
            _ => return,
        };
        if route.events.send(event).is_err() {
            self.remove_route(&thread_id);
        }
    }

    fn log_rate_limits(&self, params: &Value) {
        let Some(snapshot) = params.get("rateLimits") else {
            return;
        };
        let limit = snapshot
            .get("limitId")
            .and_then(Value::as_str)
            .unwrap_or("default");
        let mut summary: Vec<String> = ["primary", "secondary"]
            .into_iter()
            .filter_map(|window| {
                let window_value = snapshot.get(window)?;
                let used = window_value.get("usedPercent")?.as_i64()?;
                let mins = window_value
                    .get("windowDurationMins")
                    .and_then(Value::as_i64)
                    .map(|mins| format!("/{mins}m"))
                    .unwrap_or_default();
                Some(format!("{window}={used}%{mins}"))
            })
            .collect();
        if let Some(reached) = snapshot.get("rateLimitReachedType").and_then(Value::as_str) {
            summary.push(format!("reached={reached}"));
        }
        let summary = summary.join(" ");
        let mut logged = lock(&self.rate_limits);
        if logged.get(limit) != Some(&summary) {
            info!("Codex rate limits limit={limit} {summary}");
            logged.insert(limit.to_string(), summary);
        }
    }

    async fn run_turn(
        self: &Arc<Self>,
        spec: TurnSpec<'_>,
        prompt: &LlmPrompt,
        overloads: Option<mpsc::UnboundedSender<String>>,
    ) -> anyhow::Result<String> {
        let key = spec.thread_key();
        let parked = lock(&self.idle).remove(&key);
        let mut input = std::borrow::Cow::Borrowed(prompt.text.as_str());
        let (thread_id, turns) = match parked {
            Some(thread) if thread.model == spec.model && prompt.sections.is_some() => {
                input = std::borrow::Cow::Owned(thread.next_input(prompt));
                (thread.id, thread.turns)
            }
            other => {
                if let Some(previous) = other {
                    let session = Arc::clone(self);
                    tokio::spawn(async move {
                        session.delete_thread(&previous.id).await;
                    });
                }
                if let Some(parts) = &prompt.sections {
                    if !parts.suppressed_facilities.is_empty() {
                        input
                            .to_mut()
                            .insert_str(parts.world_end, &parts.suppressed_facilities);
                    }
                }
                let thread_result = self
                    .request("thread/start", thread_start_params(spec))
                    .await?;
                let id = required_string(&thread_result, "/thread/id", "thread/start")?;
                (id, 0)
            }
        };
        info!(
            "[{}] Codex model={} context_turn={} input={}B snapshot={}B",
            spec.label,
            spec.model,
            turns + 1,
            input.len(),
            prompt.len()
        );

        let (sender, mut receiver) = mpsc::unbounded_channel();
        let route = Arc::new(TurnRoute {
            events: sender,
            turn_id: Mutex::new(None),
            turn_ready: Notify::new(),
        });
        lock(&self.turns).insert(thread_id.clone(), Arc::clone(&route));
        let mut guard = TurnGuard {
            session: Arc::clone(self),
            thread_id: thread_id.clone(),
            route,
            release: Release::Interrupt,
        };

        let started = Instant::now();
        let turn_result = match self
            .request("turn/start", turn_start_params(spec, &thread_id, &input))
            .await
        {
            Ok(result) => result,
            Err(error) => {
                guard.release = Release::Delete;
                return Err(error);
            }
        };
        if let Some(turn_id) = turn_result.pointer("/turn/id").and_then(Value::as_str) {
            guard.route.set_turn_id(turn_id);
        }

        let mut last_text = String::new();
        let mut usage = None;
        let mut tokens = 0;
        capture_turn_messages(&turn_result, &mut last_text);
        while let Some(event) = receiver.recv().await {
            match event {
                TurnEvent::Usage(params) => {
                    if let Some(last) = params.pointer("/tokenUsage/last") {
                        usage = Some(usage_summary(last));
                        tokens = last["totalTokens"].as_u64().unwrap_or_else(|| {
                            last["inputTokens"].as_u64().unwrap_or(0)
                                + last["outputTokens"].as_u64().unwrap_or(0)
                        });
                    }
                }
                TurnEvent::Item(params) => {
                    if let Some(item) = params.get("item") {
                        capture_agent_message(item, &mut last_text);
                        if let Some(summary) = unexpected_item(item) {
                            warn!(
                                "[{}] Codex {} produced a non-message item: {summary}",
                                spec.label, spec.model
                            );
                        }
                    }
                }
                TurnEvent::Error(params) => {
                    let kind = error_kind(params.pointer("/error/codexErrorInfo"));
                    let message = params
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .unwrap_or("no message");
                    let will_retry = params
                        .get("willRetry")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    warn!(
                        "[{}] Codex {} error after {:.1}s kind={} will_retry={will_retry}: {message}",
                        spec.label,
                        spec.model,
                        started.elapsed().as_secs_f64(),
                        kind.as_deref().unwrap_or("-")
                    );
                    if let Some(overloads) = &overloads {
                        if is_overload(kind.as_deref(), message) {
                            let _ = overloads.send(format!(
                                "reported {}",
                                kind.as_deref().unwrap_or("overload")
                            ));
                        }
                    }
                }
                TurnEvent::Completed(params) => {
                    capture_turn_messages(&params, &mut last_text);
                    let status = params
                        .pointer("/turn/status")
                        .and_then(Value::as_str)
                        .unwrap_or("failed");
                    let error = params
                        .pointer("/turn/error/message")
                        .and_then(Value::as_str)
                        .map(str::to_string);
                    let kind = error_kind(params.pointer("/turn/error/codexErrorInfo"));
                    if let Some(usage) = &usage {
                        info!("[{}] Codex usage model={} {usage}", spec.label, spec.model);
                    }
                    guard.release = Release::Delete;
                    let reply = completed_turn(status, last_text, error, kind)?;
                    if let Some(parts) = &prompt.sections {
                        if turns + 1 < spec.config.context_turns
                            && tokens < spec.config.context_tokens
                            && crate::driver::valid_turn(&reply)
                        {
                            self.remove_route(&thread_id);
                            lock(&self.idle).insert(
                                key,
                                IdleThread {
                                    id: thread_id,
                                    model: spec.model.to_owned(),
                                    turns: turns + 1,
                                    world: prompt[..parts.world_end].into(),
                                    memory: prompt[parts.world_end..parts.memory_end].into(),
                                    context: prompt[parts.memory_end..parts.context_end].into(),
                                },
                            );
                            guard.release = Release::Kept;
                        }
                    }
                    return Ok(reply);
                }
                TurnEvent::Disconnected(reason) => return Err(anyhow::anyhow!(reason)),
            }
        }

        Err(anyhow::anyhow!(
            "Codex app-server stopped reporting thread {thread_id}"
        ))
    }
}

impl Drop for AppServerSession {
    fn drop(&mut self) {
        self.process
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take();
    }
}

struct PendingRequest {
    session: Weak<AppServerSession>,
    id: u64,
}

impl Drop for PendingRequest {
    fn drop(&mut self) {
        if let Some(session) = self.session.upgrade() {
            lock(&session.pending).remove(&self.id);
        }
    }
}

struct TurnRoute {
    events: mpsc::UnboundedSender<TurnEvent>,
    turn_id: Mutex<Option<String>>,
    turn_ready: Notify,
}

impl TurnRoute {
    fn set_turn_id(&self, turn_id: &str) {
        *lock(&self.turn_id) = Some(turn_id.to_string());
        self.turn_ready.notify_one();
    }

    fn turn_id(&self) -> Option<String> {
        lock(&self.turn_id).clone()
    }
}

enum TurnEvent {
    Item(Value),
    Usage(Value),
    Error(Value),
    Completed(Value),
    Disconnected(String),
}

struct TurnGuard {
    session: Arc<AppServerSession>,
    thread_id: String,
    route: Arc<TurnRoute>,
    release: Release,
}

impl Drop for TurnGuard {
    fn drop(&mut self) {
        if matches!(self.release, Release::Kept) {
            return;
        }
        let thread_id = self.thread_id.clone();
        let route = Arc::clone(&self.route);
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            self.session.remove_route(&thread_id);
            return;
        };
        let session = Arc::downgrade(&self.session);
        let release = std::mem::replace(&mut self.release, Release::Delete);
        runtime.spawn(async move {
            let turn_id = if !matches!(release, Release::Interrupt) {
                None
            } else {
                match route.turn_id() {
                    Some(turn_id) => Some(turn_id),
                    None => {
                        tokio::select! {
                            _ = route.turn_ready.notified() => route.turn_id(),
                            _ = tokio::time::sleep(Duration::from_secs(30)) => None,
                        }
                    }
                }
            };
            if let Some(session) = session.upgrade() {
                if let Some(turn_id) = turn_id {
                    let _ = session
                        .request(
                            "turn/interrupt",
                            json!({ "threadId": thread_id, "turnId": turn_id }),
                        )
                        .await;
                }
                session.remove_route(&thread_id);
                session.delete_thread(&thread_id).await;
            }
        });
    }
}

async fn read_stdout<R>(session: Weak<AppServerSession>, output: R)
where
    R: AsyncRead + Unpin,
{
    let mut lines = BufReader::new(output).lines();
    loop {
        match lines.next_line().await {
            Ok(Some(line)) => {
                debug!(target: "codex_stdout", "{line}");
                let Ok(message) = serde_json::from_str(&line) else {
                    warn!("Ignoring malformed Codex app-server JSONL");
                    continue;
                };
                let Some(session) = session.upgrade() else {
                    break;
                };
                session.handle_message(message);
            }
            Ok(None) => {
                if let Some(session) = session.upgrade() {
                    session.fail("Codex app-server stdout closed".to_string());
                }
                break;
            }
            Err(error) => {
                if let Some(session) = session.upgrade() {
                    session.fail(format!("Codex app-server stdout failed: {error}"));
                }
                break;
            }
        }
    }
}

fn thread_start_params(spec: TurnSpec<'_>) -> Value {
    json!({
        "model": spec.model,
        "cwd": spec.cwd.to_string_lossy(),
        "approvalPolicy": "never",
        "sandbox": "read-only",
        // Persisted threads can be deleted when the context resets.
        "ephemeral": false,
        "serviceName": CLIENT_NAME,
        // Replaces Codex's coding-agent instructions; the NPC never codes.
        "baseInstructions": spec.instructions,
        // The prompt carries everything an NPC needs; the read-only sandbox still
        // reads the whole disk, so take away the tools that read files or the web.
        "config": {
            "features": {
                "shell_tool": false,
                "unified_exec": false,
                "view_image": false,
                "image_generation": false,
                "goals": false,
                "apps": false,
                "plugins": false,
                "sleep_tool": false,
                "multi_agent": false,
                "browser_use": false,
                "computer_use": false,
                "code_mode_host": false
            },
            "web_search": "disabled"
        }
    })
}

fn turn_start_params(spec: TurnSpec<'_>, thread_id: &str, prompt: &str) -> Value {
    json!({
        "threadId": thread_id,
        "input": [{ "type": "text", "text": prompt }],
        "model": spec.model,
        "effort": spec.config.reasoning_effort,
        "approvalPolicy": "never"
    })
}

fn usage_summary(usage: &Value) -> String {
    let count = |key: &str| usage.get(key).and_then(Value::as_i64).unwrap_or(0);
    format!(
        "input={} cached={} output={} reasoning={}",
        count("inputTokens"),
        count("cachedInputTokens"),
        count("outputTokens"),
        count("reasoningOutputTokens")
    )
}

fn required_string(value: &Value, pointer: &str, method: &str) -> anyhow::Result<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("Codex app-server {method} returned no {pointer}"))
}

fn capture_turn_messages(value: &Value, last_text: &mut String) {
    let Some(items) = value.pointer("/turn/items").and_then(Value::as_array) else {
        return;
    };
    for item in items {
        capture_agent_message(item, last_text);
    }
}

fn capture_agent_message(item: &Value, last_text: &mut String) {
    if item.get("type").and_then(Value::as_str) == Some("agentMessage") {
        if let Some(text) = item.get("text").and_then(Value::as_str) {
            *last_text = text.to_string();
        }
    }
}

/// NPC turns should only answer in text, so any other item is logged; journald
/// drops messages over 4 KB, hence the cap.
fn unexpected_item(item: &Value) -> Option<String> {
    const MAX_BYTES: usize = 3000;
    let kind = item
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown");
    if matches!(kind, "agentMessage" | "userMessage" | "reasoning") {
        return None;
    }
    let mut body = item.to_string();
    if body.len() > MAX_BYTES {
        body.truncate(body.floor_char_boundary(MAX_BYTES));
        body.push('…');
    }
    Some(format!("type={kind} {body}"))
}

fn completed_turn(
    status: &str,
    last_text: String,
    error: Option<String>,
    kind: Option<String>,
) -> anyhow::Result<String> {
    if status != "completed" {
        return Err(TurnFailed {
            status: status.to_string(),
            kind,
            message: error.unwrap_or_else(|| "no error detail".to_string()),
        }
        .into());
    }
    let response = last_text.trim().to_string();
    if response.is_empty() {
        return Err(anyhow::anyhow!("Codex produced no agentMessage"));
    }
    Ok(response)
}

fn rpc_error(error: &Value) -> String {
    error
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| error.to_string())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub struct CodexInvoker {
    config: CodexConfig,
    system_prompt: String,
    run_dir: RunDir,
    app_server: CodexAppServer,
    label: String,
}

impl CodexInvoker {
    pub fn new(
        config: &CodexConfig,
        system_prompt: String,
        app_server: CodexAppServer,
        label: &str,
    ) -> anyhow::Result<Self> {
        info!(
            "Codex invoker ready (model={}, effort={}, fallback={})",
            config.model,
            config.reasoning_effort,
            config.fallback().unwrap_or("off")
        );
        Ok(Self {
            config: config.clone(),
            system_prompt,
            run_dir: RunDir::create()?,
            app_server,
            label: label.to_string(),
        })
    }
}

#[cfg(windows)]
fn codex_command() -> Command {
    use std::path::PathBuf;
    use std::sync::OnceLock;

    static PROGRAM: OnceLock<(PathBuf, Option<PathBuf>)> = OnceLock::new();

    let (program, entrypoint) = PROGRAM.get_or_init(|| {
        let path = std::env::var_os("PATH").unwrap_or_default();

        if let Some(executable) = std::env::split_paths(&path)
            .map(|directory| directory.join("codex.exe"))
            .find(|candidate| candidate.is_file())
        {
            return (executable, None);
        }

        for directory in std::env::split_paths(&path) {
            let entrypoint = directory.join("node_modules/@openai/codex/bin/codex.js");
            if !entrypoint.is_file() {
                continue;
            }
            let bundled_node = directory.join("node.exe");
            let node = if bundled_node.is_file() {
                bundled_node
            } else {
                PathBuf::from("node.exe")
            };
            return (node, Some(entrypoint));
        }

        (PathBuf::from("codex.exe"), None)
    });

    let mut command = Command::new(program);
    if let Some(entrypoint) = entrypoint {
        command.arg(entrypoint);
    }
    command
}

#[cfg(not(windows))]
fn codex_command() -> Command {
    Command::new("codex")
}

#[async_trait]
impl LlmBackend for CodexInvoker {
    async fn send_message(&self, content: &str) -> anyhow::Result<String> {
        self.send_prompt(&crate::driver::LlmPrompt::plain(content))
            .await
    }

    async fn send_prompt(&self, content: &crate::driver::LlmPrompt) -> anyhow::Result<String> {
        debug!(">>> TO CODEX ({} bytes):\n{}", content.len(), content);
        let response = self
            .app_server
            .send_turn(
                &self.config,
                self.run_dir.path(),
                &self.label,
                &self.system_prompt,
                content,
            )
            .await?;
        debug!("<<< FROM CODEX ({} bytes):\n{}", response.len(), response);
        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{duplex, split};

    fn test_session(stream: tokio::io::DuplexStream) -> Arc<AppServerSession> {
        let (output, input) = split(stream);
        let session = Arc::new(AppServerSession {
            input: AsyncMutex::new(Box::new(input)),
            pending: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
            idle: Mutex::new(HashMap::new()),
            rate_limits: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
            dead: AtomicBool::new(false),
            process: Mutex::new(None),
            _run_dir: None,
        });
        tokio::spawn(read_stdout(Arc::downgrade(&session), output));
        session
    }

    #[test]
    fn usage_summary_reads_the_last_turn_breakdown() {
        let usage = json!({
            "inputTokens": 11641,
            "cachedInputTokens": 5632,
            "outputTokens": 93,
            "reasoningOutputTokens": 43,
            "totalTokens": 11734
        });
        assert_eq!(
            usage_summary(&usage),
            "input=11641 cached=5632 output=93 reasoning=43"
        );
    }

    fn spec(config: &CodexConfig) -> TurnSpec<'_> {
        TurnSpec {
            config,
            model: &config.model,
            cwd: std::path::Path::new("/tmp"),
            label: "npc_test",
            instructions: "system",
        }
    }

    type Requests = tokio::io::Lines<BufReader<tokio::io::ReadHalf<tokio::io::DuplexStream>>>;
    type Output = tokio::io::WriteHalf<tokio::io::DuplexStream>;

    async fn read_request(lines: &mut Requests) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(1), lines.next_line())
            .await
            .unwrap();
        serde_json::from_str(&line.unwrap().unwrap()).unwrap()
    }

    async fn expect_delete(requests: &mut Requests, output: &mut Output, thread_id: &str) {
        let delete = read_request(requests).await;
        assert_eq!(delete["method"], "thread/delete");
        assert_eq!(delete["params"]["threadId"], thread_id);
        write_message(output, json!({ "id": delete["id"].clone(), "result": {} })).await;
    }

    async fn write_message(output: &mut Output, message: Value) {
        output
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    #[test]
    fn unexpected_item_reports_only_non_message_items() {
        for kind in ["agentMessage", "userMessage", "reasoning"] {
            assert_eq!(unexpected_item(&json!({ "type": kind, "text": "x" })), None);
        }
        let command = json!({ "type": "commandExecution", "command": "cat /etc/hostname" });
        let summary = unexpected_item(&command).unwrap();
        assert!(summary.starts_with("type=commandExecution "));
        assert!(summary.contains("cat /etc/hostname"));

        let long = json!({ "type": "commandExecution", "aggregatedOutput": "가".repeat(3000) });
        let summary = unexpected_item(&long).unwrap();
        assert!(summary.len() < 3100);
        assert!(summary.ends_with('…'));
    }

    fn game_prompt(state: &str, recent: &str, fresh: &str) -> LlmPrompt {
        LlmPrompt {
            text: format!("{state}{recent}{fresh}"),
            sections: Some(crate::driver::PromptSections {
                world_end: state.len(),
                memory_end: state.len(),
                context_end: state.len(),
                fresh_start: state.len() + recent.len(),
                suppressed_facilities: String::new(),
            }),
        }
    }

    #[test]
    fn large_world_changes_refresh_only_the_world() {
        let thread = IdleThread {
            id: "npc".into(),
            model: "model".into(),
            turns: 1,
            world: "old location and many departed players".into(),
            memory: "kept note\nold note\n".into(),
            context: "routine".into(),
        };
        let mut prompt = game_prompt("town\n", "kept note\nnew note\nroutineold chat", "new chat");
        let parts = prompt.sections.as_mut().unwrap();
        parts.memory_end = parts.world_end + "kept note\nnew note\n".len();
        parts.context_end = parts.memory_end + "routine".len();
        parts.suppressed_facilities = "Mailbox at home\n".into();
        assert_eq!(thread.next_input(&prompt), "town\nMailbox at home\n=== MEMORY CHANGES (- remove, + add) ===\n- old note\n+ new note\nnew chat");
    }

    #[tokio::test]
    async fn retains_successful_turns_and_sends_only_changes() {
        let (client, server) = duplex(64 * 1024);
        let session = test_session(client);
        let (server_input, mut server_output) = split(server);
        let mut requests = BufReader::new(server_input).lines();

        let fake_server = tokio::spawn(async move {
            let thread = read_request(&mut requests).await;
            assert_eq!(thread["method"], "thread/start");
            assert_eq!(thread["params"]["ephemeral"], false);
            assert_eq!(thread["params"]["sandbox"], "read-only");
            assert_eq!(thread["params"]["approvalPolicy"], "never");
            for feature in [
                "shell_tool",
                "sleep_tool",
                "multi_agent",
                "browser_use",
                "computer_use",
                "code_mode_host",
            ] {
                assert_eq!(thread["params"]["config"]["features"][feature], false);
            }
            assert_eq!(thread["params"]["config"]["web_search"], "disabled");
            assert_eq!(thread["params"]["baseInstructions"], "system");
            write_message(
                &mut server_output,
                json!({
                    "id": thread["id"].clone(),
                    "result": { "thread": { "id": "thread-1" } }
                }),
            )
            .await;

            let turn = read_request(&mut requests).await;
            assert_eq!(turn["method"], "turn/start");
            assert_eq!(turn["params"]["threadId"], "thread-1");
            assert_eq!(turn["params"]["effort"], "medium");
            assert_eq!(turn["params"]["input"][0]["text"], "event");
            write_message(
                &mut server_output,
                json!({
                    "id": turn["id"].clone(),
                    "result": {
                        "turn": { "id": "turn-1", "status": "inProgress", "items": [] }
                    }
                }),
            )
            .await;
            write_message(
                &mut server_output,
                json!({
                    "method": "item/completed",
                    "params": {
                        "threadId": "thread-1",
                        "turnId": "turn-1",
                        "item": { "id": "item-1", "type": "agentMessage", "text": r#"{"actions":[]}"# }
                    }
                }),
            )
            .await;
            write_message(
                &mut server_output,
                json!({
                    "method": "turn/completed",
                    "params": {
                        "threadId": "thread-1",
                        "turn": { "id": "turn-1", "status": "completed", "items": [] }
                    }
                }),
            )
            .await;

            let next = read_request(&mut requests).await;
            assert_eq!(next["method"], "turn/start");
            assert_eq!(next["params"]["threadId"], "thread-1");
            assert_eq!(next["params"]["input"][0]["text"], "new chat");
            write_message(
                &mut server_output,
                json!({"id":next["id"],"result":{"turn":{"id":"turn-2"}}}),
            )
            .await;
            answer(
                &mut server_output,
                "thread-1",
                "turn-2",
                r#"{"actions":[]}"#,
            )
            .await;
        });

        let config = CodexConfig::default();
        session
            .run_turn(spec(&config), &game_prompt("event", "", ""), None)
            .await
            .unwrap();
        session
            .run_turn(
                spec(&config),
                &game_prompt("event", "old chat", "new chat"),
                None,
            )
            .await
            .unwrap();
        fake_server.await.unwrap();
        let idle = lock(&session.idle);
        let parked = &idle[&spec(&config).thread_key()];
        assert_eq!((parked.id.as_str(), parked.turns), ("thread-1", 2));
    }

    #[tokio::test]
    async fn context_limits_and_invalid_replies_delete_the_thread() {
        let config = CodexConfig::default();
        let valid = r#"{"actions":[]}"#;
        check_reset(config.context_turns - 1, 100, valid).await;
        check_reset(1, config.context_tokens, valid).await;
        check_reset(1, 100, "malformed").await;
    }

    async fn check_reset(turns: u32, tokens: u64, reply: &'static str) {
        let (client, server) = duplex(16 * 1024);
        let session = test_session(client);
        let (server_input, mut server_output) = split(server);
        let mut requests = BufReader::new(server_input).lines();
        let config = CodexConfig::default();
        lock(&session.idle).insert(
            spec(&config).thread_key(),
            IdleThread {
                id: "thread-old".to_string(),
                turns,
                model: config.model.clone(),
                world: String::new(),
                memory: String::new(),
                context: String::new(),
            },
        );

        let fake_server = tokio::spawn(async move {
            let turn = read_request(&mut requests).await;
            assert_eq!(turn["method"], "turn/start");
            assert_eq!(turn["params"]["threadId"], "thread-old");
            write_message(
                &mut server_output,
                json!({ "id": turn["id"].clone(), "result": { "turn": { "id": "turn-7" } } }),
            )
            .await;
            write_message(&mut server_output, json!({
                "method": "thread/tokenUsage/updated",
                "params": {"threadId": "thread-old", "turnId": "turn-7", "tokenUsage":{"last":{"totalTokens": tokens}}}
            })).await;
            answer(&mut server_output, "thread-old", "turn-7", reply).await;
            expect_delete(&mut requests, &mut server_output, "thread-old").await;
        });

        let response = session
            .run_turn(spec(&config), &game_prompt("event", "", ""), None)
            .await;
        assert_eq!(response.unwrap(), reply);
        fake_server.await.unwrap();
        assert!(lock(&session.idle).is_empty());
    }

    #[test]
    fn a_thread_is_stale_once_its_run_dir_has_no_owner() {
        let live = RunDir::create().unwrap();
        assert!(!RunDir::abandoned(live.path()));
        assert!(!RunDir::abandoned(&std::env::temp_dir()));
        let gone = live.path().to_path_buf();
        drop(live);
        assert!(RunDir::abandoned(&gone));
        if cfg!(unix) {
            let dir = |pid: u32| std::env::temp_dir().join(format!("agent-client-{pid}-0"));
            let (init, dead) = (dir(1), dir(2_000_000_000));
            std::fs::create_dir_all(&init).unwrap();
            std::fs::create_dir_all(&dead).unwrap();
            assert!(!RunDir::abandoned(&init));
            assert!(RunDir::abandoned(&dead));
            std::fs::remove_dir(init).unwrap();
            std::fs::remove_dir(dead).unwrap();
        }
    }

    #[tokio::test]
    async fn failed_turn_start_releases_its_thread() {
        let (client, server) = duplex(16 * 1024);
        let session = test_session(client);
        let (server_input, mut server_output) = split(server);
        let mut requests = BufReader::new(server_input).lines();

        let fake_server = tokio::spawn(async move {
            let thread = read_request(&mut requests).await;
            write_message(
                &mut server_output,
                json!({
                    "id": thread["id"].clone(),
                    "result": { "thread": { "id": "thread-failed" } }
                }),
            )
            .await;

            let turn = read_request(&mut requests).await;
            write_message(
                &mut server_output,
                json!({
                    "id": turn["id"].clone(),
                    "error": { "message": "turn rejected" }
                }),
            )
            .await;

            expect_delete(&mut requests, &mut server_output, "thread-failed").await;
        });

        let config = CodexConfig::default();
        let error = session
            .run_turn(spec(&config), &game_prompt("event", "", ""), None)
            .await
            .unwrap_err();

        assert_eq!(
            error.to_string(),
            "Codex app-server turn/start failed: turn rejected"
        );
        fake_server.await.unwrap();
        assert!(lock(&session.turns).is_empty());
    }

    #[tokio::test]
    async fn dropping_a_turn_interrupts_only_that_turn() {
        let (client, server) = duplex(16 * 1024);
        let session = test_session(client);
        let (server_input, mut server_output) = split(server);
        let mut requests = BufReader::new(server_input).lines();
        let (events, _) = mpsc::unbounded_channel();
        let route = Arc::new(TurnRoute {
            events,
            turn_id: Mutex::new(Some("turn-9".to_string())),
            turn_ready: Notify::new(),
        });
        lock(&session.turns).insert("thread-9".to_string(), Arc::clone(&route));

        drop(TurnGuard {
            session: Arc::clone(&session),
            thread_id: "thread-9".to_string(),
            route,
            release: Release::Interrupt,
        });

        let interrupt = read_request(&mut requests).await;
        assert_eq!(interrupt["method"], "turn/interrupt");
        assert_eq!(interrupt["params"]["threadId"], "thread-9");
        assert_eq!(interrupt["params"]["turnId"], "turn-9");
        write_message(
            &mut server_output,
            json!({ "id": interrupt["id"].clone(), "result": {} }),
        )
        .await;

        expect_delete(&mut requests, &mut server_output, "thread-9").await;
    }

    #[test]
    fn reports_failed_turn_details() {
        let error = completed_turn(
            "failed",
            String::new(),
            Some("rate limited".to_string()),
            None,
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "Codex turn failed: rate limited");
    }

    enum Act {
        Answer(&'static str),
        AnswerAfter(Duration, &'static str),
        Overloaded,
        Fail(&'static str),
        Hang,
    }

    async fn turn_completed(
        output: &mut Output,
        thread: &str,
        turn: &str,
        status: &str,
        error: Value,
    ) {
        write_message(
            output,
            json!({
                "method": "turn/completed",
                "params": {
                    "threadId": thread,
                    "turn": { "id": turn, "status": status, "items": [], "error": error }
                }
            }),
        )
        .await;
    }

    async fn answer(output: &mut Output, thread: &str, turn: &str, text: &str) {
        write_message(
            output,
            json!({
                "method": "item/completed",
                "params": {
                    "threadId": thread,
                    "turnId": turn,
                    "item": { "id": "item", "type": "agentMessage", "text": text }
                }
            }),
        )
        .await;
        turn_completed(output, thread, turn, "completed", Value::Null).await;
    }

    async fn play(act: Act, output: Arc<AsyncMutex<Output>>, thread: String, turn: String) {
        let mut out = output.lock().await;
        match act {
            Act::Answer(text) => answer(&mut out, &thread, &turn, text).await,
            Act::AnswerAfter(delay, text) => {
                drop(out);
                tokio::spawn(async move {
                    tokio::time::sleep(delay).await;
                    answer(&mut *output.lock().await, &thread, &turn, text).await;
                });
            }
            Act::Overloaded => {
                let error = json!({
                    "message": "Selected model is at capacity. Please try a different model.",
                    "codexErrorInfo": "serverOverloaded"
                });
                let notice = json!({
                    "method": "error",
                    "params": { "threadId": thread, "turnId": turn, "willRetry": true, "error": error }
                });
                write_message(&mut out, notice).await;
            }
            Act::Fail(kind) => {
                let error =
                    json!({ "message": format!("{kind} from the fake"), "codexErrorInfo": kind });
                turn_completed(&mut out, &thread, &turn, "failed", error).await;
            }
            Act::Hang => {}
        }
    }

    /// A session whose app-server plays each model's acts in turn order (then
    /// hangs), reporting every request it reads.
    fn scripted(
        script: Vec<(&'static str, Vec<Act>)>,
    ) -> (Arc<AppServerSession>, mpsc::UnboundedReceiver<Value>) {
        let (client, server) = duplex(64 * 1024);
        let (seen_tx, seen) = mpsc::unbounded_channel();
        let mut script: HashMap<String, std::collections::VecDeque<Act>> = script
            .into_iter()
            .map(|(model, acts)| (model.to_string(), acts.into()))
            .collect();
        let (input, output) = split(server);
        let output = Arc::new(AsyncMutex::new(output));
        tokio::spawn(async move {
            let mut requests = BufReader::new(input).lines();
            let mut models = HashMap::new();
            let mut threads = 0;
            while let Ok(Some(line)) = requests.next_line().await {
                let request: Value = serde_json::from_str(&line).unwrap();
                let _ = seen_tx.send(request.clone());
                let id = request["id"].clone();
                let params = &request["params"];
                let reply = match request["method"].as_str().unwrap_or_default() {
                    "thread/start" => {
                        threads += 1;
                        let thread = format!("thread-{threads}");
                        models.insert(
                            thread.clone(),
                            params["model"].as_str().unwrap().to_string(),
                        );
                        json!({ "thread": { "id": thread } })
                    }
                    "turn/start" => {
                        let thread = params["threadId"].as_str().unwrap().to_string();
                        let turn = format!("turn-{thread}");
                        let act = script
                            .get_mut(&models[&thread])
                            .and_then(|acts| acts.pop_front())
                            .unwrap_or(Act::Hang);
                        let reply =
                            json!({ "turn": { "id": turn, "status": "inProgress", "items": [] } });
                        write_message(
                            &mut *output.lock().await,
                            json!({ "id": id, "result": reply }),
                        )
                        .await;
                        play(act, Arc::clone(&output), thread, turn).await;
                        continue;
                    }
                    _ => json!({}),
                };
                write_message(
                    &mut *output.lock().await,
                    json!({ "id": id, "result": reply }),
                )
                .await;
            }
        });
        (test_session(client), seen)
    }

    /// Models of every turn started so far, in order.
    fn started_models(seen: &mut mpsc::UnboundedReceiver<Value>) -> Vec<String> {
        std::iter::from_fn(|| seen.try_recv().ok())
            .filter(|request| request["method"] == "turn/start")
            .map(|request| request["params"]["model"].as_str().unwrap().to_string())
            .collect()
    }

    const PRIMARY: &str = "gpt-6-luna";
    const FALLBACK: &str = "gpt-5.6-luna";

    async fn send(
        session: &Arc<AppServerSession>,
        window: &FallbackWindow,
        config: &CodexConfig,
    ) -> anyhow::Result<String> {
        send_with_fallback(session, window, spec(config), &LlmPrompt::plain("event")).await
    }

    #[tokio::test(start_paused = true)]
    async fn an_overload_notice_hands_the_turn_to_the_fallback() {
        let (session, mut seen) = scripted(vec![
            (PRIMARY, vec![Act::Overloaded]),
            (FALLBACK, vec![Act::Answer("from six")]),
        ]);
        let window = FallbackWindow::default();
        let config = CodexConfig::default();
        let started = Instant::now();

        assert_eq!(send(&session, &window, &config).await.unwrap(), "from six");
        assert!(started.elapsed() < Duration::from_secs(config.fallback_after_secs));
        assert_eq!(window.state(), Window::Open);

        let mut fallback_effort = None;
        let interrupted = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                let request = seen.recv().await.unwrap();
                if request["method"] == "turn/start" && request["params"]["model"] == FALLBACK {
                    fallback_effort = Some(request["params"]["effort"].clone());
                }
                if request["method"] == "turn/interrupt" {
                    return request["params"]["threadId"].clone();
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(interrupted, "thread-1");
        assert_eq!(fallback_effort, Some(json!("medium")));
    }

    #[tokio::test(start_paused = true)]
    async fn a_silent_primary_races_the_fallback_after_the_deadline() {
        let (session, _seen) = scripted(vec![
            (PRIMARY, vec![Act::Hang]),
            (FALLBACK, vec![Act::Answer("rescued")]),
        ]);
        let started = Instant::now();

        let config = CodexConfig::default();
        let answer = send(&session, &FallbackWindow::default(), &config).await;

        assert_eq!(answer.unwrap(), "rescued");
        assert!(started.elapsed() >= Duration::from_secs(config.fallback_after_secs));
    }

    #[tokio::test(start_paused = true)]
    async fn the_window_closes_only_after_consecutive_probes_succeed() {
        let (session, mut seen) = scripted(vec![
            (
                PRIMARY,
                vec![
                    Act::Hang,
                    Act::AnswerAfter(Duration::from_secs(1), "probe 1"),
                    Act::AnswerAfter(Duration::from_secs(1), "probe 2"),
                    Act::AnswerAfter(Duration::from_secs(1), "probe 3"),
                ],
            ),
            (
                FALLBACK,
                vec![
                    Act::Answer("one"),
                    Act::Answer("two"),
                    Act::Answer("held 1"),
                    Act::Answer("held 2"),
                ],
            ),
        ]);
        let window = FallbackWindow::default();
        let config = CodexConfig::default();

        assert_eq!(send(&session, &window, &config).await.unwrap(), "one");
        assert_eq!(send(&session, &window, &config).await.unwrap(), "two");
        tokio::time::advance(Duration::from_secs(config.fallback_cooldown_secs)).await;
        assert_eq!(window.state(), Window::Expired);

        for (probe_reply, held_reply) in [("probe 1", "held 1"), ("probe 2", "held 2")] {
            let (probe, held) = tokio::join!(
                send(&session, &window, &config),
                send(&session, &window, &config)
            );
            assert_eq!(probe.unwrap(), probe_reply);
            assert_eq!(held.unwrap(), held_reply);
            assert_eq!(window.state(), Window::Expired);
        }

        assert_eq!(send(&session, &window, &config).await.unwrap(), "probe 3");
        assert_eq!(window.state(), Window::Closed);
        let started = started_models(&mut seen);
        assert_eq!(started.iter().filter(|m| m.as_str() == PRIMARY).count(), 4);
        assert_eq!(started.iter().filter(|m| m.as_str() == FALLBACK).count(), 4);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_probe_resets_progress_and_backs_off_cooldown() {
        let (session, _seen) = scripted(vec![
            (
                PRIMARY,
                vec![
                    Act::Hang,
                    Act::Answer("probe 1"),
                    Act::Hang,
                    Act::Hang,
                    Act::Hang,
                ],
            ),
            (
                FALLBACK,
                vec![
                    Act::Answer("fb 1"),
                    Act::Answer("fb 2"),
                    Act::Answer("fb 3"),
                    Act::Answer("fb 4"),
                ],
            ),
        ]);
        let window = FallbackWindow::default();
        let config = CodexConfig::default();
        let base = Duration::from_secs(config.fallback_cooldown_secs);

        assert_eq!(send(&session, &window, &config).await.unwrap(), "fb 1");
        tokio::time::advance(base).await;
        assert_eq!(window.state(), Window::Expired);

        assert_eq!(send(&session, &window, &config).await.unwrap(), "probe 1");
        assert_eq!(send(&session, &window, &config).await.unwrap(), "fb 2");
        tokio::time::advance(base).await;
        assert_eq!(window.state(), Window::Open);
        tokio::time::advance(base).await;
        assert_eq!(window.state(), Window::Expired);

        assert_eq!(send(&session, &window, &config).await.unwrap(), "fb 3");
        tokio::time::advance(base * 2).await;
        assert_eq!(window.state(), Window::Open);
        tokio::time::advance(base).await;
        assert_eq!(window.state(), Window::Expired);

        assert_eq!(send(&session, &window, &config).await.unwrap(), "fb 4");
        tokio::time::advance(base * 3).await;
        assert_eq!(window.state(), Window::Expired);
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_initial_failures_do_not_double_bump_cooldown_and_healthy_period_resets() {
        let window = FallbackWindow::default();
        let base = Duration::from_secs(600);
        let probe = Duration::from_secs(30);
        let close_via_probes = |w: &FallbackWindow| {
            for succeeded in 1..RECOVERY_PROBES_REQUIRED {
                assert_eq!(w.route(probe), Window::Expired);
                assert_eq!(
                    w.record_probe_success(),
                    Some(ProbeOutcome::Confirming(succeeded))
                );
            }
            assert_eq!(w.route(probe), Window::Expired);
            assert_eq!(w.record_probe_success(), Some(ProbeOutcome::Closed));
        };

        assert_eq!(window.open(base, Window::Closed), base);
        assert_eq!(window.open(base, Window::Closed), base);

        tokio::time::advance(base).await;
        close_via_probes(&window);
        assert_eq!(window.record_probe_success(), None);
        assert_eq!(window.state(), Window::Closed);
        assert_eq!(window.open(base, Window::Closed), base * 2);

        tokio::time::advance(base * 2).await;
        close_via_probes(&window);
        tokio::time::advance(base).await;
        assert_eq!(window.open(base, Window::Closed), base);
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_pinned_fallback_races_the_primary_and_closes_the_window() {
        let (session, mut seen) = scripted(vec![
            (PRIMARY, vec![Act::Answer("primary quick")]),
            (
                FALLBACK,
                vec![Act::AnswerAfter(Duration::from_secs(60), "late")],
            ),
        ]);
        let window = FallbackWindow::default();
        let config = CodexConfig::default();
        window.open(
            Duration::from_secs(config.fallback_cooldown_secs),
            Window::Closed,
        );
        let started = Instant::now();

        assert_eq!(
            send(&session, &window, &config).await.unwrap(),
            "primary quick"
        );
        assert!(started.elapsed() >= Duration::from_secs(config.fallback_after_secs));
        assert_eq!(window.state(), Window::Closed);
        assert_eq!(started_models(&mut seen), [FALLBACK, PRIMARY]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_prompt_pinned_fallback_never_starts_the_primary() {
        let (session, mut seen) = scripted(vec![(FALLBACK, vec![Act::Answer("fast")])]);
        let window = FallbackWindow::default();
        let config = CodexConfig::default();
        window.open(
            Duration::from_secs(config.fallback_cooldown_secs),
            Window::Closed,
        );

        assert_eq!(send(&session, &window, &config).await.unwrap(), "fast");
        assert_eq!(started_models(&mut seen), [FALLBACK]);
        assert_eq!(window.state(), Window::Open);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_fallback_still_waits_for_the_primary() {
        let (session, _seen) = scripted(vec![
            (
                PRIMARY,
                vec![Act::AnswerAfter(Duration::from_secs(45), "slow but here")],
            ),
            (FALLBACK, vec![Act::Fail("badRequest")]),
        ]);
        let window = FallbackWindow::default();

        let answer = send(&session, &window, &CodexConfig::default()).await;

        assert_eq!(answer.unwrap(), "slow but here");
        assert_eq!(window.state(), Window::Closed);
    }

    #[tokio::test]
    async fn an_overloaded_failure_falls_back_but_a_usage_limit_does_not() {
        let (session, mut seen) = scripted(vec![
            (
                PRIMARY,
                vec![
                    Act::Fail("serverOverloaded"),
                    Act::Fail("usageLimitExceeded"),
                ],
            ),
            (FALLBACK, vec![Act::Answer("covered")]),
        ]);
        let config = CodexConfig::default();

        let window = FallbackWindow::default();
        assert_eq!(send(&session, &window, &config).await.unwrap(), "covered");
        let error = send(&session, &FallbackWindow::default(), &config)
            .await
            .unwrap_err();

        let failed = error.downcast_ref::<TurnFailed>().unwrap();
        assert_eq!(failed.kind.as_deref(), Some("usageLimitExceeded"));
        assert_eq!(started_models(&mut seen), [PRIMARY, FALLBACK, PRIMARY]);
    }

    #[tokio::test]
    async fn no_fallback_model_runs_only_the_primary() {
        let (session, mut seen) = scripted(vec![(PRIMARY, vec![Act::Fail("serverOverloaded")])]);
        let config = CodexConfig {
            fallback_model: String::new(),
            ..CodexConfig::default()
        };

        assert!(send(&session, &FallbackWindow::default(), &config)
            .await
            .is_err());
        assert_eq!(started_models(&mut seen), [PRIMARY]);
    }
}
