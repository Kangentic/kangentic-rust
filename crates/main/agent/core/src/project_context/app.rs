//! What a project's tools ask of the rest of the app, one trait for each part that owns the answers.
//!
//! A method that answers a future does what it does before its first wait when that future is first polled.

use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_commands::app::MovedSettings;
use kangentic_agent_common::Platform;
use kangentic_agent_launch::running_work::{ApprovalDeed, ApprovalTask, OwnerApproval};
use kangentic_app_traits::{Announcements, PartError, Projects, Settings};
use kangentic_artifacts::outside::TaskLocks;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::config::{BoardFileError, PriorityLevelLookup, PrunedReferences, Values};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::TaskArtifacts;
use kangentic_pr::linking::PrLinkRequest;
use kangentic_project_boards::ProjectBoardService;
use kangentic_remote_hosts::files::host_transfer::HostAccessLookup;
use kangentic_remote_hosts::hosting::port_forward_plan::PortForwardPlan;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{
    BoardPromptChange, BoardPromptChangeResult, BoardPromptFiles, GitTaskChangesResult,
    PrLinkResult, Swimlane, SwimlaneRole, Task, TaskMoveInput, TaskSetRuntimeOverrideResult,
};
use kangentic_workflows::agent::agent_app::Background;

use super::ContextError;
use super::commands::ToolCommands;
use super::deletes::TaskEnds;
use super::services::TaskServices;

/// The app around the projects' tools.
#[derive(Clone)]
pub struct ContextApp {
    pub platform: Platform,
    pub projects: Arc<dyn Projects>,
    pub settings: Arc<dyn Settings>,
    pub files: Rc<dyn SavedFiles>,
    /// The windows, and whoever else follows a board.
    pub announcements: Arc<dyn Announcements>,
    pub domains: Rc<dyn AgentLinks>,
    pub sessions: Rc<dyn AgentSlotSessions>,
    pub rows: Rc<dyn BoardRows>,
    pub messages: Rc<dyn AgentMessages>,
    pub approvals: Rc<dyn Approvals>,
    pub running_agents: Rc<dyn RunningAgents>,
    pub task_work: Rc<dyn TaskWork>,
    pub task_services: Rc<dyn TaskServices>,
    pub task_ends: Rc<dyn TaskEnds>,
    pub task_artifacts: Rc<dyn TaskArtifacts>,
    pub task_locks: Arc<dyn TaskLocks>,
    pub pull_requests: Rc<dyn PullRequestLinks>,
    /// The search worker.
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub hosts: HostAccessLookup,
    pub background: Rc<dyn Background>,
    pub commands: Rc<dyn ToolCommands>,
    /// What makes, changes and deletes the boards of a project.
    pub project_boards: Rc<dyn Fn() -> ProjectBoardService>,
    /// `setPriorityLevelLookup`: the names of a project's own priorities.
    pub priority_levels: Option<PriorityLevelLookup>,
    /// `issueLinkServers`
    pub issue_link_servers: Rc<dyn Fn() -> IssueLinkServers>,
    /// `getPortForwardPlan`
    pub port_forwards: Rc<dyn Fn() -> Option<PortForwardPlan>>,
}

/// What was taken out of the Board Profiles with a column, and the profiles before and after.
#[derive(Debug, Clone, Default)]
pub struct PrunedProfiles {
    pub taken_out: PrunedReferences,
    pub before: Vec<Values>,
    pub after: Vec<Values>,
}

/// The files the app's settings and the projects' boards are saved in.
pub trait SavedFiles {
    /// `getDefaultBaseBranchForPath`
    fn board_base_branch(&self, project_path: &str) -> Option<String>;

    /// `getBoardProfiles`
    fn board_profiles(&self, project_path: &str) -> Vec<Values>;

    /// `catchUpWithFiles`: takes over what a pull brought to the board's files of a project that is not open.
    ///
    /// # Errors
    /// When the database fails.
    fn catch_up<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), ContextError>>;

    /// `setBoardProfiles`
    ///
    /// # Errors
    /// When the board's file cannot be read or written.
    fn set_board_profiles(
        &self,
        profiles: Vec<Values>,
        project_path: &str,
    ) -> Result<(), BoardFileError>;

    /// `pruneDeletedColumnFromProfiles`. A write that fails is reported there, and nothing was taken out then.
    fn prune_deleted_column(&self, column: &DeletedColumn, project_path: &str) -> PrunedProfiles;

    /// `readProjectPromptFiles`
    fn prompts(&self, project_path: &str) -> BoardPromptFiles;

    /// `applyProjectBoardPromptChange`, with the text of the starters in English. The windows are told.
    ///
    /// # Errors
    /// When a file cannot be written.
    fn change_prompts(
        &self,
        project_path: &str,
        change: &BoardPromptChange,
    ) -> Result<BoardPromptChangeResult, BoardFileError>;

    /// `writeBackForProject`: why the board was not written to its file, or `None` when it was.
    fn write_board(&self, project_id: &str, project_path: &str) -> Option<String>;

    /// `removeLocalColumn`
    fn remove_local_column(&self, project_id: &str, project_path: &str, column_id: &str);

    /// `configManager.save({ backlog: { labelColors } })`
    fn save_label_colors(&self, colors: &IndexMap<String, String>);
}

