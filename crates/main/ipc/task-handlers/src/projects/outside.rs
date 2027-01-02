//! What the messages about projects ask of the rest of the app.

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, Files};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_launch::git_exclude::{FileTracking, read_file_tracking};
use kangentic_config::config::{BoardConfigManager, BoardWindow};
use kangentic_db_repositories::RepositoryError;
use kangentic_diagnostics::logs::project_log::{current_project_log, run_with_project_log};
use kangentic_git_core::process::git_checks::EnsureGitRepoResult;
use kangentic_git_worktrees::git::git_queue::GitLockOptions;
use kangentic_git_worktrees::git::remote_git_probe::{HostGitProbe, probe_git_on_host};
use kangentic_git_worktrees::removal::rm_with_retry::RemoveWithRetryOptions;
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_i18n::Text;
use kangentic_ipc_task_lifecycle::worktrees::spare_worktrees::SpareSweeps;
use kangentic_remote_link::protocol::messages::HelperSessionRecord;
use kangentic_shared_types::{
    BoardProfile, BoardProfileEntry, ConversationExpiredNotice, LaunchStartPath, Project,
    ProjectFolderLeft, ProjectGroup, Task,
};
use kangentic_transition_engine_session_startup::{
    FirstAgent, LostSessionScope, MessagesOwed, OwedPromptReplay,
};
use kangentic_workflows::WorkflowError;
use kangentic_workflows::app::Projects;
use serde_json::{Map, Value};

use crate::app::{Failure, MainWindow, OpenProject, SessionManager};
use crate::projects::directory_move::blocking;

/// `context.projectRepo` and `context.projectGroupRepo`, as far as the messages here ask them.
pub trait ProjectRows: Projects {
    /// `listOnHost`
    ///
    /// # Errors
    /// Like every method here, when the global database cannot be read or written.
    fn on_host(&self, host_id: &str) -> Result<Vec<Project>, WorkflowError>;

    /// `getLastOpened`
    fn last_opened(&self) -> Result<Option<Project>, WorkflowError>;

    fn update_last_opened(&self, project_id: &str) -> Result<(), WorkflowError>;

    fn delete(&self, project_id: &str) -> Result<(), WorkflowError>;

    fn rename(&self, project_id: &str, name: &str) -> Result<Project, WorkflowError>;

    fn set_default_agent(&self, project_id: &str, agent: &str) -> Result<Project, WorkflowError>;

    fn set_default_model(
        &self,
        project_id: &str,
        model: Option<&str>,
    ) -> Result<Project, WorkflowError>;

    fn set_default_effort(
        &self,
        project_id: &str,
        effort: Option<&str>,
    ) -> Result<Project, WorkflowError>;

    fn reorder(&self, project_ids: &[String]) -> Result<(), WorkflowError>;

    fn set_group(&self, project_id: &str, group_id: Option<&str>) -> Result<(), WorkflowError>;

    fn groups(&self) -> Result<Vec<ProjectGroup>, WorkflowError>;

    fn create_group(&self, name: &str) -> Result<ProjectGroup, WorkflowError>;

    fn update_group(&self, group_id: &str, name: &str) -> Result<ProjectGroup, WorkflowError>;

    fn delete_group(&self, group_id: &str) -> Result<(), WorkflowError>;

    fn reorder_groups(&self, group_ids: &[String]) -> Result<(), WorkflowError>;

    fn set_group_collapsed(&self, group_id: &str, is_collapsed: bool) -> Result<(), WorkflowError>;
}

/// The project the main window shows, which opening another one changes.
pub trait ShownProject: OpenProject {
    fn show(&self, project_id: &str, project_path: &str);
}

/// The main window, as far as the messages here tell it something.
pub trait ProjectWindow: MainWindow {
    /// Sends `IPC.AUTOMATION_RUNS_INTERRUPTED`.
    fn runs_interrupted(&self, project_id: &str, count: usize);

