//! `worktree-manager.ts`: a task's worktree, made and set up, and the branches of its project.
//!
//! The rest of the original's file is in [`crate::git::git_queue`] and [`crate::removal::worktree_removal`].

use std::collections::HashSet;
use std::pin::pin;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_analytics::analytics::handled_report::ReportLevel;
use kangentic_error_reporting::handled_error_copy::ErrorCode;
use kangentic_git_core::GitError;
use kangentic_git_core::history::base_branch::{
    WorktreeBaseResolution, describe_unresolvable_base,
};
use kangentic_git_core::history::base_ref::{BaseRef, KnownTips, revisions_of_base};
use kangentic_git_core::history::ref_reader::RefReader;
use kangentic_git_core::process::fetch_throttle::{FetchIfStaleOutcome, FetchOptions};
use kangentic_git_core::process::git_client::GitClient;
use kangentic_git_core::process::git_command_error::is_xcode_license_refusal;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_core::process::git_version::is_version_at_least;
use kangentic_git_core::process::zombie_reaper::{WorktreeHolder, describe_holder};
use kangentic_git_core::worktree::half_made_worktree::{
    failed_at_half_made_worktree, past_half_made_worktrees,
};
use kangentic_git_core::worktree::task_worktree_folder::{
    task_worktree_folder_for, task_worktree_path_for, worktrees_root_for,
};
use kangentic_git_core::worktree::windows_path_budget::describe_worktree_path_length_cause;
use kangentic_git_core::worktree::worktree_errors::{
    GitUserStateError, ScriptEnd, StaleWorktreeDirectoryError, WorktreeFailureCause,
    WorktreeSetupScriptError, is_repository_state_refusal, worktree_failure_cause,
};
use kangentic_shared_domain::git::{stored_worktree_choice, task_uses_worktree};
use kangentic_shared_domain::js;
use kangentic_shared_domain::utils::{
    SLUG_LENGTH, compute_auto_branch_name, has_auto_branch_shape, slugify,
};
use kangentic_shared_types::{GitBranchChoice, Task, WorktreeSkipReason};
use tokio::time::{Instant, interval_at};
use tokio_util::sync::CancellationToken;

use crate::create::run_init_script::INIT_SCRIPT_TIMEOUT;
use crate::create::sparse_exclusion::WORKTREE_SPARSE_PATTERNS;
use crate::create::worktree_add::{
    ExpectedHead, WorktreeAdd, check_out_ref, long_paths_command_config, start_commit_of,
    switch_to_new_branch,
};
use crate::error::{ScriptAbortedError, WorktreeError, throw_if_aborted};
use crate::git::git_queue::{GIT_REMOVAL_TIMEOUT, GitLockOptions, GitQueueClearedError};
use crate::git::remote_worktree::{RemoteWorktreeBackend, WorktreeNotOursError};
use crate::removal::worktree_removal::{WorktreeRemovalCaller, WorktreeRemovalOptions};
use crate::state::worktree_porcelain::{parse_worktree_branches, parse_worktree_porcelain};
use crate::worktree_copy::copy_entries::{COPY_LIMITS, CopyEntriesRequest, copy_entries};
use crate::worktree_copy::entry_path::{
    has_glob_magic, is_claude_path, linked_folders_of, normalize_entry,
};
use crate::worktrees::Worktrees;

/// The first git whose `sparse-checkout set` takes `--no-cone`. An older one stores it as a pattern.
const SPARSE_SET_NO_CONE_MIN_GIT_VERSION: &str = "2.35.0";
/// The first git whose `sparse-checkout set` leaves the repository's own settings alone once worktrees may have theirs.
const SPARSE_SET_IN_WORKTREE_MIN_GIT_VERSION: &str = "2.36.0";
const MAX_CHECKOUT_WORKERS: usize = 8;
const INIT_SCRIPT_PROGRESS_HEARTBEAT: Duration = Duration::from_secs(30);

/// Told what a creation does now, in the original's words: `fetching`, `creating-worktree`, `init-script`.
pub type OnProgress<'a> = &'a (dyn Fn(&str) + Send + Sync);

/// The options of `ensureWorktree`, `createWorktree`, `resolveCreationStartPoint` and the setup.
#[derive(Clone, Copy, Default)]
pub struct CreationOptions<'a> {
    /// See [`OnProgress`].
    pub on_progress: Option<OnProgress<'a>>,
    /// Calls it off.
    pub signal: Option<&'a CancellationToken>,
    /// What to cut from when origin cannot be asked. `ensureWorktree` finds its own.
    pub verified_start_point: Option<&'a str>,
    /// Told how the fetch of the base went.
    pub on_fetch_outcome: Option<&'a (dyn Fn(&FetchIfStaleOutcome) + Send + Sync)>,
    /// Told once all that is left touches only the new folder. The project's next job of git may begin then.
    pub on_own_folder: Option<&'a (dyn Fn() + Send + Sync)>,
    /// What the caller has read of the project's refs. Nothing is asked twice then.
    pub refs: Option<&'a RefReader<'a>>,
}

impl CreationOptions<'_> {
    pub(crate) fn progress(&self, phase: &str) {
        if let Some(on_progress) = self.on_progress {
            on_progress(phase);
        }
    }

    pub(crate) fn throw_if_aborted(&self) -> Result<(), WorktreeError> {
        Ok(throw_if_aborted(self.signal)?)
    }
}

/// The settings a creation reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeGitConfig {
    /// `git.worktreesEnabled`
    pub worktrees_enabled: bool,
    /// `git.defaultBaseBranch`
    pub default_base_branch: String,
}

/// `WorktreeCreateResult`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeCreateResult {
    /// Where it is.
    pub worktree_path: String,
    /// The branch it is on.
    pub branch_name: String,
    /// The name of its folder.
    pub worktree_folder: String,
    /// The base it was cut from. `None` when the branch was there before.
    pub base_branch: Option<String>,
    /// The commit it was cut at. `None` when the branch was there before.
    pub fork_point_sha: Option<String>,
}

/// Why no worktree is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorktreeSkip {
    /// The task has one.
    Reused,
    /// The task gets none.
    Because(WorktreeSkipReason),
}

/// `EnsureWorktreeResult`
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnsureWorktreeResult {
    /// One was made.
    Created(WorktreeCreateResult),
    /// None was.
    Skipped(WorktreeSkip),
}

/// `WorktreeSetup`: what a worktree gets once it is made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WorktreeSetup {
    /// `git.copyFiles`
    pub copy_files: Vec<String>,
    /// `git.linkNodeModules`. On when it is missing.
    pub link_node_modules: Option<bool>,
    /// `git.linkFolders`
    pub link_folders: Vec<String>,
    /// `git.initScript`
    pub init_script: Option<String>,
}

/// Where a task starts: a name, and the commit it leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartPoint {
    pub name: String,
    pub commit: String,
}

/// What the repository's own settings say already. A new worktree writes there what is missing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct SharedSettings {
    /// Windows takes long file names.
    has_long_paths: bool,
    /// A worktree may have settings of its own.
    has_own_settings: bool,
}

/// A worktree that is being made.
struct NewTree<'a> {
    task: &'a Task,
    path: &'a str,
    branch_name: &'a str,
    /// The branch was there before, so nothing is cut.
    has_branch: bool,
    workers_config: &'a [String],
}

pub(crate) fn log_create_step(step: &str, started_at: Instant, detail: &str) {
    let elapsed = started_at.elapsed().as_millis();
    tracing::info!("[WORKTREE] create step={step} done in {elapsed}ms{detail}");
}

