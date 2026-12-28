//! What this crate asks of the rest of the app: one trait for each part that owns the answers.
//!
//! What `kangentic-automations` and `kangentic-workflows` already ask of the same parts is taken from there.

use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::cli_target::CliPlace;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_config::outside::Later;
use kangentic_shared_types::{
    AutoCommandResultNotice, ConversationExpiredNotice, LeftoverProcessReport, Session,
    SessionEvent, SessionUsage, SpawnWarningKind, StoredCliTarget,
};
use kangentic_transition_engine::agent::Asked;
use kangentic_transition_engine::column_capacity::ColumnHolder;
use kangentic_transition_engine::transition_engine::LaunchAgent;

pub use kangentic_automations::app::{AppState, Failure, FixedTags, Reports};
pub use kangentic_transition_engine::cleanup_outside::TaskLock;
pub use kangentic_transition_engine::main_thread::Listening;
pub use kangentic_workflows::agent_app::McpConnection;

/// The source of `handlerStepReporter`: a step of a handler that failed and did not stop it.
pub const HANDLER_STEP: &str = "handler_step";

/// `currentProjectId` and `currentProjectPath` of the `IpcContext`: the project the main window shows.
pub trait OpenProject {
    fn id(&self) -> Option<String>;

    fn path(&self) -> Option<String>;

    /// Sets both to `null`.
    fn close(&self);
}

/// The app's main window.
pub trait MainWindow {
    fn is_destroyed(&self) -> bool;

    /// `webContents.id`
    fn page_id(&self) -> u32;

    /// Sends `IPC.PROJECT_LIST_CHANGED`.
    fn project_list_changed(&self);

    /// Sends `IPC.TASK_CHANGED_IN_OTHER_WINDOW`.
    ///
    /// # Errors
    /// When the page is gone.
    fn task_changed_in_other_window(&self, project_id: &str) -> Result<(), Failure>;

    /// Sends `IPC.LEFTOVER_PROCESSES_REPORT`, which `sendToRenderer` drops once the window is closed.
    ///
    /// # Errors
    /// When the page is gone.
    fn leftover_processes(&self, report: &LeftoverProcessReport) -> Result<(), Failure>;

    /// Sends `IPC.TASK_AUTO_COMMAND_RESULT`.
    ///
    /// # Errors
    /// When the page is gone.
    fn auto_command_result(&self, notice: &AutoCommandResultNotice) -> Result<(), Failure>;

    /// Sends `IPC.TASK_SPAWN_BLOCKED`.
    fn spawn_blocked(&self, task_id: &str, title: &str, reason: &str, project_id: Option<&str>);

    /// Sends `IPC.TASK_SPAWN_WARNING`.
    fn spawn_warning(
        &self,
        task_id: &str,
        message: &str,
        project_id: Option<&str>,
        kind: SpawnWarningKind,
    );

    /// Sends `IPC.TASK_CONVERSATION_EXPIRED`.
    fn conversation_expired(&self, notice: &ConversationExpiredNotice);

    /// Broadcasts `IPC.BROWSER_PANE_CLOSE_REQUEST`, which reaches the detached windows too.
    ///
    /// # Errors
    /// When a page is gone.
    fn close_browser_panes(&self, project_id: &str, owner_keys: &[String]) -> Result<(), Failure>;
}

/// `getSessionPathContext`: where the paths that a session prints are.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionPathContext {
    pub project_id: String,
    /// `commandCwd`
    pub command_folder: String,
    pub shell: String,
    pub cli_target: Option<StoredCliTarget>,
}

/// `sessionManager`, as far as this crate asks it.
pub trait Sessions {
    /// `listSessions`
    fn list(&self) -> Vec<Session>;

    /// `getSession`
    fn get(&self, session_id: &str) -> Option<Session>;

    /// `getSessionAgentName`
    fn agent_name(&self, session_id: &str) -> Option<String>;

    /// `getSessionCliTarget`
    fn cli_target(&self, session_id: &str) -> Option<StoredCliTarget>;

    /// `getSessionHomeAccountId`: the login its terminal was started with.
    fn home_account_id(&self, session_id: &str) -> Option<String>;

    /// `getSessionPathContext`
    fn path_context(&self, session_id: &str) -> Option<SessionPathContext>;

    /// `reportedPlanMode`: whether the agent last said that it plans. `None` when it has said nothing.
    fn reported_plan_mode(&self, session_id: &str) -> Option<bool>;

    /// `endCommandTerminal`
    fn end_command_terminal(&self, session_id: &str);

    /// `endShellPane`
    fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// A session in the queue: `QueuedInput`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedStart {
    /// The session's.
    pub id: String,
    pub project_id: String,
    pub task_id: String,
    /// `isColumnExempt`: a Command Terminal, a workflow's own agent and a shell pane belong to no column.
    pub column_exempt: bool,
}

