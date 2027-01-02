//! Clears what earlier runs left in a project when it is opened: processes, worktrees, branches and folders that
//! no task has any more.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::{EntryKind, FileStat};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_analytics::analytics::run_state::Tags;
use kangentic_config::databases::Databases;
use kangentic_database::Stamps;
use kangentic_db_repositories::{
    AUTOMATION_RUN_RETENTION, AutomationRunRepository, FailureLog, RepositoryError,
    SessionRepository, SwimlaneRepository, TaskMoveRepository, TaskRepository, WorkflowRepository,
    workflow_keeps_runs,
};
use kangentic_error_reporting::handled_error_copy::ErrorCode;
use kangentic_git_core::worktree::task_worktree_folder::{
    candidate_worktree_paths_for, legacy_auto_branch_name_for,
};
use kangentic_git_core::worktree::worktree_folder::worktree_folder_from_path;
use kangentic_git_worktrees::disk::DiskError;
use kangentic_git_worktrees::error::caught as disk_caught;
use kangentic_git_worktrees::removal::project_ownership::set_aside::SetAsideKind;
use kangentic_mobile_bridge_relay::uploads::files::UploadFiles;
use kangentic_mobile_bridge_relay::uploads::sweep::{
    SweepOutside, VerifiedOwnership, sweep_expired_uploads,
};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_shared_types::{
    LeftoverProcessOutcome, Swimlane, SwimlaneRole, Task, TaskMoveRecordOrigin, TaskUpdateInput,
    Workflow,
};
use rusqlite::Connection;
use serde_json::json;

use crate::cleanup::cleanup_outside::{
    BranchLook, CleanupApp, CleanupGit, CleanupSessions, CleanupWorktrees, DoneRemovals, EndedTask,
    LateEntries, LeftRunning, LeftoverSweep,
};
use crate::cleanup::orphan_worktree_facts::OrphanWorktreeFacts;
use crate::main_thread::MainThread;
use crate::project_rows::{ProjectRows, caught};
use crate::sessions::session_disk::SessionDisk;
use crate::{given, short};

const REMOVAL_TIMEOUT: Duration = Duration::from_secs(3);

/// A folder changed more recently than this may belong to a start whose row is not written yet.
const ORPHAN_GRACE_PERIOD_MS: f64 = 10.0 * 60_000.0;

/// Fewer orphans than this are cleared, however many of the folders they are.
const ORPHAN_REFUSAL_MINIMUM: usize = 5;

/// The branch a task recorded.
fn branch_of(task: &Task) -> Option<&String> {
    task.branch_name.as_ref().filter(|name| !name.is_empty())
}

/// `stats.mtimeMs`, which Node adds up from whole seconds and the rest.
#[expect(
    clippy::cast_precision_loss,
    reason = "JavaScript has only this number, and rounds the same"
)]
fn modified_ms(stat: &FileStat) -> f64 {
    const SECOND: i128 = 1_000_000_000;
    let seconds = stat.modified_ns.div_euclid(SECOND) as f64;
    seconds * 1000.0 + stat.modified_ns.rem_euclid(SECOND) as f64 / 1e6
}

const HOUR_MS: f64 = 60.0 * 60_000.0;
const DAY_MS: f64 = 24.0 * HOUR_MS;

/// A project's workflow by the project's id and its own. `None` when either is gone.
pub type ReadWorkflow = Rc<dyn Fn(&str, &str) -> Result<Option<Workflow>, Caught>>;

/// Reads workflows from the projects' own databases. It never makes one.
#[must_use]
pub fn workflows_of_projects(
    databases: Databases,
    stamps: Rc<dyn Stamps>,
    log: Rc<dyn FailureLog>,
) -> ReadWorkflow {
    Rc::new(move |project_id, workflow_id| {
        let database = databases
            .existing_project(project_id)
            .map_err(|error| Caught::named("Error", &error.to_string()))?;
        let Some(connection) = database else {
            return Ok(None);
        };
        WorkflowRepository::new(&connection, &*stamps, &*log)
            .get_by_id(workflow_id)
            .map_err(|error| caught(&error))
    })
}

type PendingSweep = Shared<LocalBoxFuture<'static, LeftRunning>>;

/// What cleanup remembers for as long as the app runs, over all projects.
pub struct CleanupMemory {
    /// When this run of the app started. An automation run from before it was cut short.
    started_at: String,
    /// The one look for left processes that each project gets.
    looks: RefCell<HashMap<String, PendingSweep>>,
    refusals_reported: RefCell<HashSet<&'static str>>,
}

impl CleanupMemory {
    #[must_use]
    pub fn new(started_at: String) -> Self {
        Self {
            started_at,
            looks: RefCell::default(),
            refusals_reported: RefCell::default(),
        }
    }
}

