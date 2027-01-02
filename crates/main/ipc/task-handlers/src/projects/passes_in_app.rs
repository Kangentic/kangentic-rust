//! What brings a project in order when it opens, and lets go of it when it is deleted, as the crates below have it.

use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use futures_util::future::{LocalBoxFuture, ready};
use kangentic_activity_tracking::ToolBreakdownReplayResult;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_config::config::{BoardConfigManager, ConfigManager};
use kangentic_config::databases::Databases;
use kangentic_git_core::Git;
use kangentic_git_worktrees::create::spare_worktree::SpareProjectHooks;
use kangentic_git_worktrees::removal::project_ownership::{
    DatabaseFailure, OwnerDatabase, ProjectDatabase, ProjectStanding, VerifiedOwnership,
};
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{AutoSpawnOptions, AutoSpawns};
use kangentic_ipc_task_lifecycle::cleanup::reap_verdict::reap_verdict_of;
use kangentic_ipc_task_lifecycle::cleanup::session_folders::remove_session_folders;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::ReapOptions;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::TaskCleanup;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::outside::{ReapCaller, ReapRequest};
use kangentic_ipc_task_lifecycle::command_terminals::remote_command_terminals::RemoteCommandTerminals;
use kangentic_ipc_task_lifecycle::worktrees::spare_worktrees::{SpareHooks, SpareSweeps};
use kangentic_pr::identity::holds_pr_identity;
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_retrieval_index::worker::retrieval_client::RetrievalClient;
use kangentic_shared_types::{ConversationExpiredNotice, LaunchStartPath, Project, Session, Task};
use kangentic_transition_engine::cleanup::cleanup_outside::{
    CleanupApp, CleanupSessions, EndedTask, LateEntries, LeftRunning, SessionEnds, TaskLock,
};
use kangentic_transition_engine::cleanup::cleanup_worktrees::ProjectWorktrees;
use kangentic_transition_engine::cleanup::resource_cleanup::{
    CleanupMemory, ReadWorkflow, ResourceCleanup, Uploads,
};
use kangentic_transition_engine_session_startup::FirstAgent;
use kangentic_workflows::{WorkflowError, Workflows};

use super::{
    AppStartup, DeletedProjectParts, HostedTerminal, HostedTerminals, OwnedSweeps,
    ProjectAutoSpawn, ProjectResume, RecoveryPasses, Standing,
};
use crate::app::{Failure, MainThread};

impl HostedTerminals for Rc<RemoteCommandTerminals> {
    fn list(&self, project_id: &str) -> Result<Vec<HostedTerminal>, Failure> {
        let records = RemoteCommandTerminals::list(self, project_id)?.into_iter();
        let terminals = records.map(|record| HostedTerminal {
            session_id: record.session_id,
            host_id: record.host_id,
        });
        Ok(terminals.collect())
    }

    fn recover(&self, project: &Project) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let recovering = RemoteCommandTerminals::recover(self, project);
        Box::pin(async {
            recovering.await;
            Ok(())
        })
    }
}

/// The real [`DeletedProjectParts`].
#[derive(Clone)]
pub struct AppDeletedParts {
    pub workflows: Rc<Workflows>,
    pub cleanup: TaskCleanup,
    pub index: RetrievalClient,
    pub databases: Arc<Databases>,
}

pub(super) fn database_path(databases: &Databases, project_id: &str) -> String {
    let path = databases.paths().project_database(project_id);
    path.to_string_lossy().into_owned()
}

impl DeletedProjectParts for AppDeletedParts {
    fn detach_from_workflows(&self, project_id: &str) -> Result<(), Failure> {
        Ok(self.workflows.detach_project(project_id)?)
    }

    fn end_leftovers(
        &self,
        project_path: &str,
        tasks: &[Task],
    ) -> LocalBoxFuture<'static, Result<HashSet<String>, Failure>> {
        let (cleanup, project_path) = (self.cleanup.clone(), project_path.to_owned());
        let tasks = tasks.iter().map(|task| TerminalStopTask {
            id: task.id.clone(),
            worktree_path: task.worktree_path.clone(),
            title: Some(task.title.clone()),
        });
        let tasks: Vec<TerminalStopTask> = tasks.collect();
        Box::pin(async move {
            let options = ReapOptions::of(ReapCaller::ProjectDelete);
            let reaping = cleanup.reap_task_leftovers(Some(&project_path), &tasks, options);
            Ok(reaping.await.tasks_left_running_in_worktree)
        })
    }

    fn close_index(&self, project_id: &str) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (index, project_id) = (self.index.clone(), project_id.to_owned());
        Box::pin(async move {
            index.close_project(&project_id).await;
            Ok(())
        })
    }

    fn close_database(&self, project_id: &str) {
        self.databases.close_project(project_id);
    }

    fn database_path(&self, project_id: &str) -> String {
        database_path(&self.databases, project_id)
    }
}

