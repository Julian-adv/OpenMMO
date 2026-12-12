//! Shared priority queue and concurrency limit for NPC LLM calls.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use tokio::time::Instant;

use async_trait::async_trait;
use tokio::sync::{mpsc, oneshot, Notify};
use tracing::{debug, info};

use crate::driver::LlmBackend;
use crate::state::EventUrgency;

pub(crate) const ROUTINE_TTL: Duration = Duration::from_secs(60);
const ROUTINE_LOG_THRESHOLD: Duration = Duration::from_secs(10);

tokio::task_local! {
    /// Queue time reported by the spectator panel.
    static QUEUE_WAIT: Duration;
}

/// Queue wait for the LLM turn running in the current task, if dispatched by
/// the scheduler. `None` when called outside a dispatched turn.
pub fn queue_wait() -> Option<Duration> {
    QUEUE_WAIT.try_with(|d| *d).ok()
}

/// Priority levels for LLM requests (lower number = higher priority).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LlmPriority {
    /// Urgent: combat damage, direct chat, death (process ASAP)
    Urgent = 0,
    /// Routine: ordinary conversation, action feedback, and active-mode polls
    Routine = 1,
    /// Idle: periodic idle poll (lowest priority)
    Idle = 2,
}

impl From<EventUrgency> for LlmPriority {
    fn from(u: EventUrgency) -> Self {
        match u {
            EventUrgency::Urgent => LlmPriority::Urgent,
            EventUrgency::Routine => LlmPriority::Routine,
            EventUrgency::Noise => LlmPriority::Idle,
        }
    }
}

#[derive(Clone)]
pub struct RequestPriority(Arc<PriorityState>);

struct PriorityState {
    level: AtomicU8,
    deadline_changed: OnceLock<Arc<Notify>>,
}

impl RequestPriority {
    pub fn new(priority: LlmPriority) -> Self {
        Self(Arc::new(PriorityState {
            level: AtomicU8::new(priority as u8),
            deadline_changed: OnceLock::new(),
        }))
    }

    pub fn promote(&self, priority: LlmPriority) {
        let previous = self.0.level.fetch_min(priority as u8, Ordering::Relaxed);
        if previous == LlmPriority::Idle as u8 && priority == LlmPriority::Routine {
            if let Some(notify) = self.0.deadline_changed.get() {
                notify.notify_one();
            }
        }
    }

    fn get(&self) -> LlmPriority {
        match self.0.level.load(Ordering::Relaxed) {
            0 => LlmPriority::Urgent,
            1 => LlmPriority::Routine,
            _ => LlmPriority::Idle,
        }
    }
}

struct LlmRequest {
    priority: RequestPriority,
    submitted_at: Instant,
    run: Pin<Box<dyn Future<Output = anyhow::Result<String>> + Send>>,
    expires: bool,
    response_tx: oneshot::Sender<Option<anyhow::Result<String>>>,
    label: String,
}

impl LlmRequest {
    fn deadline(&self) -> Option<Instant> {
        (self.expires && self.priority.get() == LlmPriority::Routine)
            .then(|| self.submitted_at + ROUTINE_TTL)
    }

    fn expire(self) {
        info!(
            "LLM request expired npc={} priority=Routine wait={:.1}s",
            self.label,
            self.submitted_at.elapsed().as_secs_f64()
        );
        let _ = self.response_tx.send(None);
    }

    fn dispatch_key(&self) -> (LlmPriority, Instant) {
        (self.priority.get(), self.submitted_at)
    }
}

/// Limits execution time; queue waiting is measured separately.
pub struct TimeoutBackend {
    inner: Arc<dyn LlmBackend>,
    timeout: Duration,
}

impl TimeoutBackend {
    /// `Duration::ZERO` leaves the backend unwrapped — an escape hatch for
    /// stepping through a backend under a debugger.
    pub fn wrap(inner: Arc<dyn LlmBackend>, timeout: Duration) -> Arc<dyn LlmBackend> {
        if timeout.is_zero() {
            return inner;
        }
        Arc::new(Self { inner, timeout })
    }
}