/// Why a stale folder is in the way, in the words the user reads.
fn stale_worktree_error(
    worktree_path: &str,
    is_unreadable: bool,
    holders: &[WorktreeHolder],
) -> String {
    let detail = if is_unreadable {
        "could not be removed and could not be inspected"
    } else {
        "could not be removed and is not empty"
    };
    let blame = if holders.is_empty() {
        "A process is likely holding files in it. Close anything using this path (an open agent terminal or \
         editor, the Kangentic /preview dev server, or antivirus/search indexing) and retry."
            .to_owned()
    } else {
        let holders: Vec<String> = holders.iter().map(describe_holder).collect();
        format!("Held by {}. Close it and retry.", holders.join(", "))
    };
    format!("Cannot create worktree: a stale directory at {worktree_path} {detail}. {blame}")
}

/// Reads off a failed run what [`WorktreeSetupScriptError`] keeps.
fn script_end_of(error: &GitError) -> ScriptEnd {
    match error {
        GitError::Spawn(failure) => ScriptEnd {
            code: failure.code.clone().map(ErrorCode::Text),
            exit_code: failure.exit_code,
            signal: failure.signal.clone(),
            timed_out: failure.timed_out,
        },
        _ => ScriptEnd::default(),
    }
}

/// `BRANCH_RENAME_ANSWERS`: a refusal that answers, and is no defect.
static BRANCH_RENAME_ANSWERS: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"a branch named '.*' already exists|no branch named '|refname .* not found",
        "i",
    )
});
/// `BRANCH_REMOVE_ANSWERS`
static BRANCH_REMOVE_ANSWERS: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"branch '.*' not found|cannot delete branch '.*' (?:checked out|used by worktree) at\b",
        "i",
    )
});

/// `writeWorktreeBaseBranch(worktreeGit, baseBranch)`: notes the base in the worktree's own settings, or in the
/// repository's when git has none for a worktree.
///
/// # Errors
/// When git takes neither.
pub async fn write_worktree_base_branch(
    worktree_git: &GitClient,
    base_branch: &str,
) -> Result<(), GitError> {
    let own = ["config", "--worktree", "kangentic.baseBranch", base_branch];
    if worktree_git.raw(&own).await.is_err() {
        worktree_git
            .raw(&["config", "kangentic.baseBranch", base_branch])
            .await?;
    }
    Ok(())
}

/// `parallelCheckoutConfig(git)`, on a computer that runs `threads` at once: how many processes write the files,
/// unless the user's git says.
async fn parallel_checkout_config(git: &GitClient, threads: usize) -> Vec<String> {
    // Git fails when it has no such setting.
    let set = git.raw(&["config", "--get", "checkout.workers"]).await;
    if set.is_ok_and(|value| !js::trim(&value).is_empty()) {
        return Vec::new();
    }
    match threads.min(MAX_CHECKOUT_WORKERS) {
        0 | 1 => Vec::new(),
        workers => vec!["-c".to_owned(), format!("checkout.workers={workers}")],
    }
}

fn threads() -> usize {
    std::thread::available_parallelism().map_or(1, usize::from)
}

/// All that a start on this base with this branch asks of the project's refs, for one question to git.
pub(crate) fn revisions_of_start(base_branch: &str, branch_name: &str) -> Vec<String> {
    let mut revisions = vec!["HEAD".to_owned()];
    revisions.extend(revisions_of_base(base_branch));
    revisions.push(branch_name.to_owned());
    revisions.push(format!("refs/heads/{branch_name}^{{commit}}"));
    revisions
}

/// The name a branch of this app's own gets.
pub(crate) fn auto_branch_name(title: &str, task_id: &str) -> String {
    let slug = slugify(title, SLUG_LENGTH);
    let slug = if slug.is_empty() { "task" } else { &slug };
    compute_auto_branch_name(slug, js::first_units(task_id, 8))
}

impl Worktrees {
    /// `new WorktreeManager(projectPath)`
    ///
    /// # Errors
    /// When the project's folder is gone.
    pub async fn manager(&self, project_path: &str) -> Result<WorktreeManager, WorktreeError> {
        let remote = self.remote_worktree_backend_for(project_path);
        Ok(WorktreeManager {
            git: self.git().git_at(project_path).await?,
            worktrees: self.clone(),
            project_path: project_path.to_owned(),
            remote,
        })
    }

    /// `worktreeSkipBeforeBase(task, projectPath, worktreesEnabled)`: why a task gets no new worktree, as far as
    /// that shows before its base is looked for.
    pub async fn worktree_skip_before_base(
        &self,
        task: &Task,
        project_path: &str,
        worktrees_enabled: bool,
    ) -> Option<WorktreeSkip> {
        let because = |reason| Some(WorktreeSkip::Because(reason));
        if let Some(path) = task
            .worktree_path
            .as_deref()
            .filter(|path| !path.is_empty())
            && self.exists(path).await
            && self.git().is_inside_worktree(path).await
        {
            return Some(WorktreeSkip::Reused);
        }
        if !task_uses_worktree(worktrees_enabled, stored_worktree_choice(task.use_worktree)) {
            return because(WorktreeSkipReason::Disabled);
        }
        if !self.git().is_git_repo(project_path).await {
            return because(WorktreeSkipReason::NotARepo);
        }
        if self.git().is_inside_worktree(project_path).await {
            return because(WorktreeSkipReason::NestedWorktree);
        }
        None
    }

    /// `withPathLengthCause(error, worktreePath)`: an error the user can fix says how.
    fn with_path_length_cause(&self, error: GitError, worktree_path: &str) -> WorktreeError {
        let message = error.to_string();
        let message =
            match describe_worktree_path_length_cause(worktree_path, &error, self.platform()) {
                Some(cause) => format!("{message} {cause}"),
                None if is_repository_state_refusal(&message) => message,
                None => return error.into(),
            };
        GitUserStateError::new(message, Some(Arc::new(error))).into()
    }
}

/// `WorktreeManager`: the worktrees of one project.
#[derive(Clone)]
pub struct WorktreeManager {
    pub(crate) worktrees: Worktrees,
    pub(crate) project_path: String,
    pub(crate) git: GitClient,
    /// Set when the project is on another computer.
    pub(crate) remote: Option<Arc<dyn RemoteWorktreeBackend>>,
}

impl WorktreeManager {
    /// `withLock(operation, options)`: see [`Worktrees::with_git_lock`].
    ///
    /// # Errors
    /// With the error of `operation`, or a [`GitQueueClearedError`].
    pub fn with_lock<Answer, Failure, Operation, Work>(
        &self,
        options: GitLockOptions,
        operation: Operation,
    ) -> impl Future<Output = Result<Answer, Failure>> + Send + use<Answer, Failure, Operation, Work>
    where
        Answer: Send + 'static,
        Failure: From<GitQueueClearedError> + Send + 'static,
        Operation: FnOnce() -> Work + Send + 'static,
        Work: Future<Output = Result<Answer, Failure>> + Send + 'static,
    {
        self.worktrees
            .with_git_lock(&self.project_path, options, operation)
    }

