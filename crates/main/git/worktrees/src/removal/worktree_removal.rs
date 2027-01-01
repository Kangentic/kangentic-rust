//! The removal half of `worktree-manager.ts`: a worktree goes away, or is moved aside, and never with what a
//! link in it names.
//!
//! The order is what keeps that true. The path has to be one folder below the project's worktrees, nothing may
//! be making it, and every link has to be out before git or this app deletes anything.

use std::sync::Arc;
use std::time::Duration;

use futures_util::future::BoxFuture;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::NodeError;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointDetails, ReportLevel};
use kangentic_diagnostics::logs::project_log::carry_project_log;
use kangentic_git_core::error::Cause;
use kangentic_git_core::process::git_spawn::GitSpawnOptions;
use kangentic_git_core::process::zombie_reaper::{ReapedProcess, WorktreeHolder, ZombieReaper};
use kangentic_git_core::worktree::git_worktree_report;
use kangentic_git_core::worktree::task_worktree_folder::{
    task_worktree_path_for, worktrees_root_for,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::Task;
use serde_json::{Map, Value};
use tokio::time::Instant;

use crate::disk::errno_of_start;
use crate::error::WorktreeError;
use crate::git::git_queue::GIT_REMOVAL_TIMEOUT;
use crate::git::remote_worktree::{RemoteWorktreeBackend, RemoteWorktreeRemoval, WorktreeOwner};
use crate::removal::removal_block::RemovalBlock;
use crate::removal::rm_with_retry::RemoveWithRetryOptions;
use crate::worktree_manager::{WorktreeManager, log_create_step};
use crate::worktrees::{Worktrees, lock};

const THOROUGH_REMOVAL_BUDGET: Duration = Duration::from_secs(30);
const POST_REAP_REMOVAL_BUDGET: Duration = Duration::from_secs(10);
const NODE_MODULES_REMOVAL_BUDGET: Duration = Duration::from_secs(10);
const REMOVING_LISTENER_TIMEOUT: Duration = Duration::from_secs(2);

/// `WorktreeRemovalProfile`: how long a removal goes on trying.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorktreeRemovalProfile {
    /// Up to 30 seconds.
    #[default]
    Thorough,
    /// Two tries.
    Moderate,
    /// One.
    Fast,
}

impl WorktreeRemovalProfile {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Thorough => "thorough",
            Self::Moderate => "moderate",
            Self::Fast => "fast",
        }
    }

    /// `REAP_SCAN_TIMEOUT_MS[profile]`
    const fn scan_timeout(self) -> Duration {
        match self {
            Self::Thorough | Self::Moderate => Duration::from_secs(5),
            Self::Fast => Duration::from_millis(1500),
        }
    }

    /// `removalDeadlineFor(profile, budgetMs)`: only a thorough removal has one.
    fn deadline(self, budget: Duration) -> Option<Instant> {
        (self == Self::Thorough).then(|| Instant::now() + budget)
    }

    /// `removalOptionsFor(profile, deadline)`
    fn options(self, deadline: Option<Instant>) -> RemoveWithRetryOptions {
        let mut options = match self {
            Self::Thorough => RemoveWithRetryOptions::within(THOROUGH_REMOVAL_BUDGET),
            Self::Moderate => RemoveWithRetryOptions {
                delays: vec![Duration::ZERO, Duration::from_millis(500)],
                inner_max_retries: 2,
                ..RemoveWithRetryOptions::default()
            },
            Self::Fast => RemoveWithRetryOptions::once(),
        };
        if let Some(deadline) = deadline {
            options.budget = Some(time_left(deadline));
        }
        options
    }
}

fn time_left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

/// `nodeModulesDeadline(deadline)`: it may take half of the time, and 10 seconds at most.
fn node_modules_deadline(deadline: Option<Instant>) -> Option<Instant> {
    let half = time_left(deadline?) / 2;
    Some(Instant::now() + half.min(NODE_MODULES_REMOVAL_BUDGET))
}

/// `gitTimeoutWithin(timeoutMs, deadline)`
fn git_timeout_within(timeout: Duration, deadline: Option<Instant>) -> Duration {
    deadline.map_or(timeout, |deadline| {
        timeout.min(time_left(deadline)).max(Duration::from_secs(1))
    })
}

