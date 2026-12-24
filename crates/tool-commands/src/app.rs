//! What the commands ask of the rest of the app for one project, one trait for each part, so that they can be
//! connected one at a time. What has landed of it is connected already.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_app_config::config::{PriorityLevel, PrunedReferences};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_database::Stamps;
use kangentic_db_repositories::FailureLog;
use kangentic_pty_host::dev_ports::{DevPortLedger, DevPortRange, PortProbe};
use kangentic_remote_hosts::host_paths::AgentPaths;
use kangentic_remote_hosts::host_transfer::HostAccess;
use kangentic_remote_hosts::port_forward_plan::PortForwardPlan;
use kangentic_search_index::task_knowledge::TaskKnowledge;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{
    AppConfigBacklogPriority, AutomationRunAgainResult, BoardPromptChange, BoardPromptChangeResult,
    BoardPromptFiles, Number, Swimlane, SwimlaneRole, Task,
};
use kangentic_workflow_core::app::Databases;

use crate::error::CommandError;
use crate::profiles::Values;

/// The app around the commands of one project.
pub struct App {
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub databases: Rc<dyn Databases>,
    /// Where the agents of the project work.
    pub paths: AgentPaths,
    pub remote: Rc<dyn RemoteProject>,
    pub settings: Rc<dyn ProjectSettings>,
    pub prompts: Rc<dyn Prompts>,
    pub columns: Rc<dyn Columns>,
    pub automations: Rc<dyn Automations>,
    pub accounts: Rc<dyn Accounts>,
    /// Which task holds which port, of every project.
    pub dev_ports: Rc<dyn DevPortLedger>,
    pub port_probe: Rc<dyn PortProbe>,
    pub agents: Rc<dyn TaskAgents>,
    pub running_work: Rc<dyn RunningWork>,
    pub knowledge: Rc<dyn Knowledge>,
}

impl fmt::Debug for App {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("App").finish_non_exhaustive()
    }
}

/// `getBacklogDisplayConfig`: the names of the priorities and the colors of the labels. Both are empty when the
/// settings cannot be read.
#[derive(Debug, Clone, Default)]
pub struct BacklogDisplay {
    pub priorities: Vec<AppConfigBacklogPriority>,
    pub label_colors: IndexMap<String, String>,
}

/// The settings of the project.
pub trait ProjectSettings {
    /// `getBacklogDisplayConfig`
    fn backlog_display(&self) -> BacklogDisplay;

    /// `boardPriorityLevels`: the names of the priorities, the lowest first. The app's own when the project has none.
    fn priority_levels(&self) -> Vec<PriorityLevel>;

    /// `issueLinkServers`: the user's own servers, which every project shares.
    fn issue_link_servers(&self) -> IssueLinkServers;

    /// `getBoardProfiles`
    fn board_profiles(&self) -> Vec<Values>;

    /// `setBoardProfiles`, which gives a profile without an id one, and tells the windows and the running agents.
    ///
    /// # Errors
    /// When the board's file cannot be read or written.
    fn set_board_profiles(&self, profiles: Vec<Values>) -> Result<(), CommandError>;

    /// `pruneDeletedColumnFromProfiles`: takes a deleted column out of the Board Profiles. When their file cannot
    /// be written, nothing was taken out.
    fn prune_deleted_column(&self, column_id: &str, column_name: &str) -> PrunedReferences;

    /// `getDevServerPortRange`
    ///
    /// # Errors
    /// When the settings cannot be read.
    fn dev_port_range(&self) -> Result<DevPortRange, CommandError>;
}

/// The project's host, for a project on one.
pub trait RemoteProject {
    /// `hostAccess`. `None` for a project on this computer, and while the host cannot be reached.
    fn host_access(&self) -> Option<Arc<dyn HostAccess>>;

    /// `getPortForwardPlan`, of every project. `None` until the app has started it.
    fn port_forwards(&self) -> Option<PortForwardPlan>;
}

/// The prompts saved in the project's two board files.
pub trait Prompts {
    /// `getBoardPromptFiles`
    ///
    /// # Errors
    /// When they cannot be read.
    fn files(&self) -> Result<BoardPromptFiles, CommandError>;

    /// `applyBoardPromptChange`
    ///
    /// # Errors
    /// [`CommandError::Refused`] when a file is not one the app may write.
    fn apply(&self, change: BoardPromptChange) -> Result<BoardPromptChangeResult, CommandError>;
}

