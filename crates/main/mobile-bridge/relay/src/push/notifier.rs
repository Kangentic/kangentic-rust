//! Which of the app's events are worth a notification, and which settle one.

use std::collections::{HashMap, HashSet};
use std::error::Error;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};

use kangentic_protocol::crypto::push::{
    PushCategory, PushClearPlaintext, PushEnvelopePlaintext, PushSessionKind, seal_push_clear,
    seal_push_envelope, sealed_push_blob_length,
};
use kangentic_protocol::crypto::random::RandomSource;
use kangentic_protocol::events::event::BoardChange;
use kangentic_protocol::events::payloads::PermissionWaitKind;
use kangentic_protocol::wire::payloads::PushPlatform;
use kangentic_shared_types::{
    ActivityState, MobileDeviceConnectionState, Session, SessionStatus, TaskMoveRecordOrigin,
};
use regex::Regex;
use serde::Serialize;
use tokio::runtime::Handle;

use super::clear_ledger::{
    OutstandingNotification, PickedClear, PushClearIdentity, PushClearLedger,
};
use super::registration_store::{PushRegistration, PushRegistrationEntry, Registrations};
use super::wake_channel::{DataKey, Sending, WakeChannel, WakeMessage, WakePriority, WakeResult};
use crate::queue::Queue;
use crate::report::{BridgeReport, BridgeReports, Failure};
use crate::timers::Timers;
use kangentic_analytics::outside::{BoxError, Clock};

/// A prompt the app answers by itself is gone by then.
const PERMISSION_DEBOUNCE_MS: i64 = 2000;
/// An agent that waits between two turns goes on before this.
const IDLE_SETTLE_MS: i64 = 45_000;
const CATEGORY_COOLDOWN_MS: i64 = 30_000;
const NOTIFICATION_TITLE: &str = "Kangentic";
/// Gathers what one action settles into one message.
const CLEAR_COALESCE_MS: i64 = 5000;
/// Apple holds back an app that is woken more often than this.
const IOS_STANDALONE_CLEAR_INTERVAL_MS: i64 = 20 * 60_000;
/// The sealed text one message may hold. Google and Apple take 4,096 bytes in all.
const CLEAR_BLOB_BUDGET: usize = 3000;
const AUTOMATION_TITLE_MAX_CHARS: usize = 200;

/// What an iPhone shows when it cannot open the message. English on every phone, as in the original.
const fn placeholder_body(category: PushCategory) -> &'static str {
    match category {
        PushCategory::InputRequired => "Agent needs your attention",
        PushCategory::TurnComplete => "Agent went idle",
        PushCategory::SessionFailed => "Session stopped",
        PushCategory::PlanComplete => "Plan complete",
        PushCategory::SpawnStalled => "Task is taking a while to start",
        PushCategory::WorkflowComplete => "Workflow complete",
    }
}

/// What a notification is about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTaskContext {
    pub project_id: String,
    pub task_id: String,
    pub task_title: String,
    pub session_kind: Option<PushSessionKind>,
    pub swimlane_id: Option<String>,
}

/// Where a task is now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushTaskPlacement {
    pub swimlane_id: String,
    pub archived: bool,
    pub last_move_origin: Option<TaskMoveRecordOrigin>,
}

/// The part of `getActivityStatsSnapshot` that is read here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PushActivitySnapshot {
    pub activity: ActivityState,
    pub permission_pending: bool,
    pub permission_wait_kind: Option<PermissionWaitKind>,
}

/// `TurnEndedPayload`, as far as it is read here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndedTurn {
    pub project_id: String,
    pub task_id: String,
    /// In milliseconds since 1970. `None` when nobody saw the turn begin.
    pub turn_started_at: Option<i64>,
}

/// `BoardChangedEvent`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BoardChanged {
    pub project_id: String,
    pub change: BoardChange,
    pub ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowTaskNotice {
    pub task: PushTaskContext,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowCompleteNotice {
    pub project_id: String,
    pub workflow_id: String,
    pub title: String,
    pub task_count: usize,
}

/// What the user wrote in a Notify me automation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationNotice {
    pub project_id: String,
    pub task_id: String,
    pub task_title: String,
    pub title: String,
    pub body: String,
}

/// What the notifier asks the app. It holds no lock of its own while it asks, and an event it is told of
/// meanwhile waits until the step that asks is done.
pub trait PushWorld: Send + Sync {
    /// The Mobile bridge switch, read at every notification.
    fn is_bridge_enabled(&self) -> bool;

    /// See [`collect_connected_device_ids`].
    fn connected_device_ids(&self) -> HashSet<String>;

    /// `None` when the session belongs to nothing the phone shows, or its task is gone.
    fn task_context(&self, session_id: &str) -> Option<PushTaskContext>;

    fn task_context_by_task_id(&self, task_id: &str) -> Option<PushTaskContext>;