/// `WorktreeRemovalCaller`: who removes, for the reports.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum WorktreeRemovalCaller {
    DoneFallback,
    DoneRetryDelayed,
    DoneRetryFinal,
    DoneRetryStop,
    DoneRetryRecheck,
    DoneRetryLateReap,
    Cleanup,
    StaleCleanup,
    StartupRetry,
    McpDelete,
    ProjectDelete,
    Spare,
    CreateClear,
    #[default]
    Other,
}

impl WorktreeRemovalCaller {
    /// The word for it in a report.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DoneFallback => "done_fallback",
            Self::DoneRetryDelayed => "done_retry_delayed",
            Self::DoneRetryFinal => "done_retry_final",
            Self::DoneRetryStop => "done_retry_stop",
            Self::DoneRetryRecheck => "done_retry_recheck",
            Self::DoneRetryLateReap => "done_retry_late_reap",
            Self::Cleanup => "cleanup",
            Self::StaleCleanup => "stale_cleanup",
            Self::StartupRetry => "startup_retry",
            Self::McpDelete => "mcp_delete",
            Self::ProjectDelete => "project_delete",
            Self::Spare => "spare",
            Self::CreateClear => "create_clear",
            Self::Other => "other",
        }
    }

    /// `NO_HOLDER_COUNTED_CALLERS`: another try follows, so one with nobody to blame is only counted.
    const fn is_tried_again(self) -> bool {
        matches!(
            self,
            Self::DoneFallback | Self::DoneRetryDelayed | Self::StartupRetry
        )
    }

    /// `WARNING_REMOVAL_CALLERS`: nobody sees it fail. After the one of a deleted project, the whole `.kangentic`
    /// folder is removed for 30 seconds more, and what stays then is reported as an error.
    const fn is_only_a_warning(self) -> bool {
        self.is_tried_again() || matches!(self, Self::DoneRetryFinal | Self::ProjectDelete)
    }
}

/// `WorktreeRemovalOptions`
#[derive(Debug, Clone, Default)]
pub struct WorktreeRemovalOptions {
    /// The task it is. Without one, nothing is removed on another computer.
    pub owner: Option<WorktreeOwner>,
    /// How long git gets. 15 seconds when it is missing.
    pub timeout: Option<Duration>,
    /// How long it goes on trying.
    pub profile: WorktreeRemovalProfile,
    /// The one who asks holds the path itself.
    pub own_creation: bool,
    /// Who asks.
    pub caller: Option<WorktreeRemovalCaller>,
    /// A program in it was found and left running, which explains a failure.
    pub reap_left_running: bool,
    /// How long the folder has stayed after its task was done.
    pub stayed_for_ms: Option<i64>,
}

impl WorktreeRemovalOptions {
    /// The defaults, for this task's worktree.
    #[must_use]
    pub fn of(owner: WorktreeOwner) -> Self {
        Self {
            owner: Some(owner),
            ..Self::default()
        }
    }
}

/// `WorktreeRemovalOutcome`
#[derive(Debug, Clone, Default)]
pub(crate) struct WorktreeRemovalOutcome {
    pub removed: bool,
    pub holders: Vec<WorktreeHolder>,
}

impl WorktreeRemovalOutcome {
    fn removed() -> Self {
        Self {
            removed: true,
            ..Self::default()
        }
    }
}

/// `stayedForBucket(stayedForMs)`
#[must_use]
pub const fn stayed_for_bucket(stayed_for_ms: i64) -> &'static str {
    match stayed_for_ms {
        ..60_000 => "<1m",
        60_000..300_000 => "1-5m",
        300_000..1_800_000 => "5-30m",
        1_800_000..7_200_000 => "30m-2h",
        _ => "2h+",
    }
}

const REMOVAL_SYSCALLS: [&str; 11] = [
    "rmdir", "unlink", "rename", "scandir", "opendir", "lstat", "stat", "open", "chmod",
    "readlink", "rm",
];

/// `removalSyscallOf(syscall)`
#[must_use]
pub fn removal_syscall_of(syscall: Option<&str>) -> &'static str {
    match syscall {
        None | Some("") => "none",
        Some(syscall) => REMOVAL_SYSCALLS
            .iter()
            .find(|known| **known == syscall)
            .unwrap_or(&"other"),
    }
}