/// The uploads of a paired phone.
#[derive(Clone)]
pub struct Uploads {
    pub files: Arc<dyn UploadFiles>,
    pub outside: Arc<dyn SweepOutside>,
    /// `UploadStore::holds_folder`
    pub holds_folder: Arc<dyn Fn(&str) -> bool + Send + Sync>,
}

/// Cleans one project.
pub struct ResourceCleanup<Worktrees, Runs> {
    pub main: MainThread,
    pub rows: Rc<dyn ProjectRows>,
    pub disk: SessionDisk,
    pub worktrees: Worktrees,
    pub git: Runs,
    pub sessions: Rc<dyn CleanupSessions>,
    pub app: Rc<dyn CleanupApp>,
    pub leftovers: Rc<dyn LeftoverSweep>,
    pub uploads: Uploads,
    pub workflows: ReadWorkflow,
    pub reports: Arc<dyn ErrorReports>,
    pub memory: Rc<CleanupMemory>,
}

/// What the log says of a call to the disk that failed.
fn disk_facts(error: &Caught) -> String {
    let error = error.error();
    let code = match &error.code {
        Some(ErrorCode::Text(code)) => code.clone(),
        Some(ErrorCode::Number(code)) => code.to_string(),
        None => "unknown".to_owned(),
    };
    let errno = error
        .errno
        .as_ref()
        .map_or_else(|| "?".to_owned(), ToString::to_string);
    let syscall = error.syscall.as_deref().unwrap_or("?");
    format!("code={code} errno={errno} syscall={syscall}")
}

/// One folder of `.kangentic` whose folders each belong to something.
struct Swept<'a, Worktrees, Runs> {
    label: &'static str,
    folder: &'static str,
    is_referenced: &'a dyn Fn(&str, &str) -> bool,
    task_count: usize,
    /// Where its orphans go. `None` deletes them.
    set_aside: Option<SetAsideKind>,
    /// Only for the worktrees, which can have links in them.
    worktrees: Option<OrphanWorktreeFacts<'a, Worktrees, Runs>>,
}

/// Whether the task is in To Do because somebody brought it back from Done. A move from one board's To Do to another's
/// starts nothing over, so this looks through such moves to the one that first brought the task into a To Do. So it does
/// through a move out of a column that is gone, which may have been a To Do: a wrong no here deletes the branch.
///
/// `lanes` are the columns from before the pass began. One that came since counts as one that is gone.
fn was_restored_to_to_do(
    connection: &Connection,
    lanes: &[Swimlane],
    task: &Task,
) -> Result<bool, RepositoryError> {
    let moves = TaskMoveRepository::new(connection);
    let Some(visit) = moves.current_visit(&task.id, &task.swimlane_id)? else {
        return Ok(false);
    };
    if visit.origin == TaskMoveRecordOrigin::Unarchive {
        return Ok(true);
    }
    let may_be_from_to_do = |from: Option<&str>| {
        from.is_some_and(|from| {
            let lane = lanes.iter().find(|lane| lane.id == from);
            lane.is_none_or(|lane| has_role(lane, SwimlaneRole::Todo))
        })
    };
    if !may_be_from_to_do(visit.from_swimlane_id.as_deref()) {
        return Ok(false);
    }
    for earlier in moves.list_for_task(&task.id)?.iter().rev() {
        if earlier.origin == TaskMoveRecordOrigin::Unarchive {
            return Ok(true);
        }
        if !may_be_from_to_do(earlier.from_swimlane_id.as_deref()) {
            return Ok(false);
        }
    }
    Ok(false)
}

fn has_role(lane: &Swimlane, role: SwimlaneRole) -> bool {
    lane.role.as_ref().is_some_and(|its| *its == role)
}

/// The ids of the columns with this role, one for each board that has it.
fn lanes_with_role(
    connection: &Connection,
    stamps: &dyn Stamps,
    role: SwimlaneRole,
) -> Result<Vec<String>, RepositoryError> {
    let lanes = SwimlaneRepository::new(connection, stamps).list_all()?;
    let with_role = lanes.into_iter().filter(|lane| has_role(lane, role));
    Ok(with_role.map(|lane| lane.id).collect())
}

fn age_bucket(age_ms: f64) -> &'static str {
    match age_ms {
        age if age < HOUR_MS => "<1h",
        age if age < DAY_MS => "1-24h",
        age if age < 7.0 * DAY_MS => "1-7d",
        age if age < 30.0 * DAY_MS => "7-30d",
        _ => ">30d",
    }
}

const fn task_count_bucket(count: usize) -> &'static str {
    match count {
        0 => "0",
        1..5 => "1-4",
        5..20 => "5-19",
        20..100 => "20-99",
        _ => ">=100",
    }
}

