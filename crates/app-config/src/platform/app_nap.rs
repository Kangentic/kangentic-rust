//! Keeping this process out of App Nap on macOS while an agent works (`app-nap-activity.ts`, `app-nap-holder.ts`
//! and `app-nap-main.ts`).
//!
//! macOS slows down an app that is out of sight, unless it holds an `NSProcessInfo` activity. The app's main
//! process and the ones that run the terminals and the search index each hold one [`AppNapActivity`]. An
//! [`AppNapHolder`] decides when: while any session works, and for [`TAIL`] after the last one stops.
//!
//! The original loads the native library at the first use, which can fail. Here it is linked, so nothing loads,
//! and there is no `load` stage.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, error_name_of};
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::ActivityState;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::NativeCallError;
use crate::outside::{ErrorReports, Later, ReportLevel, ReportTags, SessionEvent, SessionEvents};

/// `NSActivityUserInitiatedAllowingIdleSystemSleep`: the Mac still goes to sleep by itself.
pub const ACTIVITY_OPTIONS: u64 = 0x00EF_FFFF;

/// What the activity says it is for. Fixed text, never the name of a task or a project.
pub const ACTIVITY_REASON: &str = "Kangentic agent working";

/// How long the activity outlives the last session that worked. A column's automations and the search index still
/// run at the end of a turn.
pub const TAIL: Duration = Duration::from_secs(2 * 60);

/// How long the app waits for another process's self-check.
pub const CHECK_TIMEOUT: Duration = Duration::from_secs(20);

/// Begins activities with the system. Only macOS has them ([`system_app_nap`](super::system_app_nap)).
pub trait AppNapCalls: Send + Sync {
    /// # Errors
    /// When the system gives none.
    fn begin(&self) -> Result<Box<dyn AppNapToken>, NativeCallError>;
}

/// An activity that is under way.
pub trait AppNapToken: Send {
    /// # Errors
    /// When the system does not end it.
    fn end(self: Box<Self>) -> Result<(), NativeCallError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppNapActivityState {
    Held,
    None,
    /// This system has no App Nap.
    Unsupported,
    Failed,
}

/// The state of another process, as the app last heard it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProcessAppNapState {
    Held,
    None,
    Unsupported,
    Failed,
    /// It has said nothing yet, which must not read as `none`.
    Unreported,
}

impl From<AppNapActivityState> for ProcessAppNapState {
    fn from(state: AppNapActivityState) -> Self {
        match state {
            AppNapActivityState::Held => Self::Held,
            AppNapActivityState::None => Self::None,
            AppNapActivityState::Unsupported => Self::Unsupported,
            AppNapActivityState::Failed => Self::Failed,
        }
    }
}

/// Where a failure happened, which is the report's `stage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppNapFailureStage {
    Begin,
    End,
    Check,
    Holder,
}

impl AppNapFailureStage {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Begin => "begin",
            Self::End => "end",
            Self::Check => "check",
            Self::Holder => "holder",
        }
    }
}

/// Where failures go. The app reports them ([`app_nap_reporter`]). Another process passes a fixed word on to it.
pub type AppNapReporter = Arc<dyn Fn(&CaughtError, AppNapFailureStage) + Send + Sync>;