/// `removalPathClassOf(worktreePath, failedPath)`: which part of a worktree a path is.
#[must_use]
pub fn removal_path_class_of(
    platform: Platform,
    worktree_path: &str,
    failed_path: Option<&str>,
) -> &'static str {
    let Some(failed_path) = failed_path.filter(|path| !path.is_empty()) else {
        return "none";
    };
    let relative = platform.relative(
        &platform.resolve(&[worktree_path]),
        &platform.resolve(&[failed_path]),
    );
    let is_outside = relative == ".."
        || relative.starts_with(&format!("..{}", platform.separator()))
        || platform.is_absolute(&relative);
    let mut segments = relative
        .split(['\\', '/'])
        .filter(|segment| !segment.is_empty());
    if relative.is_empty() {
        "root"
    } else if is_outside {
        "other"
    } else if segments.clone().next() == Some(".git") {
        ".git"
    } else if segments.any(|segment| segment == "node_modules") {
        "node_modules"
    } else {
        "other"
    }
}

/// `assertRemovableWorktreePath(projectPath, worktreePath)`: a worktree is exactly one folder below the
/// project's worktrees, and nothing else is ever removed.
///
/// # Errors
/// When the path is anything else.
pub fn assert_removable_worktree_path(
    platform: Platform,
    project_path: &str,
    worktree_path: &str,
) -> Result<(), WorktreeError> {
    let resolved = platform.resolve(&[worktree_path]);
    if platform.dirname(&resolved) == resolved {
        return Err(WorktreeError::plain(format!(
            "Refusing to remove a filesystem root as a worktree: {resolved}"
        )));
    }
    let root = platform.resolve(&[&worktrees_root_for(project_path, platform)]);
    let relative = platform.relative(&root, &resolved);
    let is_direct_child = !relative.is_empty()
        && !relative.starts_with("..")
        && !platform.is_absolute(&relative)
        && !relative.contains(platform.separator())
        && !relative.contains('/');
    if is_direct_child {
        Ok(())
    } else {
        Err(WorktreeError::plain(format!(
            "Refusing to remove {resolved}: it is not a direct child of {root}."
        )))
    }
}

/// `GitRemovalAttempt`
#[derive(Debug, Clone, Default)]
struct GitRemovalAttempt {
    removed: bool,
    timed_out: bool,
    /// A link would not come out, so nothing was deleted.
    refused: bool,
    errno: Option<String>,
    syscall: Option<&'static str>,
    path_class: Option<&'static str>,
    /// What kept that entry on the disk.
    blocked_by: Option<RemovalBlock>,
}

impl GitRemovalAttempt {
    /// `isUnexplainedFolderRefusal(attempt)`
    fn is_unexplained_folder_refusal(&self) -> bool {
        self.path_class == Some("root")
            || (self.path_class == Some("other") && self.syscall == Some("rmdir"))
    }
}

fn holder_tree_label(holder: &WorktreeHolder) -> &'static str {
    if holder.from_kangentic {
        "kangentic"
    } else {
        "outside"
    }
}

/// `holderTreeOf(holders)`: whether this app started one of them.
#[must_use]
pub fn holder_tree_of(holders: &[WorktreeHolder]) -> &'static str {
    if holders.is_empty() {
        "none"
    } else if holders.iter().any(|holder| holder.from_kangentic) {
        "kangentic"
    } else {
        "outside"
    }
}

/// `formatHolderLog(holders)`
fn format_holder_log(holders: &[WorktreeHolder]) -> String {
    if holders.is_empty() {
        return " holders=none".to_owned();
    }
    let described: Vec<String> = holders
        .iter()
        .map(|holder| {
            let command_line = js::first_units(&holder.command_line, 200);
            format!(
                "pid={} tree={} cmd={command_line}",
                holder.pid,
                holder_tree_label(holder)
            )
        })
        .collect();
    format!(" holders={} {}", holders.len(), described.join(" | "))
}

/// Finds the programs in a worktree. The real one is a [`ZombieReaper`]. The original asks none in a test.
pub trait WorktreeProcesses: Send + Sync {
    /// `reapProcessesForWorktree`: ends what an agent left behind there.
    fn reap<'a>(
        &'a self,
        worktree_path: &'a str,
        scan_timeout: Duration,
    ) -> BoxFuture<'a, Vec<ReapedProcess>>;

    /// `describeWorktreeHolders`
    fn holders<'a>(
        &'a self,
        worktree_path: &'a str,
        scan_timeout: Duration,
    ) -> BoxFuture<'a, Vec<WorktreeHolder>>;
}