    /// Why the task gets no worktree, when it need not wait for the project's git queue to hear that. `None` when
    /// it has to take its turn.
    ///
    /// The original waits behind each worktree that is being made. No job there changes this answer. What the wait
    /// does keep apart is a start and another task's switch of the project's branch, so that one is still waited for.
    pub async fn skip_out_of_turn(
        &self,
        task: &Task,
        worktrees_enabled: bool,
    ) -> Option<WorktreeSkip> {
        if self.remote.is_some() {
            return None;
        }
        let worktrees = &self.worktrees;
        let skip = worktrees
            .worktree_skip_before_base(task, &self.project_path, worktrees_enabled)
            .await
            .filter(|skip| *skip != WorktreeSkip::Reused)?;
        // Asked last, because the answer above takes a moment.
        worktrees
            .queue_leaves_project_folder(&self.project_path)
            .then_some(skip)
    }

    /// `ensureWorktree(task, gitConfig, options)`: makes the task's worktree, or says why none is made.
    ///
    /// # Errors
    /// When no base is there to cut from, or with the error of [`WorktreeManager::create_worktree`].
    pub async fn ensure_worktree(
        &self,
        task: &Task,
        git_config: &WorktreeGitConfig,
        options: CreationOptions<'_>,
    ) -> Result<EnsureWorktreeResult, WorktreeError> {
        if let Some(remote) = &self.remote {
            return remote.ensure_worktree(task, git_config, options).await;
        }
        let skip = self
            .worktrees
            .worktree_skip_before_base(task, &self.project_path, git_config.worktrees_enabled)
            .await;
        if let Some(skip) = skip {
            return Ok(EnsureWorktreeResult::Skipped(skip));
        }
        let default_base = match git_config.default_base_branch.as_str() {
            "" => "main",
            branch => branch,
        };
        let refs = self.worktrees.git().ref_reader(&self.project_path);
        let auto_name = auto_branch_name(&task.title, &task.id);
        let branch_name = task.branch_name.as_deref().unwrap_or(&auto_name);
        let base = task.base_branch.as_deref().map(js::trim);
        let base = base.filter(|base| !base.is_empty()).unwrap_or(default_base);
        let everything = revisions_of_start(base, branch_name);
        let (workers_config, resolution) =
            tokio::join!(parallel_checkout_config(&self.git, threads()), async {
                refs.read_ahead(everything).await;
                refs.resolve_worktree_base(
                    task.base_branch.as_deref(),
                    default_base,
                    options.signal,
                )
                .await
            });
        let (base_branch, start_point) = match resolution? {
            WorktreeBaseResolution::NoCommits => {
                let skip = WorktreeSkip::Because(WorktreeSkipReason::NoCommits);
                return Ok(EnsureWorktreeResult::Skipped(skip));
            }
            WorktreeBaseResolution::Unresolvable(failure) => {
                return Err(
                    GitUserStateError::new(describe_unresolvable_base(&failure), None).into(),
                );
            }
            WorktreeBaseResolution::Resolved {
                base_branch,
                start_point,
            } => (base_branch, start_point),
        };
        let options = CreationOptions {
            verified_start_point: Some(&start_point),
            refs: Some(&refs),
            ..options
        };
        let created = self
            .create_from(
                task,
                &base_branch,
                branch_name,
                Some(workers_config),
                options,
            )
            .await?;
        Ok(EnsureWorktreeResult::Created(created))
    }

    /// `createWorktree(task, baseBranch, customBranchName, options)`. It copies and links nothing, and runs no
    /// script: that is [`WorktreeManager::set_up_worktree`].
    ///
    /// # Errors
    /// When something is in the way, or git refuses, or it is called off.
    pub async fn create_worktree(
        &self,
        task: &Task,
        base_branch: &str,
        custom_branch_name: Option<&str>,
        options: CreationOptions<'_>,
    ) -> Result<WorktreeCreateResult, WorktreeError> {
        let refs = self.worktrees.git().ref_reader(&self.project_path);
        let options = CreationOptions {
            refs: Some(options.refs.unwrap_or(&refs)),
            ..options
        };
        let auto_name = auto_branch_name(&task.title, &task.id);
        let branch_name = custom_branch_name.unwrap_or(&auto_name);
        self.create_from(task, base_branch, branch_name, None, options)
            .await
    }

    /// `workers_config` is what [`parallel_checkout_config`] said, when the caller asked it before.
    async fn create_from(
        &self,
        task: &Task,
        base_branch: &str,
        branch_name: &str,
        workers_config: Option<Vec<String>>,
        options: CreationOptions<'_>,
    ) -> Result<WorktreeCreateResult, WorktreeError> {
        let own_refs = self.worktrees.git().ref_reader(&self.project_path);
        let refs = options.refs.unwrap_or(&own_refs);
        let platform = self.worktrees.platform();
        let number = task.display_id.get();
        if number.fract() != 0.0 || number <= 0.0 {
            return Err(WorktreeError::plain(format!(
                "Cannot create worktree for task {}: display_id is {}, which is not a positive integer.",
                task.id, task.display_id
            )));
        }
        let folder_name = task_worktree_folder_for(task);
        let worktrees_folder = worktrees_root_for(&self.project_path, platform);
        let worktree_path = task_worktree_path_for(task, &self.project_path, platform);

        let folder = worktrees_folder.clone();
        let made = self
            .worktrees
            .on_disk(move |disk| disk.mkdir_all(&folder))
            .await;
        if let Err(error) = made {
            tracing::error!(
                "[WORKTREE] Failed to create worktrees directory: {worktrees_folder} {error}"
            );
            let message =
                format!("Cannot create worktrees directory at {worktrees_folder}: {error}");
            return Err(WorktreeError::caused_by(message, error.into()));
        }

        options.progress("fetching");
        let workers_config = async {
            match workers_config {
                Some(config) => config,
                None => parallel_checkout_config(&self.git, threads()).await,
            }
        };
        let from_base = CreationOptions {
            refs: Some(refs),
            ..options
        };
        let known_start = async {
            refs.read_ahead(revisions_of_start(base_branch, branch_name))
                .await;
            if refs.id_of(branch_name).await.is_some() {
                return None;
            }
            self.start_point_before_fetch(base_branch, refs).await
        };
        let (workers_config, known_start) = tokio::join!(workers_config, known_start);
        let mut tree = NewTree {
            task,
            path: &worktree_path,
            branch_name,
            has_branch: false,
            workers_config: &workers_config,
        };
        if let Some(known) = known_start {
            let start_point = self.make_beside_the_fetch(&tree, &known, base_branch, from_base);
            let (start_point, shared) = start_point.await?;
            tracing::info!(
                "[WORKTREE] Created worktree (new branch): {branch_name} from {start_point}"
            );
            self.configure_new_worktree(&worktree_path, base_branch, shared, options)
                .await?;
            // Not beside the settings: git once gave no commit while they were written, on Windows.
            let fork_point_sha = self.branch_tip(branch_name).await;
            return Ok(WorktreeCreateResult {
                branch_name: branch_name.to_owned(),
                worktree_path,
                worktree_folder: folder_name,
                base_branch: Some(base_branch.to_owned()),
                fork_point_sha,
            });
        }
        let start_point = self
            .resolve_creation_start_point(base_branch, from_base)
            .await?;
        options.progress("creating-worktree");
        options.throw_if_aborted()?;

        refs.read_ahead(revisions_of_start(base_branch, branch_name))
            .await;
        let has_branch = refs.id_of(branch_name).await.is_some();
        tree.has_branch = has_branch;
        // A branch an attempt before left behind, with nothing on it yet, is as good as a new one.
        let is_at_start_point =
            has_branch && branch_name == auto_branch_name(&task.title, &task.id) && {
                let tip = refs.peel(&format!("refs/heads/{branch_name}")).await;
                tip.is_some() && refs.peel(&start_point).await == tip
            };
        let shared = self.make_tree(&tree, &start_point, options).await?;
        if has_branch {
            tracing::info!("[WORKTREE] Created worktree (existing branch): {branch_name}");
        } else {
            tracing::info!(
                "[WORKTREE] Created worktree (new branch): {branch_name} from {start_point}"
            );
        }
        let is_cut_here = !has_branch || is_at_start_point;
        self.configure_new_worktree(&worktree_path, base_branch, shared, options)
            .await?;
        let fork_point_sha = if is_cut_here {
            self.branch_tip(branch_name).await
        } else {
            None
        };
        Ok(WorktreeCreateResult {
            branch_name: branch_name.to_owned(),
            worktree_path,
            worktree_folder: folder_name,
            base_branch: is_cut_here.then(|| base_branch.to_owned()),
            fork_point_sha,
        })
    }

