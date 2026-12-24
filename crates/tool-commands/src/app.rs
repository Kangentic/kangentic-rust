//! What the commands ask of the rest of the app for one project, one trait for each part, so that they can be
//! connected one at a time. What has landed of it is connected already.

use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_agent_launch::issue_links::{IssueLinkHost, ready_issue_link_servers, resolve_issue_link};
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_app_config::config::{PriorityLevel, PrunedReferences};
use kangentic_automations::turn_app::TaskAgentState;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AttachmentFiles, DevPortListeners, DevPortRepository, FailureLog, GlobalDatabase, RepositoryError,
    TaskRepository, WorkflowHomeLinks,
};
use kangentic_git_core::GitError;
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_pty_host::dev_ports::{DevPortLedger, DevPortRange, PortProbe};
use kangentic_remote_hosts::host_paths::AgentPaths;
use kangentic_remote_hosts::host_transfer::HostAccess;
use kangentic_remote_hosts::port_forward_plan::PortForwardPlan;
use kangentic_search_index::task_knowledge::TaskKnowledge;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{
    AppConfigBacklogPriority, AutomationRunAgainResult, BoardPromptChange, BoardPromptChangeResult,
    BoardPromptFiles, Number, OrUnknown, PRLinkStatus, PRMergeReadiness, PRState, PlanApproval,
    ResolveIssueLinkResult, Swimlane, SwimlaneRole, Task, TaskMoveInput,
};
use kangentic_workflow_core::app::Databases;
use kangentic_workflow_core::{TaskOnBoard, Workflows};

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
    /// The disk of this computer, where attachments are kept.
    pub files: Rc<dyn AttachmentFiles>,
    pub task_changes: Rc<dyn TaskChanges>,
    pub task_removal: TaskRemoval,
    pub workflows: Rc<dyn TaskWorkflows>,
    pub branches: Rc<dyn Branches>,
    pub issue_links: Rc<dyn IssueLinks>,
    pub pull_requests: Rc<dyn PullRequests>,
    pub reports: Rc<dyn CommandReports>,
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

    /// `getDefaultBaseBranch`: the branch a task starts from when it names none.
    fn default_base_branch(&self) -> Option<String>;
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

    /// `notifyTaskAgentOfEdit`: gives the task's agent a note about a change of its task, now or once it has
    /// started. What the agent was doing.
    ///
    /// # Errors
    /// When the note could not be kept.
    fn note_edit(&self, task: &Task, note: &str) -> Result<TaskAgentState, CommandError>;

    /// `getSessionTurnStartedAt`, in milliseconds since 1970. `None` when no turn runs.
    fn turn_started_at(&self, session_id: &str) -> Option<i64>;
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

/// Which of a task's settings a change moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MovedSettings {
    pub model: bool,
    pub effort: bool,
}

/// What goes with a move that an agent asked for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskMoveOptions {
    /// For the agent of the column it goes to.
    pub message: Option<String>,
    /// The task's own agent asked for the move.
    pub mover_is_task_agent: bool,
    /// The session that asked, when it is the task's current one.
    pub mover_session_id: Option<String>,
    /// The session that asked, whichever it is.
    pub caller_session_id: Option<String>,
}

/// What follows a change of a task: the windows and the phones are told, and agents start or stop.
pub trait TaskChanges {
    /// `onTaskCreated`
    fn created(&self, task: &Task, column_name: &str, column_id: &str);

    /// `onTaskUpdated`
    fn updated(&self, task: &Task);

    /// `onTaskPrLinkChanged`: the same without a notice, for what no agent just asked for.
    fn pull_request_changed(&self, task: &Task);

    /// `onTaskSettingsChanged`
    fn settings_changed(&self, task: &Task, moved: MovedSettings);

    /// `onTaskDeleted`. The task's row is still there.
    fn deleted(&self, task: &Task, session_ids: &[String]);

    /// `onTasksReordered`
    fn reordered(&self, column: &Swimlane, task_ids: &[String]);

    /// `onTaskMove`
    ///
    /// # Errors
    /// When the task did not move.
    fn move_task(
        &self,
        input: TaskMoveInput,
        options: TaskMoveOptions,
    ) -> LocalBoxFuture<'static, Result<(), CommandError>>;

    /// `onBacklogChanged`
    fn backlog_changed(&self);

    /// `onLabelColorsChanged`: keeps the colors labels came with.
    fn label_colors_changed(&self, colors: &IndexMap<String, String>);

    /// `removeTaskArtifacts`: removes what the deleted task saved and drew. A failure is reported.
    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()>;
}

/// What the row of a task takes with it when it is deleted.
#[derive(Clone)]
pub struct TaskRemoval {
    pub global: Rc<dyn GlobalDatabase>,
    pub dev_ports: Rc<DevPortListeners>,
    pub home_links: Rc<WorkflowHomeLinks>,
}

impl fmt::Debug for TaskRemoval {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TaskRemoval").finish_non_exhaustive()
    }
}

impl App {
    /// `TaskRepository.delete`
    pub(crate) fn delete_row(&self, tasks: &TaskRepository<'_>, id: &str) -> Result<(), RepositoryError> {
        let TaskRemoval {
            global,
            dev_ports,
            home_links,
        } = &self.task_removal;
        let ports = DevPortRepository::new(&**global, &*self.stamps, dev_ports, &*self.failure_log);
        tasks.delete(id, ports, home_links)
    }
}

/// What a task's workflow lets an agent do.
pub trait TaskWorkflows {
    /// `taskHoldRefusal`: why the task's automations cannot be paused.
    fn hold_refusal(&self, task: &Task, project_id: &str) -> Option<String>;