impl WorktreeProcesses for ZombieReaper {
    fn reap<'a>(
        &'a self,
        worktree_path: &'a str,
        scan_timeout: Duration,
    ) -> BoxFuture<'a, Vec<ReapedProcess>> {
        Box::pin(self.reap_processes_for_worktree(worktree_path, Some(scan_timeout)))
    }

    fn holders<'a>(
        &'a self,
        worktree_path: &'a str,
        scan_timeout: Duration,
    ) -> BoxFuture<'a, Vec<WorktreeHolder>> {
        Box::pin(self.describe_worktree_holders(worktree_path, Some(scan_timeout)))
    }
}

/// Told the path of a worktree. What it answers with is only reported.
pub type WorktreeListener =
    Arc<dyn Fn(String) -> BoxFuture<'static, Result<(), Cause>> + Send + Sync>;

/// Who is told of a removal.
#[derive(Default)]
pub(crate) struct RemovalListeners {
    removing: Option<WorktreeListener>,
    removed: Option<WorktreeListener>,
}

/// One failed removal, for its report.
struct RemovalFailure<'a> {
    options: &'a WorktreeRemovalOptions,
    timed_out: bool,
    holders: &'a [WorktreeHolder],
    reaped_any: bool,
    attempt: &'a GitRemovalAttempt,
}

impl Worktrees {
    /// `setWorktreeRemovedListener(listener)`: told once a worktree is gone.
    pub fn set_worktree_removed_listener(&self, listener: Option<WorktreeListener>) {
        lock(self.removal_listeners()).removed = listener;
    }

    /// `setWorktreeRemovingListener(listener)`: told before anything of a worktree is touched, so that nothing
    /// watches a folder that goes away. It has 2 seconds.
    pub fn set_worktree_removing_listener(&self, listener: Option<WorktreeListener>) {
        lock(self.removal_listeners()).removing = listener;
    }

    fn report_listener(&self, error: &Cause, stage: &'static str) {
        let reporter = self.git().worktree_reporter();
        crate::error::report(
            reporter,
            &**error,
            &[("stage", stage)],
            &[],
            ReportLevel::Error,
        );
    }

    /// `notifyWorktreeRemoved(worktreePath)`
    async fn notify_removed(&self, worktree_path: &str) {
        let listener = lock(self.removal_listeners()).removed.clone();
        let Some(listener) = listener else { return };
        if let Err(error) = listener(worktree_path.to_owned()).await {
            self.report_listener(&error, "removed_listener");
            tracing::warn!("[WORKTREE] worktree-removed listener failed (non-fatal): {error}");
        }
    }

    /// `notifyWorktreeRemoving(worktreePath)`
    async fn notify_removing(&self, worktree_path: &str) {
        let listener = lock(self.removal_listeners()).removing.clone();
        let Some(listener) = listener else { return };
        // A task of its own, so one that takes too long still comes to its end.
        let told = tokio::spawn(carry_project_log(listener(worktree_path.to_owned())));
        let error: Cause = match tokio::time::timeout(REMOVING_LISTENER_TIMEOUT, told).await {
            Ok(Ok(Ok(()))) => return,
            Ok(Ok(Err(error))) => error,
            Ok(Err(error)) => Arc::new(error),
            Err(_) => Arc::new(WorktreeError::plain(format!(
                "worktree-removing listener timed out after {}ms",
                REMOVING_LISTENER_TIMEOUT.as_millis()
            ))),
        };
        self.report_listener(&error, "removing_listener");
        tracing::warn!("[WORKTREE] worktree-removing listener failed (non-fatal): {error}");
    }

    /// `prepareWorktreeForRemoval(worktreePath, profile, deadline)`: stops what still sets it up, waits until
    /// nobody does, and takes its links and `node_modules` out. It is done outside the git queue.
    pub async fn prepare_worktree_for_removal(
        &self,
        worktree_path: &str,
        profile: WorktreeRemovalProfile,
        deadline: Option<Instant>,
    ) {
        let started_at = Instant::now();
        if self.abort_worktree_setup(worktree_path) {
            tracing::info!(
                "[WORKTREE] remove step=setup-stop: stopped the setup script still running in {worktree_path}"
            );
        }
        if self.wait_for_worktree_creation(worktree_path).await {
            let elapsed = started_at.elapsed().as_millis();
            tracing::info!(
                "[WORKTREE] remove step=creation-wait done in {elapsed}ms: {worktree_path}"
            );
        }
        self.clear_links_and_node_modules(worktree_path, profile, deadline)
            .await;
    }

