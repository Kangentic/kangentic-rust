//! Keeping the computer from going to sleep by itself while an agent runs (`stay-awake-blocker.ts`,
//! `stay-awake-holder.ts` and `stay-awake-main.ts`). The screen may still go off.
//!
//! macOS and Linux do what Chromium does for Electron's `powerSaveBlocker`, which the original calls. Windows gets
//! a power request that also holds on a laptop with Modern Standby, and falls back to Chromium's when that fails.

use std::collections::HashSet;
use std::sync::Arc;

use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::{Session, SessionStatus};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

use super::NativeCallError;
use crate::outside::{ErrorReports, ReportLevel, ReportTags, SessionEvent, SessionEvents};

/// What the system lists as the reason. Fixed text, never the name of a task or a project.
///
/// Electron's own blocker says "Electron" here on macOS and Linux, which this app is not.
pub const STAY_AWAKE_REASON: &str = "Kangentic: an agent is running";

/// The lines a holder logs. The test of the packaged app reads them.
pub const HOLD_STARTED: &str = "[STAY-AWAKE] hold started";
pub const HOLD_RELEASED: &str = "[STAY-AWAKE] hold released";

/// Where a failure happened, which is the report's `stage`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StayAwakeFailureStage {
    Start,
    Stop,
}

impl StayAwakeFailureStage {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
        }
    }
}

pub type StayAwakeReporter = Arc<dyn Fn(&CaughtError, StayAwakeFailureStage) + Send + Sync>;