    /// Sends `IPC.TASK_PR_LINK_CHANGED`, which `sendToRenderer` drops once the window is closed.
    ///
    /// # Errors
    /// When the page is gone.
    fn links_changed(&self, project_id: &str) -> Result<(), Failure>;
}

/// `sessionManager`, for the sessions of a project that goes.
pub trait ProjectSessions: SessionManager {
    /// `remove`
    ///
    /// # Errors
    /// When the session cannot be taken out. Nobody waits for that.
    fn remove(&self, session_id: &str) -> Result<(), Failure>;

    /// `removeByTaskId`: ends and removes every session of the task.
    fn remove_of_task(&self, task_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `closeProjectInPtyHost`
    fn close_in_host(&self, project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `hasLiveOrStartingSessionInProject`: whether anything runs in the project or is about to.
    fn has_live_or_starting_in_project(&self, project_id: &str) -> bool;
}

/// `agentRegistry`, as far as a project asks it.
pub trait ProjectAgents {
    fn has(&self, agent: &str) -> bool;

    /// `removeHooks(directory)` of every agent, in the order of the registry.
    ///
    /// # Errors
    /// When a settings file cannot be written.
    fn remove_hooks(&self, directory: &str) -> Result<(), Failure>;
}

/// The parts of the app that let go of a project while it is deleted.
pub trait DeletedProjectParts {
    /// `detachProjectFromWorkflows`, which is `detach_project` in `kangentic-workflows`
    ///
    /// # Errors
    /// When the workflows cannot be written.
    fn detach_from_workflows(&self, project_id: &str) -> Result<(), Failure>;

    /// `reapTaskLeftovers(.., { caller: 'project_delete' })`: ends what the tasks left running. The answer is
    /// `tasksLeftRunningInWorktree`.
    fn end_leftovers(
        &self,
        project_path: &str,
        tasks: &[Task],
    ) -> LocalBoxFuture<'static, Result<HashSet<String>, Failure>>;

    /// `retrievalClient.closeProject`
    fn close_index(&self, project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `closeProjectDb`
    fn close_database(&self, project_id: &str);

    /// `PATHS.projectDb`
    fn database_path(&self, project_id: &str) -> String;
}

/// A worktree that goes with its project.
#[derive(Debug, Clone)]
pub struct ProjectWorktreeRemoval {
    pub project_path: String,
    pub worktree_path: String,
    /// `owner`, `caller` and `reapLeftRunning`
    pub options: WorktreeRemovalOptions,
}

/// The git of a project's folder.
pub trait ProjectGit {
    /// `fs.promises.stat(folder)` finds a folder.
    fn is_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool>;

    fn is_git_repo<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool>;

    fn is_inside_worktree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool>;

    fn has_commits<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool>;

    /// `readWorktreeHeadUnqueued(folder).branch`
    fn branch<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Option<String>>;

    /// `ensureGitRepo`
    fn ensure<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, EnsureGitRepoResult>;

    /// `probeGitOnHost(remoteGitRunnerFor(folder))`. `None` for a folder of this computer.
    fn probe_on_host<'a>(
        &'a self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'a, Result<HostGitProbe, Failure>>>;

    /// `readFileTracking`
    fn tracking<'a>(&'a self, folder: &'a str, file: &'a str) -> LocalBoxFuture<'a, FileTracking>;

    /// `prepareWorktreeForRemoval(.., 'thorough')`, and then `removeWorktree` in the project's git queue as
    /// `project-delete-worktree`.
    fn remove_worktree(
        &self,
        removal: ProjectWorktreeRemoval,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `discardProjectSpares(.., null)`
    fn discard_spares<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `removeWithRetry(folder, { budgetMs })`
    fn remove_folder<'a>(
        &'a self,
        folder: &'a str,
        options: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, Result<(), Failure>>;

    /// `WorktreeManager.clearQueue`
    fn clear_queue(&self, project_path: &str);
}

/// The real [`ProjectGit`].
#[derive(Clone)]
pub struct AppProjectGit {
    pub worktrees: Worktrees,
    pub spares: SpareSweeps,
    pub off_main: Arc<OffMain>,
    pub files: Arc<dyn Files>,
    pub platform: Platform,
}

impl ProjectGit for AppProjectGit {
    fn is_folder<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        let (files, folder) = (Arc::clone(&self.files), folder.to_owned());
        Box::pin(blocking(move || {
            let found = files.stat(&folder);
            found.is_ok_and(|found| found.kind == EntryKind::Directory)
        }))
    }

    fn is_git_repo<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.worktrees.git().is_git_repo(folder))
    }