    /// `clearLinksAndNodeModules(worktreePath, profile, deadline)`: false when a link would not come out.
    async fn clear_links_and_node_modules(
        &self,
        worktree_path: &str,
        profile: WorktreeRemovalProfile,
        deadline: Option<Instant>,
    ) -> bool {
        if !self.exists(worktree_path).await {
            return true;
        }
        let started_at = Instant::now();
        let options = profile.options(node_modules_deadline(deadline));
        let is_cleared = self.clear_worktree_links(worktree_path, &options).await;
        let elapsed = started_at.elapsed().as_millis();
        tracing::info!("[WORKTREE] remove step=node-modules done in {elapsed}ms");
        is_cleared
    }

    /// `prepareStaleWorktreeForCreation(task, projectPath, gitConfig, onProgress)`: takes the big part of a
    /// task's own leftover away before its creation gets in the git queue. Whether there was one.
    pub async fn prepare_stale_worktree_for_creation(
        &self,
        task: &Task,
        project_path: &str,
        worktrees_enabled: bool,
        on_progress: Option<&(dyn Fn(&str) + Send + Sync)>,
    ) -> bool {
        let skip = self
            .worktree_skip_before_base(task, project_path, worktrees_enabled)
            .await;
        let worktree_path = task_worktree_path_for(task, project_path, self.platform());
        if skip.is_some()
            || !self.exists(&worktree_path).await
            || self
                .is_marked_for_another_task(&worktree_path, &task.id)
                .await
        {
            return false;
        }
        if let Some(on_progress) = on_progress {
            on_progress("creating-worktree");
        }
        let started_at = Instant::now();
        let options = RemoveWithRetryOptions::within(NODE_MODULES_REMOVAL_BUDGET);
        self.clear_worktree_links(&worktree_path, &options).await;
        log_create_step("stale-node-modules", started_at, "");
        true
    }

    /// `countWorktreeRemovalFailure`: one that is explained is counted, and not reported.
    fn count_removal_failure(&self, failure: &RemovalFailure<'_>, reason: &str, message: &str) {
        let caller = failure.options.caller.unwrap_or_default().as_str();
        let errno = failure.attempt.errno.as_deref().unwrap_or("none");
        tracing::info!(
            "[WORKTREE] Counting but not reporting a removal failure ({reason}): caller={caller} errno={errno}"
        );
        let properties = [
            ("source", "worktree_removal"),
            ("message", message),
            ("reason", reason),
            ("caller", caller),
            ("profile", failure.options.profile.as_str()),
            ("errno", errno),
            ("platform", self.platform().as_str()),
        ];
        let properties: Map<String, Value> = properties
            .into_iter()
            .map(|(name, value)| (name.to_owned(), Value::from(value)))
            .collect();
        self.parts().telemetry.track_event("app_error", properties);
    }

