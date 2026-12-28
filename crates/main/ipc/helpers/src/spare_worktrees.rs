//! `spare-worktrees.ts`: which worktrees are made ahead of time for a project, and which of them may go.

use std::collections::HashSet;
use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_config::config::{BoardConfigManager, ConfigManager, app_config};
use kangentic_git_core::error::Cause;
use kangentic_git_core::worktree_folder::worktree_folder_from_path;
use kangentic_git_worktrees::project_ownership::{OwnerDatabase, VerifiedOwnership};
use kangentic_git_worktrees::spare_worktree::{
    ReferencedFolders, SpareInputs, SpareProjectHooks, SpareWorktreePool,
};
use kangentic_git_worktrees::{WorktreeError, Worktrees};
use kangentic_shared_domain::js;
use kangentic_shared_types::{AppConfigGit, Task};
use kangentic_workflows::agent_app::Background;

use crate::app::{HANDLER_STEP, Reports};
use crate::default_base_branch::first_named;

/// `spareInputsFor`, for a project on this computer. `None` when it uses no worktrees. 0.74.0 also answers nothing
/// without a Post-Worktree Script. Here such a project has a spare too, which saves the checkout.
#[must_use]
pub fn spare_inputs(
    git: AppConfigGit,
    base_branch: impl FnOnce() -> String,
) -> Option<SpareInputs> {
    if !git.worktrees_enabled {
        return None;
    }
    let script = git.init_script.as_deref().map(js::trim).unwrap_or_default();
    Some(SpareInputs {
        base_branch: base_branch(),
        init_script: script.to_owned(),
        link_node_modules: git.link_node_modules,
        copy_files: git.copy_files,
        link_folders: git.link_folders,
    })
}

/// Whether nothing about the task names a worktree or a branch yet.
#[must_use]
pub(crate) fn is_unplaced(task: &Task) -> bool {
    let named = [
        &task.worktree_path,
        &task.worktree_folder,
        &task.branch_name,
        &task.base_branch,
    ];
    named
        .into_iter()
        .all(|name| name.as_deref().is_none_or(str::is_empty))
}

/// `isSpareEligible`: whether the task can take a spare for its worktree.
pub async fn is_spare_eligible(
    worktrees: &Worktrees,
    task: &Task,
    project_path: &str,
    worktrees_enabled: bool,
) -> bool {
    is_unplaced(task)
        && worktrees
            .worktree_skip_before_base(task, project_path, worktrees_enabled)
            .await
            .is_none()
}

/// `worktreeFoldersOf`: the folders that the tasks name.
#[must_use]
pub fn worktree_folders_of(tasks: &[Task]) -> HashSet<String> {
    let named = tasks.iter().flat_map(|task| {
        let folder = task.worktree_folder.clone();
        [
            folder.filter(|folder| !folder.is_empty()),
            worktree_folder_from_path(task.worktree_path.as_deref()),
        ]
    });
    named.flatten().collect()
}

/// `referencedWorktreeFolders`: those of every task, on the board and archived.
///
/// # Errors
/// When the tasks cannot be read.
pub fn referenced_worktree_folders(database: &dyn OwnerDatabase) -> Result<HashSet<String>, Cause> {
    let tasks = database.tasks().map_err(Cause::from)?;
    Ok(worktree_folders_of(&tasks))
}

/// `inputs` of `spareHooksFor`: a project on a host has no spares, and its settings are not read.
pub(crate) fn inputs_of(
    is_on_host: bool,
    git: impl FnOnce() -> Result<AppConfigGit, Cause>,
    branch_of_board: impl FnOnce() -> Option<String>,
) -> Result<Option<SpareInputs>, Cause> {
    if is_on_host {
        return Ok(None);
    }
    let git = git()?;
    let of_settings = git.default_base_branch.clone();
    Ok(spare_inputs(git, || {
        first_named(branch_of_board(), || of_settings)
    }))
}

/// `spareHooksFor`: what the pool asks about a project. Each call blocks.
pub struct SpareHooks {
    pub worktrees: Worktrees,
    pub board: BoardConfigManager,
    pub settings: ConfigManager,
    pub database: Arc<dyn OwnerDatabase>,
    pub project_path: String,
}