/// The app, as the cleanup of a project asks it.
struct CleanedApp(TaskCleanup);

impl SessionEnds for CleanedApp {
    fn kill(&self, session_id: &str) -> Result<(), Caught> {
        self.0.sessions.kill(session_id)
    }

    fn await_exit(&self, session_id: &str) -> LocalBoxFuture<'static, Result<(), Caught>> {
        self.0.sessions.await_exit(session_id)
    }

    fn remove(&self, session_id: &str) -> Result<(), Caught> {
        self.0.sessions.remove(session_id)
    }
}

impl CleanupSessions for CleanedApp {
    fn list_sessions(&self) -> Vec<Session> {
        self.0.sessions.list()
    }

    fn reap_task_processes(
        &self,
        project_path: &str,
        tasks: Vec<EndedTask>,
        wsl_distros: Vec<String>,
        late: LateEntries,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>> {
        self.0.sessions.reap_task_processes(ReapRequest {
            project_path: Some(project_path.to_owned()),
            tasks,
            stop: true,
            wsl_distros,
            caller: ReapCaller::StartupSweep,
            report_hold: None,
            on_incomplete: Rc::new(|| {}),
            on_late: late,
        })
    }
}

impl CleanupApp for CleanedApp {
    fn lock_task<'a>(&'a self, task_id: &'a str) -> LocalBoxFuture<'a, TaskLock> {
        self.0.locks.lock(task_id)
    }

    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()> {
        self.0.churn.wait_for_churn_read(folder)
    }

    fn remove_session_folders<'a>(
        &'a self,
        project_path: &'a str,
        session_ids: Vec<String>,
    ) -> LocalBoxFuture<'a, ()> {
        let TaskCleanup {
            platform,
            folders,
            sessions,
            ..
        } = &self.0;
        Box::pin(async move {
            remove_session_folders(
                *platform,
                &**folders,
                &**sessions,
                project_path,
                &session_ids,
            )
            .await;
        })
    }

    fn left_running(&self, entries: &[LeftoverEntry]) -> LeftRunning {
        Rc::new(reap_verdict_of(entries).tasks_left_running_in_worktree)
    }

    fn holds_pr_identity(&self, task: &Task) -> bool {
        holds_pr_identity(task)
    }
}

/// What the cleanup of any project is made of.
#[derive(Clone)]
pub struct ProjectSweeps {
    pub main: MainThread,
    pub cleanup: TaskCleanup,
    pub worktrees: ProjectWorktrees,
    pub git: Git,
    pub uploads: Uploads,
    pub workflows: ReadWorkflow,
    pub reports: Arc<dyn ErrorReports>,
    pub memory: Rc<CleanupMemory>,
}

impl ProjectSweeps {
    fn of(&self, project: &Project) -> ResourceCleanup<ProjectWorktrees, Git> {
        let app = Rc::new(CleanedApp(self.cleanup.clone()));
        ResourceCleanup {
            main: self.main.clone(),
            rows: self.cleanup.repos.rows(&project.id),
            disk: self.cleanup.disk.clone(),
            worktrees: self.worktrees.clone(),
            git: self.git.clone(),
            sessions: app.clone(),
            app,
            leftovers: Rc::new(self.cleanup.leftover_sweep(&project.path)),
            uploads: self.uploads.clone(),
            workflows: self.workflows.clone(),
            reports: self.reports.clone(),
            memory: self.memory.clone(),
        }
    }
}

/// `refreshIssueLinkTitles`, for the project with this id.
pub type IssueTitles = Rc<dyn Fn(&str) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>>>;

/// Asks the search worker for `sessions.replayToolBreakdowns`, with no time limit. It gets the folder of the
/// sessions and their ids.
pub type ToolBreakdownReplays = Rc<
    dyn Fn(&str, &[String]) -> LocalBoxFuture<'static, Result<ToolBreakdownReplayResult, Failure>>,