    /// `reportWorktreeRemovalFailure(input)`
    fn report_removal_failure(&self, failure: &RemovalFailure<'_>) {
        let (options, attempt) = (failure.options, failure.attempt);
        let caller = options.caller.unwrap_or_default();
        if options.reap_left_running {
            let message = "A worktree the reap left a process in could not be removed";
            self.count_removal_failure(failure, "reap_left_running", message);
            return;
        }
        if self.platform().is_windows()
            && attempt.errno.as_deref() == Some("EBUSY")
            && attempt.is_unexplained_folder_refusal()
            && failure.holders.is_empty()
            && !failure.timed_out
            && !attempt.refused
            && caller.is_tried_again()
        {
            let message = "A worktree no probe saw a holder of could not be removed";
            self.count_removal_failure(failure, "no_holder_seen", message);
            return;
        }
        let mut facts = git_worktree_report::caught(&NodeError {
            message: "A worktree could not be removed".to_owned(),
            code: attempt.errno.clone(),
        })
        .facts()
        .clone();
        facts.error.name = Some("WorktreeRemovalFailedError".to_owned());
        let some_or_none = |is_some| if is_some { "some" } else { "none" };
        let tags = [
            ("profile", options.profile.as_str()),
            (
                "timed_out",
                if failure.timed_out { "true" } else { "false" },
            ),
            ("holders", some_or_none(!failure.holders.is_empty())),
            ("holder_tree", holder_tree_of(failure.holders)),
            ("refused", if attempt.refused { "true" } else { "false" }),
            ("caller", caller.as_str()),
            ("path_class", attempt.path_class.unwrap_or("none")),
            ("syscall", attempt.syscall.unwrap_or("none")),
            ("platform", self.platform().as_str()),
        ];
        let stayed_for = options
            .stayed_for_ms
            .filter(|_| caller == WorktreeRemovalCaller::DoneRetryFinal)
            .map(|stayed_for| ("stayed_for", stayed_for_bucket(stayed_for)));
        let blocked_by = attempt
            .blocked_by
            .map(|blocked_by| ("blocked_by", blocked_by.as_str()));
        let detail_tags = [("reaped", some_or_none(failure.reaped_any))]
            .into_iter()
            .chain(blocked_by)
            .chain(stayed_for);
        let owned = |(name, value): (&str, &str)| (name.to_owned(), value.to_owned());
        let details = ChokepointDetails {
            tags: tags.into_iter().map(owned).collect(),
            detail_tags: detail_tags.map(owned).collect(),
            // The folder stays for a retry, for the next start or for the rest of the delete, and the user sees nothing
            // of it.
            level: if caller.is_only_a_warning() {
                ReportLevel::Warning
            } else {
                ReportLevel::Error
            },
            ..ChokepointDetails::default()
        };
        self.removal_reporter()
            .report(&Caught::new(facts, None), details);
    }
}

impl WorktreeManager {
    /// `removeWorktree(worktreePath, options)`: whether it is gone.
    ///
    /// # Errors
    /// When the path is no worktree of the project's, or the other computer fails.
    pub async fn remove_worktree(
        &self,
        worktree_path: &str,
        options: &WorktreeRemovalOptions,
    ) -> Result<bool, WorktreeError> {
        if let Some(remote) = &self.remote {
            return self
                .remove_remote_worktree(&**remote, worktree_path, options)
                .await;
        }
        let outcome = self
            .remove_worktree_internal(worktree_path, options)
            .await?;
        if outcome.removed {
            self.worktrees.notify_removed(worktree_path).await;
        }
        Ok(outcome.removed)
    }

    /// Whether a creation still sets it up, which is not the caller's own.
    fn is_held_by_a_creation(
        &self,
        worktree_path: &str,
        options: &WorktreeRemovalOptions,
        what: &str,
    ) -> bool {
        let is_held =
            !options.own_creation && self.worktrees.is_worktree_creation_in_flight(worktree_path);
        if is_held {
            tracing::warn!(
                "[WORKTREE] {what} skipped: {worktree_path} (a creation is still setting it up)"
            );
        }
        is_held
    }

    fn assert_removable(&self, worktree_path: &str) -> Result<(), WorktreeError> {
        assert_removable_worktree_path(self.worktrees.platform(), &self.project_path, worktree_path)
    }

    /// `removeRemoteWorktree(worktreePath, options)`
    async fn remove_remote_worktree(
        &self,
        remote: &dyn RemoteWorktreeBackend,
        worktree_path: &str,
        options: &WorktreeRemovalOptions,
    ) -> Result<bool, WorktreeError> {
        self.assert_removable(worktree_path)?;
        if self.is_held_by_a_creation(worktree_path, options, "remove") {
            return Ok(false);
        }
        let Some(owner) = &options.owner else {
            tracing::warn!(
                "[WORKTREE] remove skipped: {worktree_path} is on a host and no task was named as its owner"
            );
            return Ok(false);
        };
        self.worktrees.notify_removing(worktree_path).await;
        if remote.remove_worktree(worktree_path, owner).await? == RemoteWorktreeRemoval::Failed {
            return Ok(false);
        }
        self.worktrees.notify_removed(worktree_path).await;
        Ok(true)
    }

