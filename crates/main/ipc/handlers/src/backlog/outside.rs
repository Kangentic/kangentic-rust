//! What the messages of the backlog ask of the rest of the app, and who answers it.

use std::collections::HashSet;
use std::error::Error;
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_automations::AbortSignal;
use kangentic_automations::turn_end::TurnEndPasses;
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::source_store::ProjectOverrides;
use kangentic_config::config::ConfigManager;
use kangentic_config::databases::Databases;
use kangentic_database::SystemStamps;
use kangentic_db_repositories::BacklogRepository;
use kangentic_ipc_task_lifecycle::agents::agent_spawn::{AgentSpawns, SpawnRequest};
use kangentic_ipc_task_lifecycle::agents::spawn_failure::SpawnFailureStep;
use kangentic_ipc_task_lifecycle::cleanup::task_cleanup::{CleanupOptions, ProjectOfTask};
use kangentic_ipc_task_lifecycle::cleanup::task_delete::TaskDeletion;
use kangentic_ipc_task_lifecycle::worktrees::task_git::{
    CheckoutOptions, EnsureOptions, SharedTask, TaskGit,
};
use kangentic_pr::linking::{LinkPrOptions, PrLinks};
use kangentic_pr::shared::connector::PrLookupCaller;
use kangentic_shared_domain::issue_links::IssueLinkServers;
use kangentic_shared_types::{ExternalSource, LaunchStartPath, Task};
use kangentic_workflows::service::service_app::TaskRemovals;
use kangentic_workflows::{WorkflowError, Workflows};
use rusqlite::Connection;
use serde_json::{Map, Value};

use crate::app::Failure;
use crate::register_all::called_off::TokenOf;

/// `issue-link-servers.ts`: the user's own issue servers.
pub trait IssueServers {
    /// `issueLinkServers`: as far as the sign-ins are read.
    fn known(&self) -> IssueLinkServers;

    /// `readyIssueLinkServers`: once they are.
    fn ready(&self) -> LocalBoxFuture<'static, IssueLinkServers>;
}

/// Told each phase of a start by its name.
pub type OnProgress = Rc<dyn Fn(&str)>;

/// The start of one promoted task, as far as every step of it is told.
#[derive(Clone)]
pub struct PromotedStart {
    pub project_id: String,
    pub project_path: String,
    /// What a step learns about the task is written here, and the next step reads it.
    pub task: SharedTask,
    pub on_progress: OnProgress,
    pub signal: AbortSignal,
}

/// The steps that start a promoted task's agent.
pub trait PromotedStarts {
    /// `createProgressCallback`
    fn progress(&self, task_id: &str) -> OnProgress;

    /// `clearSpawnProgress`
    fn clear_progress(&self, task_id: &str);

    /// `ensureTaskWorktree`
    fn worktree(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `ensureTaskBranchCheckout`
    fn checkout(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `spawnAgent`
    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `notifySpawnBlocked`
    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    );
}

/// The real steps.
#[derive(Clone)]
pub struct AgentStarts {
    /// `None` in an app that starts no agent. A task gets its worktree there, and nothing else.
    pub spawns: Option<AgentSpawns>,
    pub git: TaskGit,
}

impl PromotedStarts for AgentStarts {
    fn progress(&self, task_id: &str) -> OnProgress {
        self.git.progress.callback(task_id)
    }

    fn clear_progress(&self, task_id: &str) {
        self.git.progress.clear(task_id);
    }

    fn worktree(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (git, start) = (self.git.clone(), start.clone());
        let rows = self.git.repos.rows(&start.project_id);
        Box::pin(async move {
            let stop = TokenOf::from(&start.signal);
            let options = EnsureOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(start.on_progress),
                project_id: Some(start.project_id),
                ..EnsureOptions::default()
            };
            git.ensure_worktree(&start.task, &rows, Some(&start.project_path), options)
                .await?;
            Ok(())
        })
    }

    fn checkout(&self, start: &PromotedStart) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (git, start) = (self.git.clone(), start.clone());
        Box::pin(async move {
            let stop = TokenOf::from(&start.signal);
            let options = CheckoutOptions {
                signal: Some(stop.token.clone()),
                on_progress: Some(start.on_progress),
                project_id: Some(start.project_id),
                ..CheckoutOptions::default()
            };
            let task = start.task.borrow().clone();
            git.ensure_branch_checkout(&task, Some(&start.project_path), &options)
                .await?;
            Ok(())
        })
    }

    fn spawn(&self, request: SpawnRequest) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let spawns = self.spawns.clone();
        Box::pin(async move {
            match spawns {
                Some(spawns) => spawns.spawn(request).await,
                None => Ok(()),
            }
        })
    }

    fn blocked(
        &self,
        task: &Task,
        step: SpawnFailureStep,
        error: &(dyn Error + 'static),
        project_id: &str,
    ) {
        let notices = &self.git.notices;
        notices.spawn_blocked(task, step, error, Some(project_id), LaunchStartPath::Board);
    }
}