>;

/// The passes of an opened project that bring its agents back or start them.
pub trait AgentPasses {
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

    /// `autoSpawnForTask`, for the first agent after an account came back.
    fn start_first_agent(
        &self,
        project_id: &str,
        agent: FirstAgent,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    fn conversation_expired(&self, notice: ConversationExpiredNotice);
}

/// The real [`AgentPasses`].
#[derive(Clone)]
pub struct AppAgentPasses {
    pub startup: AppStartup,
    pub autos: AutoSpawns,
}

/// The real [`RecoveryPasses`].
#[derive(Clone)]
pub struct AppRecovery {
    pub agents: Rc<dyn AgentPasses>,
    pub sweeps: ProjectSweeps,
    pub databases: Arc<Databases>,
    pub spares: SpareSweeps,
    pub board: BoardConfigManager,
    pub settings: ConfigManager,
    pub issue_titles: IssueTitles,
    pub replays: ToolBreakdownReplays,
}

/// The database of a project that is open. A project that is removed while its folder is checked or swept gets no
/// new one from here: the original holds on to the one that was closed.
struct KeptDatabase {
    databases: Arc<Databases>,
    project_id: String,
    database: ProjectDatabase,
}

impl KeptDatabase {
    /// # Errors
    /// When the database cannot be opened.
    fn open(databases: &Arc<Databases>, project_id: &str) -> Result<Arc<Self>, Failure> {
        drop(databases.project(project_id)?);
        Ok(Arc::new(Self {
            databases: databases.clone(),
            project_id: project_id.to_owned(),
            database: ProjectDatabase::new(databases.clone(), project_id),
        }))
    }

    fn kept(&self) -> Result<&ProjectDatabase, DatabaseFailure> {
        if self.databases.open_project(&self.project_id).is_none() {
            return Err(WorkflowError::DatabaseClosed.to_string().into());
        }
        Ok(&self.database)
    }
}

impl OwnerDatabase for KeptDatabase {
    fn token(&self) -> Result<Option<String>, DatabaseFailure> {
        self.kept()?.token()
    }

    fn set_token(&self, token: &str) -> Result<(), DatabaseFailure> {
        self.kept()?.set_token(token)
    }

    fn tasks(&self) -> Result<Vec<Task>, DatabaseFailure> {
        self.kept()?.tasks()
    }

    fn session_ids(&self) -> Result<Vec<String>, DatabaseFailure> {
        self.kept()?.session_ids()
    }
}

/// The sweeps of a project whose folder is proven to be this database's.
struct AppSweeps {
    cleanup: Rc<ResourceCleanup<ProjectWorktrees, Git>>,
    ownership: Rc<VerifiedOwnership>,
    spares: SpareSweeps,
    spare_hooks: Arc<dyn SpareProjectHooks>,
}

impl OwnedSweeps for AppSweeps {
    fn clean_stale(
        &self,
        keep_session_ids: HashSet<String>,
    ) -> LocalBoxFuture<'static, Result<usize, Failure>> {
        let (cleanup, ownership) = (self.cleanup.clone(), self.ownership.clone());
        let mut cleaning: LocalBoxFuture<'static, Result<usize, Failure>> =
            Box::pin(async move { Ok(cleanup.clean(&ownership, &keep_session_ids).await?) });
        // It looks for leftovers before this returns, so ahead of the sweep of the spares and of the resume.
        // Whoever waits for it polls it again, which is when its first wait learns whom to wake.
        match cleaning
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(cleaned) => Box::pin(ready(cleaned)),
            Poll::Pending => cleaning,
        }
    }

    fn sweep_spares(&self) {
        self.spares
            .sweep_at_open(&self.ownership, self.spare_hooks.clone());
    }
}