    fn is_inside_worktree<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        Box::pin(self.worktrees.git().is_inside_worktree(folder))
    }

    fn has_commits<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, bool> {
        let git = self.worktrees.git();
        // It fails only where nobody has accepted the Xcode license. The folder opens all the same, and the first start of a
        // task says why git cannot run.
        Box::pin(async move { git.has_commits(folder).await.unwrap_or(false) })
    }

    fn branch<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let head = self
                .worktrees
                .git()
                .read_worktree_head_unqueued(folder)
                .await;
            head.branch
        })
    }

    fn ensure<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, EnsureGitRepoResult> {
        Box::pin(self.worktrees.git().ensure_git_repo(folder))
    }

    fn probe_on_host<'a>(
        &'a self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'a, Result<HostGitProbe, Failure>>> {
        let runner = self.worktrees.git().remote_git_runner_for(folder)?;
        Some(Box::pin(
            async move { Ok(probe_git_on_host(&*runner).await?) },
        ))
    }

    fn tracking<'a>(&'a self, folder: &'a str, file: &'a str) -> LocalBoxFuture<'a, FileTracking> {
        let (off_main, files) = (&self.off_main, &self.files);
        Box::pin(read_file_tracking(
            off_main,
            files,
            self.platform,
            folder,
            file,
        ))
    }

    fn remove_worktree(
        &self,
        removal: ProjectWorktreeRemoval,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let worktrees = self.worktrees.clone();
        Box::pin(async move {
            let manager = worktrees.manager(&removal.project_path).await?;
            let folder = &removal.worktree_path;
            worktrees
                .prepare_worktree_for_removal(folder, WorktreeRemovalProfile::Thorough, None)
                .await;
            let removing = manager.clone();
            let label = GitLockOptions::labeled("project-delete-worktree");
            manager
                .with_lock(label, move || async move {
                    let ProjectWorktreeRemoval {
                        worktree_path,
                        options,
                        ..
                    } = removal;
                    removing.remove_worktree(&worktree_path, &options).await
                })
                .await
                .map(drop)
                .map_err(|error: WorktreeError| error.into())
        })
    }

    fn discard_spares<'a>(
        &'a self,
        project_path: &'a str,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move { Ok(self.spares.discard(project_path, None).await?) })
    }

    fn remove_folder<'a>(
        &'a self,
        folder: &'a str,
        options: &'a RemoveWithRetryOptions,
    ) -> LocalBoxFuture<'a, Result<(), Failure>> {
        Box::pin(async move { Ok(self.worktrees.remove_with_retry(folder, options).await?) })
    }

    fn clear_queue(&self, project_path: &str) {
        self.worktrees.clear_git_queue(project_path);
    }
}

/// `context.boardConfigManager`
pub trait ProjectBoard {
    /// Attaches the main window's project.
    fn attach(&self, project_id: &str, project_path: &str);

    /// `readyForReconcile`. `None` for a project of this computer.
    fn ready_for_reconcile(&self) -> Option<LocalBoxFuture<'static, ()>>;

    /// `teamReconcileBlockedReason`
    fn blocked_reason(&self) -> Option<Text>;

    fn exists(&self) -> bool;

    /// `applyConfigOnOpen` when there is a team's file, and then `exportFromDb`, on a thread that may wait for the disk.
    /// The answer is the warnings.
    ///
    /// # Errors
    /// When the project's database cannot be read or written.
    fn reconcile(&self) -> LocalBoxFuture<'static, Result<Vec<String>, RepositoryError>>;

