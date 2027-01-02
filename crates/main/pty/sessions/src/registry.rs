//! The rows of every session the app knows, in the order they were added.

mod managed_session;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use indexmap::IndexMap;
use kangentic_activity_tracking::local_time::iso_text;
use kangentic_pty_lifecycle::agent_parser::AgentParser;
use kangentic_pty_lifecycle::session_row::{NewSession, SessionRow, SessionRows};
use kangentic_shared_domain::sessions::{is_live_session_status, takes_no_agent_slot};
use kangentic_shared_types::{
    EventType, IdleReason, Number, OrUnknown, PermissionMode, PromptReason, Session, SessionEvent,
    SessionRecord, SessionRecordStatus, SessionStatus, ShellPaneOwner, StartBlockedReason,
    SuspendedBy,
};
use serde::Serialize;

use crate::agent::SessionAgent;
pub use managed_session::{AgentRanBy, LauncherPresence, ManagedSession};

/// Whether the app made this event with no hook behind it: the stand-in for a prompt that the output tracker
/// makes, or one of the app's own idles.
#[must_use]
pub fn is_synthetic_session_event(event: &SessionEvent) -> bool {
    let detail = event.detail.as_deref();
    match event.r#type.known() {
        Some(EventType::Prompt) => detail == Some(PromptReason::PtyActivity.as_str()),
        Some(EventType::Idle) => {
            let own = [IdleReason::Prompt, IdleReason::Silence, IdleReason::Timeout];
            own.iter().any(|reason| detail == Some(reason.as_str()))
        }
        _ => false,
    }
}

/// `isLiveSession`: whether another start for the same task would collide with this one.
#[must_use]
pub fn is_live_session(session: Option<&Session>) -> bool {
    session.is_some_and(|session| is_live_session_status(session.status))
}

/// What a suspend does to the session's record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum SuspendDbAction {
    /// It ran and can be resumed.
    Suspend,
    /// It was queued, so no agent ran under it.
    ExitQueued,
    Noop,
}

#[must_use]
pub fn decide_suspend_db_action(record: Option<&SessionRecord>) -> SuspendDbAction {
    let Some(record) = record else {
        return SuspendDbAction::Noop;
    };
    let can_resume = record
        .agent_session_id
        .as_ref()
        .is_some_and(|id| !id.is_empty());
    match record.status.known() {
        Some(SessionRecordStatus::Running | SessionRecordStatus::Exited) if can_resume => {
            SuspendDbAction::Suspend
        }
        Some(SessionRecordStatus::Queued) => SuspendDbAction::ExitQueued,
        _ => SuspendDbAction::Noop,
    }
}

/// The entries of the project's sessions.
#[must_use]
pub fn filter_cache_by_project<T>(
    cache: IndexMap<String, T>,
    project_of: impl Fn(&str) -> Option<String>,
    project_id: &str,
) -> IndexMap<String, T> {
    let is_of_project = |session_id: &str| project_of(session_id).as_deref() == Some(project_id);
    cache
        .into_iter()
        .filter(|(session_id, _)| is_of_project(session_id))
        .collect()
}

/// A suspended row for a task with no live session, so that it can still be resumed.
#[derive(Debug, Clone, Default)]
pub struct SuspendedPlaceholderInput {
    pub task_id: String,
    pub project_id: String,
    pub cwd: String,
    /// Why the task does not run, when that is more than a pause.
    pub start_blocked_reason: Option<StartBlockedReason>,
    pub suspended_by: Option<SuspendedBy>,
}

/// A row for whoever needs a field that [`Session`] leaves out, such as the agent's name.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedSessionSummary {
    pub id: String,
    pub task_id: String,
    pub project_id: String,
    pub status: SessionStatus,
    pub started_at: String,
    pub exit_code: Option<Number>,
    pub start_blocked_reason: Option<StartBlockedReason>,
    pub suspended_by: Option<SuspendedBy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_slow: Option<bool>,
    pub agent_name: Option<String>,
    pub isolated_swimlane_id: Option<String>,
    pub transient: bool,
    pub workflow_id: Option<String>,
    pub shell_for: Option<ShellPaneOwner>,
    pub design_agent_for: Option<String>,
    pub command_terminal_slot: Option<String>,
    pub command_terminal_branch: Option<String>,
    pub command_terminal_label: Option<String>,
}