impl RecoveryPasses for AppRecovery {
    fn verify_ownership(
        &self,
        project: &Project,
    ) -> LocalBoxFuture<'static, Result<Standing, Failure>> {
        let worktrees = self.sweeps.worktrees.worktrees.clone();
        let database = match KeptDatabase::open(&self.databases, &project.id) {
            Ok(database) => database,
            Err(error) => return Box::pin(ready(Err(error))),
        };
        let spare_database = database.clone();
        let database_path = database_path(&self.databases, &project.id);
        let project_path = project.path.clone();
        let verifying = tokio::spawn(async move {
            worktrees
                .verify_project_ownership(&project_path, &database_path, database)
                .await
        });
        let (passes, project) = (self.clone(), project.clone());
        Box::pin(async move {
            Ok(match verifying.await? {
                ProjectStanding::Owned(ownership) => Standing::Owned(Rc::new(AppSweeps {
                    cleanup: Rc::new(passes.sweeps.of(&project)),
                    ownership: Rc::new(ownership),
                    spares: passes.spares.clone(),
                    spare_hooks: Arc::new(SpareHooks {
                        worktrees: passes.sweeps.worktrees.worktrees.clone(),
                        board: passes.board.clone(),
                        settings: passes.settings.clone(),
                        database: spare_database,
                        project_path: project.path.clone(),
                    }),
                })),
                ProjectStanding::Foreign { owner_database } => Standing::Foreign { owner_database },
                ProjectStanding::Unclaimed => Standing::Unclaimed,
            })
        })
    }

    fn sweep_automation_runs(&self, project: &Project) -> usize {
        self.sweeps.of(project).sweep_automation_runs()
    }

    fn refresh_issue_titles(
        &self,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<Vec<String>, Failure>> {
        (self.issue_titles)(project_id)
    }

    fn resume_suspended(
        &self,
        project: &Project,
        resume: ProjectResume,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.agents.resume_suspended(project, resume)
    }

    fn auto_spawn(
        &self,
        project: &Project,
        spawn: ProjectAutoSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.agents.auto_spawn(project, spawn)
    }

    fn start_first_agent(
        &self,
        project_id: &str,
        agent: FirstAgent,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.agents.start_first_agent(project_id, agent, start_path)
    }

    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.agents.conversation_expired(notice);
    }

    fn replay_tool_breakdowns(
        &self,
        sessions_folder: &str,
        session_ids: &[String],
    ) -> LocalBoxFuture<'static, Result<ToolBreakdownReplayResult, Failure>> {
        (self.replays)(sessions_folder, session_ids)
    }
}

impl AgentPasses for AppAgentPasses {
    fn resume_suspended(
        &self,
        project: &Project,
        resume: ProjectResume,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.startup.resume_suspended(project, resume)
    }

    fn auto_spawn(
        &self,
        project: &Project,
        spawn: ProjectAutoSpawn,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        self.startup.auto_spawn(project, spawn)
    }

    fn start_first_agent(
        &self,
        project_id: &str,
        agent: FirstAgent,
        start_path: LaunchStartPath,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (autos, project_id) = (self.autos.clone(), project_id.to_owned());
        Box::pin(async move {
            let FirstAgent {
                task_id,
                title,
                swimlane_id,
            } = agent;
            let options = AutoSpawnOptions {
                explicit_start: false,
                start_path: Some(start_path),
            };
            autos
                .start(&project_id, &task_id, &title, &swimlane_id, options)
                .await
        })
    }

    fn conversation_expired(&self, notice: ConversationExpiredNotice) {
        self.autos.git.notices.conversation_expired(&notice);
    }
}

impl fmt::Debug for AppAgentPasses {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppAgentPasses")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppDeletedParts {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppDeletedParts")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for ProjectSweeps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProjectSweeps")
            .finish_non_exhaustive()
    }
}

impl fmt::Debug for AppRecovery {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AppRecovery")
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use kangentic_config::config::{AppPaths, LaunchEnvironment};
    use kangentic_config::databases::ProjectAccess;
    use kangentic_config::disk::LocalDisk;
    use kangentic_database::SystemStamps;
    use kangentic_shared_types::{LeftoverProcessOutcome, LeftoverProcessPlace};
    use kangentic_transition_engine::cleanup::cleanup_outside::{CleanupApp, SessionEnds};

    use super::*;
    use crate::tests::cleanup_world::{Cleanup, run, task};

    // runs-here: every terminal and program is made up.
    #[test]
    fn the_sweep_knows_a_task_with_a_pull_request_or_a_pushed_branch_from_one_without() {
        run(async {
            let app = CleanedApp(Cleanup::new().cleanup.clone());
            let with = |members| app.holds_pr_identity(&task(&members));

            assert!(with(serde_json::json!({ "pr_number": 7 })));
            assert!(with(serde_json::json!({ "pushed_branch": "task/one" })));
            assert!(!with(serde_json::json!({ "branch_name": "task/one" })));
        });
    }