    /// `None` for a task that is gone.
    ///
    /// # Errors
    /// When the database cannot be read.
    fn read_task_placement(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<PushTaskPlacement>, BoxError>;

    /// `None` for a phone that is not paired any more.
    fn device_static_public_key(&self, device_id: &str) -> Option<Vec<u8>>;

    fn activity_snapshot(&self, session_id: &str) -> Option<PushActivitySnapshot>;

    /// A workflow's task. Its step check says when it needs the user, so its idle turns do not.
    fn is_workflow_step_session(&self, session_id: &str) -> bool;

    /// Whether the notice waits for the task's Design agent. The one who takes it runs it later, or drops it.
    fn hold_for_design_agent(&self, session_id: &str, send_notice: SendNotice) -> bool;
}

/// Sends the notice that was held.
pub type SendNotice = Box<dyn FnOnce() + Send>;

/// The phones with a connection up. One that is only paired still gets notifications.
pub fn collect_connected_device_ids<'a>(
    states: impl IntoIterator<Item = (&'a str, MobileDeviceConnectionState)>,
) -> HashSet<String> {
    states
        .into_iter()
        .filter(|(_, state)| *state == MobileDeviceConnectionState::Connected)
        .map(|(device_id, _)| device_id.to_owned())
        .collect()
}

#[expect(
    clippy::expect_used,
    reason = "the pattern is fixed, and a test runs it"
)]
static PUSH_TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"Expo(?:nent)?PushToken\[[^\]]*\]").expect("a fixed pattern"));

/// Takes the phone's address out of a text that goes to the log.
#[must_use]
pub fn redact_push_tokens(text: &str) -> String {
    PUSH_TOKEN
        .replace_all(text, "ExponentPushToken[redacted]")
        .into_owned()
}

/// Cuts at whole characters, and says so with three dots inside the limit.
#[must_use]
pub fn truncate_text(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    let kept: String = text.chars().take(max_chars.saturating_sub(3)).collect();
    format!("{kept}...")
}

fn fits_budget(plaintext: &impl Serialize) -> bool {
    sealed_push_blob_length(plaintext).is_ok_and(|length| length <= CLEAR_BLOB_BUDGET)
}

/// Halves the body until the message fits. The body is sent twice, because older phones read it as the
/// detail.
fn fit_automation_text(
    mut plaintext: PushEnvelopePlaintext,
    title: &str,
    body: &str,
) -> (String, String) {
    let title = truncate_text(title, AUTOMATION_TITLE_MAX_CHARS);
    plaintext.title = Some(title.clone());
    let mut max_body_chars = body.chars().count();
    let mut fitted = body.to_owned();
    loop {
        plaintext.detail.clone_from(&fitted);
        plaintext.body = Some(fitted.clone());
        if max_body_chars == 0 || fits_budget(&plaintext) {
            return (title, fitted);
        }
        max_body_chars /= 2;
        fitted = truncate_text(body, max_body_chars);
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a time in milliseconds is exact"
)]
const fn wire_time(milliseconds: i64) -> f64 {
    milliseconds as f64
}

/// The start of a phone's id, which is what the log names it by.
fn short_id(device_id: &str) -> String {
    device_id.chars().take(8).collect()
}

fn push_key(registration: &PushRegistration) -> Result<[u8; 32], BoxError> {
    let bytes = kangentic_protocol::crypto::primitives::hex_to_bytes(&registration.push_key_hex)?;
    <[u8; 32]>::try_from(bytes).map_err(|_| "the push key is not 32 bytes".into())
}

/// The parts of a message only some notifications have.
#[derive(Debug, Default)]
struct Dispatch {
    wait_kind: Option<PermissionWaitKind>,
    /// A title and a body the user wrote. Such a notice is asked for, so it is never held back and
    /// nothing takes it away.
    written: Option<(String, String)>,
}

/// One notification, before it is known which phones get it.
struct Notice {
    context: PushTaskContext,
    /// What the cooldown counts by.
    cooldown_subject: String,
    /// Empty when the notification is about no session.
    session_id: String,
    category: PushCategory,
    detail: String,
    dispatch: Dispatch,
}

impl Notice {
    fn new(
        context: PushTaskContext,
        cooldown_subject: &str,
        session_id: &str,
        category: PushCategory,
        detail: String,
    ) -> Self {
        Self {
            context,
            cooldown_subject: cooldown_subject.to_owned(),
            session_id: session_id.to_owned(),
            category,
            detail,
            dispatch: Dispatch::default(),
        }
    }

    fn plaintext(&self, now: i64) -> PushEnvelopePlaintext {
        let written = self.dispatch.written.as_ref();
        PushEnvelopePlaintext {
            category: self.category,
            project_id: self.context.project_id.clone(),
            task_id: self.context.task_id.clone(),
            session_id: self.session_id.clone(),
            task_title: self.context.task_title.clone(),
            detail: self.detail.clone(),
            sent_at: wire_time(now),
            session_kind: self.context.session_kind,
            wait_kind: self.dispatch.wait_kind,
            title: written.map(|(title, _)| title.clone()),
            body: written.map(|(_, body)| body.clone()),
            clears: Vec::new(),
        }
    }