#[async_trait]
impl LlmBackend for TimeoutBackend {
    async fn send_message(&self, content: &str) -> anyhow::Result<String> {
        self.send_prompt(&crate::driver::LlmPrompt::plain(content))
            .await
    }

    async fn send_prompt(&self, content: &crate::driver::LlmPrompt) -> anyhow::Result<String> {
        tokio::time::timeout(self.timeout, self.inner.send_prompt(content))
            .await
            .map_err(|_| anyhow::anyhow!("LLM call timed out after {}s", self.timeout.as_secs()))?
    }
}

/// Handle for submitting LLM requests to the scheduler.
#[derive(Clone)]
pub struct LlmScheduler {
    request_tx: mpsc::UnboundedSender<LlmRequest>,
    deadline_changed: Arc<Notify>,
    request_timeout: Duration,
}

impl LlmScheduler {
    /// Start the shared scheduler with a per-call backend timeout.
    pub fn new(max_concurrent: usize, request_timeout: Duration) -> Self {
        let (request_tx, request_rx) = mpsc::unbounded_channel();
        let deadline_changed = Arc::new(Notify::new());
        tokio::spawn(scheduler_loop(
            request_rx,
            max_concurrent,
            deadline_changed.clone(),
        ));
        info!(
            "LLM scheduler started (max_concurrent={}, request_timeout={}s)",
            max_concurrent,
            request_timeout.as_secs()
        );
        Self {
            request_tx,
            deadline_changed,
            request_timeout,
        }
    }

    pub fn request_timeout(&self) -> Duration {
        self.request_timeout
    }

    /// Queue an LLM request and wait for its response.
    pub async fn submit(
        &self,
        label: &str,
        priority: LlmPriority,
        prompt: String,
        invoker: Arc<dyn LlmBackend>,
    ) -> anyhow::Result<String> {
        self.enqueue(label, RequestPriority::new(priority), false, async move {
            invoker.send_message(&prompt).await
        })
        .await
        .expect("fixed prompts do not expire")
    }

    /// A queued routine turn can expire before the prompt is built.
    pub async fn submit_deferred<F>(
        &self,
        label: &str,
        priority: RequestPriority,
        run: F,
    ) -> Option<anyhow::Result<String>>
    where
        F: Future<Output = anyhow::Result<String>> + Send + 'static,
    {
        if priority.get() == LlmPriority::Idle {
            priority
                .0
                .deadline_changed
                .get_or_init(|| self.deadline_changed.clone());
        }
        self.enqueue(label, priority, true, run).await
    }

    async fn enqueue<F>(
        &self,
        label: &str,
        priority: RequestPriority,
        expires: bool,
        run: F,
    ) -> Option<anyhow::Result<String>>
    where
        F: Future<Output = anyhow::Result<String>> + Send + 'static,
    {
        let (response_tx, response_rx) = oneshot::channel();
        info!(
            "LLM request queued npc={label} priority={:?}",
            priority.get()
        );
        if self
            .request_tx
            .send(LlmRequest {
                expires,
                priority,
                submitted_at: Instant::now(),
                run: Box::pin(run),
                response_tx,
                label: label.to_string(),
            })
            .is_err()
        {
            return Some(Err(anyhow::anyhow!("LLM scheduler shut down")));
        }
        response_rx
            .await
            .unwrap_or_else(|_| Some(Err(anyhow::anyhow!("LLM scheduler dropped request"))))
    }
}

