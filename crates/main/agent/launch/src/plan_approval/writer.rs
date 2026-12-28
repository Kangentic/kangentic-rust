use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{Files, is_not_a_directory, is_not_found};
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::{PermissionMode, Session};
use tokio::runtime::Handle;
use tokio::task::AbortHandle;

use super::workflow::{WorkflowNotices, notify_workflows_reading_board};
use super::{
    DecisionHost, DecisionReadCache, DecisionSession, PlanApprovalDecision, PlanApprovalSpawns,
    read_plan_approval_decision,
};
use crate::js;

/// The file in the folder of a session that its plan hook reads.
pub const PLAN_APPROVAL_FILE_NAME: &str = "plan-approval.json";

#[must_use]
pub fn plan_approval_decision_path(session_dir: &str, platform: Platform) -> String {
    platform.join(&[session_dir, PLAN_APPROVAL_FILE_NAME])
}

/// How long changes are collected before one pass. A drag makes several.
const REFRESH_DEBOUNCE: Duration = Duration::from_millis(100);
/// How long after a write that failed the next one is.
const WRITE_RETRY: Duration = Duration::from_secs(1);
/// How many such writes there are in a row. Every new change starts over.
const WRITE_RETRY_LIMIT: u8 = 3;

/// Ends when a file is no longer being read.
pub type OpenRead = Pin<Box<dyn Future<Output = ()> + Send>>;

/// What the writer needs of the app.
pub trait PlanApprovalHost: DecisionHost + WorkflowNotices + Send + Sync + 'static {
    /// Whether the agent of this session can have its plan approved. A session that waits for its start has no
    /// agent yet.
    fn agent_can_approve(&self, session_id: &str) -> bool;

    /// `openReadBlockingRename`: the read that keeps the file from being replaced, when there is one.
    fn open_read_blocking_rename(&self, path: &str) -> Option<OpenRead>;

    /// `safeWriteJson` with `plan_approval` as its source, which reports a write that fails. It must not make the
    /// folder.
    fn write_decision(&self, path: &str, decision: &PlanApprovalDecision) -> bool;
}

#[derive(Debug, Clone)]
struct TrackedSession {
    project_id: String,
    task_id: String,
    decision_path: String,
    /// Where the path came from, for the log.
    folder_source: &'static str,
    folder_missing_logged: bool,
    agent_can_approve: bool,
    bypass_available: bool,
    /// What the file holds.
    decision: Option<PlanApprovalDecision>,
}

#[derive(Debug, Default)]
struct State {
    sessions: IndexMap<String, TrackedSession>,
    refresh_timer: Option<AbortHandle>,
    retry_timer: Option<AbortHandle>,
    retries_left: u8,
    /// The boards whose workflows are told after the next pass.
    boards_to_notify: IndexSet<String>,
    is_disposed: bool,
}

/// Keeps the decision each plan hook reads up to date, for every session that runs. The app has one.
///
/// The app hands it every change: [`Self::note_session`] for each session at the start and when one changes,
/// [`Self::forget_session`] when one ends, [`Self::schedule_refresh`] when a board or the settings change. What
/// the file holds and what [`Self::approves`] says are always the same.
///
/// The folder of a session is made by its start alone. Without it nothing is written and nothing is reported: the
/// project may be gone, and the user decides on the plan.
pub struct PlanApprovalWriter<Host> {
    host: Arc<Host>,
    files: Arc<dyn Files>,
    spawns: Arc<PlanApprovalSpawns>,
    platform: Platform,
    runtime: Handle,
    state: Mutex<State>,
    /// Held for a whole write, and for a whole pass over the sessions, which reads each board once. So an older
    /// decision never replaces a newer one.
    writing: Mutex<()>,
}

impl<Host: PlanApprovalHost> PlanApprovalWriter<Host> {
    /// Has to be called inside a tokio runtime, which its timers run on.
    #[must_use]
    pub fn start(
        host: Arc<Host>,
        files: Arc<dyn Files>,
        spawns: Arc<PlanApprovalSpawns>,
        platform: Platform,
    ) -> Arc<Self> {
        // Asked before a session starts. So its agent counts as able, and as able to go on without permission
        // checks. The user may turn the task's automations on again while the session runs.
        let reader = Arc::clone(&host);
        spawns.set_mode_resolver(move |project_id, task_id| {
            let session = DecisionSession {
                project_id,
                task_id,
                agent_can_approve: true,
                bypass_available: true,
                ignore_disabled_automations: true,
            };
            let decision =
                read_plan_approval_decision(&*reader, &session, &mut DecisionReadCache::new())
                    .map_err(|failure| failure.to_string())?;
            Ok(decision
                .filter(|decision| decision.approve)
                .map(|decision| decision.mode))
        });
        Arc::new(Self {
            host,
            files,
            spawns,
            platform,
            runtime: Handle::current(),
            state: Mutex::new(State {
                retries_left: WRITE_RETRY_LIMIT,
                ..State::default()
            }),
            writing: Mutex::default(),
        })
    }