    /// Clears the folder and checks the worktree out in it. What the repository's settings said meanwhile.
    async fn make_tree(
        &self,
        tree: &NewTree<'_>,
        start_point: &str,
        options: CreationOptions<'_>,
    ) -> Result<SharedSettings, WorktreeError> {
        let NewTree { task, path, .. } = *tree;
        options.throw_if_aborted()?;
        let reuses_empty_folder = if self.worktrees.exists(path).await {
            self.clear_the_way(task, path, options).await?
        } else {
            if task
                .worktree_path
                .as_ref()
                .is_some_and(|path| !path.is_empty())
            {
                // Git still knows the worktree whose folder is gone, and would refuse the path.
                if let Err(error) = self.git.raw(&["worktree", "prune"]).await {
                    tracing::warn!("[WORKTREE] prune before recreating {path} failed: {error}");
                }
                options.throw_if_aborted()?;
            }
            false
        };

        let started_at = Instant::now();
        let add = |has_branch| {
            self.add_tree(
                tree,
                start_point,
                has_branch,
                reuses_empty_folder,
                options.signal,
            )
        };
        let (mut added, shared) = tokio::join!(add(tree.has_branch), self.shared_settings());
        if let Err(error) = &added
            && self.clear_stale_registration(error, path, options).await?
        {
            // `worktree add -b` makes the branch before it looks at the path, so the refused one left it behind.
            let has_branch = tree.has_branch || self.local_branch_exists(tree.branch_name).await;
            added = add(has_branch).await;
        }
        added.map_err(|error| self.worktrees.with_path_length_cause(error, path))?;
        log_create_step("worktree-add", started_at, "");
        Ok(shared)
    }

    /// One `git worktree add`, on a branch that is there or on a new one.
    async fn add_tree(
        &self,
        tree: &NewTree<'_>,
        start_point: &str,
        has_branch: bool,
        reuses_empty_folder: bool,
        signal: Option<&CancellationToken>,
    ) -> Result<(), GitError> {
        let mut args = long_paths_command_config(self.worktrees.platform());
        args.extend_from_slice(tree.workers_config);
        args.extend(["worktree", "add"].map(str::to_owned));
        if reuses_empty_folder {
            args.push("--force".to_owned());
        }
        let target = if has_branch {
            vec![tree.path, tree.branch_name]
        } else {
            vec!["-b", tree.branch_name, tree.path, start_point]
        };
        args.extend(target.into_iter().map(str::to_owned));
        let add = WorktreeAdd {
            worktree_path: tree.path,
            args: &args,
            expected: ExpectedHead::Branch(tree.branch_name.to_owned()),
            reuses_empty_folder,
            signal,
        };
        self.worktrees.add_worktree(&self.git, add).await
    }

    /// `clearStaleRegistration(addError, worktreePath, signal)`: prunes after git refused a path that it still knows as the
    /// worktree of a folder that is gone. True when the caller should add again. Never with `--force`: a branch that is
    /// checked out elsewhere and a worktree that somebody locked stay refused.
    async fn clear_stale_registration(
        &self,
        refusal: &GitError,
        worktree_path: &str,
        options: CreationOptions<'_>,
    ) -> Result<bool, WorktreeError> {
        if worktree_failure_cause(refusal) != WorktreeFailureCause::PathRegistered
            || self.worktrees.exists(worktree_path).await
        {
            return Ok(false);
        }
        options.throw_if_aborted()?;
        if let Err(error) = self.git.raw(&["worktree", "prune"]).await {
            tracing::warn!(
                "[WORKTREE] prune of the stale registration at {worktree_path} failed: {error}"
            );
            return Ok(false);
        }
        options.throw_if_aborted()?;
        tracing::info!(
            "[WORKTREE] Cleared a stale registration at {worktree_path}; adding it again"
        );
        Ok(true)
    }

    /// Where a task starts as far as this computer knows, when origin still has to be asked. `None` when nothing
    /// is won by going ahead: the base is no branch, or it was fetched just now.
    pub(crate) async fn start_point_before_fetch(
        &self,
        base_branch: &str,
        refs: &RefReader<'_>,
    ) -> Option<StartPoint> {
        if self
            .worktrees
            .git()
            .has_fetched_lately(&self.project_path, base_branch)
        {
            return None;
        }
        let BaseRef::Branch {
            local_sha,
            remote_sha,
            ..
        } = refs.classify_base_ref(base_branch).await
        else {
            return None;
        };
        let known = KnownTips {
            local_sha: Some(local_sha),
            remote_sha: Some(remote_sha),
        };
        let name = refs
            .preferred_branch_start_point(base_branch, known)
            .await?;
        let commit = refs.peel(&name).await?;
        Some(StartPoint { name, commit })
    }

    /// Makes the worktree where the base is now, while origin is asked, and moves it when that brings another
    /// start. 0.74.0 does the one after the other. No script and no agent has seen the folder yet, so a task
    /// starts at the same commit as there. Gives the start, and what [`WorktreeManager::make_tree`] does.
    async fn make_beside_the_fetch(
        &self,
        tree: &NewTree<'_>,
        known: &StartPoint,
        base_branch: &str,
        options: CreationOptions<'_>,
    ) -> Result<(String, SharedSettings), WorktreeError> {
        options.progress("creating-worktree");
        let (made, start_point) = tokio::join!(
            self.make_tree(tree, &known.name, options),
            self.resolve_creation_start_point(base_branch, options)
        );
        let own_refs = self.worktrees.git().ref_reader(&self.project_path);
        let refs = options.refs.unwrap_or(&own_refs);
        let (path, branch_name) = (tree.path, tree.branch_name);
        // The next start goes on with a branch that is there. So none may stay behind at the older commit.
        let start_point = match start_point {
            Ok(start_point) => start_point,
            Err(called_off) => {
                if let Err(error) = self.clear_the_way(tree.task, path, options).await
                    && !error.is_abort()
                {
                    tracing::warn!(
                        "[WORKTREE] could not clear {path} after its start was called off: {error}"
                    );
                }
                // A folder that could not go still has the branch checked out, and git would keep it.
                self.take_off_branch(path, branch_name).await;
                self.remove_branch(branch_name).await;
                return Err(called_off);
            }
        };
        let shared = match made {
            Ok(shared) => shared,
            Err(error) => {
                self.point_branch_at(branch_name, &start_point, refs).await;
                return Err(error);
            }
        };
        let moving = self.move_to_start(
            path,
            branch_name,
            known,
            &start_point,
            refs,
            tree.workers_config,
        );
        if let Err(error) = moving.await {
            // Never on the older commit. So it is made again, in the way of 0.74.0.
            tracing::warn!("[WORKTREE] could not move {path} to {start_point}: {error}");
            // First of all, because the folder may be in use, or the start called off before it is made again.
            self.point_branch_at(branch_name, &start_point, refs).await;
            self.clear_the_way(tree.task, path, options).await?;
            self.remove_branch(branch_name).await;
            self.make_tree(tree, &start_point, options).await?;
        }
        Ok((start_point, shared))
    }