    fn record(
        &self,
        task_id: &str,
        now: i64,
        bound_at_resolution: bool,
    ) -> OutstandingNotification {
        OutstandingNotification {
            identity: PushClearIdentity {
                category: self.category,
                project_id: self.context.project_id.clone(),
                task_id: task_id.to_owned(),
                session_id: self.session_id.clone(),
                session_kind: self.context.session_kind,
            },
            notified_at: now,
            swimlane_id: self.context.swimlane_id.clone(),
            bound_at_resolution,
        }
    }
}

/// A notification on its way to one phone.
struct VisibleDelivery {
    cooldown_key: String,
    stamped_at: i64,
    device_id: String,
    category: PushCategory,
    message: WakeMessage,
    /// The ledger's key, when a clear can take this notification away.
    clear_key: Option<String>,
    replaced_record: Option<OutstandingNotification>,
    piggybacked: Vec<PickedClear>,
}

/// A message on its way that only clears.
struct ClearDelivery {
    device_id: String,
    platform: PushPlatform,
    stamped_at: i64,
    message: WakeMessage,
    picked: Vec<PickedClear>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum TimerKey {
    PermissionDebounce(String),
    IdleSettle(String),
    /// By phone.
    ClearFlush(String),
}

struct State {
    disposed: bool,
    last_activity: HashMap<String, ActivityState>,
    timers: Timers<TimerKey>,
    cooldowns: HashMap<String, i64>,
    ledger: PushClearLedger,
    last_standalone_clear_at: HashMap<String, i64>,
}

/// What the notifier is made with.
pub struct PushNotifierParts {
    pub world: Arc<dyn PushWorld>,
    pub registrations: Arc<dyn Registrations>,
    pub wake_channel: Arc<dyn WakeChannel>,
    pub reports: Arc<dyn BridgeReports>,
    pub random: Arc<dyn RandomSource>,
    pub clock: Arc<dyn Clock>,
    pub runtime: Handle,
}

/// One event, one timer or the answer to one send, handled to its end.
type Job = Box<dyn FnOnce(&Arc<Shared>) + Send>;

struct Shared {
    parts: PushNotifierParts,
    state: Mutex<State>,
    /// A step asks the app things with the lock free. Without the queue, the event that settles a prompt could
    /// pass while that prompt is on its way into the ledger, and nothing would take the notification back.
    jobs: Queue<Job>,
}

/// Tells phones that are not connected about what needs the user, and takes it back once it is settled.
///
/// The app hands it every event of its sessions and boards, in the order they happen. After
/// [`Self::dispose`] every call does nothing.
#[derive(Clone)]
pub struct PushNotifier(Arc<Shared>);

impl PushNotifier {
    #[must_use]
    pub fn new(parts: PushNotifierParts) -> Self {
        let state = State {
            disposed: false,
            last_activity: HashMap::new(),
            timers: Timers::new(parts.runtime.clone()),
            cooldowns: HashMap::new(),
            ledger: PushClearLedger::default(),
            last_standalone_clear_at: HashMap::new(),
        };
        Self(Arc::new(Shared {
            parts,
            state: Mutex::new(state),
            jobs: Queue::default(),
        }))
    }

    fn run(&self, job: impl FnOnce(&Arc<Shared>) + Send + 'static) {
        Shared::run(&self.0, job);
    }

    /// The session manager's `activity`.
    pub fn session_activity(&self, session_id: &str, activity: ActivityState) {
        let session_id = session_id.to_owned();
        self.run(move |shared| shared.activity_changed(&session_id, activity));
    }

    /// The session manager's `exit`. `intentional` is what the app or the user ended.
    pub fn session_exit(&self, session_id: &str, exit_code: i64, intentional: bool) {
        let session_id = session_id.to_owned();
        self.run(move |shared| shared.session_ended(&session_id, exit_code, intentional));
    }

    /// The session manager's `plan-exit`.
    pub fn plan_exit(&self, session_id: &str) {
        let session_id = session_id.to_owned();
        self.run(move |shared| {
            let category = PushCategory::PlanComplete;
            shared.notify_session(&session_id, category, String::new(), Dispatch::default());
        });
    }

    /// The session manager's `turn-ended`. A turn that began after the plan was shown settles it.
    pub fn turn_ended(&self, turn: &EndedTurn) {
        let Some(turn_started_at) = turn.turn_started_at else {
            return;
        };
        let turn = turn.clone();
        self.run(move |shared| {
            shared.resolve_clears(|notification| {
                let identity = &notification.identity;
                identity.category == PushCategory::PlanComplete
                    && identity.project_id == turn.project_id
                    && identity.task_id == turn.task_id
                    && turn_started_at > notification.notified_at
            });
        });
    }

