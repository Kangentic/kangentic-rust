//! What the end of a task asks of the rest of the app. `system.rs` has the real ones.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::agent::wsl_distro::WslDistroFacts;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_automations::AbortSignal;
use kangentic_automations::stop_script::TerminalStopTask;
use kangentic_git_core::worktree::worktree_head::WorktreeHead;
use kangentic_git_worktrees::git::remote_worktree::{RemoteWorktreeOwnership, WorktreeOwner};
use kangentic_git_worktrees::removal::worktree_removal::{
    WorktreeRemovalOptions, WorktreeRemovalProfile,
};
use kangentic_pty_output::process_tag::reap::LeftoverEntry;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use kangentic_transition_engine::cleanup::cleanup_outside::{EndedTask, LateEntries, SessionEnds};

use crate::app::{Failure, Sessions};
use crate::command_terminals::command_terminal_leftovers::ReapReportHold;
use crate::worktrees::task_git::outside::{Held, Work};

/// `TaskReapCaller`: who looks for what a task left running. A report names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReapCaller {
    DoneMove,
    TaskCleanup,
    McpDelete,
    ProjectDelete,
    StartupSweep,
    CommandTerminal,
    LostCommandTerminal,
    LeftoverList,
}

impl ReapCaller {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DoneMove => "done_move",
            Self::TaskCleanup => "task_cleanup",
            Self::McpDelete => "mcp_delete",
            Self::ProjectDelete => "project_delete",
            Self::StartupSweep => "startup_sweep",
            Self::CommandTerminal => "command_terminal",
            Self::LostCommandTerminal => "lost_command_terminal",
            Self::LeftoverList => "leftover_list",
        }
    }
}

/// The arguments of `reapTaskProcesses`.
#[derive(Clone)]
pub struct ReapRequest {
    pub project_path: Option<String>,
    pub tasks: Vec<EndedTask>,
    /// Off, it only says what it finds.
    pub stop: bool,
    /// The distros that the tasks ran a CLI in.
    pub wsl_distros: Vec<String>,
    pub caller: ReapCaller,
    pub report_hold: Option<Rc<dyn ReapReportHold>>,
    /// Told that it did not get to the end.
    pub on_incomplete: Rc<dyn Fn()>,
    /// Told what it finds after its answer.
    pub on_late: LateEntries,
}

/// `sessionManager`, for a task that ends.
pub trait TaskSessions: Sessions + SessionEnds {
    /// `removeByTaskId`: ends every terminal of the task, and answers once their processes are gone.
    fn remove_by_task_id(
        &self,
        task_id: &str,
        keep_shell_panes: bool,
    ) -> LocalBoxFuture<'static, ()>;

    /// `reapTaskProcesses`
    fn reap_task_processes(
        &self,
        request: ReapRequest,
    ) -> LocalBoxFuture<'static, Result<Vec<LeftoverEntry>, Caught>>;

    /// `checkReportedProcesses`: whether each still runs. `None` when nobody can tell.
    fn check_reported_processes(
        &self,
        processes: Vec<ProcessIdentity>,
    ) -> LocalBoxFuture<'static, Vec<Option<bool>>>;
}

/// `stopBeforeReap`: a project's Stop script. It never fails.
pub trait TerminalStops {
    fn stop_before_reap<'a>(
        &'a self,
        project_path: Option<&'a str>,
        tasks: &'a [TerminalStopTask],
        signal: Option<&'a AbortSignal>,
    ) -> LocalBoxFuture<'a, ()>;
}

/// `stopWorktreePreviews`: the previews of the app itself that development builds start.
pub trait WorktreePreviews {
    fn stop<'a>(&'a self, worktree_paths: &'a [String]) -> LocalBoxFuture<'a, ()>;
}

/// `endDesignAgentFor`
pub trait DesignAgentEnds {
    fn end_for(
        &self,
        project_id: Option<&str>,
        task_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// `discardAnnotationDraft(projectPath, taskId, { retire })`
pub trait DraftRemoval {
    fn discard(
        &self,
        project_path: &str,
        task_id: &str,
        retire: bool,
    ) -> LocalBoxFuture<'static, Result<(), Failure>>;
}

/// `waitForChurnRead`: a count of changed lines that still runs holds files of the folder open.
pub trait ChurnReads {
    fn wait_for_churn_read<'a>(&'a self, folder: &'a str) -> LocalBoxFuture<'a, ()>;
}

/// The Linux systems on this computer.
pub trait Distros {
    /// `isWslDistroRunning`
    fn is_running<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, bool>;

    /// `resolveWslDistroFacts`
    fn facts<'a>(&'a self, distro: &'a str) -> LocalBoxFuture<'a, Result<WslDistroFacts, Failure>>;
}

/// The worktrees, as far as their removal asks them.
pub trait RemovableWorktrees {
    /// `remoteWorktreeBackendFor(projectPath) !== null`: the project is on another computer.
    fn is_on_host(&self, project_path: &str) -> bool;

    /// `worktreeOwnership`, of the project's host. `None` for a project on this computer.
    fn ownership<'a>(
        &'a self,
        project_path: &'a str,
        worktree_path: &'a str,
        owner: &'a WorktreeOwner,
    ) -> Work<'a, Option<RemoteWorktreeOwnership>>;

    /// `readWorktreeHead`
    fn head<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, WorktreeHead>;

    /// `waitForWorktreeCreation`
    fn wait_for_creation<'a>(&'a self, worktree_path: &'a str) -> LocalBoxFuture<'a, ()>;

    /// `prepareWorktreeForRemoval`
    fn prepare<'a>(
        &'a self,
        worktree_path: &'a str,
        profile: WorktreeRemovalProfile,
    ) -> LocalBoxFuture<'a, ()>;

    /// `new WorktreeManager(projectPath)`
    fn remover<'a>(&'a self, project_path: &'a str) -> Work<'a, Rc<dyn WorktreeRemover>>;

    /// `withLock`, after everything a user waits for. The work that has it ends when the answer is dropped.
    fn lock_in_background(&self, project_path: &str, label: String) -> Work<'static, Held>;

    /// `scheduleRemovedWorktreeDeletion`
    fn schedule_deletion(&self, project_path: &str);
}

/// `WorktreeManager`, as far as a removal asks it.
pub trait WorktreeRemover {
    /// `removeWorktree`: whether it is gone.
    fn remove<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool>;

    /// `moveWorktreeAside`: whether it was moved.
    fn move_aside<'a>(
        &'a self,
        worktree_path: &'a str,
        options: &'a WorktreeRemovalOptions,
    ) -> Work<'a, bool>;

    /// `pruneWorktrees`
    fn prune(&self) -> Work<'_, ()>;

    /// `removeBranch`
    fn remove_branch<'a>(&'a self, branch_name: &'a str) -> LocalBoxFuture<'a, ()>;
}