/// `sessionManager`, for the agent limit of a column.
pub trait ColumnSlots {
    /// `columnBlocks`: the column holds the task back, whatever room the app has.
    fn blocks(&self, project_id: &str, task_id: &str) -> bool;

    /// `listColumnHolders`
    fn holders(&self) -> Vec<ColumnHolder>;

    /// `listColumnClaims`: the tasks of a project that hold a slot or wait for one.
    fn claims(&self, project_id: &str) -> HashSet<String>;

    /// `listQueuedInputs`, first in line first.
    fn queued(&self) -> Vec<QueuedStart>;
}

/// Told a session, with what it was when the app still knows.
pub type SessionListener = Rc<dyn Fn(&str, Option<&Session>)>;

/// Told a session and what its agent did.
pub type EventListener = Rc<dyn Fn(&str, &SessionEvent)>;

/// Told a session and what it has used.
pub type UsageListener = Rc<dyn Fn(&str, &SessionUsage)>;

/// The conversation that a session's agent opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSessionReport<'a> {
    pub session_id: &'a str,
    pub task_id: &'a str,
    pub project_id: &'a str,
    pub agent_session_id: &'a str,
}

/// What `sessionManager` tells. Each listens until its answer is dropped.
pub trait SessionEvents {
    /// `session-removed`
    fn on_removed(&self, listener: SessionListener) -> Listening;

    /// `session-changed`
    fn on_changed(&self, listener: SessionListener) -> Listening;

    /// `agent-session-id`
    fn on_agent_session_id(&self, listener: Rc<dyn Fn(AgentSessionReport<'_>)>) -> Listening;

    /// `event`
    fn on_event(&self, listener: EventListener) -> Listening;

    /// `usage`
    fn on_usage(&self, listener: UsageListener) -> Listening;
}

/// `withTaskLock`: one piece of work at a time for each task, in the order they asked.
pub trait TaskLocks {
    /// Takes the task's place in line at once. The work that has the lock ends when the answer is dropped.
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock>;
}

/// A background session to stop.
#[derive(Debug, Clone, PartialEq)]
pub struct BackgroundStop {
    pub agent_session_id: String,
    pub cli_path: String,
    /// The environment of the login it runs on. `None` is the app's own.
    pub env: Option<Environment>,
}

/// An adapter's `stopBackgroundSession`. True when its CLI stopped one.
pub type BackgroundStopper =
    Arc<dyn Fn(BackgroundStop) -> Later<Result<bool, AnyError>> + Send + Sync>;

/// An agent's adapter, as far as this crate asks it.
pub trait ServiceAgent: LaunchAgent {
    /// `backgroundSessionOf`: the background session a conversation went on in. `None` for an agent without it.
    fn background_session_of<'a>(
        &'a self,
        _agent_session_id: &'a str,
        _cwd: &'a str,
        _place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, Option<String>>> {
        None
    }

    /// `stopBackgroundSession`. There for an agent whose `stops_background_sessions` says so.
    fn background_stopper(&self) -> Option<BackgroundStopper> {
        None
    }

    /// `onWorktreeRemoved`: drops what the agent's CLI remembers of the folder, in its home at `place`. `None`
    /// for an agent that remembers nothing.
    fn on_worktree_removed<'a>(
        &'a self,
        _worktree_path: &'a str,
        _place: Option<&'a CliPlace>,
    ) -> Option<Asked<'a, ()>> {
        None
    }

    /// `sweepRemovedFolderTrust`: drops what the agent's CLI remembers of folders that are gone, and says how many
    /// those were. `None` for an agent that remembers nothing.
    fn sweep_removed_folder_trust(&self) -> Option<Asked<'_, usize>> {
        None
    }

    /// The agent has the app's tools when it reads its first prompt: it has a `kangenticMcp`, and no
    /// `kangenticMcpMissesFirstTurn`.
    fn has_tools_on_first_turn(&self) -> bool {
        false
    }
}

/// `agentRegistry`
pub trait Agents {
    fn get(&self, name: &str) -> Option<Rc<dyn ServiceAgent>>;

    /// `list`: the names, in the order of the registry.
    fn names(&self) -> Vec<String>;

    /// `getBySessionType`: the first agent whose sessions are recorded as this type.
    fn get_by_session_type(&self, session_type: &str) -> Option<Rc<dyn ServiceAgent>> {
        let agents = self.names().into_iter().filter_map(|name| self.get(&name));
        agents
            .into_iter()
            .find(|agent| agent.session_type() == session_type)
    }
}

/// `mcpServerHandle`: the app's own tools, as an agent reaches them.
pub trait ToolServer {
    /// `urlForProject(projectId)` and `token`. `None` while the server does not run.
    fn connection(&self, project_id: &str) -> Option<McpConnection>;
}