/// Looks at the links agents add to tasks.
pub trait AgentLinks {
    /// `reportUnrecognisedArtifactDomains(urls, 'agent')`
    fn report_domains(&self, urls: &[&str]);
}

/// The session manager, as far as the slots and the turns of the agents go.
pub trait AgentSlotSessions {
    /// `agentSlotsInUse`
    fn slots_in_use(&self) -> usize;

    /// `queuedCount`
    fn queued(&self) -> usize;

    /// `workTurnStartedAt`, in milliseconds since 1970.
    fn work_turn_started_at(&self, session_id: &str) -> Option<i64>;

    /// `drainQueue`: starts the agents that wait, where there is room now.
    fn drain_queue(&self);
}

/// The rows of a project's board: `getProjectRepos`.
pub trait BoardRows {
    /// The column a task is in. `None` when there is no such task.
    ///
    /// # Errors
    /// When the project's database cannot be read, here and below.
    fn column_of_task(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> Result<Option<String>, ContextError>;

    /// # Errors
    /// See [`BoardRows::column_of_task`].
    fn column_name(
        &self,
        project_id: &str,
        column_id: &str,
    ) -> Result<Option<String>, ContextError>;
}

/// What agents are told, and who told them.
pub trait AgentMessages {
    /// `taskAgentState`
    ///
    /// # Errors
    /// When the task's session cannot be read.
    fn agent_state(
        &self,
        project_id: &str,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, ContextError>;

    /// `deliverTaskEditNote`: what the agent was doing.
    ///
    /// # Errors
    /// When the note could not be kept.
    fn note_edit(
        &self,
        project_id: &str,
        task: &Task,
        note: &str,
    ) -> Result<TaskAgentState, ContextError>;

    /// `deliverMessageAfterMove`, which nobody waits for.
    fn deliver_after_move(&self, project_id: &str, task_id: &str, column_name: &str, message: &str);

    /// `isOwnersCall`: whether the owner asked for what this session does.
    fn is_owners_call(&self, session_id: Option<String>) -> LocalBoxFuture<'static, bool>;
}

/// The owner's yes, read from the conversation of the agent that asks.
pub trait Approvals {
    /// `resolveOwnerApproval`
    fn resolve<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, OwnerApproval>;

    /// `resolveDeedApproval`
    fn resolve_deed<'a>(
        &'a self,
        caller_session_id: &'a str,
        deed: &'a ApprovalDeed,
    ) -> LocalBoxFuture<'a, OwnerApproval>;
}

/// The links between tasks and pull requests, of every project.
pub trait PullRequestLinks {
    /// `linkPRForTask`
    ///
    /// # Errors
    /// When the task cannot be read or written, here and below.
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        request: &'a PrLinkRequest,
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, PartError>>;

    /// `linkPromotedPullRequest`
    ///
    /// # Errors
    /// See [`PullRequestLinks::link`].
    fn link_promoted<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, PartError>>;

    /// `isConnectorPullRequestUrl`
    fn is_pull_request_url(&self, url: &str) -> bool;
}

/// Agents that run already, when the settings they run with change.
pub trait RunningAgents {
    /// `propagateBoardProfileChange`
    fn profiles_changed(&self, previous: &[Values], profiles: &[Values], project_id: &str);

    /// `propagateStrategyToLiveSessions` with the reason `MCP_UPDATE_COLUMN`, and with what
    /// `buildColumnStrategyChanges` finds between the two.
    fn column_changed(&self, project_id: &str, before: &Swimlane, after: &Swimlane);

    /// `applyTaskSettingsToLiveSession`. The caller holds the task's lock.
    ///
    /// # Errors
    /// When it failed. A refusal is an answer.
    fn apply_task_settings<'a>(
        &'a self,
        project_id: &'a str,
        project_path: &'a str,
        task_id: &'a str,
        moved: MovedSettings,
    ) -> LocalBoxFuture<'a, Result<TaskSetRuntimeOverrideResult, ContextError>>;
}

/// A move that an agent asked for: the arguments of `handleTaskMove`, whose origin is `agent`.
pub struct AgentMove {
    pub input: TaskMoveInput,
    pub project_id: String,
    pub project_path: String,
    pub mover_is_task_agent: bool,
    pub mover_session_id: Option<String>,
    /// A message follows, so the column sends none of its own.
    pub carries_message: bool,
    /// Whether the owner asked for it. The answer may come after the move has registered.
    pub owner_requested: LocalBoxFuture<'static, bool>,
}

/// The work behind a task's own window: its moves, and what it changed.
pub trait TaskWork {
    /// `handleTaskMove`
    ///
    /// # Errors
    /// When the task did not move.
    fn move_task(&self, asked: AgentMove) -> LocalBoxFuture<'static, Result<(), ContextError>>;

    /// `readTaskChanges`, without links to the commits.
    ///
    /// # Errors
    /// When git did not say.
    fn changes<'a>(
        &'a self,
        project_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, ContextError>>;
}