    /// Reads the files of the open project on a thread that may wait for the disk. What asks for something of them after
    /// that finds it in memory.
    fn read_files(&self, project_path: &str) -> LocalBoxFuture<'static, ()>;

    /// `applyConfigOnOpen` for the first board, before the project is opened. [`Self::reconcile`] then has these warnings.
    ///
    /// # Errors
    /// Those of [`Self::reconcile`].
    fn apply_early(&self) -> Result<(), RepositoryError>;

    fn send_open_warnings(&self, project_id: &str, warnings: Vec<String>);

    /// `getBoardProfiles`
    ///
    /// # Errors
    /// When the board's files cannot be read. [`AppProjectBoard`] reads those as none.
    fn profiles(&self, project_path: &str) -> Result<Vec<BoardProfile>, Failure>;

    /// `getDefaultBaseBranchForPath`
    fn default_base_branch(&self, project_path: &str) -> Option<String>;
}

/// The real [`ProjectBoard`].
#[derive(Clone)]
pub struct AppProjectBoard {
    pub board: BoardConfigManager,
    pub window: Arc<dyn BoardWindow>,
}

impl ProjectBoard for AppProjectBoard {
    fn attach(&self, project_id: &str, project_path: &str) {
        let window = Arc::clone(&self.window);
        self.board
            .attach(project_id, Path::new(project_path), window);
    }

    fn ready_for_reconcile(&self) -> Option<LocalBoxFuture<'static, ()>> {
        self.board.ready_for_reconcile().map(|ready| ready as _)
    }

    fn blocked_reason(&self) -> Option<Text> {
        self.board.team_reconcile_blocked_reason()
    }

    fn exists(&self) -> bool {
        self.board.exists()
    }

    fn reconcile(&self) -> LocalBoxFuture<'static, Result<Vec<String>, RepositoryError>> {
        let project = current_project_log();
        let reconciled = self.board.later_but_first(move |board| match project {
            Some(project) => run_with_project_log(project, || board.reconcile()),
            None => board.reconcile(),
        });
        // There is no answer when it panicked, which the log has, or when the app quits.
        Box::pin(async move { reconciled.await.unwrap_or_else(|| Ok(Vec::new())) })
    }

    fn read_files(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        let folder = PathBuf::from(project_path);
        let read = self
            .board
            .later(move |board| drop(board.board_profiles(Some(&folder))));
        Box::pin(async move { read.await.unwrap_or_default() })
    }

    fn apply_early(&self) -> Result<(), RepositoryError> {
        self.board.apply_config_early()
    }

    fn send_open_warnings(&self, project_id: &str, warnings: Vec<String>) {
        self.board.send_open_warnings(project_id, warnings);
    }

    fn profiles(&self, project_path: &str) -> Result<Vec<BoardProfile>, Failure> {
        let rows = self.board.board_profiles(Some(Path::new(project_path)));
        Ok(rows.into_iter().map(profile_of).collect())
    }

    fn default_base_branch(&self, project_path: &str) -> Option<String> {
        self.board
            .default_base_branch_for_path(Path::new(project_path))
    }
}

/// A profile as a person may have written it. The original takes every object of the list for one, so what does not
/// fit is left out of it, and the project's agents still start.
fn profile_of(mut row: Map<String, Value>) -> BoardProfile {
    let mut text = |name: &str| match row.remove(name) {
        Some(Value::String(text)) => Some(text),
        _ => None,
    };
    let (id, name, description) = (text("id"), text("name"), text("description"));
    let columns = match row.remove("columns") {
        Some(Value::Object(columns)) => columns,
        _ => Map::new(),
    };
    BoardProfile {
        id: id.unwrap_or_default(),
        name: name.unwrap_or_default(),
        columns: columns
            .into_iter()
            .map(|(lane_id, entry)| (lane_id, entry_of(entry)))
            .collect(),
        description,
    }
}

