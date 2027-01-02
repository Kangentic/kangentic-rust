//! What the commands ask of the rest of the app for one project, one trait for each part, so that they can be
//! connected one at a time. What has landed of it is connected already.

mod artifacts;
mod workflows;

use std::fmt;
use std::io;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use indexmap::IndexMap;
use kangentic_accounts::moves::task_switch::TaskAccountSwitchResult;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::CliPlace;
use kangentic_agent_launch::issue_links::{
    IssueLinkHost, ready_issue_link_servers, resolve_issue_link,
};
use kangentic_agent_launch::running_work::{ApprovalTask, OwnerApproval};
use kangentic_artifacts::artifacts::outside::Agents;
use kangentic_artifacts::design_kit::is_ancestor_of_head;
use kangentic_automations::turn_end::turn_app::TaskAgentState;
use kangentic_config::config::{PriorityLevel, PrunedReferences};
use kangentic_config::databases::LentGlobal;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AttachmentFiles, DevPortListeners, DevPortRepository, FailureLog, RepositoryError,
    TaskRepository, WorkflowHomeLinks,
};
use kangentic_dev_ports::{DevPortLedger, DevPortRange, PortProbe};
use kangentic_git_core::GitError;
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_remote_hosts::files::host_paths::AgentPaths;
use kangentic_remote_hosts::files::host_transfer::HostAccess;
use kangentic_remote_hosts::hosting::port_forward_plan::PortForwardPlan;
use kangentic_retrieval_index::remote_targets::RemoteExecutionAgents;
use kangentic_retrieval_index::search::task_knowledge::TaskKnowledge;
use kangentic_retrieval_index::worker::calls::RetrievalCalls;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_domain::sessions::RunGroup;
use kangentic_shared_types::{
    AppConfigBacklogPriority, AutomationRunAgainResult, BoardPromptChange, BoardPromptChangeResult,
    BoardPromptFiles, GitTaskChangesResult, PlanApproval, PrLinkResult, Project,
    ResolveIssueLinkResult, Swimlane, SwimlaneRole, Task, TaskMoveInput, TaskReport,
    UsageDashboardStats, UsageStatsScope, UsageTimePeriod, Workflow,
};
use kangentic_usage_stats::{UsageStatsHost, UsageStatsRequest, UsageStatsService};
use kangentic_workflows::app::Databases;
use kangentic_workflows::{TaskOnBoard, WorkflowError, Workflows};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

pub use self::artifacts::{
    ArtifactTools, DeliveredPicture, DesignGuide, GuideEdit, NoteRelay, PictureFolder, Pictures,
    SavedDesignGuide, ServedBuilds, Shot, ViewerPictures,
};
pub use self::workflows::{SendBack, WorkflowCalls, WorkflowChecks};
use crate::columns::profiles::Values;
use crate::error::CommandError;

/// `projectRepo.list()`: every project the user sees, asked at each call.
pub type ProjectsNow = Rc<dyn Fn() -> Result<Vec<Project>, WorkflowError>>;

/// The app around the commands of one project.
pub struct App {
    pub stamps: Rc<dyn Stamps>,
    pub failure_log: Rc<dyn FailureLog>,
    pub databases: Rc<dyn Databases>,
    pub projects: ProjectsNow,
    /// The system the app runs on.
    pub platform: Platform,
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
    pub workflow_calls: Rc<dyn WorkflowCalls>,
    pub workflow_checks: Rc<dyn WorkflowChecks>,
    pub branches: Rc<dyn Branches>,
    pub issue_links: Rc<dyn IssueLinks>,
    pub pull_requests: Rc<dyn PullRequests>,
    /// `agentRegistry`, by the agents' names.
    pub agent_registry: Arc<dyn Agents>,
    /// The same agents, as far as they run on servers.
    pub remote_agents: Rc<dyn RemoteExecutionAgents>,
    pub histories: Rc<dyn AgentHistories>,
    pub session_files: Rc<dyn SessionFiles>,
    /// The search worker.
    pub retrieval: Arc<dyn RetrievalCalls>,
    pub usage: Rc<dyn Usage>,
    pub agent_slots: Rc<dyn AgentSlots>,
    pub task_reports: Rc<dyn TaskReports>,
    pub artifacts: ArtifactTools,
    pub design_guide: Rc<dyn DesignGuide>,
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

    /// `catchUpWithFiles`: takes over what a pull brought to the board's files while the project was not open. A change of the
    /// board writes the files again, and would write over it.
    ///
    /// # Errors
    /// When the board cannot be read or written.
    fn catch_up_with_files(&self) -> LocalBoxFuture<'_, Result<(), CommandError>>;