impl SpareProjectHooks for SpareHooks {
    fn inputs(&self) -> Result<Option<SpareInputs>, Cause> {
        let project = Path::new(&self.project_path);
        inputs_of(
            self.worktrees
                .remote_worktree_backend_for(&self.project_path)
                .is_some(),
            || Ok(app_config(&self.settings.effective_config(Some(project))).git),
            || self.board.default_base_branch_for_path(project),
        )
    }

    fn referenced_folders(&self) -> Result<HashSet<String>, Cause> {
        referenced_worktree_folders(&*self.database)
    }
}

impl fmt::Debug for SpareHooks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("SpareHooks").finish_non_exhaustive()
    }
}

/// The two calls of the pool that a project's opening and its removal make.
pub trait SparePool {
    fn stop(&self, project_path: &str) -> LocalBoxFuture<'static, ()>;

    fn sweep(
        &self,
        project_path: &str,
        inputs: Option<SpareInputs>,
        referenced: ReferencedFolders,
    ) -> LocalBoxFuture<'static, Result<(), WorktreeError>>;
}

impl SparePool for SpareWorktreePool {
    fn stop(&self, project_path: &str) -> LocalBoxFuture<'static, ()> {
        let (pool, project_path) = (self.clone(), project_path.to_owned());
        Box::pin(async move { Self::stop(&pool, &project_path).await })
    }

    fn sweep(
        &self,
        project_path: &str,
        inputs: Option<SpareInputs>,
        referenced: ReferencedFolders,
    ) -> LocalBoxFuture<'static, Result<(), WorktreeError>> {
        let (pool, project_path) = (self.clone(), project_path.to_owned());
        Box::pin(
            async move { Self::sweep(&pool, &project_path, inputs.as_ref(), &referenced).await },
        )
    }
}

/// The spares of a project that is opened or taken away.
#[derive(Clone)]
pub struct SpareSweeps {
    pub pool: Rc<dyn SparePool>,
    pub background: Rc<dyn Background>,
    pub reports: Rc<dyn Reports>,
}

impl SpareSweeps {
    fn report(&self, error: &(dyn std::error::Error + 'static), step: &'static str) {
        let tags = [("area", "spares"), ("step", step)];
        self.reports.report(HANDLER_STEP, error, &tags, &[]);
    }

    /// `sweepSpareWorktreesAtOpen`: removes the spares that no longer fit. It goes on in the background.
    pub fn sweep_at_open(&self, ownership: &VerifiedOwnership, hooks: Arc<dyn SpareProjectHooks>) {
        self.sweep_at(ownership.project_path(), hooks);
    }

    pub(crate) fn sweep_at(&self, project_path: &str, hooks: Arc<dyn SpareProjectHooks>) {
        let inputs = match hooks.inputs() {
            Ok(inputs) => inputs,
            Err(error) => {
                self.report(&*error, "sweep_inputs_read");
                tracing::warn!(
                    "[SPARE] startup pass skipped for {project_path}: could not read its settings: {error}"
                );
                return;
            }
        };
        let swept = self.pool.sweep(
            project_path,
            inputs,
            Arc::new(move || hooks.referenced_folders()),
        );
        let (this, project_path) = (self.clone(), project_path.to_owned());
        self.background.spawn(Box::pin(async move {
            if let Err(error) = swept.await {
                this.report(&error, "startup_sweep");
                tracing::warn!("[SPARE] startup pass failed for {project_path}: {error}");
            }
        }));
    }

    /// `discardProjectSpares`: removes every spare of a project that no task names. Without a database, every one.
    ///
    /// # Errors
    /// When the pool cannot look at them.
    pub async fn discard(
        &self,
        project_path: &str,
        database: Option<&dyn OwnerDatabase>,
    ) -> Result<(), WorktreeError> {
        self.pool.stop(project_path).await;
        let referenced = match database.map(referenced_worktree_folders).transpose() {
            Ok(referenced) => referenced.unwrap_or_default(),
            Err(error) => {
                self.report(&*error, "referenced_folders_read");
                tracing::warn!(
                    "[SPARE] Could not read the task rows of {project_path}; keeping its spares: {error}"
                );
                return Ok(());
            }
        };
        let referenced: ReferencedFolders = Arc::new(move || Ok(referenced.clone()));
        self.pool.sweep(project_path, None, referenced).await
    }
}

impl fmt::Debug for SpareSweeps {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SpareSweeps")
            .finish_non_exhaustive()
    }
}
