//! The app's own parts that its clean-up ends: the real [`CleanUpApp`].

use std::cell::OnceCell;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use kangentic_agent_common::agent::cli_print::CliRuns;
use kangentic_agents_antigravity_qwen::pop_out::PopOutWindowManager;
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_app_config::config::{BoardConfigManager, ConfigManager};
use kangentic_app_config::databases::Databases;
use kangentic_app_config::disk::Disk;
use kangentic_browser_sessions::idle_sweep::IdleBrowserSweep;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::registry::PaneRegistry;
use kangentic_git_core::diff_watcher::DiffWatcher;
use kangentic_git_worktrees::spare_worktree::SpareWorktreePool;
use kangentic_pty_sessions::reports::abandoned::record_abandoned_launches;
use kangentic_search_index::answer_session_pool::AnswerSessionPool;
use kangentic_transitions::terminal_submit_scheduler::TerminalSubmitScheduler;

use super::clean_up::{CleanUpApp, CleanUpStep, StepError};
use crate::announcements::Announcements;
use crate::program::Program;
use crate::updater::Updater;

/// The program, for the parts that are made before it.
pub type ProgramSlot = Rc<OnceCell<Weak<Program>>>;

/// What the app's messages give the clean-up.
pub trait OpenProject {
    /// `stopAccounts`
    fn stop_accounts(&self);

    /// `stopMetricsSnapshotTimer`
    fn stop_metrics_snapshots(&self);

    /// `getCurrentProjectId`
    fn id(&self) -> Option<String>;

    /// `deleteProjectFromIndex`
    ///
    /// # Errors
    /// When the global database refuses.
    fn delete_from_index(&self, project_id: &str) -> Result<(), StepError>;
}

/// `getShutdownDependencies()` and what `shutdown.ts` imports.
pub struct AppParts<Primed> {
    /// Filled once the program is made, which takes this clean-up with it.
    pub program: ProgramSlot,
    pub messages: Rc<dyn OpenProject>,
    pub settings: ConfigManager,
    pub board: BoardConfigManager,
    pub databases: Arc<Databases>,
    pub updater: Rc<Updater>,
    pub announcements: Rc<Announcements>,
    pub browser_panes: Arc<PaneRegistry>,
    pub lanes: Arc<LaneManager>,
    pub idle_browsers: Arc<IdleBrowserSweep>,
    pub pop_outs: Rc<PopOutWindowManager>,
    pub answer_sessions: AnswerSessionPool<Primed>,
    pub cli_runs: Arc<CliRuns>,
    pub spare_worktrees: Arc<SpareWorktreePool>,
    pub diff_watcher: Arc<DiffWatcher>,
    pub terminal_submits: Rc<TerminalSubmitScheduler>,
    pub disk: Arc<dyn Disk>,
    /// `ABANDONED_LAUNCHES_FILE_PATH`
    pub abandoned_launches_file: PathBuf,
}

impl<Primed: Send + 'static> CleanUpApp for AppParts<Primed> {
    fn run(&self, step: CleanUpStep) -> Result<(), StepError> {
        match step {
            CleanUpStep::FlushProjectSettings => self.settings.flush_unwritten_project_overrides(),
            CleanUpStep::ClearPendingTimers => {
                if let Some(program) = self.program.get().and_then(Weak::upgrade) {
                    program.clear_pending_timers()?;
                }
            }
            CleanUpStep::StopUpdaterTimers => self.updater.stop_timers(),
            CleanUpStep::StopAnnouncementTimers => self.announcements.stop_timers(),
            CleanUpStep::StopMetricsSnapshotTimer => self.messages.stop_metrics_snapshots(),
            CleanUpStep::StopIdleBrowserSweep => self.idle_browsers.stop(),
            CleanUpStep::StopAccounts => self.messages.stop_accounts(),
            CleanUpStep::DetachBrowserPanes => self.browser_panes.detach_all(),
            CleanUpStep::DestroyLanes => self.lanes.destroy_all(),
            CleanUpStep::DestroyPopOuts => self.pop_outs.destroy_all(),
            CleanUpStep::DisposeAnswerSessions => self.answer_sessions.dispose_all(),
            CleanUpStep::StopCliRuns => self.cli_runs.stop_all_cli_runs(),
            CleanUpStep::AbortSpareWorktrees => self.spare_worktrees.abort_all_builds(),
            CleanUpStep::DetachBoardConfig => self.board.detach(),
            CleanUpStep::CloseDiffWatcher => self.diff_watcher.close_all(),
            CleanUpStep::CancelTerminalSubmits => self.terminal_submits.cancel_all(),
            CleanUpStep::CloseDatabases => self.databases.close_all(),
        }
        Ok(())
    }

    fn record_abandoned_launches(&self, launches: &[Tags]) -> Result<(), StepError> {
        record_abandoned_launches(&*self.disk, &self.abandoned_launches_file, launches)?;
        Ok(())
    }

    fn open_project_id(&self) -> Option<String> {
        self.messages.id()
    }

    fn delete_project_from_index(&self, project_id: &str) -> Result<(), StepError> {
        self.messages.delete_from_index(project_id)
    }
}