    /// `setBoardProfiles`, which gives a profile without an id one, and tells the windows and the running agents.
    ///
    /// # Errors
    /// When the board's file cannot be read or written.
    fn set_board_profiles(&self, profiles: Vec<Values>) -> Result<(), CommandError>;

    /// `pruneDeletedColumnFromProfiles`: takes a deleted column out of the Board Profiles. When their file cannot
    /// be written, nothing was taken out.
    fn prune_deleted_column(&self, column: &DeletedColumn) -> PrunedReferences;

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

/// The accounts agents run on.
pub trait Accounts {
    /// `switchTaskAccount`: moves the task's session when its turn ends.
    ///
    /// # Errors
    /// When the switch itself failed. One that is refused is an answer.
    fn switch_task<'a>(
        &'a self,
        task_id: &'a str,
        account: &'a str,
    ) -> LocalBoxFuture<'a, Result<TaskAccountSwitchResult, CommandError>>;
}

/// `readRunGroups`: which tasks hold an agent, wait for one or are paused.
pub type RunGroupOf = Box<dyn Fn(&str) -> RunGroup>;

/// The agents of the project's tasks.
pub trait TaskAgents {
    fn run_groups(&self) -> RunGroupOf;

    /// `readTaskAgentState`
    ///
    /// # Errors
    /// When the task's session cannot be read.
    fn state(
        &self,
        task: &Task,
        role: Option<SwimlaneRole>,
    ) -> Result<TaskAgentState, CommandError>;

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

    /// `hasLiveOrStartingSession`: whether the task has an agent, or one on its way that its row does not name yet.
    fn is_live_or_starting(&self, task_id: &str) -> bool;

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
    pub global: Rc<dyn LentGlobal>,
    pub dev_ports: Arc<DevPortListeners>,
    pub home_links: Arc<WorkflowHomeLinks>,
}

impl fmt::Debug for TaskRemoval {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("TaskRemoval")
            .finish_non_exhaustive()
    }
}

impl App {
    /// `TaskRepository.delete`
    pub(crate) fn delete_row(
        &self,
        tasks: &TaskRepository<'_>,
        id: &str,
    ) -> Result<(), RepositoryError> {
        let TaskRemoval {
            global,
            dev_ports,
            home_links,
        } = &self.task_removal;
        global.lend(&mut |global| {
            let ports =
                DevPortRepository::new(global, &*self.stamps, dev_ports, &*self.failure_log);
            tasks.delete(id, ports, home_links)
        })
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

    /// `resolveWorkflow`: by its id, or by a title that only one has.
    ///
    /// # Errors
    /// When none or more than one has the title, or the workflows cannot be read.
    fn resolve(&self, home_project_id: &str, selector: &str) -> Result<Workflow, CommandError>;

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

    fn resolve(&self, home_project_id: &str, selector: &str) -> Result<Workflow, CommandError> {
        Ok(self.resolve_workflow(home_project_id, selector)?)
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

    /// `isAncestorOfHead`: whether a commit is on the branch of a checkout. No when git does not say.
    fn is_on_branch<'a>(&'a self, checkout: &'a str, commit: String) -> LocalBoxFuture<'a, bool>;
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

    fn is_on_branch<'a>(&'a self, checkout: &'a str, commit: String) -> LocalBoxFuture<'a, bool> {
        Box::pin(async move { is_ancestor_of_head(self.git(), checkout, &commit).await })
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
    ) -> LocalBoxFuture<'a, Result<PrLinkResult, CommandError>>;

    /// `isConnectorPullRequestUrl`
    fn is_pull_request_url(&self, url: &str) -> bool;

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

/// An agent that can run a session, as its adapter describes itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryAgent {
    pub name: String,
    pub display_name: String,
    /// Whether the app can read its conversations (`parseTranscript`).
    pub reads_transcripts: bool,
}

/// A conversation that an agent keeps in a file of its own.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredConversation {
    pub agent_session_id: String,
    pub cwd: String,
    /// Where the agent ran, when that is not this computer.
    pub place: Option<CliPlace>,
    /// The file the agent named itself.
    pub reported_path: Option<String>,
}

/// The conversations agents keep.
pub trait AgentHistories {
    /// `agentRegistry.getBySessionType`
    fn agent(&self, session_type: &str) -> Option<HistoryAgent>;