/// Passes on what was done, and what was left on purpose, each only when there is some.
fn tell_of_leftovers(
    leftovers: &dyn LeftoverSweep,
    titles: &IndexMap<String, String>,
    entries: &[LeftoverEntry],
) {
    let (kept, acted): (Vec<_>, Vec<_>) = entries
        .iter()
        .cloned()
        .partition(|entry| entry.outcome == LeftoverProcessOutcome::Kept);
    if !acted.is_empty() {
        leftovers.report(&acted, titles);
    }
    if !kept.is_empty() {
        leftovers.keep(&kept);
    }
}

impl<Worktrees: CleanupWorktrees, Runs: CleanupGit> ResourceCleanup<Worktrees, Runs> {
    fn read<T>(
        &self,
        work: impl FnOnce(&Connection, &dyn Stamps) -> Result<T, RepositoryError>,
    ) -> Result<T, Caught> {
        self.rows.read(work).map_err(|error| caught(&error))
    }

    fn tasks<T>(
        &self,
        work: impl FnOnce(&TaskRepository<'_>) -> Result<T, RepositoryError>,
    ) -> Result<T, Caught> {
        self.read(|connection, stamps| work(&TaskRepository::new(connection, stamps)))
    }

    fn now_ms(&self) -> f64 {
        self.main.timers.now_ms()
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "whole milliseconds since 1970"
    )]
    fn now_whole_ms(&self) -> i64 {
        self.now_ms().round() as i64
    }

    /// Runs every cleanup in turn. Answers how many automation runs an earlier run of the app was cut short in,
    /// for the board to show. The folders of `keep_session_ids` stay, for sessions that run on a host.
    ///
    /// # Errors
    /// When the project's rows cannot be read or written. What was to come after that is not done.
    pub async fn clean(
        &self,
        ownership: &Worktrees::Ownership,
        keep_session_ids: &HashSet<String>,
    ) -> Result<usize, Caught> {
        let project_path = ownership.project_path().to_string_lossy();
        // First, because a process that is still there holds the folders that go next.
        let left_running = self.sweep_left_processes(&project_path).await;
        self.clean_to_do_tasks(&project_path).await?;
        self.retry_done_removals(&project_path, &left_running)
            .await?;
        self.worktrees
            .schedule_removed_worktree_deletion(&project_path);
        self.prune_orphaned_folders(&project_path, keep_session_ids)
            .await?;
        let now_ms = self.now_whole_ms();
        self.worktrees
            .purge_expired_set_aside(ownership, now_ms)
            .await;
        let Uploads {
            files,
            outside,
            holds_folder,
        } = &self.uploads;
        sweep_expired_uploads(
            ownership,
            now_ms,
            |name| holds_folder(name),
            files,
            &**outside,
        )
        .await;
        Ok(self.sweep_automation_runs())
    }