/// `stayAwakeReporter`
#[must_use]
pub fn stay_awake_reporter(reports: Arc<dyn ErrorReports>) -> StayAwakeReporter {
    Arc::new(move |error, stage| {
        let tags = ReportTags::from([("stage", stage.as_str().to_owned())]);
        reports.report("stay_awake", error, tags, ReportLevel::Error);
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StayAwakeBlockerState {
    Held,
    None,
    Failed,
}

/// Keeps the computer awake between `hold` and `release`. It reports or logs its own failures.
pub trait StayAwakeBlocker: Send + Sync {
    fn hold(&self);
    fn release(&self);
    fn state(&self) -> StayAwakeBlockerState;
}

/// Ends when it is dropped.
pub type Hold = Box<dyn Send + Sync>;

/// Electron's `powerSaveBlocker` for `prevent-app-suspension`. As there, a failure shows only in the log.
pub trait PowerSaveBlocker: Send + Sync {
    fn start(&self) -> Hold;
}

/// One hold of a [`PowerSaveBlocker`] at a time (`createElectronStayAwakeBlocker`).
pub struct PlainBlocker {
    blocker: Box<dyn PowerSaveBlocker>,
    hold: Mutex<Option<Hold>>,
}

impl PlainBlocker {
    #[must_use]
    pub fn new(blocker: Box<dyn PowerSaveBlocker>) -> Self {
        Self {
            blocker,
            hold: Mutex::default(),
        }
    }
}

impl StayAwakeBlocker for PlainBlocker {
    fn hold(&self) {
        self.hold.lock().get_or_insert_with(|| self.blocker.start());
    }

    fn release(&self) {
        self.hold.lock().take();
    }

    fn state(&self) -> StayAwakeBlockerState {
        if self.hold.lock().is_some() {
            StayAwakeBlockerState::Held
        } else {
            StayAwakeBlockerState::None
        }
    }
}

/// Makes the power requests of Windows.
pub trait PowerRequests: Send + Sync {
    /// # Errors
    /// When Windows makes none.
    fn create(&self) -> Result<Box<dyn PowerRequest>, NativeCallError>;
}

/// A request for the system to stay on, which holds between `set` and `clear`.
pub trait PowerRequest: Send {
    /// # Errors
    /// When Windows refuses.
    fn set(&self) -> Result<(), NativeCallError>;

    /// # Errors
    /// When Windows refuses.
    fn clear(&self) -> Result<(), NativeCallError>;

    /// Ends the request, also one that is still set.
    ///
    /// # Errors
    /// When Windows refuses.
    fn close(self: Box<Self>) -> Result<(), NativeCallError>;
}

/// The blocker of Windows (`createWin32PowerRequestBlocker`).
///
/// The original loads the native library at the first hold, which can fail. Here it is linked, so there is no
/// `load` stage.
pub struct PowerRequestBlocker {
    requests: Box<dyn PowerRequests>,
    fallback: Box<dyn StayAwakeBlocker>,
    reporter: StayAwakeReporter,
    state: Mutex<PowerRequestState>,
}

#[derive(Default)]
struct PowerRequestState {
    /// Made at the first hold, and used again for the next ones.
    request: Option<Box<dyn PowerRequest>>,
    is_held: bool,
    /// From the first failure on, the fallback does the work.
    has_failed: bool,
}

impl PowerRequestBlocker {
    #[must_use]
    pub fn new(
        requests: Box<dyn PowerRequests>,
        fallback: Box<dyn StayAwakeBlocker>,
        reporter: StayAwakeReporter,
    ) -> Self {
        Self {
            requests,
            fallback,
            reporter,
            state: Mutex::default(),
        }
    }

    fn set(&self, state: &mut PowerRequestState) -> Result<(), NativeCallError> {
        let request = match state.request.take() {
            Some(request) => request,
            None => self.requests.create()?,
        };
        state.request.insert(request).set()
    }

    fn fail(
        &self,
        state: &mut PowerRequestState,
        error: NativeCallError,
        stage: StayAwakeFailureStage,
    ) {
        (self.reporter)(&error.caught(), stage);
        // A request whose set or clear failed can still be set, and would then keep the computer awake until the
        // app quits. Closing it ends it.
        if let Some(Err(error)) = state.request.take().map(PowerRequest::close) {
            (self.reporter)(&error.caught(), StayAwakeFailureStage::Stop);
        }
        state.has_failed = true;
    }
}

impl StayAwakeBlocker for PowerRequestBlocker {
    fn hold(&self) {
        let mut state = self.state.lock();
        if !state.has_failed && !state.is_held {
            match self.set(&mut state) {
                Ok(()) => state.is_held = true,
                Err(error) => self.fail(&mut state, error, StayAwakeFailureStage::Start),
            }
        }
        if state.has_failed {
            self.fallback.hold();
        }
    }

    fn release(&self) {
        let mut state = self.state.lock();
        if state.is_held {
            state.is_held = false;
            if let Some(Err(error)) = state.request.as_ref().map(|request| request.clear()) {
                self.fail(&mut state, error, StayAwakeFailureStage::Stop);
            }
        }
        if state.has_failed {
            self.fallback.release();
        }
    }

    fn state(&self) -> StayAwakeBlockerState {
        let state = self.state.lock();
        if state.has_failed {
            return match self.fallback.state() {
                StayAwakeBlockerState::Held => StayAwakeBlockerState::Held,
                _ => StayAwakeBlockerState::Failed,
            };
        }
        if state.is_held {
            StayAwakeBlockerState::Held
        } else {
            StayAwakeBlockerState::None
        }
    }
}

/// Holds while the setting is on and any session runs: a task's agent, a Command Terminal or a workflow's agent,
/// here or on a host. A session that waits, is paused or has ended does not hold.
///
/// A quit does nothing here: the hold ends with the process. The original catches what the blocker throws. A
/// blocker reports its own failures here, so none reaches the holder.
pub struct StayAwakeHolder {
    blocker: Box<dyn StayAwakeBlocker>,
    log: Box<dyn Fn(&'static str) + Send + Sync>,
    state: Mutex<HolderState>,
}

struct HolderState {
    running: HashSet<String>,
    is_enabled: bool,
    is_held: bool,
}

impl StayAwakeHolder {
    #[must_use]
    pub fn new(
        blocker: Box<dyn StayAwakeBlocker>,
        is_enabled: bool,
        log: Box<dyn Fn(&'static str) + Send + Sync>,
    ) -> Self {
        Self {
            blocker,
            log,
            state: Mutex::new(HolderState {
                running: HashSet::new(),
                is_enabled,
                is_held: false,
            }),
        }
    }

    pub fn note_session(&self, session_id: &str, status: SessionStatus) {
        let mut state = self.state.lock();
        if status == SessionStatus::Running {
            state.running.insert(session_id.to_owned());
        } else {
            state.running.remove(session_id);
        }
        self.reconcile(&mut state);
    }

    /// Replaces what is known with the list `sessions` gives. It is asked once it is this call's turn, so an older
    /// list never overwrites a newer one.
    pub fn resync(&self, sessions: impl FnOnce() -> Vec<Session>) {
        let mut state = self.state.lock();
        let running = sessions()
            .into_iter()
            .filter(|session| session.status == SessionStatus::Running);
        state.running = running.map(|session| session.id).collect();
        self.reconcile(&mut state);
    }

    pub fn set_enabled(&self, is_enabled: bool) {
        let mut state = self.state.lock();
        state.is_enabled = is_enabled;
        self.reconcile(&mut state);
    }

    #[must_use]
    pub fn is_held(&self) -> bool {
        self.state.lock().is_held
    }

    fn reconcile(&self, state: &mut HolderState) {
        let should_hold = state.is_enabled && !state.running.is_empty();
        if should_hold == state.is_held {
            return;
        }
        state.is_held = should_hold;
        if should_hold {
            self.blocker.hold();
            (self.log)(HOLD_STARTED);
        } else {
            self.blocker.release();
            (self.log)(HOLD_RELEASED);
        }
    }
}

/// Feeds the holder from the sessions of this app (`attachStayAwakeToSessionManager`). It stops when the result is
/// dropped.
///
/// An exit reads the whole list again instead of dropping its session, because a late exit of a terminal that was
/// replaced would end the hold while the new agent works. A shell pane runs no agent and never holds.
#[must_use]
pub fn attach_stay_awake(
    holder: Arc<StayAwakeHolder>,
    sessions: &Arc<dyn SessionEvents>,
) -> Box<dyn Send + Sync> {
    let source = Arc::downgrade(sessions);
    let resync = move |holder: &StayAwakeHolder| {
        let Some(source) = source.upgrade() else {
            return;
        };
        holder.resync(|| {
            let mut sessions = source.list_sessions();
            sessions.retain(|session| !is_shell_pane_session(session));
            sessions
        });
    };
    let listening = sessions.listen(Box::new({
        let (holder, resync) = (Arc::clone(&holder), resync.clone());
        move |event| match event {
            SessionEvent::Changed {
                session_id,
                session,
            } => {
                if !is_shell_pane_session(session) {
                    holder.note_session(session_id, session.status);
                }
            }
            SessionEvent::Exit { .. }
            | SessionEvent::Removed { .. }
            | SessionEvent::PtyHostLost
            | SessionEvent::PtyHostRestarted => resync(&holder),
            SessionEvent::Activity { .. } => {}
        }
    }));
    resync(&holder);
    listening
}

/// The one holder of a run of the app (`startStayAwakeOnce`), which the setting reaches.
///
/// It stays locked while the holder is built, so a change of the setting that comes then is not lost.
#[derive(Default)]
pub struct StayAwake(Mutex<Option<StartedHolder>>);

/// The holder, and what feeds it the sessions.
type StartedHolder = (Arc<StayAwakeHolder>, Box<dyn Send + Sync>);

impl StayAwake {
    /// Builds the holder the first time. A second start, after the window was closed and opened again, builds
    /// nothing and gets the same one.
    pub fn start_once(
        &self,
        sessions: &Arc<dyn SessionEvents>,
        build: impl FnOnce() -> StayAwakeHolder,
    ) -> Arc<StayAwakeHolder> {
        let mut started = self.0.lock();
        let (holder, _listening) = started.get_or_insert_with(|| {
            let holder = Arc::new(build());
            let listening = attach_stay_awake(Arc::clone(&holder), sessions);
            (holder, listening)
        });
        Arc::clone(holder)
    }

    /// `applyStayAwakeSetting`. Nothing before the start, which reads the setting itself.
    pub fn apply_setting(&self, is_enabled: bool) {
        if let Some((holder, _)) = &*self.0.lock() {
            holder.set_enabled(is_enabled);
        }
    }
}