    /// Sets a task's new branch to the start that the fetch gave, whatever is in its folder. A failure is only logged.
    async fn point_branch_at(&self, branch_name: &str, start_point: &str, refs: &RefReader<'_>) {
        if self.branch_tip(branch_name).await.is_none() {
            return;
        }
        let Some(commit) = refs.peel(start_point).await else {
            return;
        };
        let branch = format!("refs/heads/{branch_name}");
        if let Err(error) = self.git.raw(&["update-ref", &branch, &commit]).await {
            tracing::warn!("[WORKTREE] could not move {branch_name} to {start_point}: {error}");
        }
    }

    /// Takes a worktree off this branch, so that git can delete the branch. A folder that is on another one stays as it
    /// is. In a folder without a `.git`, git would answer for the project's own checkout.
    async fn take_off_branch(&self, worktree_path: &str, branch_name: &str) {
        let git_file = self.worktrees.platform().join(&[worktree_path, ".git"]);
        if !self.worktrees.exists(&git_file).await {
            return;
        }
        let current = self
            .worktrees
            .raw(worktree_path, &["branch", "--show-current"])
            .await;
        if current.is_ok_and(|current| js::trim(&current) == branch_name)
            && let Err(error) = self
                .worktrees
                .raw(worktree_path, &["switch", "--detach"])
                .await
        {
            tracing::warn!("[WORKTREE] could not take {worktree_path} off {branch_name}: {error}");
        }
    }

    /// Makes a spare of a worktree again that was on this new branch: it is on no branch, and the branch is gone.
    ///
    /// # Errors
    /// When git refuses one of the two.
    pub(crate) async fn undo_new_branch(
        &self,
        worktree_path: &str,
        branch_name: &str,
    ) -> Result<(), WorktreeError> {
        self.worktrees
            .raw(worktree_path, &["switch", "--detach"])
            .await?;
        self.git.raw(&["branch", "-D", branch_name]).await?;
        Ok(())
    }

    /// Moves a task's new branch, which was cut at `known`, to the start that the fetch gave. What a hook or
    /// a script changed in the folder stays, and git refuses when that is in the way.
    ///
    /// # Errors
    /// When git refuses.
    pub(crate) async fn move_to_start(
        &self,
        worktree_path: &str,
        branch_name: &str,
        known: &StartPoint,
        start_point: &str,
        refs: &RefReader<'_>,
        workers_config: &[String],
    ) -> Result<(), WorktreeError> {
        let commit = refs.peel(start_point).await;
        if start_point == known.name && commit.as_ref() == Some(&known.commit) {
            return Ok(());
        }
        let started_at = Instant::now();
        let git = self.worktrees.git().git_at(worktree_path).await?;
        let mut args = long_paths_command_config(self.worktrees.platform());
        args.extend_from_slice(workers_config);
        args.extend(["switch", "-C", branch_name, start_point].map(str::to_owned));
        switch_to_new_branch(&git, worktree_path, &args, branch_name, commit.as_deref()).await?;
        // Git notes origin's branch as the one to pull from, and only for a start on origin.
        if known.name.starts_with("origin/") && !start_point.starts_with("origin/") {
            // Without one there is nothing to take back. When git fails, a pull there takes origin's branch, and the
            // worktree is made all the same.
            let _ = git.raw(&["branch", "--unset-upstream", branch_name]).await;
        }
        log_create_step(
            "move-to-fetched",
            started_at,
            &format!(" (to {start_point})"),
        );
        Ok(())
    }

    /// Removes the task's own leftover at the path. Whether an empty folder is left, which git can use.
    async fn clear_the_way(
        &self,
        task: &Task,
        worktree_path: &str,
        options: CreationOptions<'_>,
    ) -> Result<bool, WorktreeError> {
        let platform = self.worktrees.platform();
        if self
            .worktrees
            .is_marked_for_another_task(worktree_path, &task.id)
            .await
        {
            return Err(WorktreeNotOursError::new(format!(
                "Worktree folder {} is marked as another task's, or its mark could not be read, so it was left \
                 alone and this task has no worktree.",
                platform.basename(worktree_path)
            ))
            .into());
        }
        let started_at = Instant::now();
        let removal = WorktreeRemovalOptions {
            own_creation: true,
            caller: Some(WorktreeRemovalCaller::CreateClear),
            ..WorktreeRemovalOptions::default()
        };
        let outcome = self
            .remove_worktree_internal(worktree_path, &removal)
            .await?;
        let mut is_empty_folder_left = false;
        if !outcome.removed {
            let path = worktree_path.to_owned();
            let left = self
                .worktrees
                .on_disk(move |disk| disk.readdir(&path, platform))
                .await;
            let stale = |is_unreadable| {
                stale_worktree_error(worktree_path, is_unreadable, &outcome.holders)
            };
            match left {
                Ok(names) if names.is_empty() => is_empty_folder_left = true,
                Ok(_) => return Err(StaleWorktreeDirectoryError::new(stale(false), None).into()),
                Err(error) => {
                    tracing::warn!(
                        "[WorktreeManager] Could not inspect stale worktree dir: {worktree_path} (code={} \
                         errno={} syscall={}): {error}",
                        error.code(),
                        error.errno,
                        error.syscall
                    );
                    return Err(StaleWorktreeDirectoryError::new(
                        stale(true),
                        Some(Arc::new(error)),
                    )
                    .into());
                }
            }
        }
        log_create_step(
            "stale-dir",
            started_at,
            &format!(" (reuseHusk={is_empty_folder_left})"),
        );
        options.throw_if_aborted()?;
        Ok(is_empty_folder_left)
    }

    /// `resolveCreationStartPoint(baseBranch, options)`: what to cut a worktree from, after a fetch of it.
    ///
    /// # Errors
    /// When it is called off.
    pub async fn resolve_creation_start_point(
        &self,
        base_branch: &str,
        options: CreationOptions<'_>,
    ) -> Result<String, WorktreeError> {
        let started_at = Instant::now();
        let git = self.worktrees.git();
        let own_refs = git.ref_reader(&self.project_path);
        let refs = options.refs.unwrap_or(&own_refs);
        let base = refs.classify_base_ref(base_branch).await;
        if let Some(start_point) = base.fixed_start_point() {
            let kind = if matches!(base, BaseRef::Tag { .. }) {
                "tag"
            } else {
                "commit"
            };
            log_create_step("fetch", started_at, &format!(" (skipped: {kind} base)"));
            options.throw_if_aborted()?;
            return Ok(start_point.to_owned());
        }
        let fetch = FetchOptions {
            signal: options.signal.cloned(),
            ..FetchOptions::default()
        };
        let fetched = git
            .fetch_if_stale(&self.project_path, base_branch, fetch)
            .await;
        if let Some(on_fetch_outcome) = options.on_fetch_outcome {
            on_fetch_outcome(&fetched.outcome);
        }
        // The one that was just now can have ended after the refs were read.
        if fetched.outcome != FetchIfStaleOutcome::Throttled || refs.is_older_than_a_fetch() {
            refs.forget();
        }
        let fetched = fetched.start_point;
        // A repository can be told to fetch other branches only. Then origin's stays as it was, or missing.
        let has_landed =
            fetched == format!("origin/{base_branch}") && refs.peel(&fetched).await.is_some();
        let start_point = if has_landed {
            let local_sha = match base {
                BaseRef::Branch { local_sha, .. } => local_sha,
                _ => None,
            };
            let known = KnownTips {
                local_sha: Some(local_sha),
                ..KnownTips::default()
            };
            let preferred = refs.preferred_branch_start_point(base_branch, known);
            preferred.await.unwrap_or(fetched)
        } else {
            options.verified_start_point.map_or(fetched, str::to_owned)
        };
        log_create_step("fetch", started_at, "");
        options.throw_if_aborted()?;
        Ok(start_point)
    }