/// What follows a change of a column: the windows are told, tasks start or stop, and the board's file is written.
/// Each answers why the file was not written, or `None` when it was.
pub trait Columns {
    /// `onSwimlaneUpdated`. `previous` is the column before, when its settings changed.
    fn updated(&self, column: &Swimlane, previous: Option<&Swimlane>) -> Option<String>;

    /// `onSwimlaneDeleted`
    fn deleted(&self, column: &Swimlane) -> Option<String>;
}

/// The automations of the project's columns.
pub trait Automations {
    /// `onRunAutomation`: runs one against a task now.
    ///
    /// # Errors
    /// When it could not be started. One that ran and failed is an answer.
    fn run_again<'a>(
        &'a self,
        automation_id: &'a str,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<AutomationRunAgainResult, CommandError>>;
}

/// Why a session stays on its account.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AccountSwitchRefusal {
    Unavailable,
    NoSession,
    NoAccounts,
    StaysOnAccount,
    UnknownAccount,
    NotSignedIn,
    NoSubscription,
    /// When the account has usage again, in seconds since 1970, if that is known.
    Full {
        frees_at: Option<Number>,
    },
    AlreadyOnAccount,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RefusedAccountSwitch {
    pub reason: AccountSwitchRefusal,
    /// The names of the accounts that can run now.
    pub runnable: Vec<String>,
    /// The account the session runs on.
    pub current: Option<String>,
}

/// The accounts agents run on.
pub trait Accounts {
    /// `switchTaskAccount`: moves the task's session when its turn ends. The name of the account it goes to.
    ///
    /// # Errors
    /// The outer one when the switch itself failed.
    fn switch_task<'a>(
        &'a self,
        task_id: &'a str,
        account: &'a str,
    ) -> LocalBoxFuture<'a, Result<Result<String, RefusedAccountSwitch>, CommandError>>;
}

/// `readRunGroups`: which tasks hold an agent, wait for one or are paused.
pub type RunGroupOf = Box<dyn Fn(&str) -> RunGroup>;

/// The agents of the project's tasks.
pub trait TaskAgents {
    fn run_groups(&self) -> RunGroupOf;

    /// `readTaskAgentState`
    fn state(&self, task: &Task, role: Option<SwimlaneRole>) -> TaskAgentState;

    /// `agentRegistry.get(agent)?.displayName`: what an agent is called, such as "Claude Code".
    fn display_name(&self, agent: &str) -> Option<String>;
}

/// `TaskWorktreeRead`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskWorktreeRead {
    Unreadable,
    Read {
        branch: Option<String>,
        base_branch: String,
        /// `None` when they could not be counted.
        commits_not_on_base: Option<u64>,
        uncommitted_files: u64,
    },
}

/// `TaskRunningWork`: what ends when a task is reset or deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskRunningWork {
    pub live_agent: bool,
    /// `None` when the task has no worktree.
    pub worktree: Option<TaskWorktreeRead>,
}

/// The work an agent may not end on its own.
pub trait RunningWork {
    /// `readTaskRunningWork`. The task can be another project's.
    ///
    /// # Errors
    /// When it cannot be read. The task then counts as running.
    fn read<'a>(
        &'a self,
        task: &'a Task,
        project_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskRunningWork, CommandError>>;

    /// `resolveOwnerApproval`: whether the owner said yes to this in the caller's conversation.
    ///
    /// # Errors
    /// When the conversation cannot be read.
    fn approval<'a>(
        &'a self,
        caller_session_id: &'a str,
        tasks: &'a [ApprovalTask],
    ) -> LocalBoxFuture<'a, Result<OwnerApproval, CommandError>>;
}

/// `TaskKnowledgeRead`
#[derive(Debug, Clone)]
pub enum TaskKnowledgeRead {
    IndexOff,
    IndexOn {
        summaries_on: bool,
        by_task: IndexMap<String, TaskKnowledge>,
    },
}

/// What the Knowledge Graph index knows.
pub trait Knowledge {
    /// `readTaskKnowledge`. A read that fails answers that nothing is known.
    fn of_tasks<'a>(&'a self, task_ids: &'a [String]) -> LocalBoxFuture<'a, TaskKnowledgeRead>;
}