    /// Stops what tasks that ended left running, once for each project while the app runs. A second caller
    /// waits for the same look, and one that failed is made again by the next caller. Answers the tasks with a
    /// process still in their worktree.
    pub fn sweep_left_processes(&self, project_path: &str) -> PendingSweep {
        if let Some(look) = self.memory.looks.borrow().get(project_path) {
            return look.clone();
        }
        if !self.leftovers.is_stopping_enabled() {
            let nothing: LocalBoxFuture<'static, LeftRunning> =
                Box::pin(async { LeftRunning::default() });
            return nothing.shared();
        }
        let look = self.look_for_left_processes(project_path);
        let (memory, project) = (Rc::clone(&self.memory), project_path.to_owned());
        let look: LocalBoxFuture<'static, LeftRunning> = Box::pin(async move {
            look.await.unwrap_or_else(|error| {
                tracing::warn!("[TASK-REAP] Startup sweep failed (non-fatal): {error}");
                memory.looks.borrow_mut().remove(&project);
                LeftRunning::default()
            })
        });
        let look = look.shared();
        self.memory
            .looks
            .borrow_mut()
            .insert(project_path.to_owned(), look.clone());
        look
    }

    fn look_for_left_processes(
        &self,
        project_path: &str,
    ) -> impl Future<Output = Result<LeftRunning, Caught>> + 'static + use<Worktrees, Runs> {
        let (rows, sessions) = (Rc::clone(&self.rows), Rc::clone(&self.sessions));
        let (app, leftovers) = (Rc::clone(&self.app), Rc::clone(&self.leftovers));
        let project_path = project_path.to_owned();
        async move {
            let ended = rows.read(|connection, stamps| {
                let tasks = TaskRepository::new(connection, stamps);
                let mut ended = tasks.list_archived()?;
                for lane_id in lanes_with_role(connection, stamps, SwimlaneRole::Todo)? {
                    ended.extend(tasks.list(Some(&lane_id))?);
                }
                Ok(ended)
            });
            let ended = ended.map_err(|error| caught(&error))?;
            if ended.is_empty() {
                return Ok(LeftRunning::default());
            }
            let titles: Rc<IndexMap<String, String>> = Rc::new(
                ended
                    .iter()
                    .map(|task| (task.id.clone(), task.title.clone()))
                    .collect(),
            );
            let task_ids: Vec<String> = titles.keys().cloned().collect();
            let distros = leftovers.wsl_distros_of(&task_ids)?;
            let late: LateEntries = {
                let (leftovers, titles) = (Rc::clone(&leftovers), Rc::clone(&titles));
                Rc::new(move |entries| tell_of_leftovers(&*leftovers, &titles, entries))
            };
            let ended = ended.into_iter().map(|task| EndedTask {
                id: task.id,
                worktree_path: task.worktree_path,
            });
            let entries = sessions
                .reap_task_processes(&project_path, ended.collect(), distros, late)
                .await?;
            tell_of_leftovers(&*leftovers, &titles, &entries);
            Ok(app.left_running(&entries))
        }
    }

    /// Marks the runs that an earlier run of the app did not finish, and deletes old ones. Answers how many it
    /// marked, and 0 when the marked ones stand and only the delete failed, as in the original.
    #[must_use]
    pub fn sweep_automation_runs(&self) -> usize {
        let now = self.now_whole_ms();
        let keeps_elsewhere = |project_id: &str, workflow_id: &str| {
            // The runs stay while it cannot be told.
            (self.workflows)(project_id, workflow_id).map_or(true, |workflow| {
                workflow.is_some_and(|workflow| {
                    workflow_keeps_runs(
                        workflow.state.as_str(),
                        workflow.finished_at.as_deref(),
                        now,
                    )
                })
            })
        };
        let swept = self.read(|connection, stamps| {
            let runs = AutomationRunRepository::new(connection, stamps);
            let interrupted = runs.mark_stale_runs_interrupted(&self.memory.started_at)?;
            match runs.workflow_ids_keeping_runs(now, keeps_elsewhere) {
                Ok(keep) => {
                    runs.prune_to(AUTOMATION_RUN_RETENTION, &keep)?;
                }
                Err(error) => tracing::warn!(
                    "[automations] Could not read which workflows keep their runs, so none were pruned: {error}"
                ),
            }
            Ok(interrupted)
        });
        match swept {
            Ok(interrupted) => {
                if interrupted > 0 {
                    tracing::info!(
                        "[automations] Marked {interrupted} interrupted run(s) from a previous session"
                    );
                }
                interrupted
            }
            Err(error) => {
                tracing::warn!("[automations] Run sweep failed: {error}");
                0
            }
        }
    }

    /// Resets the tasks in the To Do of each board that still have a session, a worktree or a branch. Answers how
    /// many it reset.
    ///
    /// # Errors
    /// When the project's rows cannot be read or written. The tasks after that one are not looked at.
    pub async fn clean_to_do_tasks(&self, project_path: &str) -> Result<usize, Caught> {
        let (lanes, listed) = self.read(|connection, stamps| {
            let lanes = SwimlaneRepository::new(connection, stamps).list_all()?;
            let tasks = TaskRepository::new(connection, stamps);
            let mut listed = Vec::new();
            for lane in lanes
                .iter()
                .filter(|lane| has_role(lane, SwimlaneRole::Todo))
            {
                listed.extend(tasks.list(Some(&lane.id))?);
            }
            Ok((lanes, listed))
        })?;
        if listed.is_empty() {
            return Ok(0);
        }
        let known_branches = self.git.branches(project_path);
        let without_branch = listed.iter().filter(|task| branch_of(task).is_none());
        let expected = without_branch.map(legacy_auto_branch_name_for).collect();
        known_branches.look_ahead(expected).await;
        let mut cleaned = 0;
        let mut branches = Vec::new();
        for task in listed {
            let mut ended_sessions = Vec::new();
            let is_cleaned = {
                let _lock = self.app.lock_task(&task.id).await;
                self.clean_to_do_task(
                    project_path,
                    &lanes,
                    &task.id,
                    &*known_branches,
                    &mut ended_sessions,
                    &mut branches,
                )
                .await
            };
            // Also after a failure, because the rows that named these folders are gone.
            self.app
                .remove_session_folders(project_path, ended_sessions)
                .await;
            cleaned += usize::from(is_cleaned?);
        }
        if !branches.is_empty() {
            // When it fails, git can still count a branch as in use and keep it. A branch that stays loses nobody's work.
            let _ = self
                .git
                .run_here(project_path, &["worktree", "prune"])
                .await;
            for branch in branches {
                let deleted = self
                    .git
                    .run_here(project_path, &["branch", "-D", &branch])
                    .await;
                if deleted.is_ok() {
                    tracing::info!("[RESOURCE_CLEANUP] Deleted branch: {branch}");
                }
            }
        }
        if cleaned > 0 {
            tracing::info!(
                "[RESOURCE_CLEANUP] Cleaned {cleaned} backlog task(s) with stale resources"
            );
        }
        Ok(cleaned)
    }

    /// Runs with the task locked. Answers whether there was something to clean and it all went.
    async fn clean_to_do_task(
        &self,
        project_path: &str,
        lanes: &[Swimlane],
        task_id: &str,
        known_branches: &dyn BranchLook,
        ended_sessions: &mut Vec<String>,
        branches: &mut Vec<String>,
    ) -> Result<bool, Caught> {
        let is_to_do = |id: &str| {
            lanes
                .iter()
                .any(|lane| lane.id == id && has_role(lane, SwimlaneRole::Todo))
        };
        // As it is now, because a move can have run while this waited for the lock.
        let Some(task) = self
            .tasks(|tasks| tasks.get_by_id(task_id))?
            .filter(|task| is_to_do(&task.swimlane_id))
        else {
            return Ok(false);
        };
        let (title, short_id) = (&task.title, short(&task.id));
        if self.read(|connection, _| was_restored_to_to_do(connection, lanes, &task))? {
            // It was brought back from Done, with its work. Only its session goes.
            let Some(session_id) = task.session_id.as_ref().filter(|id| !id.is_empty()) else {
                return Ok(false);
            };
            self.end_session(session_id).await;
            self.delete_session_records(&task.id, ended_sessions)?;
            self.update(TaskUpdateInput {
                session_id: Some(None),
                ..TaskUpdateInput::no_change(&task.id)
            })?;
            tracing::info!(
                "[RESOURCE_CLEANUP] Cleared the session of task \"{title}\" ({short_id}), restored to To Do with its worktree and branch kept"
            );
            return Ok(true);
        }

        let mut folders = Vec::new();
        for folder in candidate_worktree_paths_for(&task, project_path, self.disk.platform) {
            if !self
                .worktrees
                .is_marked_for_another_task(&folder, &task.id)
                .await
            {
                folders.push(folder);
            }
        }
        let expected_branch = legacy_auto_branch_name_for(&task);
        let branch_name = branch_of(&task);
        let has_stale_fields = given(task.worktree_path.as_deref()).is_some()
            || branch_name.is_some()
            || given(task.session_id.as_deref()).is_some();
        let looked_for = folders.clone();
        let has_stale_folder = self
            .disk
            .ask(move |files| looked_for.iter().any(|folder| files.stat(folder).is_ok()))
            .await;
        let has_stale_branch =
            branch_name.is_some() || known_branches.is_there(&expected_branch).await;
        if !has_stale_fields && !has_stale_folder && !has_stale_branch {
            return Ok(false);
        }
        let is_held_by_creation = || {
            let held = folders
                .iter()
                .find(|folder| self.worktrees.is_creation_in_flight(folder));
            if let Some(held) = held {
                tracing::info!(
                    "[RESOURCE_CLEANUP] Skipped task \"{title}\" ({short_id}): a creation is still setting up {held}"
                );
            }
            held.is_some()
        };
        if is_held_by_creation() {
            return Ok(false);
        }
        tracing::info!(
            "[RESOURCE_CLEANUP] Cleaning stale resources for task \"{title}\" ({short_id})"
        );
        if let Some(session_id) = task.session_id.as_ref().filter(|id| !id.is_empty()) {
            self.end_session(session_id).await;
            if is_held_by_creation() {
                return Ok(false);
            }
        }
        self.delete_session_records(&task.id, ended_sessions)?;
        for folder in &folders {
            if !self.exists(folder).await {
                continue;
            }
            self.app.wait_for_churn_read(folder).await;
            let are_links_out = self.worktrees.clear_links(folder).await;
            if self.worktrees.is_creation_in_flight(folder) {
                tracing::info!(
                    "[RESOURCE_CLEANUP] Stopped cleaning task \"{title}\" ({short_id}): a creation started setting up {folder}"
                );
                return Ok(false);
            }
            if are_links_out {
                self.remove_worktree_folder(project_path, folder).await;
            } else {
                tracing::warn!(
                    "[RESOURCE_CLEANUP] Left {folder}: a linked folder would not come out"
                );
            }
        }
        branches.extend(branch_name.cloned());
        if branch_name != Some(&expected_branch) {
            branches.push(expected_branch);
        }
        if has_stale_fields {
            // Its commits are found again by this once the branch is gone.
            let head_sha = match branch_name {
                Some(branch) if self.app.holds_pr_identity(&task) => {
                    self.git.local_branch_sha(project_path, branch).await
                }
                _ => None,
            };
            self.update(TaskUpdateInput {
                worktree_path: Some(None),
                branch_name: Some(None),
                resolved_base_branch: Some(None),
                session_id: Some(None),
                head_sha: head_sha.map(Some),
                ..TaskUpdateInput::no_change(&task.id)
            })?;
        }
        Ok(true)
    }

    fn update(&self, change: TaskUpdateInput) -> Result<(), Caught> {
        self.tasks(|tasks| tasks.update(change).map(drop))
    }

    /// `ended_sessions` gets the ids first, because nothing else has them once the records are gone. Their folders
    /// go even when the records cannot be deleted.
    fn delete_session_records(
        &self,
        task_id: &str,
        ended_sessions: &mut Vec<String>,
    ) -> Result<(), Caught> {
        self.read(|connection, stamps| {
            let sessions = SessionRepository::new(connection, stamps);
            *ended_sessions = sessions.list_ids_for_task(task_id)?;
            sessions.delete_by_task_id(task_id)
        })
    }

    /// Ends the session and waits until it has. One that fails to is left as it is.
    async fn end_session(&self, session_id: &str) {
        if self.sessions.kill(session_id).is_err() {
            return;
        }
        let exited = self.sessions.await_exit(session_id);
        if self.sessions.remove(session_id).is_err() || exited.await.is_err() {
            return;
        }
        tracing::info!("[RESOURCE_CLEANUP] Removed PTY session {session_id}");
    }

    async fn exists(&self, path: &str) -> bool {
        let path = path.to_owned();
        self.disk.ask(move |files| files.stat(&path).is_ok()).await
    }

    async fn remove_worktree_folder(&self, project_path: &str, folder: &str) {
        let args = ["worktree", "remove", "--force", folder];
        if self.git.run_here(project_path, &args).await.is_err() {
            tracing::info!(
                "[RESOURCE_CLEANUP] git worktree remove failed, falling back to manual removal"
            );
            if let Err(error) = self.worktrees.remove_with_retry(folder).await {
                tracing::warn!("[RESOURCE_CLEANUP] Could not remove worktree directory: {error}");
                return;
            }
        }
        tracing::info!("[RESOURCE_CLEANUP] Removed worktree directory: {folder}");
    }

    /// Takes away the worktrees that finished tasks still have, because an earlier try failed. Answers how many
    /// went.
    ///
    /// # Errors
    /// When the project's rows cannot be read or written, or its repository cannot be reached.
    pub async fn retry_done_removals(
        &self,
        project_path: &str,
        left_running: &LeftRunning,
    ) -> Result<usize, Caught> {
        let left_over = self.read(|connection, stamps| {
            let tasks = TaskRepository::new(connection, stamps);
            let mut left_over = Vec::new();
            for lane_id in lanes_with_role(connection, stamps, SwimlaneRole::Done)? {
                left_over.extend(tasks.list_all_in_swimlane(&lane_id)?);
            }
            left_over.retain(|task| given(task.worktree_path.as_deref()).is_some());
            Ok(left_over)
        })?;
        if left_over.is_empty() {
            return Ok(0);
        }
        let removals = self.worktrees.removals(project_path).await?;
        let (mut cleaned, mut failed) = (0, 0);
        for task in left_over {
            let _lock = self.app.lock_task(&task.id).await;
            let Some(current) = self.tasks(|tasks| tasks.get_by_id(&task.id))? else {
                continue;
            };
            let Some(folder) = current
                .worktree_path
                .as_ref()
                .filter(|path| !path.is_empty())
            else {
                continue;
            };
            let (title, short_id) = (&task.title, short(&task.id));
            let moved = removals.move_aside(&current, folder, REMOVAL_TIMEOUT);
            let is_left_running = left_running.contains(&task.id);
            let removed =
                removals.remove_in_place(&current, folder, REMOVAL_TIMEOUT, is_left_running);
            let work = async move { Ok(moved.await? || removed.await?) };
            let label = format!("retry-remove-worktree:{short_id}");
            match removals.in_turn(label, Box::pin(work)).await {
                Ok(true) => {}
                Ok(false) => {
                    tracing::warn!(
                        "[RESOURCE_CLEANUP] Retry pass could not remove worktree for \"{title}\" ({short_id}) at {folder} - will retry on next project open"
                    );
                    failed += 1;
                    continue;
                }
                Err(error) => {
                    tracing::warn!(
                        "[RESOURCE_CLEANUP] Retry pass refused to remove worktree for \"{title}\" ({short_id}) at {folder}: {error}"
                    );
                    failed += 1;
                    continue;
                }
            }
            self.update(TaskUpdateInput {
                worktree_path: Some(None),
                ..TaskUpdateInput::no_change(&task.id)
            })?;
            tracing::info!(
                "[RESOURCE_CLEANUP] Retry pass cleaned Done-task worktree: {title} ({short_id})"
            );
            cleaned += 1;
        }
        if cleaned > 0 || failed > 0 {
            tracing::info!(
                "[RESOURCE_CLEANUP] Retry pass: cleaned {cleaned}, still-stuck {failed}"
            );
        }
        Ok(cleaned)
    }

    /// Takes away the folders in `.kangentic` that nothing on the board has any more.
    ///
    /// # Errors
    /// When the project's rows cannot be read.
    pub async fn prune_orphaned_folders(
        &self,
        project_path: &str,
        keep_session_ids: &HashSet<String>,
    ) -> Result<(), Caught> {
        let tasks = self.tasks(|tasks| {
            let mut all = tasks.list(None)?;
            all.extend(tasks.list_archived()?);
            Ok(all)
        })?;
        let task_count = tasks.len();
        let worktrees: HashSet<String> = tasks
            .iter()
            .filter_map(|task| worktree_folder_from_path(task.worktree_path.as_deref()))
            .collect();
        let has_worktree = |path: &str, name: &str| {
            worktrees.contains(name)
                || self.worktrees.is_creation_in_flight(path)
                || self.worktrees.is_spare(name)
        };
        let facts =
            OrphanWorktreeFacts::new(&self.worktrees, &self.git, &self.disk, project_path, &tasks);
        let swept = Swept {
            label: "worktree",
            folder: "worktrees",
            is_referenced: &has_worktree,
            task_count,
            set_aside: Some(SetAsideKind::Worktrees),
            worktrees: Some(facts),
        };
        self.prune_folder(project_path, swept).await;

        let mut sessions: HashSet<String> = tasks.iter().map(|task| task.id.clone()).collect();
        sessions.extend(tasks.iter().filter_map(|task| task.session_id.clone()));
        for session in self.sessions.list_sessions() {
            sessions.extend([session.id, session.task_id]);
        }
        let recorded = self
            .rows
            .sessions(|sessions| sessions.list_all_session_ids());
        sessions.extend(recorded.map_err(|error| caught(&error))?);
        let is_session =
            |_: &str, name: &str| sessions.contains(name) || keep_session_ids.contains(name);
        let is_task = |_: &str, name: &str| tasks.iter().any(|task| task.id == name);
        let others = [
            Swept {
                label: "session",
                folder: "sessions",
                is_referenced: &is_session,
                task_count,
                set_aside: None,
                worktrees: None,
            },
            Swept {
                label: "task",
                folder: "tasks",
                is_referenced: &is_task,
                task_count,
                set_aside: Some(SetAsideKind::Tasks),
                worktrees: None,
            },
            Swept {
                label: "artifact",
                folder: "artifacts",
                is_referenced: &is_task,
                task_count,
                set_aside: Some(SetAsideKind::Artifacts),
                worktrees: None,
            },
        ];
        for swept in others {
            self.prune_folder(project_path, swept).await;
        }
        Ok(())
    }

    async fn prune_folder(&self, project_path: &str, mut swept: Swept<'_, Worktrees, Runs>) {
        let platform = self.disk.platform;
        let label = swept.label;
        let parent = platform.join(&[project_path, ".kangentic", swept.folder]);
        let listed = parent.clone();
        let folders = self.disk.ask(move |files| {
            let mut names = files.names_in(&listed).ok()?;
            names.retain(|name| {
                let entry = files.link_stat(&platform.join(&[&listed, name]));
                entry.is_ok_and(|entry| entry.kind == EntryKind::Directory)
            });
            // As Node lists them. Windows has an order of its own, and gives it.
            if platform != Platform::Windows {
                names.sort_unstable();
            }
            Some(names)
        });
        // It was never made, when it cannot be read.
        let Some(folders) = folders.await else { return };
        let folder_count = folders.len();
        let mut orphans = Vec::new();
        let mut newest_age_ms = f64::INFINITY;
        for name in folders {
            let path = platform.join(&[&parent, &name]);
            if (swept.is_referenced)(&path, &name) {
                continue;
            }
            let asked = path.clone();
            let stat = self.disk.ask(move |files| {
                let stat = files.stat(&asked);
                stat.map_err(|error| disk_caught(&DiskError::new(&error, "stat", &asked)))
            });
            let stat = match stat.await {
                Ok(stat) => stat,
                Err(error) => {
                    tracing::warn!(
                        "[RESOURCE_CLEANUP] Skipping orphaned {label} directory (stat failed): {name} ({}): {error}",
                        disk_facts(&error)
                    );
                    continue;
                }
            };
            let age_ms = self.now_ms() - modified_ms(&stat);
            if age_ms < ORPHAN_GRACE_PERIOD_MS {
                tracing::info!(
                    "[RESOURCE_CLEANUP] Skipping recently modified {label} directory (grace period): {name}"
                );
                continue;
            }
            if let Some(facts) = &mut swept.worktrees
                && (facts.keeps_for_mark(&path, &name).await
                    || facts.keeps_foreign_worktree(&path, &name).await)
            {
                continue;
            }
            newest_age_ms = newest_age_ms.min(age_ms);
            orphans.push(name);
        }
        // What stays as another board's or somebody else's says nothing about this database, so it counts on
        // neither side.
        let kept = swept
            .worktrees
            .as_ref()
            .map_or(0, OrphanWorktreeFacts::kept_count);
        let own_count = folder_count - kept;
        if orphans.len() >= ORPHAN_REFUSAL_MINIMUM && orphans.len() * 2 > own_count {
            tracing::warn!(
                "[RESOURCE_CLEANUP] Refused to clear {} of {own_count} {label} directories: that is most of the folder, and this database may not be the one that made them",
                orphans.len()
            );
            self.report_refusal(&swept, &orphans, folder_count, newest_age_ms)
                .await;
            return;
        }
        for name in orphans {
            let path = platform.join(&[&parent, &name]);
            tracing::info!("[RESOURCE_CLEANUP] Removing orphaned {label} directory: {name}");
            if swept.worktrees.is_some() && !self.worktrees.clear_links(&path).await {
                tracing::warn!(
                    "[RESOURCE_CLEANUP] Kept {label} directory {name}: a linked folder would not come out"
                );
                continue;
            }
            if (swept.is_referenced)(&path, &name) {
                tracing::info!(
                    "[RESOURCE_CLEANUP] Kept {label} directory referenced since the sweep began: {name}"
                );
                continue;
            }
            if let Some(kind) = swept.set_aside {
                // One that cannot be moved stays. Deleting it instead would lose the only copy.
                self.worktrees
                    .move_into_set_aside(project_path, kind, &path)
                    .await;
            } else if let Err(error) = self.worktrees.remove_with_retry(&path).await {
                tracing::warn!(
                    "[RESOURCE_CLEANUP] Could not remove orphaned {label} directory: {name} ({}): {error}",
                    disk_facts(&error)
                );
            }
        }
    }

    /// Once for each kind of folder while the app runs.
    async fn report_refusal(
        &self,
        swept: &Swept<'_, Worktrees, Runs>,
        orphans: &[String],
        folder_count: usize,
        newest_age_ms: f64,
    ) {
        let label = swept.label;
        if !self.memory.refusals_reported.borrow_mut().insert(label) {
            return;
        }
        let mut sweep = IndexMap::from([
            ("orphans".to_owned(), json!(orphans.len())),
            ("directories".to_owned(), json!(folder_count)),
            (
                "newest_orphan_age".to_owned(),
                json!(age_bucket(newest_age_ms)),
            ),
            (
                "tasks".to_owned(),
                json!(task_count_bucket(swept.task_count)),
            ),
        ]);
        if let Some(facts) = &swept.worktrees {
            sweep.extend(facts.refusal_counts(orphans).await);
        }
        let error = Caught::named(
            "Error",
            &format!("Refused an orphan sweep of most of a {label} folder"),
        );
        self.reports.report_handled_error(
            &error,
            ReportDetails {
                tags: Tags::from([
                    ("source".to_owned(), "orphan_sweep_refused".to_owned()),
                    ("folder".to_owned(), label.to_owned()),
                ]),
                contexts: IndexMap::from([("orphan_sweep".to_owned(), sweep)]),
                fingerprint: Some(vec!["orphan-sweep-refused".to_owned(), label.to_owned()]),
                level: ReportLevel::Warning,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    /// The words are those of `pruneOrphanedDirectories`, for an error of Node's and for one with no facts.
    #[test]
    fn a_failed_delete_is_logged_with_its_code_number_and_call() {
        let missing = io::Error::from_raw_os_error(2);
        let caught = disk_caught(&DiskError::new(&missing, "rmdir", "/repo/one"));
        let errno = if cfg!(windows) { -4058 } else { -2 };
        assert_eq!(
            disk_facts(&caught),
            format!("code=ENOENT errno={errno} syscall=rmdir")
        );
        assert_eq!(
            disk_facts(&Caught::named("Error", "no")),
            "code=unknown errno=? syscall=?"
        );
    }
}