    /// Whether the next plan of this session is approved.
    #[must_use]
    pub fn approves(&self, session_id: &str) -> bool {
        let state = self.state();
        state
            .sessions
            .get(session_id)
            .is_some_and(|tracked| approves(tracked.decision.as_ref()))
    }

    /// Reads every decision again soon. With a board, the workflows that read it are told as well.
    pub fn schedule_refresh(self: &Arc<Self>, board_project_id: Option<&str>) {
        let mut state = self.state();
        state.retries_left = WRITE_RETRY_LIMIT;
        if let Some(board) = board_project_id.filter(|board| !board.is_empty()) {
            state.boards_to_notify.insert(board.to_owned());
        }
        self.queue_refresh(&mut state);
    }

    /// Ends the writer. It waits for nothing, so the app can call it while it quits.
    pub fn dispose(&self) {
        self.spawns.clear_mode_resolver();
        let mut state = self.state();
        for timer in [state.refresh_timer.take(), state.retry_timer.take()]
            .into_iter()
            .flatten()
        {
            timer.abort();
        }
        state.sessions.clear();
        state.boards_to_notify.clear();
        state.is_disposed = true;
    }

    /// Takes over a session that is new or has changed, and writes its decision when that may be another one.
    /// This reads the board and writes the file, so async code calls it where work may block.
    pub fn note_session(self: &Arc<Self>, session: &Session) {
        if session.transient == Some(true) {
            return;
        }
        let session_id = session.id.as_str();
        // One that rests plans nothing, and its folder may go.
        if !is_live_session_status(session.status) {
            self.state().sessions.shift_remove(session_id);
            return;
        }
        let agent_can_approve = self.host.agent_can_approve(session_id);
        let known = {
            let mut state = self.state();
            state.sessions.get_mut(session_id).map(|tracked| {
                let is_changed = tracked.agent_can_approve != agent_can_approve;
                tracked.agent_can_approve = agent_can_approve;
                is_changed
            })
        };
        match known {
            Some(false) => return,
            Some(true) => {}
            None => {
                let Some(tracked) = self.track(session, agent_can_approve) else {
                    return;
                };
                let mut state = self.state();
                if state.is_disposed {
                    return;
                }
                state.sessions.insert(session_id.to_owned(), tracked);
            }
        }
        self.state().retries_left = WRITE_RETRY_LIMIT;
        self.write(session_id, true);
    }

    /// A session as it is first seen. `None` when nobody knows its folder.
    fn track(&self, session: &Session, agent_can_approve: bool) -> Option<TrackedSession> {
        let (session_dir, folder_source, bypass_available) = match self.spawns.get(&session.id) {
            Some(spawned) => (spawned.session_dir, "record", spawned.bypass_available),
            // Without a note of its start, the folder is where every start makes it.
            None => {
                let project = self.host.project(&session.project_id)?;
                if project.path.is_empty() {
                    return None;
                }
                let folder = [project.path.as_str(), ".kangentic", "sessions", &session.id];
                (self.platform.join(&folder), "derived", false)
            }
        };
        Some(TrackedSession {
            project_id: session.project_id.clone(),
            task_id: session.task_id.clone(),
            decision_path: plan_approval_decision_path(&session_dir, self.platform),
            folder_source,
            folder_missing_logged: false,
            agent_can_approve,
            bypass_available,
            decision: None,
        })
    }