/// `linkPromotedPullRequest`, and the look at what it linked.
pub trait PromotedPullRequests {
    /// Links the pull request a task was imported from. Whether there was one to link.
    fn link(
        &self,
        project_id: &str,
        task_id: &str,
        external_url: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>>;

    /// `linkPR` as a link pass, which keeps the link when the platform does not find it.
    fn read(&self, project_id: &str, task_id: &str)
    -> LocalBoxFuture<'static, Result<(), Failure>>;
}

impl PromotedPullRequests for PrLinks {
    fn link(
        &self,
        project_id: &str,
        task_id: &str,
        external_url: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<bool, Failure>> {
        let links = self.clone();
        let [project_id, task_id, url, path] =
            [project_id, task_id, external_url, project_path].map(str::to_owned);
        Box::pin(async move {
            let linked = links
                .link_promoted_pull_request(&project_id, &task_id, Some(&url), Some(&path))
                .await?;
            Ok(linked.is_some())
        })
    }

    fn read(
        &self,
        project_id: &str,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let links = self.clone();
        let options = LinkPrOptions {
            force: true,
            preserve_link_on_not_found: true,
            ..LinkPrOptions::for_task(Some(project_id), task_id, PrLookupCaller::LinkPass)
        };
        Box::pin(async move {
            links.link_pr(options).await?;
            Ok(())
        })
    }
}

/// What a task has beside its row, for one that leaves the board.
pub trait TaskEnds {
    /// `sessionManager.removeByTaskId(taskId, { keepShellPanes: true })`
    fn end_sessions(&self, task_id: &str) -> LocalBoxFuture<'static, ()>;

    /// `cleanupTaskResources`: its sessions, its worktree and its branch.
    fn clean_up(
        &self,
        task: &Task,
        project_id: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;

    /// `TaskRepository.delete`: the row, its links, and the dev ports kept for it.
    ///
    /// # Errors
    /// When the row cannot be deleted.
    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure>;

    /// `removeTaskArtifacts`. It never fails.
    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()>;
}

impl TaskEnds for TaskDeletion {
    fn end_sessions(&self, task_id: &str) -> LocalBoxFuture<'static, ()> {
        self.cleanup.sessions.remove_by_task_id(task_id, true)
    }

    fn clean_up(
        &self,
        task: &Task,
        project_id: &str,
        project_path: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let (cleanup, task) = (self.cleanup.clone(), task.clone());
        let [project_id, project_path] = [project_id, project_path].map(str::to_owned);
        Box::pin(async move {
            let rows = cleanup.repos.rows(&project_id);
            let project = ProjectOfTask {
                id: Some(&project_id),
                path: Some(&project_path),
            };
            let options = CleanupOptions::default();
            cleanup
                .cleanup_task_resources(&task, &rows, project, &options)
                .await
        })
    }

    fn delete_row(&self, database: &Connection, task_id: &str) -> Result<(), Failure> {
        Ok(TaskRemovals::delete_row(self, database, task_id)?)
    }

    fn remove_artifacts(&self, project_path: &str, task_id: &str) -> LocalBoxFuture<'static, ()> {
        self.artifacts.remove(Some(project_path), task_id)
    }
}

/// The workflow a task is in.
pub trait WorkflowOfTask {
    /// `isInWorkflow` and `workflowTitleOf`: the workflow's title.
    fn title(&self, task: &Task, project_id: &str) -> Option<String>;
}

impl WorkflowOfTask for Workflows {
    fn title(&self, task: &Task, project_id: &str) -> Option<String> {
        self.is_in_workflow(task, project_id)
            .then(|| self.workflow_title_of(task, project_id))
    }
}

/// The messages that wait to be pasted into a task's terminal.
pub trait PendingDeliveries {
    /// `supersedeMessageDeliveries`
    fn supersede(&self, task_id: &str);
}

impl PendingDeliveries for TurnEndPasses {
    fn supersede(&self, task_id: &str) {
        self.supersede_deliveries(task_id);
    }
}

/// `BacklogRepository.findByExternalIds`, for a board that asks from a thread of its own.
pub trait ImportedIds: Send + Sync {
    /// Which of these ids of a source are on the board or in the backlog.
    ///
    /// # Errors
    /// When the project's database cannot be read.
    fn find(
        &self,
        project_id: &str,
        source: ExternalSource,
        ids: &[String],
        repository: &str,
    ) -> Result<HashSet<String>, BoardError>;
}

impl ImportedIds for Databases {
    fn find(
        &self,
        project_id: &str,
        source: ExternalSource,
        ids: &[String],
        repository: &str,
    ) -> Result<HashSet<String>, BoardError> {
        // Closed with its project, which was removed while the service was asked.
        let database = self
            .open_project(project_id)
            .ok_or_else(|| BoardError::Other(WorkflowError::DatabaseClosed.to_string()))?;
        let backlog = BacklogRepository::new(&database, &SystemStamps);
        let found = backlog
            .find_by_external_ids(source.as_str(), ids, Some(repository))
            .map_err(|error| BoardError::Other(error.to_string()))?;
        Ok(found.into_iter().collect())
    }
}

/// The settings of a project, with the saved sources in them.
pub struct SettingsWithSources(pub Arc<ConfigManager>);

impl ProjectOverrides for SettingsWithSources {
    fn load(&self, project_path: &str) -> Option<Map<String, Value>> {
        self.0.load_project_overrides(Path::new(project_path))
    }

    fn save(&self, project_path: &str, overrides: Map<String, Value>) -> bool {
        self.0
            .save_project_overrides(Path::new(project_path), overrides)
    }
}

macro_rules! opaque {
    ($($name:ident),+) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )+};
}

opaque!(PromotedStart, AgentStarts, SettingsWithSources);
