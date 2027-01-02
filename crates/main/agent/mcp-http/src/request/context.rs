//! What a tool can do in one project. The commands behind the tools are another crate's.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use kangentic_agent_launch::running_work::{ApprovalDeed, OwnerApproval, ProjectInQuestion};
use kangentic_artifacts::artifacts::design_roles::DesignRole;
use kangentic_artifacts::originals::brought::OriginalInput;
use kangentic_artifacts::originals::pane::PaneKit;
use kangentic_db_repositories::RepositoryError;
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_shared_types::{ProjectBoard, Swimlane, Task};
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::error::ToolError;
use crate::request::board_changes::BoardAsked;
use crate::tools::browser_capture_file::DeliveredCapture;

/// What a command answers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CommandResponse {
    pub success: bool,
    /// `Null` when the command has no data to give.
    pub data: Value,
    pub error: Option<String>,
    pub message: Option<String>,
    pub picture: Option<Picture>,
}

/// A picture for the agent to look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub base64: String,
    /// `image/png` or `image/jpeg`.
    pub mime_type: String,
}

/// Puts a PNG where the caller's agent can open it.
pub type SavePicture =
    Arc<dyn Fn(Vec<u8>) -> BoxFuture<'static, Result<DeliveredCapture, ToolError>> + Send + Sync>;

/// What a tool adds to a project's context for one call. The original spreads these over the context.
#[derive(Clone, Default)]
pub struct CallFacts {
    /// Whether an agent makes the call, for the commands that ask.
    pub is_agent: bool,
    /// The task whose agent calls.
    pub task_id: Option<String>,
    /// The same task, for a command that writes to a board and is not told which. The resolved project fills it, and
    /// only for a call that names no project.
    pub own_board_task_id: Option<String>,
    /// The session that calls.
    pub session_id: Option<String>,
    pub design_role: Option<DesignRole>,
    /// The page of the caller's browser, for `artifact_original` with no file named.
    pub captured_original: Option<OriginalInput>,
    /// The design kit of that page, or why the page gave none, for `artifact_kit`.
    pub captured_kit: Option<Result<PaneKit, String>>,
    /// For `artifact_picture`.
    pub save_picture: Option<SavePicture>,
}

/// The answer to a command, once it is there.
pub type Answering = BoxFuture<'static, Result<CommandResponse, ToolError>>;

/// A task of one project that is to go to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMove {
    /// Its number or its id.
    pub task: String,
    /// The column it lands in. To Do without one.
    pub column: Option<String>,
    /// The board of the other project, by name or id.
    pub board: Option<String>,
    pub target_project_id: String,
}

/// What the question about such a move names, and who asks it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectMoveAsker {
    pub source: ProjectInQuestion,
    pub target: ProjectInQuestion,
    /// The task whose agent calls. It cannot move its own.
    pub task_id: Option<String>,
}

/// One project, as the tools see it.
pub trait CommandContext: Send + Sync {
    /// Starts `commandHandlers[command]`, or `None` when no command has that name.
    fn run(&self, command: &str, params: Map<String, Value>, facts: CallFacts)
    -> Option<Answering>;

    /// Runs `work` on the project's database.
    ///
    /// # Errors
    /// When the database does not open.
    fn with_database(&self, work: &mut dyn FnMut(&Connection)) -> Result<(), ToolError>;

    /// The one board of this project that a call means.
    ///
    /// # Errors
    /// When the name fits none, when several are there and none is named, or when they cannot be read.
    fn board(&self, asked: BoardAsked) -> BoxFuture<'static, Result<ProjectBoard, ToolError>>;

    /// `resolveColumn`: the board's column of this name, or its To Do without one. `None` when it has no such column.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn column(&self, board_id: &str, name: Option<&str>) -> Result<Option<Swimlane>, ToolError>;

    /// `resolveTask`: the task with this number or id.
    ///
    /// # Errors
    /// When the board cannot be read.
    fn task(&self, reference: &str) -> Result<Option<Task>, ToolError>;

    /// `columnWithAgentState`: a column's name, with what the task's agent does when that is known.
    fn column_with_agent_state(&self, column: &str, agent_state: Option<&str>) -> String;

    /// What the user has to say yes to before the task goes, or `None` for one that loses nothing. An error says why it
    /// may not go at all.
    fn describe_project_move(
        &self,
        asked: &ProjectMove,
        asker: ProjectMoveAsker,
    ) -> BoxFuture<'static, Result<Option<ApprovalDeed>, ToolError>>;

    /// Moves a task of this project to another one. `may_end_work` says that the user agreed to what it loses.
    fn move_task_to_project(&self, asked: &ProjectMove, may_end_work: bool) -> Answering;

    /// Whether the user said yes to this in the conversation of this session.
    fn deed_approval(
        &self,
        caller_session_id: &str,
        deed: &ApprovalDeed,
    ) -> BoxFuture<'static, Result<OwnerApproval, ToolError>>;

    /// `agentPathsOf(context)`: where the project's agents find its files.
    fn agent_paths(&self) -> AgentPaths;
}

/// What `work` finds in the project's database.
pub(crate) fn in_database<Found>(
    context: &dyn CommandContext,
    mut work: impl FnMut(&Connection) -> Result<Found, RepositoryError>,
) -> Result<Found, ToolError> {
    let mut found = None;
    context.with_database(&mut |connection| found = Some(work(connection)))?;
    match found {
        Some(found) => Ok(found?),
        None => Err(ToolError::new("The project's database was not read.")),
    }
}
