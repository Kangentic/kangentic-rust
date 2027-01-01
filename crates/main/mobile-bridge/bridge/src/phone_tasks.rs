//! What a phone does to a task, and what it sends to a task's agent.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_commands::{CommandResponse, StagedAttachment};
use kangentic_git_worktrees::git::local_only_commits::LocalBranch;
use kangentic_git_worktrees::git::remote_worktree::WorktreeOwner;
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_mobile_bridge_relay::uploads::paste::PasteSessions;
use kangentic_mobile_bridge_relay::uploads::store::UploadStore;
use kangentic_protocol::wire::payloads::StartSessionOutcome;
use kangentic_shared_types::{
    CommandTerminalHistoryEntry, GitPendingChangesResult, Number, OrUnknown, PRState,
    SpawnTransientSessionResult, TaskMoveInput,
};
use serde_json::{Map, Value};

use crate::app::Asked;

/// Work that has begun, whether or not somebody waits for its end.
pub type Work<T> = LocalBoxFuture<'static, Asked<T>>;

/// A move of a task on a board the app knows.
#[derive(Debug, Clone, PartialEq)]
pub struct PhoneMove {
    pub input: TaskMoveInput,
    pub project_id: String,
    pub project_path: String,
}

/// What a start came to.
pub struct TaskStart {
    pub outcome: StartSessionOutcome,
    /// The start itself, when an agent is starting.
    pub settled: Option<Work<()>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseOutcome {
    /// Nothing ran.
    NotLive,
    /// Whoever asked did not want it any more.
    Declined,
    Paused,
}

/// The pull request of a task, as far as it says which commits are safe.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkedPullRequest {
    pub number: Option<Number>,
    pub state: Option<OrUnknown<PRState>>,
    pub url: Option<String>,
    pub head_shas: Vec<String>,
}

/// What git is told when it looks for unsaved work. It never asks anybody for a password.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct UnsavedWorkProbe {
    /// Whose worktree it has to be.
    pub owner: Option<WorktreeOwner>,
    /// Whether the branch is deleted with the worktree. `None` when that does not matter.
    pub auto_cleanup: Option<bool>,
    pub pull_request: Option<LinkedPullRequest>,
}

/// The board's own ways to move a task and to start and end its agent.
pub trait PhoneTasks {
    /// Calls `on_committed` once the task is on its new place, long before the agent of the column runs.
    fn move_task(&self, asked: PhoneMove, on_committed: Box<dyn FnOnce()>) -> Work<()>;

    /// The person asked for the agent.
    fn start(&self, project_id: &str, task_id: &str) -> Work<TaskStart>;

    /// The person only opened the task, so nothing starts that they did not ask for.
    fn open(&self, project_id: &str, task_id: &str) -> Work<TaskStart>;

    /// Calls `on_accepted` once the pause is certain, before the agent has ended.
    fn pause(
        &self,
        project_id: &str,
        task_id: &str,
        on_accepted: Box<dyn FnOnce()>,
    ) -> Work<PauseOutcome>;

    /// What the worktree has that is nowhere else.
    fn unsaved_in_worktree(
        &self,
        worktree: &str,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult>;

    /// The same for a branch that is not checked out.
    fn unsaved_on_branch(
        &self,
        project_path: &str,
        branch: LocalBranch,
        probe: UnsavedWorkProbe,
    ) -> Work<GitPendingChangesResult>;
}

/// A message for the next agent of a task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageToHold {
    pub project_id: String,
    pub task_id: String,
    pub text: String,
    /// The session the person wrote it to, while that is about to run.
    pub sent_to_session: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Held {
    Kept,
    Refused { error: String },
}

pub trait PhoneMessages {
    /// # Errors
    /// When the message cannot be written down.
    fn hold(&self, message: MessageToHold) -> Asked<Held>;

    /// Types the text into the session as the person's own and presses Enter. `leading_packets` are pasted
    /// before it, one by one.
    fn submit(&self, session_id: &str, text: &str, leading_packets: Vec<String>) -> Work<()>;
}

/// The agents that run at the root of a project and on no task.
pub trait PhoneTerminals {
    /// Starts one with nobody at the desk, so nothing of it may ask or wait long. With the id of a conversation
    /// it goes on with that one.
    fn start(
        &self,
        project_id: &str,
        agent_session_id: Option<&str>,
    ) -> Work<SpawnTransientSessionResult>;

    /// The ended conversations that can go on, the newest first.
    fn earlier(&self, project_id: &str) -> Work<Vec<CommandTerminalHistoryEntry>>;
}

/// One call of a board tool.
#[derive(Debug, Clone)]
pub struct ToolCall {
    /// The command's own name.
    pub tool: String,
    pub params: Map<String, Value>,
    /// Files the phone uploaded, for the task the tool writes.
    pub attachments: Vec<StagedAttachment>,
}

/// Runs a tool on one project, as a phone's call.
pub type ToolRun = Box<dyn FnOnce(ToolCall) -> Work<CommandResponse>>;

pub trait PhoneTools {
    /// The project that is open on the desktop.
    fn open_project(&self) -> Option<String>;

    /// `None` when there is no such project.
    ///
    /// # Errors
    /// When the global database cannot be read.
    fn of_project(&self, project_id: &str) -> Asked<Option<ToolRun>>;
}

/// The files phones upload, and where they are pasted.
#[derive(Clone)]
pub struct PhoneUploads {
    pub store: UploadStore,
    pub files: Arc<dyn UploadFiles>,
    pub sessions: Arc<dyn PasteSessions>,
}

/// The parts a phone acts through.
#[derive(Clone)]
pub struct PhoneActions {
    pub tasks: Rc<dyn PhoneTasks>,
    pub messages: Rc<dyn PhoneMessages>,
    pub terminals: Rc<dyn PhoneTerminals>,
    pub tools: Rc<dyn PhoneTools>,
    pub uploads: PhoneUploads,
}