    /// Asked beside the checkout, so nothing waits for it.
    async fn shared_settings(&self) -> SharedSettings {
        let names = r"^(core\.longpaths|extensions\.worktreeconfig)$";
        let asked = ["config", "--local", "--type=bool", "--get-regexp", names];
        // Git fails when it has neither.
        let said = self.git.raw(&asked).await.unwrap_or_default();
        // The last one counts, as for git.
        let is_on = |name: &str| {
            let mut values = said
                .lines()
                .filter_map(|line| line.trim_end().split_once(' '));
            values
                .rfind(|(key, _)| *key == name)
                .is_some_and(|(_, value)| value == "true")
        };
        SharedSettings {
            has_long_paths: is_on("core.longpaths"),
            has_own_settings: is_on("extensions.worktreeconfig"),
        }
    }

    /// `configureNewWorktree(worktreePath, baseBranch)`
    async fn configure_new_worktree(
        &self,
        worktree_path: &str,
        base_branch: &str,
        shared: SharedSettings,
        options: CreationOptions<'_>,
    ) -> Result<(), WorktreeError> {
        let started_at = Instant::now();
        let git = self.worktrees.git().git_at(worktree_path).await?;
        if self.worktrees.platform().is_windows() && !shared.has_long_paths {
            // The worktree works without it, except for long file names.
            let _ = git.raw(&["config", "core.longpaths", "true"]).await;
        }
        let version = self.worktrees.git().get_installed_git_version().await;
        let is_new_enough = version.as_deref().is_some_and(|version| {
            is_version_at_least(version, SPARSE_SET_IN_WORKTREE_MIN_GIT_VERSION)
        });
        // Two that write the repository's settings at once would refuse each other. All after this is in the
        // worktree's own, as long as git takes them. 0.74.0 keeps the others waiting to the end.
        if shared.has_own_settings
            && is_new_enough
            && let Some(on_own_folder) = options.on_own_folder
        {
            on_own_folder();
        }
        if let Err(error) = exclude_commands(&git, version.as_deref()).await {
            tracing::warn!(
                "[WORKTREE] Sparse-checkout not available (worktrees need git 2.26+), skipping: {error}"
            );
        }
        self.note_base_branch(&git, base_branch).await;
        log_create_step("configure", started_at, "");
        Ok(())
    }

    /// [`write_worktree_base_branch`], whose failure ends nothing.
    async fn note_base_branch(&self, git: &GitClient, base_branch: &str) {
        if let Err(error) = write_worktree_base_branch(git, base_branch).await {
            self.worktrees
                .report(&error.into(), "base_branch_write", ReportLevel::Error);
        }
    }

    /// `createSpareCheckout(folderName, baseBranch, options)`: a worktree on no branch, for a task to come.
    ///
    /// # Errors
    /// When the folder is there, or git refuses, or it is called off.
    pub async fn create_spare_checkout(
        &self,
        folder_name: &str,
        base_branch: &str,
        options: CreationOptions<'_>,
    ) -> Result<String, WorktreeError> {
        let platform = self.worktrees.platform();
        let worktrees_folder = worktrees_root_for(&self.project_path, platform);
        let worktree_path = platform.join(&[&worktrees_folder, folder_name]);
        if self.worktrees.exists(&worktree_path).await {
            return Err(WorktreeError::plain(format!(
                "Cannot build a spare worktree at {worktree_path}: the folder already exists."
            )));
        }
        self.worktrees
            .on_disk(move |disk| disk.mkdir_all(&worktrees_folder))
            .await?;
        let (workers_config, start_point) = tokio::join!(
            parallel_checkout_config(&self.git, threads()),
            self.resolve_creation_start_point(base_branch, options)
        );
        let start_point = start_point?;
        let start_commit = start_commit_of(&self.git, &start_point).await;
        let mut args = long_paths_command_config(platform);
        args.extend(workers_config);
        let command = ["worktree", "add", "--detach", &worktree_path, &start_point];
        args.extend(command.map(str::to_owned));
        let started_at = Instant::now();
        let add = WorktreeAdd {
            worktree_path: &worktree_path,
            args: &args,
            expected: ExpectedHead::DetachedAt(start_commit),
            reuses_empty_folder: false,
            signal: options.signal,
        };
        let adding = self.worktrees.add_worktree(&self.git, add);
        let (added, shared) = tokio::join!(adding, self.shared_settings());
        added.map_err(|error| self.worktrees.with_path_length_cause(error, &worktree_path))?;
        log_create_step(
            "worktree-add",
            started_at,
            &format!(" (spare, detached at {start_point})"),
        );
        self.configure_new_worktree(&worktree_path, base_branch, shared, options)
            .await?;
        Ok(worktree_path)
    }

    /// `localBranchExists(branchName)`
    pub async fn local_branch_exists(&self, branch_name: &str) -> bool {
        self.branch_tip(branch_name).await.is_some()
    }

    /// `parallelCheckoutConfig(spareGit)`. A spare can have settings of its own. One whose folder is gone gets none
    /// here, and its switch says so.
    pub(crate) async fn workers_config_at(&self, spare_path: &str) -> Vec<String> {
        match self.worktrees.git().git_at(spare_path).await {
            Ok(git) => parallel_checkout_config(&git, threads()).await,
            Err(_) => Vec::new(),
        }
    }

    /// `switchSpareToNewBranch(sparePath, branchName, startPoint, baseBranch)`: puts a spare on a task's branch.
    /// `refs` and `workers_config` are what the claim has read already.
    ///
    /// # Errors
    /// When git refuses.
    pub(crate) async fn switch_spare_to_new_branch(
        &self,
        spare_path: &str,
        branch_name: &str,
        start_point: &str,
        refs: &RefReader<'_>,
        workers_config: &[String],
    ) -> Result<(), WorktreeError> {
        let git = self.worktrees.git().git_at(spare_path).await?;
        let start_commit = refs.peel(start_point).await;
        let mut args = long_paths_command_config(self.worktrees.platform());
        args.extend_from_slice(workers_config);
        args.extend(["switch", branch_name].map(str::to_owned));
        let started_at = Instant::now();
        // The branch first, as `git worktree add -b` does. `git switch -c` reads the start twice, for the files and
        // then for the branch, so a fetch in between would leave the branch at a newer commit than the files.
        git.raw(&["branch", branch_name, start_point]).await?;
        switch_to_new_branch(
            &git,
            spare_path,
            &args,
            branch_name,
            start_commit.as_deref(),
        )
        .await?;
        log_create_step(
            "switch",
            started_at,
            &format!(" (spare, {branch_name} at {start_point})"),
        );
        Ok(())
    }