    /// `locateSessionHistoryFile` of the agent: its file on this computer, or `None` when there is none.
    ///
    /// # Errors
    /// When looking for it failed.
    fn locate<'a>(
        &'a self,
        session_type: &'a str,
        conversation: &'a StoredConversation,
    ) -> LocalBoxFuture<'a, Result<Option<String>, CommandError>>;
}

/// The files of sessions on this computer's disk.
pub trait SessionFiles {
    fn exists(&self, path: &str) -> bool;

    /// How many bytes a file has.
    ///
    /// # Errors
    /// When there is no such file.
    fn size<'a>(&'a self, path: &'a str) -> LocalBoxFuture<'a, io::Result<u64>>;

    /// At most `most` bytes of a file, from `start` on.
    ///
    /// # Errors
    /// When it cannot be read.
    fn read<'a>(
        &'a self,
        path: &'a str,
        start: u64,
        most: u64,
    ) -> LocalBoxFuture<'a, io::Result<Vec<u8>>>;
}

/// The disk itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct ThisDisk;

impl SessionFiles for ThisDisk {
    fn exists(&self, path: &str) -> bool {
        std::path::Path::new(path).exists()
    }

    fn size<'a>(&'a self, path: &'a str) -> LocalBoxFuture<'a, io::Result<u64>> {
        Box::pin(async move { Ok(tokio::fs::metadata(path).await?.len()) })
    }

    fn read<'a>(
        &'a self,
        path: &'a str,
        start: u64,
        most: u64,
    ) -> LocalBoxFuture<'a, io::Result<Vec<u8>>> {
        Box::pin(async move {
            let mut file = tokio::fs::File::open(path).await?;
            file.seek(io::SeekFrom::Start(start)).await?;
            let mut bytes = Vec::new();
            file.take(most).read_to_end(&mut bytes).await?;
            Ok(bytes)
        })
    }
}

/// The usage statistics of every project.
pub trait Usage {
    /// `usageStatsService.getDashboardStats`
    ///
    /// # Errors
    /// When they cannot be read.
    fn dashboard(
        &self,
        scope: UsageStatsScope,
        period: UsageTimePeriod,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, CommandError>>;
}

impl<Host: UsageStatsHost> Usage for UsageStatsService<Host> {
    fn dashboard(
        &self,
        scope: UsageStatsScope,
        period: UsageTimePeriod,
    ) -> LocalBoxFuture<'_, Result<UsageDashboardStats, CommandError>> {
        Box::pin(async move {
            let request = UsageStatsRequest {
                scope,
                period,
                drill: None,
                custom_window: None,
                live_sessions: Vec::new(),
            };
            let stats = self.dashboard_stats(&request).await;
            stats.map_err(|error| CommandError::App(Box::new(error)))
        })
    }
}

/// `AgentSlotsReading`: how many agents this computer runs, of every project.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentSlotsReading {
    pub running: usize,
    pub queued: usize,
    /// How many may run at once. `None` for no limit.
    pub cap: Option<usize>,
}

pub trait AgentSlots {
    /// `readAgentSlots`
    fn read(&self) -> AgentSlotsReading;
}

/// What a report is read with (`TaskReportReadOptions`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TaskReportOptions {
    /// How many commits it names. `None` for the usual number.
    pub commit_limit: Option<usize>,
    pub without_ledger: bool,
    pub without_index: bool,
}

/// The report of a task, and what it changed.
pub trait TaskReports {
    /// `readTaskReport`
    ///
    /// # Errors
    /// When it cannot be read.
    fn read<'a>(
        &'a self,
        task_id: &'a str,
        options: TaskReportOptions,
    ) -> LocalBoxFuture<'a, Result<TaskReport, CommandError>>;

    /// `readTaskChanges`, without links to the commits.
    ///
    /// # Errors
    /// When git did not say.
    fn changes<'a>(
        &'a self,
        task_id: &'a str,
    ) -> LocalBoxFuture<'a, Result<GitTaskChangesResult, CommandError>>;
}

/// Hears of a failure that the agent is told in other words, or not at all.
pub trait CommandReports {
    /// `mcpCommandReporter.report`
    ///
    /// `stage` says where, when it is not the whole command. A warning is for what the agent did not see fail.
    fn report(
        &self,
        error: &CommandError,
        command: &'static str,
        stage: Option<&'static str>,
        is_warning: bool,
    );

    /// `artifactToolsReporter.report`, which is `createChokepointReporter('artifact_tools')`.
    fn report_artifacts(&self, error: &CommandError, stage: &'static str, is_warning: bool);

    /// A picture the browser failed on every try, as a warning. `cause` is the browser's reason as a fixed word.
    fn report_picture(&self, error: &CommandError, cause: &'static str);
}