/// `appNapReporter`
#[must_use]
pub fn app_nap_reporter(reports: Arc<dyn ErrorReports>) -> AppNapReporter {
    Arc::new(move |error, stage| {
        let tags = ReportTags::from([("stage", stage.as_str().to_owned())]);
        reports.report("app_nap", error, tags, ReportLevel::Error);
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AppNapCheckOutcome {
    Passed,
    Failed,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppNapCheckResult {
    pub outcome: AppNapCheckOutcome,
    /// The class of the error when it failed, never its message.
    pub error_name: Option<String>,
}

impl AppNapCheckResult {
    fn failed(error_name: &str) -> Self {
        Self {
            outcome: AppNapCheckOutcome::Failed,
            error_name: Some(error_name.to_owned()),
        }
    }
}

/// What an [`AppNapHolder`] turns on and off.
pub trait AppNapSwitch: Send + Sync {
    fn begin(&self);
    fn end(&self);
}

/// The one activity of this process.
///
/// The first failure is reported and ends its use: from then on it does nothing until the app restarts.
pub struct AppNapActivity {
    calls: Option<Box<dyn AppNapCalls>>,
    reporter: AppNapReporter,
    on_state_change: Option<Box<dyn Fn(AppNapActivityState) + Send + Sync>>,
    held: Mutex<HeldActivity>,
}

#[derive(Default)]
struct HeldActivity {
    token: Option<Box<dyn AppNapToken>>,
    /// The class of the first error.
    failed: Option<String>,
    last_told: Option<AppNapActivityState>,
}

impl AppNapActivity {
    /// `calls` is None on a system without App Nap. `on_state_change` is told the state now and at each change of
    /// it, so another process can keep the app informed. It must not call the activity.
    #[must_use]
    pub fn new(
        calls: Option<Box<dyn AppNapCalls>>,
        reporter: AppNapReporter,
        on_state_change: Option<Box<dyn Fn(AppNapActivityState) + Send + Sync>>,
    ) -> Self {
        let activity = Self {
            calls,
            reporter,
            on_state_change,
            held: Mutex::default(),
        };
        activity.tell_state(&mut activity.held.lock());
        activity
    }

    #[must_use]
    pub fn state(&self) -> AppNapActivityState {
        self.state_of(&self.held.lock())
    }

    /// Begins and ends an activity of its own, and leaves the held one alone.
    pub fn self_check(&self) -> AppNapCheckResult {
        let Some(calls) = &self.calls else {
            return AppNapCheckResult {
                outcome: AppNapCheckOutcome::Unsupported,
                error_name: None,
            };
        };
        let mut held = self.held.lock();
        if let Some(name) = &held.failed {
            return AppNapCheckResult::failed(name);
        }
        if let Err(error) = calls.begin().and_then(AppNapToken::end) {
            let name = self.fail(&mut held, error, AppNapFailureStage::Check);
            self.tell_state(&mut held);
            return AppNapCheckResult::failed(&name);
        }
        AppNapCheckResult {
            outcome: AppNapCheckOutcome::Passed,
            error_name: None,
        }
    }

    fn state_of(&self, held: &HeldActivity) -> AppNapActivityState {
        if self.calls.is_none() {
            AppNapActivityState::Unsupported
        } else if held.failed.is_some() {
            AppNapActivityState::Failed
        } else if held.token.is_some() {
            AppNapActivityState::Held
        } else {
            AppNapActivityState::None
        }
    }

    fn tell_state(&self, held: &mut HeldActivity) {
        let state = self.state_of(held);
        if held.last_told == Some(state) {
            return;
        }
        held.last_told = Some(state);
        if let Some(tell) = &self.on_state_change {
            tell(state);
        }
    }

    /// The class of the error.
    fn fail(&self, held: &mut HeldActivity, error: NativeCallError, stage: AppNapFailureStage) -> String {
        let error = error.caught();
        let name = error_name_of(&error).to_owned();
        held.failed = Some(name.clone());
        (self.reporter)(&error, stage);
        name
    }
}

impl AppNapSwitch for AppNapActivity {
    fn begin(&self) {
        let Some(calls) = &self.calls else { return };
        let mut held = self.held.lock();
        if held.failed.is_some() || held.token.is_some() {
            return;
        }
        match calls.begin() {
            Ok(token) => held.token = Some(token),
            Err(error) => {
                self.fail(&mut held, error, AppNapFailureStage::Begin);
            }
        }
        self.tell_state(&mut held);
    }

    fn end(&self) {
        let mut held = self.held.lock();
        // After a failed check an activity stays held until the app quits, as in the original.
        if held.failed.is_some() {
            return;
        }
        if let Some(Err(error)) = held.token.take().map(AppNapToken::end) {
            self.fail(&mut held, error, AppNapFailureStage::End);
        }
        self.tell_state(&mut held);
    }
}

/// Tells another process to hold its activity whenever this one does (`mirrorAppNapHold`). The search index runs
/// in one that has no holder of its own.
pub struct MirroredAppNap<Follower> {
    pub activity: Arc<dyn AppNapSwitch>,
    /// Told true and false after the activity itself. Its failure is reported and changes nothing here.
    pub follower: Follower,
    pub reporter: AppNapReporter,
}

impl<Follower> MirroredAppNap<Follower>
where
    Follower: Fn(bool) -> Result<(), CaughtError> + Send + Sync,
{
    fn tell(&self, is_held: bool) {
        if let Err(error) = (self.follower)(is_held) {
            (self.reporter)(&error, AppNapFailureStage::Holder);
        }
    }
}

impl<Follower> AppNapSwitch for MirroredAppNap<Follower>
where
    Follower: Fn(bool) -> Result<(), CaughtError> + Send + Sync,
{
    fn begin(&self) {
        self.activity.begin();
        self.tell(true);
    }

    fn end(&self) {
        self.activity.end();
        self.tell(false);
    }
}

/// Holds the activity while an agent works. A quit does nothing here: the activity ends with the process.
///
/// The original catches what the activity throws. A switch reports its own failures here, so none reaches it.
pub struct AppNapHolder {
    inner: Arc<Holder>,
}

struct Holder {
    switch: Box<dyn AppNapSwitch>,
    tail: Duration,
    runtime: Handle,
    state: Mutex<HolderState>,
}

#[derive(Default)]
struct HolderState {
    active: HashSet<String>,
    is_held: bool,
    /// The wait that ends the hold.
    tail: Option<AbortHandle>,
    is_disposed: bool,
}

impl AppNapHolder {
    /// `tail` is [`TAIL`], except in tests.
    #[must_use]
    pub fn new(switch: Box<dyn AppNapSwitch>, tail: Duration, runtime: Handle) -> Self {
        Self {
            inner: Arc::new(Holder {
                switch,
                tail,
                runtime,
                state: Mutex::default(),
            }),
        }
    }

    pub fn note_activity(&self, session_id: &str, activity: ActivityState) {
        let mut state = self.inner.state.lock();
        if is_active(Some(activity)) {
            state.active.insert(session_id.to_owned());
        } else {
            state.active.remove(session_id);
        }
        self.reconcile(&mut state);
    }

    /// The session exited or was removed. A crash leaves no word that it went idle.
    pub fn note_session_gone(&self, session_id: &str) {
        let mut state = self.inner.state.lock();
        state.active.remove(session_id);
        self.reconcile(&mut state);
    }

    /// Stops acting. A held activity stays until the process ends.
    pub fn dispose(&self) {
        let mut state = self.inner.state.lock();
        state.is_disposed = true;
        state.clear_tail();
    }

    fn reconcile(&self, state: &mut HolderState) {
        if state.is_disposed {
            return;
        }
        if !state.active.is_empty() {
            state.clear_tail();
            if !state.is_held {
                state.is_held = true;
                self.inner.switch.begin();
            }
            return;
        }
        if !state.is_held || state.tail.is_some() {
            return;
        }
        let (holder, tail) = (Arc::downgrade(&self.inner), self.inner.tail);
        let waiting = self.inner.runtime.spawn(async move {
            tokio::time::sleep(tail).await;
            if let Some(holder) = holder.upgrade() {
                holder.end_after_tail(tokio::task::id());
            }
        });
        state.tail = Some(waiting.abort_handle());
    }
}

impl Holder {
    /// `waited` names the wait, because one that was called off can already be past its sleep.
    fn end_after_tail(&self, waited: tokio::task::Id) {
        let mut state = self.state.lock();
        if state.tail.as_ref().map(AbortHandle::id) != Some(waited) {
            return;
        }
        state.tail = None;
        state.is_held = false;
        self.switch.end();
    }
}

impl HolderState {
    fn clear_tail(&mut self) {
        if let Some(tail) = self.tail.take() {
            tail.abort();
        }
    }
}

/// Feeds the holder from the sessions of this app (`attachToSessionManager`). It stops when the result is dropped.
#[must_use]
pub fn attach_app_nap(holder: Arc<AppNapHolder>, sessions: &dyn SessionEvents) -> Box<dyn Send + Sync> {
    sessions.listen(Box::new(move |event| match event {
        SessionEvent::Activity { session_id, activity } => holder.note_activity(session_id, activity),
        SessionEvent::Exit { session_id } | SessionEvent::Removed { session_id } => {
            holder.note_session_gone(session_id);
        }
        _ => {}
    }))
}

/// Asks another process for its self-check, and waits as long as it is told. None when it cannot be reached.
pub type AppNapCheckRequester<'a> =
    &'a (dyn Fn(Duration) -> Later<Result<Option<AppNapCheckResult>, CaughtError>> + Send + Sync);

/// The self-check that runs once the start of the app has settled (`runAppNapSelfChecks`).
pub struct AppNapSelfChecks<'a> {
    pub activity: &'a AppNapActivity,
    /// None when no process runs the terminals.
    pub pty_host: Option<AppNapCheckRequester<'a>>,
    /// None when no process runs the search index.
    pub retrieval_worker: Option<AppNapCheckRequester<'a>>,
    pub reporter: &'a AppNapReporter,
    /// Marks every later report, because a process is not covered (`noteAppNapProcessFailure`).
    pub note_process_failure: &'a (dyn Fn() + Send + Sync),
    /// One line for each process. The test of the packaged app reads them, so their words are fixed.
    pub log: &'a (dyn Fn(&str) + Send + Sync),
}

impl AppNapSelfChecks<'_> {
    pub async fn run(&self) {
        self.say("main", &self.activity.self_check());
        self.check("pty host", self.pty_host).await;
        self.check("retrieval worker", self.retrieval_worker).await;
    }

    async fn check(&self, process: &str, requester: Option<AppNapCheckRequester<'_>>) {
        let answer = match requester {
            Some(request) => request(CHECK_TIMEOUT).await,
            None => Ok(None),
        };
        let result = match answer {
            Ok(Some(result)) => result,
            Ok(None) => {
                return (self.log)(&format!(
                    "[APP-NAP] {process} activity check skipped: no {process}"
                ));
            }
            Err(error) => {
                (self.reporter)(&error, AppNapFailureStage::Check);
                AppNapCheckResult::failed(error_name_of(&error))
            }
        };
        if result.outcome == AppNapCheckOutcome::Failed {
            (self.note_process_failure)();
        }
        self.say(process, &result);
    }

    fn say(&self, process: &str, result: &AppNapCheckResult) {
        let outcome = match result.outcome {
            AppNapCheckOutcome::Passed => "passed".to_owned(),
            AppNapCheckOutcome::Unsupported => "skipped: unsupported".to_owned(),
            AppNapCheckOutcome::Failed => {
                format!("failed: {}", result.error_name.as_deref().unwrap_or("Error"))
            }
        };
        (self.log)(&format!("[APP-NAP] {process} activity check {outcome}"));
    }
}