    /// Notes the base of a spare that has its task's branch now. The commit the branch is at.
    ///
    /// # Errors
    /// When the folder is gone.
    pub(crate) async fn finish_spare(
        &self,
        spare_path: &str,
        branch_name: &str,
        base_branch: &str,
    ) -> Result<Option<String>, WorktreeError> {
        let git = self.worktrees.git().git_at(spare_path).await?;
        self.note_base_branch(&git, base_branch).await;
        Ok(self.branch_tip(branch_name).await)
    }

    async fn commit_of(&self, reference: &str) -> Option<String> {
        let revision = format!("{reference}^{{commit}}");
        let commit = self
            .git
            .raw(&["rev-parse", "--verify", &revision])
            .await
            .ok()?;
        let commit = js::trim(&commit);
        (!commit.is_empty()).then(|| commit.to_owned())
    }

    /// `branchTip(branchName)`
    async fn branch_tip(&self, branch_name: &str) -> Option<String> {
        self.commit_of(&format!("refs/heads/{branch_name}")).await
    }

    /// `setUpWorktree(worktreePath, setup, options)`
    ///
    /// # Errors
    /// See [`WorktreeManager::prepare_worktree_files`] and [`WorktreeManager::run_worktree_init_script`].
    pub async fn set_up_worktree(
        &self,
        worktree_path: &str,
        setup: &WorktreeSetup,
        options: CreationOptions<'_>,
    ) -> Result<(), WorktreeError> {
        self.prepare_worktree_files(worktree_path, setup, options.signal)
            .await?;
        self.run_worktree_init_script(worktree_path, setup.init_script.as_deref(), options)
            .await
    }

    /// `prepareWorktreeFiles(worktreePath, setup, options)`: copies, then links.
    ///
    /// # Errors
    /// When a copy fails, or it is called off.
    pub async fn prepare_worktree_files(
        &self,
        worktree_path: &str,
        setup: &WorktreeSetup,
        signal: Option<&CancellationToken>,
    ) -> Result<(), WorktreeError> {
        if self.remote.is_some() {
            return Ok(());
        }
        self.copy_worktree_files(worktree_path, setup, signal)
            .await?;
        if setup.link_node_modules.unwrap_or(true) {
            let started_at = Instant::now();
            self.worktrees
                .link_node_modules(worktree_path, &self.project_path)
                .await;
            log_create_step("link-node-modules", started_at, "");
        }
        self.link_folders(worktree_path, &setup.link_folders).await;
        Ok(throw_if_aborted(signal)?)
    }

    /// `linkFolders(worktreePath, setup)`
    pub async fn link_folders(&self, worktree_path: &str, link_folders: &[String]) {
        if link_folders.is_empty() {
            return;
        }
        let started_at = Instant::now();
        self.worktrees
            .link_worktree_folders(worktree_path, &self.project_path, link_folders)
            .await;
        log_create_step("link-folders", started_at, "");
    }

    /// `copyWorktreeFiles(worktreePath, setup, options)`
    ///
    /// # Errors
    /// When a copy fails, or it is called off.
    pub async fn copy_worktree_files(
        &self,
        worktree_path: &str,
        setup: &WorktreeSetup,
        signal: Option<&CancellationToken>,
    ) -> Result<(), WorktreeError> {
        throw_if_aborted(signal)?;
        let started_at = Instant::now();
        let request = CopyEntriesRequest {
            project_path: self.project_path.clone(),
            worktree_path: worktree_path.to_owned(),
            entries: setup.copy_files.clone(),
            linked_folders: linked_folders_of(setup.link_node_modules, Some(&setup.link_folders)),
        };
        let copied = if self.needs_copy_worker(&setup.copy_files).await {
            self.worktrees
                .parts()
                .copy_client
                .copy(request, signal)
                .await?
        } else {
            let platform = self.worktrees.platform();
            let signal = signal.cloned();
            self.worktrees
                .on_disk(move |disk| {
                    let check = || Ok(throw_if_aborted(signal.as_ref())?);
                    copy_entries(disk, platform, &request, COPY_LIMITS, &check)
                })
                .await?
        };
        let counts = format!(
            " (files={} unchanged={} skippedLinks={})",
            copied.copied, copied.unchanged, copied.skipped_links
        );
        log_create_step("copy-files", started_at, &counts);
        Ok(throw_if_aborted(signal)?)
    }

    /// `needsCopyWorker(entries)`: a list of plain files is copied here.
    async fn needs_copy_worker(&self, entries: &[String]) -> bool {
        let platform = self.worktrees.platform();
        let files: Vec<(String, bool)> = entries
            .iter()
            .filter_map(|entry| normalize_entry(entry))
            .filter(|file| !is_claude_path(file))
            .map(|file| {
                (
                    platform.join(&[&self.project_path, &file]),
                    has_glob_magic(&file),
                )
            })
            .collect();
        self.worktrees
            .on_disk(move |disk| {
                files.iter().any(|(path, has_pattern)| {
                    disk.stat_path(path).map_or(*has_pattern, |stat| {
                        stat.kind == kangentic_agent_common::files::EntryKind::Directory
                    })
                })
            })
            .await
    }

    /// `runWorktreeInitScript(worktreePath, setup, options)`: the project's Post-Worktree Script.
    ///
    /// # Errors
    /// When the script fails, or it is called off.
    pub async fn run_worktree_init_script(
        &self,
        worktree_path: &str,
        init_script: Option<&str>,
        options: CreationOptions<'_>,
    ) -> Result<(), WorktreeError> {
        options.throw_if_aborted()?;
        let script = js::trim(init_script.unwrap_or_default());
        if self.remote.is_some() || script.is_empty() {
            return Ok(());
        }
        options.progress("init-script");
        let started_at = Instant::now();
        tracing::info!("[INIT-SCRIPT] Running post-worktree script in {worktree_path}: {script}");
        let is_aborted = || options.signal.is_some_and(CancellationToken::is_cancelled);
        let mut run = pin!(self.worktrees.run_init_script(
            script,
            worktree_path,
            INIT_SCRIPT_TIMEOUT,
            options.signal.cloned()
        ));
        let period = INIT_SCRIPT_PROGRESS_HEARTBEAT;
        let mut heartbeat = interval_at(started_at + period, period);
        let outcome = loop {
            tokio::select! {
                biased;
                outcome = &mut run => break outcome,
                // It may be called off while this waits.
                _ = heartbeat.tick() => if !is_aborted() {
                    options.progress("init-script");
                },
            }
        };
        let elapsed = started_at.elapsed().as_millis();
        let error = match outcome {
            Ok(output) => {
                for (name, text) in [("stdout", &output.stdout), ("stderr", &output.stderr)] {
                    let text = js::trim(text);
                    if !text.is_empty() {
                        tracing::info!("[INIT-SCRIPT] {name}:\n{text}");
                    }
                }
                tracing::info!("[INIT-SCRIPT] Post-worktree script completed in {elapsed}ms");
                log_create_step("init-script", started_at, "");
                return Ok(());
            }
            Err(error) => error,
        };
        if is_aborted() {
            tracing::info!(
                "[INIT-SCRIPT] Post-worktree script stopped in {worktree_path} after {elapsed}ms: creation was \
                 aborted"
            );
            return Err(ScriptAbortedError.into());
        }
        tracing::error!(
            "[INIT-SCRIPT] Post-worktree script failed in {worktree_path} after {elapsed}ms: {error}"
        );
        let end = script_end_of(&error);
        match self.worktrees.with_path_length_cause(error, worktree_path) {
            WorktreeError::Git(error) => {
                let message = error.to_string();
                let failure = WorktreeSetupScriptError::new(message, end, Some(Arc::new(error)));
                Err(Box::new(failure).into())
            }
            failure => Err(failure),
        }
    }

