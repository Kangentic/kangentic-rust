//! What starting the sessions of a project asks of the rest of the app.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::IntervalSweep;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_launch::launch::ShimLauncher;
use kangentic_agent_launch::prompt::{
    ExpiredConversationRecapInput, ExpiredConversationRecapSources,
    build_expired_conversation_recap,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_database::Stamps;
use kangentic_db_repositories::SessionRepository;
use kangentic_pty_lifecycle::lifecycle::adapter_lifecycle::CommandHolds;
use kangentic_pty_lifecycle::spawn::spawn_failure_handler::SpawnRequest;
use kangentic_shared_types::{
    AppConfig, BoardProfile, OrUnknown, Secret, SessionStatus, StartBlockedReason, SuspendedBy,
    Task, Workflow,
};
use kangentic_transition_engine::cleanup::cleanup_outside::TaskLock;
use kangentic_transition_engine::project_rows::ProjectRows;
use kangentic_transition_engine::sessions::session_disk::SessionDisk;
use kangentic_transition_engine::spawn::spawn_preamble::SpawnPreambleProjectDefaults;
use kangentic_transition_engine::transition_engine::{FindAgent, StartAccounts, StartHosts};
use std::cell::RefCell;

use super::missing_worktree::StartupWorktrees;

/// A session the app has now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    pub id: String,
    pub task_id: String,
    pub status: SessionStatus,
}

/// A session that is shown as paused, with no process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuspendedPlaceholder {
    pub task_id: String,
    pub project_id: String,
    pub cwd: String,
    pub start_blocked_reason: Option<OrUnknown<StartBlockedReason>>,
    /// `None` when whoever asks does not say.
    pub suspended_by: Option<OrUnknown<SuspendedBy>>,
}

/// A session that was started, or put in the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartedSession {
    pub id: String,
    pub status: SessionStatus,
}

/// The terminals (`SessionManager`).
pub trait StartupSessions {
    fn sessions(&self) -> Vec<ListedSession>;

    /// Whether the task has a session in any state.
    fn has_session_for_task(&self, task_id: &str) -> bool;

    /// `findLiveSessionByTaskId`: whether the task has a session that runs or waits to.
    fn has_live_session(&self, task_id: &str) -> bool;

    /// The shell the user chose.
    fn shell(&self) -> LocalBoxFuture<'_, Result<String, Caught>>;

    /// An [`AbortError`](kangentic_agent_common::shared::abort_utils::AbortError) by name says that the session was
    /// ended while it started.
    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'_, Result<StartedSession, Caught>>;

    /// # Errors
    /// When it cannot be shown.
    fn register_suspended_placeholder(
        &self,
        placeholder: SuspendedPlaceholder,
    ) -> Result<(), Caught>;

    /// Tells of a turn that began before the session had a row.
    ///
    /// # Errors
    /// When the turn cannot be stored.
    fn reannounce_open_turn(&self, session_id: &str) -> Result<(), Caught>;
}

/// The settings (`ConfigManager`).
pub trait StartupSettings {
    /// # Errors
    /// When they cannot be read.
    fn load(&self) -> Result<AppConfig, Caught>;

    /// With the project's own over them.
    ///
    /// # Errors
    /// When they cannot be read.
    fn effective(&self, project_path: &str) -> Result<AppConfig, Caught>;
}

/// Which step of a start failed before the agent ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreflightCause {
    FirstAgent,
    Discovery,
    Prepare,
    Spawn,
    UnknownAgent,
}

impl PreflightCause {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::FirstAgent => "recovery_first_agent",
            Self::Discovery => "recovery_discovery",
            Self::Prepare => "recovery_prepare",
            Self::Spawn => "recovery_spawn",
            Self::UnknownAgent => "unknown_agent",
        }
    }
}

/// `reportPreflightFailure`, always with the start path `startup_recovery`.
#[derive(Debug, Clone)]
pub struct PreflightFailure {
    pub cause: PreflightCause,
    pub error: Option<Caught>,
    pub agent: Option<String>,
    pub agent_cli_version: Option<String>,
}

/// The rest of the app.
pub trait StartupApp {
    fn is_shutting_down(&self) -> bool;

    /// `withTaskLock`: only one change of a task is made at a time. It ends when the answer is dropped.
    fn lock_task<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, TaskLock>;