async fn scheduler_loop(
    mut request_rx: mpsc::UnboundedReceiver<LlmRequest>,
    max_concurrent: usize,
    deadline_changed: Arc<Notify>,
) {
    let mut queue: Vec<LlmRequest> = Vec::new();
    let mut in_flight: usize = 0;
    let (done_tx, mut done_rx) = mpsc::unbounded_channel::<()>();

    loop {
        while in_flight < max_concurrent {
            // Include requests already buffered when the slot opened.
            for _ in 0..request_rx.len() {
                let Ok(request) = request_rx.try_recv() else {
                    break;
                };
                queue.push(request);
            }
            let next = queue
                .iter()
                .enumerate()
                .map(|(i, r)| (i, r.dispatch_key()))
                .min_by_key(|(_, key)| *key);
            if let Some((index, (priority, _))) = next {
                let req = queue.remove(index);
                // Skip requests whose receiver has been dropped (NPC disconnected)
                if req.response_tx.is_closed() {
                    debug!("[Scheduler] Skipping orphaned request for '{}'", req.label);
                    continue;
                }
                if req
                    .deadline()
                    .is_some_and(|deadline| deadline <= Instant::now())
                {
                    req.expire();
                    continue;
                }
                in_flight += 1;
                debug!(
                    "[Scheduler] Dispatching {:?} request for '{}' ({} in flight, {} queued)",
                    priority,
                    req.label,
                    in_flight,
                    queue.len()
                );
                let done_tx = done_tx.clone();
                let waited = req.submitted_at.elapsed();
                info!(
                    "LLM request dispatched npc={} priority={:?} wait={:.1}s routine_overdue={}",
                    req.label,
                    priority,
                    waited.as_secs_f64(),
                    priority == LlmPriority::Routine && waited >= ROUTINE_LOG_THRESHOLD
                );
                tokio::spawn(QUEUE_WAIT.scope(waited, async move {
                    let result = req.run.await;
                    let _ = req.response_tx.send(Some(result));
                    let _ = done_tx.send(());
                }));
            } else {
                break;
            }
        }

        let deadline = queue.iter().filter_map(LlmRequest::deadline).min();
        tokio::select! {
          _ = async { tokio::time::sleep_until(deadline.unwrap()).await }, if deadline.is_some() => {
            let now = Instant::now();
            for req in queue.extract_if(.., |r| r.deadline().is_some_and(|d| d <= now)) {
                req.expire();
            }
          }
          _ = deadline_changed.notified() => {}
          recv = request_rx.recv() => {
            match recv {
              Some(req) => {
                debug!(
                  "[Scheduler] Queued {:?} request for '{}' ({} in flight, {} queued)",
                  req.priority.get(), req.label, in_flight, queue.len() + 1
                );
                queue.push(req);
              }
              None => {
                // All senders dropped — scheduler shutting down
                debug!("[Scheduler] All senders dropped, shutting down");
                return;
              }
            }
          }
          Some(()) = done_rx.recv() => {
            in_flight = in_flight.saturating_sub(1);
            debug!("[Scheduler] Request completed ({} in flight, {} queued)", in_flight, queue.len());
          }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn queued_request(
        priority: LlmPriority,
        submitted_at: Instant,
    ) -> (
        LlmRequest,
        oneshot::Receiver<Option<anyhow::Result<String>>>,
    ) {
        let (response_tx, response_rx) = oneshot::channel();
        (
            LlmRequest {
                priority: RequestPriority::new(priority),
                submitted_at,
                expires: true,
                run: Box::pin(async { Ok(String::new()) }),
                response_tx,
                label: "test".into(),
            },
            response_rx,
        )
    }

    #[test]
    fn urgent_always_precedes_routine_regardless_of_wait() {
        let now = Instant::now();
        let (urgent, _urgent_rx) = queued_request(LlmPriority::Urgent, now);
        for age in [0, 10, 20, 3600] {
            let (routine, _rx) =
                queued_request(LlmPriority::Routine, now - Duration::from_secs(age));
            assert!(urgent.dispatch_key() < routine.dispatch_key());
        }
    }

    #[test]
    fn idle_promotion_preserves_wait_time_for_routine_scheduling() {
        let submitted_at = Instant::now();
        let now = submitted_at + Duration::from_secs(3600);
        let (request, _rx) = queued_request(LlmPriority::Idle, submitted_at);
        let (routine, _routine_rx) = queued_request(LlmPriority::Routine, now);
        assert!(routine.dispatch_key() < request.dispatch_key());
        request.priority.promote(LlmPriority::Routine);
        assert!(request.dispatch_key() < routine.dispatch_key());
    }

    async fn block_slot(
        scheduler: &LlmScheduler,
    ) -> (
        oneshot::Sender<()>,
        tokio::task::JoinHandle<Option<anyhow::Result<String>>>,
    ) {
        let (started_tx, started_rx) = oneshot::channel();
        let (release_tx, release_rx) = oneshot::channel();
        let blocker = {
            let scheduler = scheduler.clone();
            tokio::spawn(async move {
                scheduler
                    .submit_deferred(
                        "blocker",
                        RequestPriority::new(LlmPriority::Urgent),
                        async {
                            started_tx.send(()).unwrap();
                            release_rx.await.unwrap();
                            Ok(String::new())
                        },
                    )
                    .await
            })
        };
        started_rx.await.unwrap();
        (release_tx, blocker)
    }

    #[tokio::test(start_paused = true)]
    async fn routine_expires_while_all_slots_remain_busy() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        let (release, blocker) = block_slot(&scheduler).await;
        let pending = scheduler.submit_deferred(
            "expired",
            RequestPriority::new(LlmPriority::Routine),
            async { panic!("expired request ran") },
        );
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        tokio::task::yield_now().await;
        tokio::time::advance(ROUTINE_TTL - Duration::from_millis(1)).await;
        assert!(futures_util::poll!(&mut pending).is_pending());
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(tokio::time::timeout(Duration::from_millis(5), pending)
            .await
            .unwrap()
            .is_none());
        assert!(!blocker.is_finished());
        release.send(()).unwrap();
        blocker.await.unwrap().unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn idle_promoted_to_routine_expires_even_without_a_free_slot() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        let (release, blocker) = block_slot(&scheduler).await;
        let priority = RequestPriority::new(LlmPriority::Idle);
        let pending = scheduler.submit_deferred("idle", priority.clone(), async {
            panic!("expired request ran")
        });
        tokio::pin!(pending);
        assert!(futures_util::poll!(&mut pending).is_pending());
        tokio::task::yield_now().await;
        tokio::time::advance(ROUTINE_TTL).await;
        assert!(futures_util::poll!(&mut pending).is_pending());
        priority.promote(LlmPriority::Routine);
        assert!(tokio::time::timeout(Duration::from_millis(5), pending)
            .await
            .unwrap()
            .is_none());
        release.send(()).unwrap();
        blocker.await.unwrap().unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn urgent_promotion_prevents_scheduled_expiry() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        let (release, blocker) = block_slot(&scheduler).await;
        let (request, response) = queued_request(LlmPriority::Routine, Instant::now());
        let priority = request.priority.clone();
        scheduler.request_tx.send(request).unwrap();
        tokio::task::yield_now().await;
        tokio::time::advance(Duration::from_secs(59)).await;
        priority.promote(LlmPriority::Urgent);
        tokio::time::advance(Duration::from_secs(2)).await;
        release.send(()).unwrap();
        blocker.await.unwrap().unwrap().unwrap();
        response.await.unwrap().unwrap().unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn dispatch_skips_expired_routine_but_keeps_idle() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        for priority in [LlmPriority::Routine, LlmPriority::Idle] {
            let (request, response) = queued_request(priority, Instant::now() - ROUTINE_TTL);
            scheduler.request_tx.send(request).unwrap();
            assert_eq!(
                response.await.unwrap().is_none(),
                priority == LlmPriority::Routine
            );
        }
    }

    #[tokio::test]
    async fn dispatches_buffered_requests_by_priority_then_submission_time() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));

        let now = Instant::now();
        let (order_tx, mut order_rx) = mpsc::unbounded_channel();
        let mut responses = Vec::new();
        for (label, priority, age) in [
            ("idle", LlmPriority::Idle, 3600),
            ("urgent_new", LlmPriority::Urgent, 0),
            ("urgent_old", LlmPriority::Urgent, 60),
            ("routine_newer", LlmPriority::Routine, 11),
            ("routine_oldest", LlmPriority::Routine, 45),
            ("routine_fresh", LlmPriority::Routine, 0),
        ] {
            let (mut request, response) = queued_request(priority, now - Duration::from_secs(age));
            let order_tx = order_tx.clone();
            request.run = Box::pin(async move {
                order_tx.send(label).unwrap();
                Ok(String::new())
            });
            scheduler.request_tx.send(request).unwrap();
            responses.push(response);
        }
        for response in responses {
            response.await.unwrap().unwrap().unwrap();
        }
        let mut order = Vec::new();
        while let Ok(label) = order_rx.try_recv() {
            order.push(label);
        }
        assert_eq!(
            order,
            [
                "urgent_old",
                "urgent_new",
                "routine_oldest",
                "routine_newer",
                "routine_fresh",
                "idle"
            ]
        );
    }

    #[tokio::test]
    async fn queued_work_can_be_promoted_without_losing_its_place() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        let (release_tx, blocker) = block_slot(&scheduler).await;

        let order = Arc::new(std::sync::Mutex::new(Vec::new()));
        let priority = RequestPriority::new(LlmPriority::Routine);
        let routine = scheduler.submit_deferred("routine", priority.clone(), {
            let order = Arc::clone(&order);
            async move {
                order.lock().unwrap().push("routine");
                Ok(String::new())
            }
        });
        tokio::pin!(routine);
        assert!(futures_util::poll!(&mut routine).is_pending());
        let urgent =
            scheduler.submit_deferred("urgent", RequestPriority::new(LlmPriority::Urgent), {
                let order = Arc::clone(&order);
                async move {
                    order.lock().unwrap().push("urgent");
                    Ok(String::new())
                }
            });
        tokio::pin!(urgent);
        assert!(futures_util::poll!(&mut urgent).is_pending());
        tokio::task::yield_now().await;
        assert!(order.lock().unwrap().is_empty());
        priority.promote(LlmPriority::Urgent);
        priority.promote(LlmPriority::Idle);
        assert_eq!(priority.get(), LlmPriority::Urgent);
        release_tx.send(()).unwrap();
        let (routine, urgent) = tokio::join!(routine, urgent);
        routine.unwrap().unwrap();
        urgent.unwrap().unwrap();
        blocker.await.unwrap().unwrap().unwrap();
        assert_eq!(*order.lock().unwrap(), ["routine", "urgent"]);
    }

    #[tokio::test]
    async fn cancelled_queued_work_is_not_executed() {
        let scheduler = LlmScheduler::new(1, Duration::from_secs(120));
        {
            let cancelled = scheduler.submit_deferred(
                "cancelled",
                RequestPriority::new(LlmPriority::Urgent),
                async {
                    panic!("cancelled work must not execute");
                },
            );
            tokio::pin!(cancelled);
            assert!(futures_util::poll!(&mut cancelled).is_pending());
        }
        scheduler
            .submit("next", LlmPriority::Routine, String::new(), probe())
            .await
            .unwrap();
    }

    struct Probe {
        hold: Duration,
        seen: Arc<std::sync::Mutex<Vec<Option<Duration>>>>,
    }

    #[async_trait]
    impl LlmBackend for Probe {
        async fn send_message(&self, _prompt: &str) -> anyhow::Result<String> {
            self.seen.lock().unwrap().push(queue_wait());
            tokio::time::sleep(self.hold).await;
            Ok(String::new())
        }
    }

    /// An idle probe, for tests that need a backend but assert nothing on it.
    fn probe() -> Arc<dyn LlmBackend> {
        Arc::new(Probe {
            hold: Duration::ZERO,
            seen: Arc::new(std::sync::Mutex::new(Vec::new())),
        })
    }

    #[derive(Default)]
    struct Hang {
        cancelled: Arc<std::sync::atomic::AtomicBool>,
    }

    struct SetOnDrop(Arc<std::sync::atomic::AtomicBool>);
    impl Drop for SetOnDrop {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[async_trait]
    impl LlmBackend for Hang {
        async fn send_message(&self, _prompt: &str) -> anyhow::Result<String> {
            let _guard = SetOnDrop(Arc::clone(&self.cancelled));
            std::future::pending::<()>().await;
            unreachable!()
        }
    }

    #[tokio::test]
    async fn a_hung_backend_gives_up_and_is_cancelled() {
        let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let backend = TimeoutBackend::wrap(
            Arc::new(Hang {
                cancelled: Arc::clone(&cancelled),
            }),
            Duration::from_millis(50),
        );

        let err = backend.send_message("p").await.unwrap_err();
        assert!(err.to_string().contains("timed out"), "{err}");
        // Dropping the inner future is what kills a `kill_on_drop` child.
        assert!(cancelled.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_hung_backend_only_holds_its_slot_until_the_timeout() {
        let sched = LlmScheduler::new(1, Duration::from_millis(50));
        let hung = TimeoutBackend::wrap(Arc::new(Hang::default()), sched.request_timeout());

        let stuck = {
            let s = sched.clone();
            tokio::spawn(async move {
                s.submit("hung", LlmPriority::Routine, "p".into(), hung)
                    .await
            })
        };
        tokio::time::sleep(Duration::from_millis(10)).await; // let it claim the only slot

        // Would never return if the hung call kept the slot.
        let next = tokio::time::timeout(
            Duration::from_secs(5),
            sched.submit("next", LlmPriority::Routine, "p".into(), probe()),
        )
        .await;
        assert!(next.expect("slot never freed").is_ok());
        assert!(stuck.await.unwrap().is_err());
    }

    #[test]
    fn a_zero_timeout_leaves_the_backend_alone() {
        let inner = probe();
        let wrapped = TimeoutBackend::wrap(Arc::clone(&inner), Duration::ZERO);
        assert!(Arc::ptr_eq(&inner, &wrapped));
    }

    #[tokio::test]
    async fn queue_wait_reflects_time_spent_behind_a_full_scheduler() {
        let sched = LlmScheduler::new(1, Duration::from_secs(120)); // one slot, so the second turn waits
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let backend = |hold| {
            Arc::new(Probe {
                hold,
                seen: Arc::clone(&seen),
            }) as Arc<dyn LlmBackend>
        };

        let hold = Duration::from_millis(300);
        let a = {
            let s = sched.clone();
            let b = backend(hold);
            tokio::spawn(async move { s.submit("a", LlmPriority::Routine, "p".into(), b).await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await; // let `a` claim the slot
        let b = {
            let s = sched.clone();
            let b = backend(Duration::ZERO);
            tokio::spawn(async move { s.submit("b", LlmPriority::Routine, "p".into(), b).await })
        };

        a.await.unwrap().unwrap();
        b.await.unwrap().unwrap();

        let waits = seen.lock().unwrap().clone();
        assert_eq!(waits.len(), 2);
        // `a` ran first with no meaningful wait; `b` sat behind `a`'s hold.
        assert!(waits[0].unwrap() < Duration::from_millis(100));
        assert!(
            waits[1].unwrap() >= Duration::from_millis(250),
            "second turn should report the queue wait, got {:?}",
            waits[1]
        );
    }

    #[tokio::test]
    async fn queue_wait_is_none_outside_a_dispatched_turn() {
        assert!(queue_wait().is_none());
    }
}