    /// The session manager's `session-changed`. A task that runs again settles that it did not.
    pub fn session_changed(&self, session_id: &str, session: &Session) {
        let is_workflow_agent = session
            .workflow_id
            .iter()
            .flatten()
            .any(|id| !id.is_empty());
        if session.status != SessionStatus::Running
            || session.transient == Some(true)
            || is_workflow_agent
        {
            return;
        }
        let (project_id, task_id) = (session.project_id.clone(), session.task_id.clone());
        let session_id = session_id.to_owned();
        self.run(move |shared| {
            shared.resolve_task(&project_id, &task_id, |notification| {
                match notification.identity.category {
                    PushCategory::SpawnStalled => true,
                    PushCategory::SessionFailed => notification.identity.session_id != session_id,
                    _ => false,
                }
            });
        });
    }

    /// The board's own events. A task that left its column settles what was said about it there.
    pub fn board_changed(&self, event: &BoardChanged) {
        let event = event.clone();
        self.run(move |shared| shared.apply_board_change(&event));
    }

    /// The task's agent takes long to start.
    pub fn notify_task_stalled(&self, task_id: &str) {
        let task_id = task_id.to_owned();
        self.run(move |shared| {
            if let Some(context) = shared.parts.world.task_context_by_task_id(&task_id) {
                let category = PushCategory::SpawnStalled;
                shared.notify(&Notice::new(context, &task_id, "", category, String::new()));
            }
        });
    }

    /// A workflow's task needs the user.
    pub fn notify_workflow_task(&self, notice: WorkflowTaskNotice) {
        let subject = format!("workflow-task:{}", notice.task.task_id);
        let category = PushCategory::InputRequired;
        let notice = Notice::new(notice.task, &subject, "", category, notice.detail);
        self.run(move |shared| shared.notify(&notice));
    }

    pub fn notify_workflow_complete(&self, notice: WorkflowCompleteNotice) {
        let detail = match notice.task_count {
            1 => "Its task is in Done.".to_owned(),
            count => format!("All {count} tasks are in Done."),
        };
        let context = PushTaskContext {
            project_id: notice.project_id,
            task_id: String::new(),
            task_title: notice.title,
            session_kind: None,
            swimlane_id: None,
        };
        let category = PushCategory::WorkflowComplete;
        let notice = Notice::new(context, &notice.workflow_id, "", category, detail);
        self.run(move |shared| shared.notify(&notice));
    }

    /// A Notify me automation. It reaches a phone that is connected, or that wants no such kind.
    pub fn notify_automation(&self, notice: AutomationNotice) {
        let subject = format!("automation:{}", notice.task_id);
        let context = PushTaskContext {
            project_id: notice.project_id,
            task_id: notice.task_id,
            task_title: notice.task_title,
            session_kind: None,
            swimlane_id: None,
        };
        let mut sent = Notice::new(
            context,
            &subject,
            "",
            PushCategory::InputRequired,
            String::new(),
        );
        let now = self.0.parts.clock.now();
        let (title, body) = fit_automation_text(sent.plaintext(now), &notice.title, &notice.body);
        sent.detail.clone_from(&body);
        sent.dispatch.written = Some((title, body));
        self.run(move |shared| shared.notify(&sent));
    }

    /// Ends every timer. What is on its way arrives still.
    pub fn dispose(&self) {
        let mut state = self.0.state();
        state.disposed = true;
        state.timers.clear_all();
        state.last_activity.clear();
        state.cooldowns.clear();
        state.ledger.clear();
        state.last_standalone_clear_at.clear();
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn live_state(&self) -> Option<MutexGuard<'_, State>> {
        Some(self.state()).filter(|state| !state.disposed)
    }

    /// Does `job` after the ones that came before it, and before this returns when nobody is at one.
    fn run(shared: &Arc<Self>, job: impl FnOnce(&Arc<Self>) + Send + 'static) {
        shared.jobs.push(Box::new(job));
        shared.jobs.drain(|job| job(shared));
    }

    fn activity_changed(self: &Arc<Self>, session_id: &str, activity: ActivityState) {
        let Some(mut state) = self.live_state() else {
            return;
        };
        let previous = state.last_activity.insert(session_id.to_owned(), activity);
        drop(state);
        if previous == Some(activity) {
            return;
        }
        match previous {
            Some(ActivityState::Permission) => {
                self.resolve_session_category(session_id, PushCategory::InputRequired);
            }
            Some(ActivityState::Idle) => {
                self.resolve_session_category(session_id, PushCategory::TurnComplete);
            }
            Some(ActivityState::Thinking) | None => {}
        }
        let debounce = TimerKey::PermissionDebounce(session_id.to_owned());
        let settle = TimerKey::IdleSettle(session_id.to_owned());
        match activity {
            ActivityState::Permission => {
                self.clear_timers(&[settle]);
                Self::schedule(self, debounce, PERMISSION_DEBOUNCE_MS);
            }
            ActivityState::Thinking => self.clear_timers(&[debounce, settle]),
            ActivityState::Idle => {
                self.clear_timers(&[debounce]);
                if previous == Some(ActivityState::Thinking) {
                    Self::schedule(self, settle, IDLE_SETTLE_MS);
                }
            }
        }
    }

