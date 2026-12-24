//! What this crate asks of the rest of the app: one trait for each part that owns the answers.
//!
//! What `kangentic-automations` and `kangentic-workflow-core` already ask of the same parts is taken from there.

use futures_util::future::LocalBoxFuture;
use kangentic_shared_types::{LeftoverProcessReport, Session, StoredCliTarget};

pub use kangentic_automations::app::{AppState, Failure, FixedTags, Reports};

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

    /// `getSessionPathContext`
    fn path_context(&self, session_id: &str) -> Option<SessionPathContext>;

    /// `endCommandTerminal`
    fn end_command_terminal(&self, session_id: &str);

    /// `endShellPane`
    fn end_shell_pane(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;
}