    // runs-here: every terminal and program is made up.
    #[test]
    fn the_sweep_ends_the_terminal_it_names_and_hears_when_there_is_none() {
        run(async {
            let world = Cleanup::new();
            let app = CleanedApp(world.cleanup.clone());

            app.kill("s-1").unwrap();
            app.await_exit("s-2").await.unwrap();
            app.remove("s-3").unwrap();
            app.wait_for_churn_read("a folder").await;
            assert_eq!(
                world.take_asked(),
                [
                    "kill s-1",
                    "await exit s-2",
                    "exited s-2",
                    "remove s-3",
                    "wait for the count in a folder",
                ]
            );

            world.session_is_dead();
            let refused = app.kill("s-4").unwrap_err();
            assert!(refused.to_string().contains("no such session"), "{refused}");
        });
    }

    /// A task whose program still runs in its worktree keeps that worktree.
    // runs-here: every terminal and program is made up.
    #[test]
    fn the_sweep_knows_which_task_still_runs_something_in_its_worktree() {
        run(async {
            let app = CleanedApp(Cleanup::new().cleanup.clone());
            let left = |task_id: &str, outcome, place| LeftoverEntry {
                task_id: task_id.to_owned(),
                pid: 7,
                start_key: "key".to_owned(),
                label: "server".to_owned(),
                outcome,
                reason: None,
                because: None,
                place,
            };
            let running = app.left_running(&[
                left(
                    "runs",
                    LeftoverProcessOutcome::Kept,
                    LeftoverProcessPlace::Worktree,
                ),
                left(
                    "ended",
                    LeftoverProcessOutcome::Stopped,
                    LeftoverProcessPlace::Worktree,
                ),
            ]);
            assert!(running.contains("runs"));
            assert!(!running.contains("ended"));
        });
    }

    /// The token proves whose folder it is. Without it a sweep would take another's folder for its own. A database that
    /// was closed answers nothing, and is not opened anew for a project that is being removed.
    #[test]
    fn the_owner_of_a_folder_is_asked_of_the_database_that_was_open_and_of_no_new_one() {
        let folder = tempfile::tempdir().unwrap();
        let inside = |name: &str| folder.path().join(name).to_string_lossy().into_owned();
        let paths = AppPaths::new(&LaunchEnvironment {
            arguments: Vec::new(),
            data_dir: Some(inside("data")),
            app_data: Some(inside("settings")),
            home: inside("home"),
        });
        let databases = Arc::new(Databases::new(
            paths.unwrap(),
            Arc::new(LocalDisk),
            Arc::new(SystemStamps),
            ProjectAccess::Owner,
        ));
        let file = PathBuf::from(database_path(&databases, "project-1"));
        // The temp folder can have a short name on Windows, and the app takes the long one.
        let expected = "data/projects/project-1.db";
        assert!(file.ends_with(expected), "{}", file.display());

        let kept = KeptDatabase::open(&databases, "project-1").unwrap();
        assert!(file.exists() && folder.path().join(expected).exists());
        assert_eq!(kept.token().unwrap(), None);
        kept.set_token("token-1").unwrap();
        assert_eq!(kept.token().unwrap().as_deref(), Some("token-1"));

        let rows = "PRAGMA foreign_keys = OFF; \
                    INSERT INTO tasks (id, title, swimlane_id, position, created_at, updated_at, display_id) \
                    VALUES ('task-1', 'Fix it', 'column', 0, 't', 't', 12); \
                    INSERT INTO sessions (id, task_id, session_type, command, cwd, started_at, status) \
                    VALUES ('session-1', 'task-1', 'claude_agent', 'claude', '/p', 't', 'exited')";
        let database = databases.project("project-1").unwrap();
        database.execute_batch(rows).unwrap();
        drop(database);
        // What is not in these two lists is an orphan, and its folder is moved away.
        let tasks = kept.tasks().unwrap();
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].id, "task-1");
        assert_eq!(kept.session_ids().unwrap(), ["session-1"]);

        databases.close_project("project-1");
        assert!(kept.token().is_err());
        assert!(kept.set_token("token-2").is_err());
        assert!(kept.tasks().is_err());
        assert!(kept.session_ids().is_err());
        assert!(databases.open_project("project-1").is_none());
    }
}