    fn session_ended(self: &Arc<Self>, session_id: &str, exit_code: i64, intentional: bool) {
        let Some(mut state) = self.live_state() else {
            return;
        };
        state.last_activity.remove(session_id);
        drop(state);
        self.clear_timers(&[
            TimerKey::PermissionDebounce(session_id.to_owned()),
            TimerKey::IdleSettle(session_id.to_owned()),
        ]);
        self.resolve_session_category(session_id, PushCategory::InputRequired);
        if !intentional {
            let detail = format!("exit code {exit_code}");
            let category = PushCategory::SessionFailed;
            self.notify_session(session_id, category, detail, Dispatch::default());
        }
    }

    fn apply_board_change(self: &Arc<Self>, event: &BoardChanged) {
        for task_id in &event.ids {
            match event.change {
                BoardChange::TaskDeleted => self.resolve_task(&event.project_id, task_id, |_| true),
                BoardChange::TaskUpdated => {
                    if let Err(error) = self.reconcile_task_placement(&event.project_id, task_id) {
                        self.report("push_resolve", &*error);
                        tracing::warn!(%error, "resolving clears for a board change failed");
                        return;
                    }
                }
                _ => return,
            }
        }
    }

    fn report(&self, stage: &str, error: &(dyn Error + 'static)) {
        self.parts
            .reports
            .report(BridgeReport::at(stage, Failure::of(error)));
    }

    fn clear_timers(&self, keys: &[TimerKey]) {
        let mut state = self.state();
        for key in keys {
            state.timers.clear(key);
        }
    }

    /// Arms a timer that is not running yet.
    fn schedule(shared: &Arc<Self>, key: TimerKey, delay_ms: i64) {
        let Some(mut state) = shared.live_state() else {
            return;
        };
        if state.timers.is_armed(&key) {
            return;
        }
        let weak = Arc::downgrade(shared);
        state.timers.arm(key.clone(), delay_ms, move |timer| {
            let Some(shared) = weak.upgrade() else { return };
            Self::run(&shared, move |shared| {
                if !shared.state().timers.take(&key, timer) {
                    return;
                }
                match key {
                    TimerKey::PermissionDebounce(session_id) => shared.prompt_stayed(&session_id),
                    TimerKey::IdleSettle(session_id) => Self::idle_settled(shared, &session_id),
                    TimerKey::ClearFlush(device_id) => Self::flush_clears(shared, &device_id),
                }
            });
        });
    }

    fn prompt_stayed(self: &Arc<Self>, session_id: &str) {
        let Some(snapshot) = self.parts.world.activity_snapshot(session_id) else {
            return;
        };
        if snapshot.permission_pending {
            let dispatch = Dispatch {
                wait_kind: snapshot.permission_wait_kind,
                written: None,
            };
            self.notify_session(
                session_id,
                PushCategory::InputRequired,
                String::new(),
                dispatch,
            );
        }
    }

    fn idle_settled(shared: &Arc<Self>, session_id: &str) {
        let world = &shared.parts.world;
        let is_idle = world
            .activity_snapshot(session_id)
            .is_some_and(|snapshot| snapshot.activity == ActivityState::Idle);
        if !is_idle || world.is_workflow_step_session(session_id) {
            return;
        }
        let send = |shared: &Arc<Self>, session_id: &str| {
            shared.notify_session(
                session_id,
                PushCategory::TurnComplete,
                String::new(),
                Dispatch::default(),
            );
        };
        let weak = Arc::downgrade(shared);
        let held_id = session_id.to_owned();
        let held = Box::new(move || {
            if let Some(shared) = weak.upgrade() {
                Self::run(&shared, move |shared| send(shared, &held_id));
            }
        });
        if !world.hold_for_design_agent(session_id, held) {
            send(shared, session_id);
        }
    }

    fn notify_session(
        self: &Arc<Self>,
        session_id: &str,
        category: PushCategory,
        detail: String,
        dispatch: Dispatch,
    ) {
        if self.live_state().is_none() {
            return;
        }
        let Some(context) = self.parts.world.task_context(session_id) else {
            return;
        };
        let notice = Notice::new(context, session_id, session_id, category, detail);
        self.notify(&Notice { dispatch, ..notice });
    }

    /// Sends a notice to every phone it is for.
    fn notify(self: &Arc<Self>, notice: &Notice) {
        let world = &self.parts.world;
        if self.live_state().is_none() || !world.is_bridge_enabled() {
            return;
        }
        let connected = world.connected_device_ids();
        let entries: Vec<_> = self
            .parts
            .registrations
            .list()
            .into_iter()
            .map(|entry| {
                let public_key = world.device_static_public_key(&entry.device_id);
                (entry, public_key)
            })
            .collect();
        let now = self.parts.clock.now();
        let mut deliveries = Vec::new();
        let mut failures = Vec::new();
        {
            let Some(mut state) = self.live_state() else {
                return;
            };
            state.ledger.prune(now);
            for (entry, public_key) in &entries {
                let is_connected = connected.contains(&entry.device_id);
                match self.prepare(
                    &mut state,
                    notice,
                    entry,
                    public_key.as_deref(),
                    is_connected,
                    now,
                ) {
                    Ok(delivery) => deliveries.extend(delivery),
                    Err(error) => failures.push(error),
                }
            }
        }
        for error in failures {
            self.report("push_key", &*error);
        }
        for delivery in deliveries {
            self.deliver(delivery);
        }
    }

    /// Seals the notice for one phone and notes that it went out. `None` when this phone gets none.
    fn prepare(
        &self,
        state: &mut State,
        notice: &Notice,
        entry: &PushRegistrationEntry,
        public_key: Option<&[u8]>,
        is_connected: bool,
        now: i64,
    ) -> Result<Option<VisibleDelivery>, BoxError> {
        let PushRegistrationEntry {
            device_id,
            registration,
        } = entry;
        let category = notice.category;
        let user_requested = notice.dispatch.written.is_some();
        let accepts_clears = registration.accepts_clears == Some(true);
        let subject = &notice.cooldown_subject;
        // Nothing settles a finished workflow, and what the user asked for stays until they dismiss it.
        let clear_key =
            (accepts_clears && category != PushCategory::WorkflowComplete && !user_requested)
                .then(|| format!("{subject}|{category}"));
        let cooldown_key = format!("{device_id}|{subject}|{category}");
        if !user_requested {
            if let Some(categories) = &registration.categories
                && !categories.contains(&category)
            {
                return Ok(None);
            }
            if is_connected {
                if let Some(clear_key) = &clear_key {
                    // The phone posts this one itself. It gives a Command Terminal's no task.
                    let is_terminal =
                        notice.context.session_kind == Some(PushSessionKind::CommandTerminal);
                    let task_id = if is_terminal {
                        ""
                    } else {
                        &notice.context.task_id
                    };
                    let record = notice.record(task_id, now, true);
                    state.ledger.record_dispatched(device_id, clear_key, record);
                }
                return Ok(None);
            }
            let last_notified_at = state.cooldowns.get(&cooldown_key);
            if last_notified_at.is_some_and(|last| now - last < CATEGORY_COOLDOWN_MS) {
                return Ok(None);
            }
        }
        let Some(public_key) = public_key else {
            return Ok(None);
        };

        let mut plaintext = notice.plaintext(now);
        let piggybacked = if accepts_clears {
            let pick = state.ledger.pick_for_message(device_id, |clears| {
                fits_budget(&PushEnvelopePlaintext {
                    clears: clears.to_vec(),
                    ..plaintext.clone()
                })
            });
            pick.picked
        } else {
            Vec::new()
        };
        plaintext.clears = piggybacked.iter().map(|pick| pick.entry.clone()).collect();
        let key = push_key(registration)?;
        let blob = seal_push_envelope(&key, public_key, &plaintext, &*self.parts.random)?;

        if !user_requested {
            state.cooldowns.insert(cooldown_key.clone(), now);
        }
        let replaced_record = clear_key.as_ref().and_then(|clear_key| {
            let record = notice.record(&notice.context.task_id, now, false);
            state.ledger.record_dispatched(device_id, clear_key, record)
        });
        let shows_placeholder = registration.platform == PushPlatform::Ios;
        Ok(Some(VisibleDelivery {
            cooldown_key,
            stamped_at: now,
            device_id: device_id.clone(),
            category,
            message: WakeMessage {
                token: registration.expo_push_token.clone(),
                title: shows_placeholder.then(|| NOTIFICATION_TITLE.to_owned()),
                body: shows_placeholder.then(|| placeholder_body(category).to_owned()),
                blob,
                data_key: DataKey::Envelope,
                priority: WakePriority::High,
                mutable_content: true,
                content_available: false,
            },
            clear_key,
            replaced_record,
            piggybacked,
        }))
    }

    fn deliver(self: &Arc<Self>, delivery: VisibleDelivery) {
        let sending = self.parts.wake_channel.send(delivery.message.clone());
        let shared = Arc::clone(self);
        self.parts.runtime.spawn(async move {
            if let Some(result) = shared.sent(sending, &delivery.device_id, "push_send").await {
                Self::run(&shared, move |shared| shared.delivered(delivery, result));
            }
        });
    }

    /// Waits for a send, and gives why it failed. `None` when the phone is no longer registered, and was
    /// dropped.
    async fn sent(
        self: &Arc<Self>,
        sending: Sending,
        device_id: &str,
        stage: &str,
    ) -> Option<Result<(), String>> {
        match sending.await {
            Ok(WakeResult::Delivered) => Some(Ok(())),
            Ok(WakeResult::DeviceNotRegistered) => {
                self.drop_unregistered_device(device_id.to_owned()).await;
                None
            }
            Ok(WakeResult::SendFailed { detail }) => Some(Err(redact_push_tokens(&detail))),
            Err(error) => {
                self.report(stage, &*error);
                Some(Err(redact_push_tokens(&error.to_string())))
            }
        }
    }

    fn delivered(&self, delivery: VisibleDelivery, result: Result<(), String>) {
        let device_id = &delivery.device_id;
        let Err(reason) = result else {
            self.state()
                .ledger
                .remove_if_unchanged(device_id, &delivery.piggybacked);
            return;
        };
        tracing::warn!(device = short_id(device_id), category = %delivery.category, reason, "a push failed");
        let mut state = self.state();
        // The cooldown is for notices that arrived. A later one may have taken it over since.
        if state.cooldowns.get(&delivery.cooldown_key) == Some(&delivery.stamped_at) {
            state.cooldowns.remove(&delivery.cooldown_key);
        }
        if let Some(clear_key) = &delivery.clear_key {
            state.ledger.forget_if_unchanged(
                device_id,
                clear_key,
                delivery.stamped_at,
                delivery.replaced_record,
            );
        }
    }

    /// Removing the registration writes a file, so it is done on a thread that may wait for the disk.
    async fn drop_unregistered_device(self: &Arc<Self>, device_id: String) {
        tracing::warn!(
            device = short_id(&device_id),
            "the phone is no longer registered with Expo; dropping its push registration"
        );
        let (shared, removed_id) = (Arc::clone(self), device_id.clone());
        let removing =
            tokio::task::spawn_blocking(move || shared.parts.registrations.remove(&removed_id))
                .await;
        if let Err(error) = removing {
            tracing::warn!(%error, "dropping a push registration failed");
        }
        Self::run(self, move |shared| {
            shared.state().ledger.drop_device(&device_id)
        });
    }

    fn resolve_session_category(self: &Arc<Self>, session_id: &str, category: PushCategory) {
        self.resolve_clears(|notification| {
            notification.identity.category == category
                && notification.identity.session_id == session_id
        });
    }

    fn resolve_task(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
        matches: impl Fn(&OutstandingNotification) -> bool,
    ) {
        self.resolve_clears(|notification| {
            notification.identity.project_id == project_id
                && notification.identity.task_id == task_id
                && matches(notification)
        });
    }

    fn reconcile_task_placement(
        self: &Arc<Self>,
        project_id: &str,
        task_id: &str,
    ) -> Result<(), BoxError> {
        let lanes: Vec<String> = self
            .state()
            .ledger
            .outstanding_for_task(project_id, task_id)
            .filter_map(|notification| notification.swimlane_id.clone())
            .collect();
        if lanes.is_empty() {
            return Ok(());
        }
        let placement = self.parts.world.read_task_placement(project_id, task_id)?;
        let Some(placement) = placement.filter(|placement| !placement.archived) else {
            self.resolve_task(project_id, task_id, |notification| {
                notification.swimlane_id.is_some()
            });
            return Ok(());
        };
        let lane = placement.swimlane_id.as_str();
        if lanes.iter().all(|placed| placed == lane) {
            return Ok(());
        }
        let left_lane = |notification: &OutstandingNotification| {
            notification
                .swimlane_id
                .as_deref()
                .is_some_and(|placed| placed != lane)
        };
        // The column's own rule moved the task on when its plan was done. The user has not seen the plan.
        let keeps_plan = placement.last_move_origin == Some(TaskMoveRecordOrigin::AutoMove);
        let is_kept = |notification: &OutstandingNotification| {
            keeps_plan && notification.identity.category == PushCategory::PlanComplete
        };
        if keeps_plan {
            self.state().ledger.rebaseline(
                |notification| {
                    notification.identity.project_id == project_id
                        && notification.identity.task_id == task_id
                        && is_kept(notification)
                        && left_lane(notification)
                },
                lane,
            );
        }
        self.resolve_task(project_id, task_id, |notification| {
            !is_kept(notification) && left_lane(notification)
        });
        Ok(())
    }

    fn resolve_clears(self: &Arc<Self>, matches: impl Fn(&OutstandingNotification) -> bool) {
        let has_match = self
            .live_state()
            .is_some_and(|state| state.ledger.has_outstanding(&matches));
        if !has_match {
            return;
        }
        let connected = self.parts.world.connected_device_ids();
        let now = self.parts.clock.now();
        let devices = self.state().ledger.resolve(matches, &connected, now);
        for device_id in devices {
            Self::schedule_clear_flush(self, &device_id);
        }
    }

    fn find_registration(&self, device_id: &str) -> Option<PushRegistration> {
        let entries = self.parts.registrations.list();
        let entry = entries
            .into_iter()
            .find(|entry| entry.device_id == device_id)?;
        Some(entry.registration)
    }

    fn schedule_clear_flush(shared: &Arc<Self>, device_id: &str) {
        let last_standalone_at = shared
            .state()
            .last_standalone_clear_at
            .get(device_id)
            .copied();
        let is_ios = |registration: PushRegistration| registration.platform == PushPlatform::Ios;
        let delay_ms = match last_standalone_at {
            Some(last) if shared.find_registration(device_id).is_some_and(is_ios) => {
                let next = last + IOS_STANDALONE_CLEAR_INTERVAL_MS - shared.parts.clock.now();
                next.max(CLEAR_COALESCE_MS)
            }
            _ => CLEAR_COALESCE_MS,
        };
        Self::schedule(shared, TimerKey::ClearFlush(device_id.to_owned()), delay_ms);
    }

    /// Sends one message that only clears, with as many clears as fit.
    fn flush_clears(shared: &Arc<Self>, device_id: &str) {
        let world = &shared.parts.world;
        let now = shared.parts.clock.now();
        shared.state().ledger.prune(now);
        if !world.is_bridge_enabled() {
            return shared.state().ledger.drop_pending(device_id);
        }
        let registration = shared.find_registration(device_id);
        let Some(registration) =
            registration.filter(|registration| registration.accepts_clears == Some(true))
        else {
            return shared.state().ledger.drop_device(device_id);
        };
        // A phone that has connected since follows the app itself.
        let is_connected = world.connected_device_ids().contains(device_id);
        let public_key = world.device_static_public_key(device_id);
        let Some(public_key) = public_key.filter(|_| !is_connected) else {
            return shared.state().ledger.drop_pending(device_id);
        };

        let pick = shared.state().ledger.pick_for_message(device_id, |clears| {
            fits_budget(&PushClearPlaintext {
                clears: clears.to_vec(),
                sent_at: wire_time(now),
            })
        });
        if pick.picked.is_empty() {
            return shared.state().ledger.drop_pending(device_id);
        }
        let plaintext = PushClearPlaintext {
            clears: pick.picked.iter().map(|pick| pick.entry.clone()).collect(),
            sent_at: wire_time(now),
        };
        let sealed = push_key(&registration).and_then(|key| {
            Ok(seal_push_clear(
                &key,
                &public_key,
                &plaintext,
                &*shared.parts.random,
            )?)
        });
        let blob = match sealed {
            Ok(blob) => blob,
            Err(error) => {
                shared.report("push_key", &*error);
                return shared.state().ledger.drop_pending(device_id);
            }
        };
        let is_ios = registration.platform == PushPlatform::Ios;
        if is_ios {
            let stamps = &mut shared.state().last_standalone_clear_at;
            stamps.insert(device_id.to_owned(), now);
        }
        if pick.unsent_left {
            Self::schedule_clear_flush(shared, device_id);
        }
        shared.deliver_clear(ClearDelivery {
            device_id: device_id.to_owned(),
            platform: registration.platform,
            stamped_at: now,
            message: WakeMessage {
                token: registration.expo_push_token,
                title: None,
                body: None,
                blob,
                data_key: DataKey::Clear,
                priority: WakePriority::Normal,
                mutable_content: false,
                content_available: is_ios,
            },
            picked: pick.picked,
        });
    }

    fn deliver_clear(self: &Arc<Self>, delivery: ClearDelivery) {
        let sending = self.parts.wake_channel.send(delivery.message.clone());
        let shared = Arc::clone(self);
        self.parts.runtime.spawn(async move {
            if let Some(result) = shared
                .sent(sending, &delivery.device_id, "push_clear")
                .await
            {
                Self::run(&shared, move |shared| {
                    shared.clear_delivered(&delivery, result)
                });
            }
        });
    }

    fn clear_delivered(&self, delivery: &ClearDelivery, result: Result<(), String>) {
        let device_id = &delivery.device_id;
        let Err(reason) = result else {
            let ledger = &mut self.state().ledger;
            if delivery.platform == PushPlatform::Ios {
                ledger.mark_standalone_sent(device_id, &delivery.picked);
            } else {
                ledger.remove_if_unchanged(device_id, &delivery.picked);
            }
            return;
        };
        tracing::warn!(device = short_id(device_id), reason, "a clear push failed");
        let stamps = &mut self.state().last_standalone_clear_at;
        if stamps.get(device_id) == Some(&delivery.stamped_at) {
            stamps.remove(device_id);
        }
    }
}