    /// `moveWorktreeAside(worktreePath, options)`: takes it off its path at once. What was moved is deleted by
    /// [`Worktrees::schedule_removed_worktree_deletion`]. False when nothing moved.
    ///
    /// # Errors
    /// As for [`WorktreeManager::remove_worktree`].
    pub async fn move_worktree_aside(
        &self,
        worktree_path: &str,
        options: &WorktreeRemovalOptions,
    ) -> Result<bool, WorktreeError> {
        if let Some(remote) = &self.remote {
            return self
                .remove_remote_worktree(&**remote, worktree_path, options)
                .await;
        }
        self.assert_removable(worktree_path)?;
        if self.is_held_by_a_creation(worktree_path, options, "move aside") {
            return Ok(false);
        }
        let worktrees = &self.worktrees;
        worktrees.notify_removing(worktree_path).await;
        let started_at = Instant::now();
        if worktrees.exists(worktree_path).await {
            let moved = worktrees
                .move_into_removed_worktrees(&self.project_path, worktree_path)
                .await;
            let Some(moved_to) = moved else {
                return Ok(false);
            };
            worktrees.clear_moved_worktree_links(&moved_to).await;
            let git_file = worktrees.platform().join(&[&moved_to, ".git"]);
            // Without it, no git command in the copy reaches the repository. It goes with the copy otherwise.
            let _ = worktrees
                .on_disk(move |disk| disk.unlink_path(&git_file))
                .await;
            let elapsed = started_at.elapsed().as_millis();
            tracing::info!("[WORKTREE] moved aside: {worktree_path} -> {moved_to} in {elapsed}ms");
        }
        let timeout = options.timeout.unwrap_or(GIT_REMOVAL_TIMEOUT);
        if let Err(error) = worktrees.prune(&self.project_path, timeout).await {
            tracing::warn!(
                "[WORKTREE] prune after moving {worktree_path} aside failed (non-fatal): {error}"
            );
        }
        worktrees.notify_removed(worktree_path).await;
        Ok(true)
    }

    /// `removeWorktreeInternal(worktreePath, options)`: a removal nobody but the caller hears the end of.
    pub(crate) async fn remove_worktree_internal(
        &self,
        worktree_path: &str,
        options: &WorktreeRemovalOptions,
    ) -> Result<WorktreeRemovalOutcome, WorktreeError> {
        self.assert_removable(worktree_path)?;
        if self.is_held_by_a_creation(worktree_path, options, "remove") {
            return Ok(WorktreeRemovalOutcome::default());
        }
        let worktrees = &self.worktrees;
        worktrees.notify_removing(worktree_path).await;
        if !worktrees.exists(worktree_path).await {
            return Ok(WorktreeRemovalOutcome::removed());
        }

        let timeout = options.timeout.unwrap_or(GIT_REMOVAL_TIMEOUT);
        let profile = options.profile;
        let started_at = Instant::now();
        let log_removed = || {
            let total = started_at.elapsed().as_millis();
            tracing::info!(
                "[WORKTREE] remove finished: {worktree_path} removed=true total={total}ms"
            );
        };
        tracing::info!(
            "[WORKTREE] remove start: {worktree_path} (profile={})",
            profile.as_str()
        );
        let deadline = profile.deadline(THOROUGH_REMOVAL_BUDGET);
        let mut attempt = self
            .try_git_removal(worktree_path, profile, timeout, deadline)
            .await;
        if attempt.removed {
            log_removed();
            return Ok(WorktreeRemovalOutcome::removed());
        }
        let mut timed_out = attempt.timed_out;

        let processes = &worktrees.parts().processes;
        let reap_started_at = Instant::now();
        let reaped = processes.reap(worktree_path, profile.scan_timeout()).await;
        let elapsed = reap_started_at.elapsed().as_millis();
        tracing::info!(
            "[WORKTREE] remove step=reap done in {elapsed}ms (killed={})",
            reaped.len()
        );
        if !reaped.is_empty() {
            let deadline = profile.deadline(POST_REAP_REMOVAL_BUDGET);
            attempt = self
                .try_git_removal(worktree_path, profile, timeout, deadline)
                .await;
            if attempt.removed {
                log_removed();
                return Ok(WorktreeRemovalOutcome::removed());
            }
            timed_out = timed_out || attempt.timed_out;
        }

        let holders = processes
            .holders(worktree_path, profile.scan_timeout())
            .await;
        // The folder stays, so git keeps its note of it. This is for the notes of folders that are gone, and a prune that
        // fails leaves them to the next one.
        let _ = worktrees.prune(&self.project_path, timeout).await;
        tracing::warn!(
            "[WORKTREE] remove finished: {worktree_path} removed=false timedOut={timed_out} total={}ms{}",
            started_at.elapsed().as_millis(),
            format_holder_log(&holders)
        );
        worktrees.report_removal_failure(&RemovalFailure {
            options,
            timed_out,
            holders: &holders,
            reaped_any: !reaped.is_empty(),
            attempt: &attempt,
        });
        Ok(WorktreeRemovalOutcome {
            removed: false,
            holders,
        })
    }