/// The fields of a column's entry, as `resolveColumnStrategy` takes them: a switch is off unless it is `true`, and an
/// emptied session setting is the default one. Any other field that cannot be read is left out.
fn entry_of(entry: Value) -> BoardProfileEntry {
    let Value::Object(mut fields) = entry else {
        return BoardProfileEntry::default();
    };
    for name in ["autoSpawn", "handoffContext"] {
        if let Some(value) = fields.get_mut(name) {
            *value = Value::Bool(*value == Value::Bool(true));
        }
    }
    for (name, default) in [
        ("sessionTarget", "main"),
        ("sessionSpawnStrategy", "create_or_resume"),
    ] {
        if let Some(value) = fields.get_mut(name).filter(|value| value.is_null()) {
            *value = Value::from(default);
        }
    }
    let is_readable = |(name, value): &(String, Value)| {
        let alone = Map::from_iter([(name.clone(), value.clone())]);
        serde_json::from_value::<BoardProfileEntry>(Value::Object(alone)).is_ok()
    };
    let readable: Map<_, _> = fields.into_iter().filter(is_readable).collect();
    serde_json::from_value(Value::Object(readable)).unwrap_or_default()
}

/// The properties of the `board_snapshot` event.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BoardSnapshot {
    pub columns: usize,
    pub custom_columns: bool,
    pub task_bucket: &'static str,
    pub profiles: usize,
}

/// What the app starts for a project that is opened.
pub trait OpenedProjectParts {
    /// `ensureLocalIgnores`
    fn ensure_local_ignores(&self, project_path: &str) -> LocalBoxFuture<'static, ()>;

    /// `applyRuntimeConfig`
    fn apply_runtime_config(&self, project_path: &str);

    /// `prRefreshScheduler.startForProject`
    fn start_pull_request_refresh(&self, project: &Project);

    /// `gitFetchScheduler.startForProject`
    fn start_fetches(&self, project: &Project);

    /// `retrievalService.startForProject`
    fn start_index(&self, project: &Project);

    /// `trackBootWork`: runs the work. The launch has not settled before it is over.
    fn run_boot_work(&self, work: LocalBoxFuture<'static, ()>);

    /// A failure that nothing catches, as an `unhandledRejection` is.
    fn uncaught(&self, error: &Failure);

    /// `trackEvent('board_snapshot', snapshot)`
    fn count_board(&self, snapshot: &BoardSnapshot);
}

/// `recoveredProjects` and `snapshottedProjects` of the `IpcContext`. A clone is the same one.
#[derive(Debug, Clone, Default)]
pub struct OpenedProjects(Rc<RefCell<Opened>>);

#[derive(Debug, Default)]
struct Opened {
    recovered: HashSet<String>,
    snapshotted: HashSet<String>,
}

impl OpenedProjects {
    /// `recoveredProjects.has`: whether the project's agents came back since the app started.
    #[must_use]
    pub fn is_recovered(&self, project_id: &str) -> bool {
        self.0.borrow().recovered.contains(project_id)
    }

    /// `recoveredProjects.add`
    pub fn add_recovered(&self, project_id: &str) {
        self.0.borrow_mut().recovered.insert(project_id.to_owned());
    }

    /// `recoveredProjects.delete`
    pub fn forget_recovery(&self, project_id: &str) {
        self.0.borrow_mut().recovered.remove(project_id);
    }

    /// Whether the project's board is counted now for the first time.
    pub(crate) fn add_snapshotted(&self, project_id: &str) -> bool {
        self.0
            .borrow_mut()
            .snapshotted
            .insert(project_id.to_owned())
    }