impl From<&ManagedSession> for ManagedSessionSummary {
    fn from(session: &ManagedSession) -> Self {
        Self {
            id: session.id.clone(),
            task_id: session.task_id.clone(),
            project_id: session.project_id.clone(),
            status: session.status.get(),
            started_at: session.started_at.clone(),
            exit_code: session.exit_code.get().map(Number::from),
            start_blocked_reason: session.start_blocked_reason.get(),
            suspended_by: session.suspended_by.get(),
            start_slow: session.shown_start_slow(),
            agent_name: session.agent_name.clone(),
            isolated_swimlane_id: session.isolated_swimlane_id.clone().flatten(),
            transient: session.transient,
            workflow_id: session.workflow_id.clone(),
            shell_for: session.shell_for.clone(),
            design_agent_for: session.design_agent_for.clone(),
            command_terminal_slot: session.command_terminal_slot.clone(),
            command_terminal_branch: session.command_terminal_branch.borrow().clone(),
            command_terminal_label: session.command_terminal_label.borrow().clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct SessionCounts {
    pub active: usize,
    pub suspended: usize,
    pub total: usize,
}

/// `SessionRegistry`
#[derive(Default)]
pub struct SessionRegistry {
    rows: RefCell<IndexMap<String, Rc<ManagedSession>>>,
    /// Every row that somebody still holds, those that have left `rows` included.
    made: RefCell<Vec<Weak<ManagedSession>>>,
    agents: RefCell<Vec<Weak<dyn SessionAgent>>>,
}

fn address_of<T: ?Sized>(pointer: *const T) -> *const () {
    pointer.cast()
}

impl SessionRegistry {
    /// An agent that a start is about to be made with. The row of that start then holds it as this crate's
    /// kind of agent too.
    pub(crate) fn note_agent(&self, agent: &Rc<dyn SessionAgent>) {
        let mut agents = self.agents.borrow_mut();
        agents.retain(|known| known.strong_count() > 0);
        let address = address_of(Rc::as_ptr(agent));
        if !agents
            .iter()
            .any(|known| address_of(known.as_ptr()) == address)
        {
            agents.push(Rc::downgrade(agent));
        }
    }

    fn agent_of(&self, parser: &Rc<dyn AgentParser>) -> Option<Rc<dyn SessionAgent>> {
        let address = address_of(Rc::as_ptr(parser));
        let agents = self.agents.borrow();
        let known = agents
            .iter()
            .find(|known| address_of(known.as_ptr()) == address);
        known.and_then(Weak::upgrade)
    }

    /// A row with this id is replaced, and the new one takes its place in the order.
    pub fn set(&self, session: ManagedSession) -> Rc<ManagedSession> {
        let session = Rc::new(session);
        let mut made = self.made.borrow_mut();
        made.retain(|row| row.strong_count() > 0);
        made.push(Rc::downgrade(&session));
        let replaced = self
            .rows
            .borrow_mut()
            .insert(session.id.clone(), session.clone());
        // Its end can call back.
        drop(made);
        drop(replaced);
        session
    }

    pub fn get(&self, session_id: &str) -> Option<Rc<ManagedSession>> {
        self.rows.borrow().get(session_id).cloned()
    }

    /// Whether there was one.
    pub fn delete(&self, session_id: &str) -> bool {
        let removed = self.rows.borrow_mut().shift_remove(session_id);
        removed.is_some()
    }

    pub fn has(&self, session_id: &str) -> bool {
        self.rows.borrow().contains_key(session_id)
    }

    pub fn clear(&self) {
        let rows = self.rows.take();
        drop(rows);
    }

    /// The rows as they are now.
    pub fn values(&self) -> Vec<Rc<ManagedSession>> {
        self.rows.borrow().values().cloned().collect()
    }

    /// The row that a contract of the spawn crate handed back, which may have left the registry. An id would
    /// not do, because a later session can take it.
    pub(crate) fn row_of(&self, row: &Rc<dyn SessionRow>) -> Option<Rc<ManagedSession>> {
        let address = address_of(Rc::as_ptr(row));
        let made = self.made.borrow();
        made.iter()
            .find(|known| address_of(known.as_ptr()) == address)
            .and_then(Weak::upgrade)
    }

    fn first(&self, is_wanted: impl Fn(&ManagedSession) -> bool) -> Option<Rc<ManagedSession>> {
        self.rows
            .borrow()
            .values()
            .find(|session| is_wanted(session))
            .cloned()
    }

    pub fn find_by_task_id(&self, task_id: &str) -> Option<Rc<ManagedSession>> {
        self.first(|session| session.task_id == task_id)
    }

    /// Every row of the task.
    pub fn list_by_task_id(&self, task_id: &str) -> Vec<Rc<ManagedSession>> {
        let rows = self.rows.borrow();
        let of_task = rows.values().filter(|session| session.task_id == task_id);
        of_task.cloned().collect()
    }

    /// The task's first row that runs or waits to, whatever stale row comes before it.
    pub fn find_live_session_by_task_id(&self, task_id: &str) -> Option<Session> {
        self.first(|session| session.task_id == task_id && session.is_live())
            .map(|session| session.to_session())
    }

    /// Whether anything runs in the project or waits to, one that is still hidden included.
    pub(crate) fn has_live_session_in_project(&self, project_id: &str) -> bool {
        self.first(|session| session.project_id == project_id && session.is_live())
            .is_some()
    }

    pub fn has_session_for_task(&self, task_id: &str) -> bool {
        self.find_by_task_id(task_id).is_some()
    }

    /// Whether the task has a live session that is not being ended.
    pub fn has_live_session_for_task(&self, task_id: &str) -> bool {
        self.first(|session| {
            session.task_id == task_id && session.is_live() && !session.intentional_exit.get()
        })
        .is_some()
    }

    /// Whether the session is ending or has nothing that runs, so that what its terminal still prints is not
    /// for a viewer.
    pub fn is_session_teardown_in_flight(&self, session_id: &str) -> bool {
        self.get(session_id).is_none_or(|session| {
            session.status.get() != SessionStatus::Running || session.intentional_exit.get()
        })
    }

    pub fn session_project_id(&self, session_id: &str) -> Option<String> {
        self.get(session_id)
            .map(|session| session.project_id.clone())
    }

    pub fn session_task_id(&self, session_id: &str) -> Option<String> {
        self.get(session_id).map(|session| session.task_id.clone())
    }

    pub fn session_agent_name(&self, session_id: &str) -> Option<String> {
        self.get(session_id)?.agent_name.clone()
    }

    pub fn session_permission_mode(&self, session_id: &str) -> Option<OrUnknown<PermissionMode>> {
        self.get(session_id)?.permission_mode.clone()
    }

    pub fn session(&self, session_id: &str) -> Option<Session> {
        self.get(session_id).map(|session| session.to_session())
    }

    pub fn list_sessions(&self) -> Vec<Session> {
        let rows = self.rows.borrow();
        rows.values().map(|session| session.to_session()).collect()
    }

    pub fn list_managed_summaries(&self) -> Vec<ManagedSessionSummary> {
        let rows = self.rows.borrow();
        rows.values()
            .map(|session| ManagedSessionSummary::from(&**session))
            .collect()
    }

    pub fn session_counts(&self) -> SessionCounts {
        let rows = self.rows.borrow();
        let count = |status| {
            rows.values()
                .filter(|session| session.status.get() == status)
                .count()
        };
        SessionCounts {
            active: count(SessionStatus::Running),
            suspended: count(SessionStatus::Suspended),
            total: rows.len(),
        }
    }

    /// How many agent slots are taken.
    pub fn count_running(&self) -> usize {
        let takes_slot = |session: &&Rc<ManagedSession>| {
            session.status.get() == SessionStatus::Running && !takes_no_agent_slot(&***session)
        };
        self.rows.borrow().values().filter(takes_slot).count()
    }

    /// Adds a suspended row in place of the task's exited ones. A task that has any other row keeps it, and
    /// gets none.
    pub fn register_suspended_placeholder(
        &self,
        input: SuspendedPlaceholderInput,
        now_ms: f64,
    ) -> Option<Rc<ManagedSession>> {
        let existing = self.list_by_task_id(&input.task_id);
        if existing
            .iter()
            .any(|row| row.status.get() != SessionStatus::Exited)
        {
            return None;
        }
        for row in existing {
            self.delete(&row.id);
        }
        Some(self.set(ManagedSession {
            id: uuid::Uuid::new_v4().to_string(),
            task_id: input.task_id,
            project_id: input.project_id,
            command_cwd: input.cwd.clone(),
            cwd: input.cwd,
            started_at: iso_text(now_ms).unwrap_or_default(),
            start_blocked_reason: Cell::new(input.start_blocked_reason),
            suspended_by: Cell::new(input.suspended_by),
            ..ManagedSession::placeholder()
        }))
    }
}

impl SessionRows for SessionRegistry {
    fn get(&self, session_id: &str) -> Option<Rc<dyn SessionRow>> {
        self.get(session_id)
            .map(|session| session as Rc<dyn SessionRow>)
    }

    fn list_by_task_id(&self, task_id: &str) -> Vec<Rc<dyn SessionRow>> {
        let rows = self.list_by_task_id(task_id).into_iter();
        rows.map(|session| session as Rc<dyn SessionRow>).collect()
    }

    fn add(&self, session: NewSession) -> Rc<dyn SessionRow> {
        let agent = session
            .agent_parser
            .as_ref()
            .and_then(|parser| self.agent_of(parser));
        self.set(ManagedSession {
            agent,
            ..session.into()
        })
    }

    fn delete(&self, session_id: &str) {
        self.delete(session_id);
    }
}