    /// Lets go of a session that ended or was removed.
    pub fn forget_session(&self, session_id: &str) {
        self.state().sessions.shift_remove(session_id);
        self.spawns.forget(session_id);
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn queue_refresh(self: &Arc<Self>, state: &mut State) {
        if state.refresh_timer.is_some() || state.is_disposed {
            return;
        }
        let writer = Arc::clone(self);
        let timer = self.runtime.spawn(async move {
            tokio::time::sleep(REFRESH_DEBOUNCE).await;
            writer.state().refresh_timer = None;
            tokio::task::spawn_blocking(move || writer.refresh());
        });
        state.refresh_timer = Some(timer.abort_handle());
    }

    fn refresh(self: &Arc<Self>) {
        {
            let _writing = self.writing();
            let mut cache = DecisionReadCache::new();
            let session_ids: Vec<String> = self.state().sessions.keys().cloned().collect();
            for session_id in session_ids {
                self.write_in_turn(&session_id, &mut cache, true);
            }
        }
        let boards = std::mem::take(&mut self.state().boards_to_notify);
        for board in boards {
            notify_workflows_reading_board(&*self.host, &board);
        }
    }

    fn writing(&self) -> MutexGuard<'_, ()> {
        self.writing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Writes the decision of one session, from a board read now.
    fn write(self: &Arc<Self>, session_id: &str, waits_for_read: bool) {
        let _writing = self.writing();
        self.write_in_turn(session_id, &mut DecisionReadCache::new(), waits_for_read);
    }

    /// Writes the decision of one session when the file holds another. The caller holds `writing`.
    /// `waits_for_read` is false after such a wait, so a read that never ends delays a write only once.
    fn write_in_turn(
        self: &Arc<Self>,
        session_id: &str,
        cache: &mut DecisionReadCache,
        waits_for_read: bool,
    ) {
        let Some(mut tracked) = self.state().sessions.get(session_id).cloned() else {
            return;
        };
        let decision = self.decide(session_id, &tracked, cache);
        // The folder of a running session can be made anew, without the file.
        if approves(tracked.decision.as_ref()) && !self.files.exists(&tracked.decision_path) {
            tracked.decision = None;
        }
        if tracked.decision.as_ref() == Some(&decision) {
            return;
        }
        let is_written = if self.is_folder_missing(&tracked.decision_path) {
            tracked.decision = None;
            if !tracked.folder_missing_logged {
                tracked.folder_missing_logged = true;
                let (id, source) = (js::first_units(session_id, 8), tracked.folder_source);
                tracing::warn!(
                    "[plan-approval] Session {id} has no session folder (path from {source}), so no decision was written"
                );
            }
            false
        } else {
            let open_read = if waits_for_read {
                self.host.open_read_blocking_rename(&tracked.decision_path)
            } else {
                None
            };
            if let Some(open_read) = open_read {
                self.keep(session_id, tracked);
                self.write_after(session_id, open_read);
                return;
            }
            self.replace_file(&mut tracked, decision)
        };
        self.keep(session_id, tracked);
        if is_written {
            self.state().retries_left = WRITE_RETRY_LIMIT;
        } else {
            self.schedule_retry();
        }
    }

    /// Whether the file holds the decision now.
    fn replace_file(&self, tracked: &mut TrackedSession, decision: PlanApprovalDecision) -> bool {
        if self.host.write_decision(&tracked.decision_path, &decision) {
            tracked.decision = Some(decision);
            tracked.folder_missing_logged = false;
            return true;
        }
        // A file that says yes when the answer is no has to go. Without one the user decides.
        if !decision.approve && approves(tracked.decision.as_ref()) {
            let removed = self.files.remove_file(&tracked.decision_path);
            if removed.map_or_else(|error| is_not_found(&error), |()| true) {
                tracked.decision = None;
            }
        }
        false
    }

    /// Decides and writes again once the read has ended.
    fn write_after(self: &Arc<Self>, session_id: &str, open_read: OpenRead) {
        let (writer, session_id) = (Arc::clone(self), session_id.to_owned());
        self.runtime.spawn(async move {
            open_read.await;
            tokio::task::spawn_blocking(move || writer.write(&session_id, false));
        });
    }

    /// A board that cannot be read approves nothing.
    fn decide(
        &self,
        session_id: &str,
        tracked: &TrackedSession,
        cache: &mut DecisionReadCache,
    ) -> PlanApprovalDecision {
        let session = DecisionSession {
            project_id: &tracked.project_id,
            task_id: &tracked.task_id,
            agent_can_approve: tracked.agent_can_approve,
            bypass_available: tracked.bypass_available,
            ignore_disabled_automations: false,
        };
        let decision =
            read_plan_approval_decision(&*self.host, &session, cache).unwrap_or_else(|failure| {
                let id = js::first_units(session_id, 8);
                tracing::warn!(
                    "[plan-approval] Could not read the decision for session {id}: {failure}"
                );
                None
            });
        decision.unwrap_or_else(|| PlanApprovalDecision {
            approve: false,
            mode: PermissionMode::Default.into(),
            detail: None,
        })
    }

    /// Stores what a write found out, when the session is still there.
    fn keep(&self, session_id: &str, written: TrackedSession) {
        if let Some(tracked) = self.state().sessions.get_mut(session_id) {
            tracked.decision = written.decision;
            tracked.folder_missing_logged = written.folder_missing_logged;
        }
    }

    /// Whether the folder of the file is not there. Another failure is left for the write, which reports it.
    fn is_folder_missing(&self, path: &str) -> bool {
        let stat = self.files.stat(&self.platform.dirname(path));
        stat.is_err_and(|error| is_not_found(&error) || is_not_a_directory(&error))
    }

    fn schedule_retry(self: &Arc<Self>) {
        let mut state = self.state();
        if state.retry_timer.is_some() || state.retries_left == 0 || state.is_disposed {
            return;
        }
        state.retries_left -= 1;
        let writer = Arc::clone(self);
        let timer = self.runtime.spawn(async move {
            tokio::time::sleep(WRITE_RETRY).await;
            let mut state = writer.state();
            state.retry_timer = None;
            writer.queue_refresh(&mut state);
        });
        state.retry_timer = Some(timer.abort_handle());
    }
}

fn approves(decision: Option<&PlanApprovalDecision>) -> bool {
    decision.is_some_and(|decision| decision.approve)
}