    /// `isMoveInFlight(taskId) || isResumeInFlight(taskId)`
    fn is_board_spawn_in_flight(&self, task_id: &str) -> bool;

    fn report_preflight_failure(&self, failure: PreflightFailure);

    /// `appendCallerSession`: the MCP server's address, with the session that calls it.
    fn caller_url(&self, server_url: Option<&str>, session_id: &str) -> Option<String>;
}

/// What the automations have to know of a turn of a new session. The app has [`TurnRecords`](super::TurnRecords).
pub trait StartupTurns {
    /// `recordKangenticTypedInProject`: what the agent gets as input came from the app, and not from the user.
    fn note_typed(&self, project_id: &str, session_id: &str, text: &str);

    /// `markRecapSession`: the session's first turn only answers a recap.
    fn mark_recap(&self, session_id: &str);

    /// `carryInterruptedTurn`: the turn a restart cut off goes on in the new session. A failure is reported.
    fn carry_interrupted_turn(
        &self,
        sessions: &SessionRepository<'_>,
        from_record_id: &str,
        to_record_id: &str,
    );
}

/// The workflows (`workflow-home.ts`).
pub trait StartupWorkflows {
    fn is_task_held_by_pause(&self, task: &Task, project_id: &str) -> bool;

    /// # Errors
    /// When the database of the workflow's project fails.
    fn workflow_of_task(&self, task: &Task, project_id: &str) -> Result<Option<Workflow>, Caught>;
}

/// Writes the recap of a conversation that is gone.
pub type Recap = Rc<dyn Fn(ExpiredConversationRecapInput) -> LocalBoxFuture<'static, String>>;

/// The [`Recap`] that reads these sources.
pub fn recap_from<Sources: ExpiredConversationRecapSources + 'static>(sources: Sources) -> Recap {
    let sources = Rc::new(sources);
    Rc::new(move |input| {
        let sources = Rc::clone(&sources);
        Box::pin(async move { build_expired_conversation_recap(&input, &*sources).await })
    })
}

/// The app's MCP server, as an agent of the project reaches it.
#[derive(Debug, Clone)]
pub struct McpEndpoint {
    pub url: String,
    pub token: Secret,
}

/// The project whose sessions start.
#[derive(Debug, Clone)]
pub struct StartupProject {
    pub id: String,
    pub path: String,
    pub defaults: SpawnPreambleProjectDefaults,
    pub profiles: Vec<BoardProfile>,
    pub mcp: Option<McpEndpoint>,
}

/// What the app has one of.
pub struct StartupParts {
    pub rows: Rc<dyn ProjectRows>,
    pub stamps: Rc<dyn Stamps>,
    pub agents: FindAgent,
    pub sessions: Rc<dyn StartupSessions>,
    pub settings: Rc<dyn StartupSettings>,
    pub accounts: Rc<dyn StartAccounts>,
    pub hosts: Rc<dyn StartHosts>,
    pub worktrees: Rc<dyn StartupWorktrees>,
    pub workflows: Rc<dyn StartupWorkflows>,
    pub turns: Rc<dyn StartupTurns>,
    pub app: Rc<dyn StartupApp>,
    /// `createExpiredRecapSources(projectId)`, made again for each pass.
    pub recap_of_project: Rc<dyn Fn(&str) -> Recap>,
    pub holds: Rc<CommandHolds>,
    pub shims: Arc<ShimLauncher>,
    pub disk: SessionDisk,
    pub usage: Arc<dyn UsageEvents>,
    /// Remembers which projects were swept since the app started.
    pub interval_sweep: Rc<RefCell<IntervalSweep>>,
    pub clock: Arc<dyn Clock>,
    pub time_zone: jiff::tz::TimeZone,
    /// A packaged app logs no times.
    pub is_packaged: bool,
}

impl StartupParts {
    pub(super) fn platform(&self) -> Platform {
        self.disk.platform
    }

    /// `fs.existsSync`. It answers in place, as a read of the rows does, so that nothing comes between it and what is
    /// done with the answer.
    pub(super) fn exists(&self, path: &str) -> bool {
        self.disk.files.exists(path)
    }

    pub(super) fn count_spawn_failure(&self, agent: &str, reason: &'static str) {
        let props: UmamiProps = [("agent", agent), ("reason", reason)]
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value.into()))
            .collect();
        self.usage.track_event("spawn_failed", Some(props));
    }
}