    /// `checkWorkflowMoveForAgent`: why an agent may not move the task there.
    fn move_refusal(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        mover_is_task_agent: bool,
    ) -> Option<String>;

    /// `isInWorkflow`
    fn holds(&self, task: &Task, project_id: &str) -> bool;

    /// `setTaskPlanApproval`. The task as it is then.
    ///
    /// # Errors
    /// When it can no longer change, or the app has not started its workflows yet.
    fn set_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: TaskOnBoard<'_>,
        plan_approval: Option<PlanApproval>,
    ) -> Result<Task, CommandError>;
}

impl TaskWorkflows for Workflows {
    fn hold_refusal(&self, task: &Task, project_id: &str) -> Option<String> {
        self.task_hold_refusal(task, project_id)
    }

    fn move_refusal(
        &self,
        project_id: &str,
        task: &Task,
        to_swimlane_id: &str,
        mover_is_task_agent: bool,
    ) -> Option<String> {
        self.check_move_for_agent(project_id, task, to_swimlane_id, mover_is_task_agent)
    }

    fn holds(&self, task: &Task, project_id: &str) -> bool {
        self.is_in_workflow(task, project_id)
    }

    fn set_plan_approval(
        &self,
        home_project_id: &str,
        workflow_id: &str,
        task: TaskOnBoard<'_>,
        plan_approval: Option<PlanApproval>,
    ) -> Result<Task, CommandError> {
        self.require_ready()?;
        Ok(self.set_task_plan_approval(home_project_id, workflow_id, task, plan_approval)?)
    }
}

/// Why it is not known which folder has a branch checked out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BranchReadError {
    /// `RemoteGitUnavailableError`: the project's host did not answer.
    #[error("{0}")]
    HostUnavailable(String),
    #[error("{0}")]
    Failed(String),
}

/// The branches of a project.
pub trait Branches {
    /// The folder that has the branch checked out. `None` for a project without git too.
    ///
    /// # Errors
    /// When git did not say.
    fn checked_out_at<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, BranchReadError>>;
}

impl Branches for Worktrees {
    fn checked_out_at<'a>(
        &'a self,
        project_path: &'a str,
        branch: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<String>, BranchReadError>> {
        Box::pin(async move {
            if !self.git().is_project_git_repo(project_path).await {
                return Ok(None);
            }
            let holding = async {
                let manager = self.manager(project_path).await?;
                manager.find_worktree_holding_branch(branch).await
            };
            holding.await.map_err(|error| match error {
                WorktreeError::Git(GitError::RemoteUnavailable(error)) => {
                    BranchReadError::HostUnavailable(error.to_string())
                }
                error => BranchReadError::Failed(error.to_string()),
            })
        })
    }
}

/// The issue trackers a link can name.
pub trait IssueLinks {
    /// `readyIssueLinkServers`
    fn ready_servers(&self) -> LocalBoxFuture<'_, IssueLinkServers>;

    /// `resolveIssueLink`: the issue that a link or a number names. `own_pull_request` is the task's own.
    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: &'a str,
        own_pull_request: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult>;
}

impl<Host: IssueLinkHost> IssueLinks for Host {
    fn ready_servers(&self) -> LocalBoxFuture<'_, IssueLinkServers> {
        Box::pin(ready_issue_link_servers(self))
    }

    fn resolve<'a>(
        &'a self,
        text: &'a str,
        project_path: &'a str,
        own_pull_request: Option<&'a str>,
    ) -> LocalBoxFuture<'a, ResolveIssueLinkResult> {
        Box::pin(resolve_issue_link(
            self,
            text,
            Some(project_path),
            own_pull_request,
        ))
    }
}

/// Who asks for a pull request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestLookup {
    /// An agent, with `link_pr`.
    Agent,
    /// The pass after a link was written.
    LinkPass,
}

/// `PRLinkResult`
#[derive(Debug, Clone)]
pub struct PullRequestLink {
    pub status: PRLinkStatus,
    pub task: Option<Task>,
    pub message: Option<String>,
}

/// The pull requests of a project.
pub trait PullRequests {
    /// `linkPRForTask`, forced, with the project's own options: its folder, its default base branch, and whether
    /// it asks again while checks run. What a later ask finds goes to [`TaskChanges::pull_request_changed`].
    ///
    /// `keep_on_not_found` keeps the link when there is no such pull request. `linked` hears of the task when the
    /// link changed.
    ///
    /// # Errors
    /// When the lookup failed in a way it has no answer for.
    fn link<'a>(
        &'a self,
        task_id: &'a str,
        lookup: PullRequestLookup,
        keep_on_not_found: bool,
        linked: &'a dyn Fn(&Task),
    ) -> LocalBoxFuture<'a, Result<PullRequestLink, CommandError>>;

    /// `isConnectorPullRequestUrl`
    fn is_pull_request_url(&self, url: &str) -> bool;

    /// `prReadinessNote`: `, merge ready`, or nothing.
    fn readiness_note(
        &self,
        state: Option<&OrUnknown<PRState>>,
        readiness: Option<&OrUnknown<PRMergeReadiness>>,
    ) -> String;

    /// `linkPromotedPullRequest`: links the pull request a backlog item was imported from to its task. The task
    /// when it did.
    ///
    /// # Errors
    /// When the task cannot be read or written.
    fn link_promoted<'a>(
        &'a self,
        task_id: &'a str,
        external_url: &'a str,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<Option<Task>, CommandError>>;
}

/// `mcpCommandReporter`: hears of a failure that ends no command.
pub trait CommandReports {
    /// `stage` says where. A warning is for what the agent did not see fail.
    fn report(&self, error: &CommandError, command: &'static str, stage: &'static str, is_warning: bool);
}