    /// `tryGitRemoval(worktreePath, profile, timeoutMs, deadline)`
    async fn try_git_removal(
        &self,
        worktree_path: &str,
        profile: WorktreeRemovalProfile,
        timeout: Duration,
        deadline: Option<Instant>,
    ) -> GitRemovalAttempt {
        let worktrees = &self.worktrees;
        let is_cleared = worktrees
            .clear_links_and_node_modules(worktree_path, profile, deadline)
            .await;
        if !is_cleared {
            tracing::warn!(
                "[WORKTREE] remove refused: a linked folder in {worktree_path} would not come out"
            );
            return GitRemovalAttempt {
                refused: true,
                ..GitRemovalAttempt::default()
            };
        }
        let removed = GitRemovalAttempt {
            removed: true,
            ..GitRemovalAttempt::default()
        };
        let started_at = Instant::now();
        let args = ["worktree", "remove", worktree_path, "--force"];
        let options = GitSpawnOptions::within(git_timeout_within(timeout, deadline));
        let git = worktrees.git();
        match git
            .run_git_with_timeout(&self.project_path, &args, options)
            .await
        {
            Ok(_) => return removed,
            Err(error) => tracing::info!(
                "[WORKTREE] remove step=git-remove failed in {}ms, falling back to manual removal: {error}",
                started_at.elapsed().as_millis()
            ),
        }
        let started_at = Instant::now();
        // Kept from the original: a prune that fails counts as a folder that would not go, though it is gone.
        let manual = async {
            let options = profile.options(deadline);
            worktrees.remove_with_retry(worktree_path, &options).await?;
            worktrees
                .prune(&self.project_path, git_timeout_within(timeout, deadline))
                .await
        };
        let error = match manual.await {
            Ok(()) => {
                let elapsed = started_at.elapsed().as_millis();
                tracing::info!("[WORKTREE] remove step=manual-rm done in {elapsed}ms");
                return removed;
            }
            Err(error) => error,
        };
        let timed_out = if let WorktreeError::RemovalTimeout(timeout) = &error {
            tracing::warn!(
                "[WORKTREE] remove step=manual-rm timed out after {}ms (budget {}ms): {worktree_path}",
                started_at.elapsed().as_millis(),
                timeout.budget.as_millis()
            );
            true
        } else {
            false
        };
        let (disk_error, spawn_code) = (error.disk_error(), error.start_code());
        // Another process starts git, and what it tells of a failed start names neither call nor path.
        let path = disk_error.map(|error| error.path.as_str());
        let syscall = disk_error.map(|error| error.syscall);
        let errno = disk_error
            .map(|error| error.errno)
            .or_else(|| errno_of_start(spawn_code?));
        let attempt = GitRemovalAttempt {
            removed: false,
            timed_out,
            refused: false,
            errno: disk_error
                .map(|error| error.code().to_owned())
                .or_else(|| spawn_code.map(str::to_owned)),
            syscall: Some(removal_syscall_of(syscall)),
            path_class: Some(removal_path_class_of(
                worktrees.platform(),
                worktree_path,
                path,
            )),
            blocked_by: Some(worktrees.removal_block_of(&error).await),
        };
        let message = disk_error.map_or_else(|| error.to_string(), ToString::to_string);
        tracing::warn!(
            "[WorktreeManager] Could not remove worktree after retries: {worktree_path} (code={} errno={} \
             syscall={} path={}): {message}",
            attempt.errno.as_deref().unwrap_or("unknown"),
            errno.map_or_else(|| "?".to_owned(), |errno| errno.to_string()),
            syscall.unwrap_or("?"),
            path.unwrap_or("?")
        );
        attempt
    }
}

#[cfg(test)]
mod tests;