    /// Takes the project out of both, as [`ProjectWork::forget_that_it_was_opened`] does.
    ///
    /// [`ProjectWork::forget_that_it_was_opened`]: kangentic_ipc_task_lifecycle::projects::hide_project::ProjectWork
    pub fn forget(&self, project_id: &str) {
        let mut opened = self.0.borrow_mut();
        opened.recovered.remove(project_id);
        opened.snapshotted.remove(project_id);
    }
}

/// `ProjectStanding`: whose folder a project's is.
pub enum Standing {
    /// This database's, so what nobody needs there may go.
    Owned(Rc<dyn OwnedSweeps>),
    Foreign {
        owner_database: String,
    },
    Unclaimed,
}

/// The passes that delete something. Only the proof that the folder is this database's own gives them.
pub trait OwnedSweeps {
    /// `cleanupStaleResourcesAsync`: how many automation runs were cut short.
    fn clean_stale(
        &self,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>>;

    /// `sweepSpareWorktreesAtOpen`
    fn sweep_spares(&self);
}

/// The arguments of `resumeSuspendedSessions` beside the project.
#[derive(Clone)]
pub struct ProjectResume {
    /// The project's profiles, as its board has them.
    pub profiles: Vec<BoardProfile>,
    /// Only these sessions.
    pub only_session_ids: Option<HashSet<String>>,
    /// Also a session that a pause holds.
    pub resume_regardless: bool,
    pub board_default_base_branch: Option<String>,
    /// `rejoinRemote`: `None` when this app has no hosts.
    pub snapshots: Option<HostSnapshots>,
    pub told: Rc<dyn ResumeListener>,
}

/// Asks a host for the sessions it has.
pub type HostSnapshots =
    Rc<dyn Fn(&str) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, Failure>>>;

/// What a resume tells while it goes on: the hooks of `ResumeSuspendedOptions`.
pub trait ResumeListener {
    /// `onConversationExpired`
    fn conversation_expired(&self, notice: ConversationExpiredNotice);

    /// `onOwedPromptReplayed`
    fn owed_prompt_replayed(&self, replay: &OwedPromptReplay);

    /// `onMessagesOwed`
    ///
    /// # Errors
    /// When the project cannot be read.
    fn messages_owed(&self, owed: MessagesOwed) -> Result<(), Failure>;
}

/// Starts a task's first agent as a move on the board does.
pub type FirstAgentStarter = Rc<dyn Fn(FirstAgent) -> LocalBoxFuture<'static, Result<(), Failure>>>;

/// The arguments of `autoSpawnTasks` beside the project.
#[derive(Clone)]
pub struct ProjectAutoSpawn {
    pub profiles: Vec<BoardProfile>,
    pub lost_scope: Option<LostSessionScope>,
    pub start_first_agent: Option<FirstAgentStarter>,
}

/// What brings a project's agents and leftovers in order after the app started.
pub trait RecoveryPasses {
    /// `verifyProjectOwnership`. It begins with this call.
    fn verify_ownership(
        &self,
        project: &Project,
    ) -> LocalBoxFuture<'static, Result<Standing, Failure>>;

    /// `sweepAutomationRuns`: how many runs were cut short.
    fn sweep_automation_runs(&self, project: &Project) -> usize;