    /// `renameBranch(taskId, oldBranchName, newTitle)`: the new name, or `None` when it keeps the old.
    pub async fn rename_branch(
        &self,
        task_id: &str,
        old_name: &str,
        new_title: &str,
    ) -> Option<String> {
        let new_name = auto_branch_name(new_title, task_id);
        if new_name == old_name {
            return None;
        }
        let Err(error) = self.git.raw(&["branch", "-m", old_name, &new_name]).await else {
            return Some(new_name);
        };
        tracing::error!("[WORKTREE] Branch rename failed: {error}");
        if !BRANCH_RENAME_ANSWERS.is_match(&error.to_string()) {
            self.worktrees
                .report(&error.into(), "branch_rename", ReportLevel::Error);
        }
        None
    }

    async fn run_git(&self, args: &[&str]) -> Result<String, GitError> {
        let options = GitSpawnOptions::within(GIT_REMOVAL_TIMEOUT);
        let git = self.worktrees.git();
        let output = git
            .run_git_with_timeout(&self.project_path, args, options)
            .await?;
        Ok(output.stdout)
    }

    /// `removeBranch(branchName)`. Where nobody has accepted the Xcode license git runs nothing, and nobody reports that.
    pub async fn remove_branch(&self, branch_name: &str) {
        if let Err(error) = self.run_git(&["branch", "-D", branch_name]).await
            && !is_xcode_license_refusal(&error)
            && !BRANCH_REMOVE_ANSWERS.is_match(&error.to_string())
        {
            self.worktrees
                .report(&error.into(), "branch_remove", ReportLevel::Error);
        }
    }

    /// `removeBranchIfNothingLost(branchName)`: whether nothing but this branch would have lost a commit, and so
    /// it was removed.
    pub async fn remove_branch_if_nothing_lost(&self, branch_name: &str) -> bool {
        let reference = format!("refs/heads/{branch_name}");
        let excluded = format!("--exclude={branch_name}");
        let counted = self
            .run_git(&[
                "rev-list",
                "--count",
                &reference,
                "--not",
                &excluded,
                "--branches",
                "--tags",
                "--remotes",
            ])
            .await;
        // A count that failed proves nothing, so the branch stays.
        if !counted.is_ok_and(|count| js::trim(&count) == "0") {
            return false;
        }
        self.remove_branch(branch_name).await;
        true
    }

    /// `listBranchChoices()`: the branches of origin, then those of a person that are only here.
    ///
    /// # Errors
    /// When git cannot list the ones of origin.
    pub async fn list_branch_choices(&self) -> Result<Vec<GitBranchChoice>, WorktreeError> {
        let list_local = [
            "for-each-ref",
            "--sort=-committerdate",
            "--format=%(refname:lstrip=2)",
            "refs/heads/",
        ];
        let (remote, local) = tokio::join!(self.list_remote_branches(), self.git.raw(&list_local));
        let remote = remote?;
        let local = local.unwrap_or_default();
        let known: HashSet<&str> = remote.iter().map(String::as_str).collect();
        let only_here = local.split('\n').map(js::trim).filter(|name| {
            !name.is_empty() && !known.contains(name) && !has_auto_branch_shape(name)
        });
        let choice = |name: &str, local| GitBranchChoice {
            name: name.to_owned(),
            local,
        };
        let remote_choices = remote.iter().map(|name| choice(name, false));
        Ok(remote_choices
            .chain(only_here.map(|name| choice(name, true)))
            .collect())
    }

    /// `listRemoteBranches()`: the branches of origin, the newest first.
    ///
    /// # Errors
    /// When git cannot list them.
    pub async fn list_remote_branches(&self) -> Result<Vec<String>, WorktreeError> {
        let args = ["fetch", "--prune", "--no-auto-gc"];
        let fetch = || self.git.raw(&args);
        // Offline, the ones known from before do.
        let _ = past_half_made_worktrees(None, None, failed_at_half_made_worktree, fetch).await;
        let listed = self
            .git
            .raw(&[
                "branch",
                "-r",
                "--sort=-committerdate",
                "--format=%(refname:short)",
            ])
            .await?;
        let mut seen = HashSet::new();
        let names = listed
            .split('\n')
            .map(js::trim)
            .filter(|name| !name.ends_with("/HEAD"))
            .filter_map(|name| name.strip_prefix("origin/"))
            .filter(|name| !name.is_empty() && seen.insert(*name));
        Ok(names.map(str::to_owned).collect())
    }

    /// `checkoutBranch(branchName)`: in the project's own folder.
    ///
    /// # Errors
    /// When a file git tracks is changed, or git refuses.
    pub async fn checkout_branch(&self, branch_name: &str) -> Result<(), WorktreeError> {
        let current = self.git.revparse(&["--abbrev-ref", "HEAD"]).await?;
        let status = self.git.status().await?;
        let has_changes = status
            .files
            .iter()
            .any(|file| file.index != '?' && file.working_dir != '?');
        let is_current = js::trim(&current) == branch_name;
        if has_changes {
            let message = if is_current {
                format!(
                    "Cannot start work on '{branch_name}': the main repo has uncommitted changes. Commit or \
                     stash them, or enable worktree mode for this task."
                )
            } else {
                format!(
                    "Cannot switch to branch '{branch_name}': you have uncommitted changes. Commit or stash \
                     your changes, or enable worktree mode for this task."
                )
            };
            return Err(GitUserStateError::new(message, None).into());
        }
        if !is_current {
            check_out_ref(&self.git, &self.project_path, branch_name, true).await?;
        }
        Ok(())
    }

    /// `pruneWorktrees()`
    ///
    /// # Errors
    /// When git fails.
    pub async fn prune_worktrees(&self) -> Result<(), WorktreeError> {
        self.worktrees
            .prune(&self.project_path, GIT_REMOVAL_TIMEOUT)
            .await
    }

    /// `listWorktrees()`: their paths, the project's own folder first.
    ///
    /// # Errors
    /// When git fails.
    pub async fn list_worktrees(&self) -> Result<Vec<String>, WorktreeError> {
        let output = self.git.raw(&["worktree", "list", "--porcelain"]).await?;
        let worktrees = parse_worktree_porcelain(&output).into_iter();
        Ok(worktrees.map(|worktree| worktree.path).collect())
    }

    /// `findWorktreeHoldingBranch(branchName)`
    ///
    /// # Errors
    /// When git fails.
    pub async fn find_worktree_holding_branch(
        &self,
        branch_name: &str,
    ) -> Result<Option<String>, WorktreeError> {
        let output = self.git.raw(&["worktree", "list", "--porcelain"]).await?;
        Ok(parse_worktree_branches(&output).swap_remove(branch_name))
    }
}

/// Leaves the project's own commands out of the worktree, because the agent reads them from the project.
async fn exclude_commands(git: &GitClient, version: Option<&str>) -> Result<(), GitError> {
    let [everything, but_commands] = WORKTREE_SPARSE_PATTERNS;
    let takes_no_cone = version
        .is_some_and(|version| is_version_at_least(version, SPARSE_SET_NO_CONE_MIN_GIT_VERSION));
    if takes_no_cone {
        git.raw(&[
            "sparse-checkout",
            "set",
            "--no-cone",
            everything,
            but_commands,
        ])
        .await?;
    } else {
        git.raw(&["sparse-checkout", "init", "--no-cone"]).await?;
        git.raw(&["sparse-checkout", "set", everything, but_commands])
            .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