    /// `refreshIssueLinkTitles`: the tasks whose links got a title.
    fn refresh_issue_titles(
        &self,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>>;

    /// `resumeSuspendedSessions`
    fn resume_suspended(
        &self,
        project: &Project,
        resume: ProjectResume,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `autoSpawnTasks`
    fn auto_spawn(
        &self,
        project: &Project,
        spawn: ProjectAutoSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `autoSpawnForTask`
    fn start_first_agent(
        &self,
        project_id: &str,
        agent: FirstAgent,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `notifyConversationExpired`
    fn conversation_expired(&self, notice: ConversationExpiredNotice);

    /// `retrievalClient.call('sessions.replayToolBreakdowns', .., { timeoutMs: null })`
    fn replay_tool_breakdowns(
        &self,
        sessions_folder: &str,
        session_ids: &[String],
    ) -> LocalBoxFuture<
        'static,
        Result<kangentic_activity_tracking::ToolBreakdownReplayResult, Failure>,
    >;
}

/// A Command Terminal that runs on a host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostedTerminal {
    pub session_id: String,
    pub host_id: String,
}

/// The Command Terminals of a project: `command-terminal-restore.ts`.
pub trait TerminalRestores {
    /// `claimCommandTerminalRestore`
    fn claim(&self, project_id: &str);

    /// `startCommandTerminalRestore`, which goes on in the background.
    fn start(&self, project_id: &str);

    /// `skipCommandTerminalRestore`
    fn skip(&self, project_id: &str);
}

/// The Command Terminals that run on a host: `remote-command-terminals.ts`.
pub trait HostedTerminals {
    /// `listRemoteCommandTerminals`
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn list(&self, project_id: &str) -> Result<Vec<HostedTerminal>, Failure>;

    /// `recoverRemoteCommandTerminals`
    fn recover(&self, project: &Project) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// `context.remoteHosting`
pub trait ProjectHosts {
    /// `status.get(hostId)?.state === 'connected'`
    fn is_connected(&self, host_id: &str) -> bool;

    /// `hostService.snapshot`: the sessions the host has.
    fn snapshot(
        &self,
        host_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<HelperSessionRecord>, Failure>>;

    /// `considerProgramUpdate`
    fn consider_program_update(&self, host_id: &str);

    /// `expectFirstConnect`
    fn expect_first_connect(&self, host_id: &str);

    /// `hosts.getById(hostId)?.reveal_pending`
    ///
    /// # Errors
    /// When the hosts cannot be read.
    fn is_reveal_pending(&self, host_id: &str) -> Result<bool, Failure>;

    /// `hosts.clearRevealPending`
    ///
    /// # Errors
    /// When the hosts cannot be written.
    fn clear_reveal_pending(&self, host_id: &str) -> Result<(), Failure>;

    /// `hostService.endSessionsLeftRunning`: how many ended.
    fn end_sessions_left_running(
        &self,
        host_id: &str,
        project_ids: HashSet<String>,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>>;

    /// `admin.removeShellFolder`. `None` when this app cannot set up hosts.
    fn remove_shell_folder(
        &self,
        folder: &str,
    ) -> Option<LocalBoxFuture<'static, Result<Option<ProjectFolderLeft>, Failure>>>;
}

impl fmt::Debug for AppProjectGit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppProjectGit")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppProjectBoard {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppProjectBoard")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for Standing {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Owned(_) => formatter.write_str("Owned"),
            Self::Foreign { owner_database } => formatter
                .debug_tuple("Foreign")
                .field(owner_database)
                .finish(),
            Self::Unclaimed => formatter.write_str("Unclaimed"),
        }
    }
}

impl fmt::Debug for ProjectResume {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectResume")
            .field("only_session_ids", &self.only_session_ids)
            .field("resume_regardless", &self.resume_regardless)
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectAutoSpawn {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectAutoSpawn")
            .field("lost_scope", &self.lost_scope)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// `kangentic.json` is written by hand too, so a profile that does not fit is no reason to have none.
    #[test]
    fn reads_the_profiles_that_a_person_wrote() {
        let read = |row: Value| json!(profile_of(row.as_object().unwrap().clone()));
        let columns = json!({
            "a": {"autoSpawn": "yes", "modelOverride": "big", "effortOverride": null, "later": 1},
            "b": "none",
            "c": {"autoSpawn": true, "handoffContext": null, "agentOverride": 5},
            "d": {"sessionTarget": null, "sessionSpawnStrategy": null},
        });
        assert_eq!(
            read(json!({"id": "f", "name": "Fast", "description": "Quick", "columns": columns})),
            json!({
                "id": "f", "name": "Fast", "description": "Quick",
                "columns": {
                    "a": {"autoSpawn": false, "modelOverride": "big", "effortOverride": null},
                    "b": {},
                    "c": {"autoSpawn": true, "handoffContext": false},
                    "d": {"sessionTarget": "main", "sessionSpawnStrategy": "create_or_resume"},
                },
            })
        );
        let nothing = json!({"id": "", "name": "", "columns": {}});
        assert_eq!(read(json!({})), nothing);
        assert_eq!(read(json!({"id": 4, "name": null, "columns": []})), nothing);
    }
}
