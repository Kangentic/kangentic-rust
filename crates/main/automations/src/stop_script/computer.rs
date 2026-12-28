//! What the Stop script asks for, on this computer. Nothing here decides.

use std::fmt;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_browser_sessions::design_browser::DesignBrowser;
use kangentic_browser_sessions::lanes::LaneManager;
use kangentic_browser_sessions::registry::PaneUnregisterReason;
use kangentic_config::config::BoardConfigManager;
use kangentic_git_core::Git;
use kangentic_git_core::spawn_with_abort::{SpawnTarget, SpawnWithAbortOptions};
use kangentic_pty_output::process_tag::reap::TaskProbe;

use super::{ProbedTask, ScriptRun, StopScriptHost};
use crate::abort::TokenOf;
use crate::app::Failure;
use crate::started::timer_delay;

/// `sessionManager.probeTaskProcesses`
pub type TaskProbes = Rc<
    dyn Fn(
        &str,
        Vec<ProbedTask>,
        bool,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<TaskProbe>>, Failure>>,
>;

/// The parts of the app that a Stop script runs with.
#[derive(Clone)]
pub struct StopScriptComputer {
    /// Runs its line of the shell.
    pub git: Git,
    pub boards: Arc<BoardConfigManager>,
    pub lanes: Arc<LaneManager>,
    pub design_browser: Arc<DesignBrowser>,
    pub probes: TaskProbes,
}

impl StopScriptHost for StopScriptComputer {
    fn stop_script(&self, project_path: &str) -> Option<String> {
        self.boards.stop_script_for_path(Path::new(project_path))
    }

    fn run_script(&self, run: ScriptRun) -> LocalBoxFuture<'static, Result<(), Failure>> {
        let git = self.git.clone();
        Box::pin(async move {
            let stop = TokenOf::from(&run.signal);
            let target = SpawnTarget {
                command: &run.command,
                args: None,
                cwd: &run.folder,
                label: run.label,
                signal_kill_asserts_timeout: false,
            };
            let options = SpawnWithAbortOptions {
                signal: Some(stop.token.clone()),
                env: Some(run.env),
                ..SpawnWithAbortOptions::within(timer_delay(run.timeout_ms))
            };
            git.spawn_with_abort(target, options).await?;
            Ok(())
        })
    }

    fn folder_exists(&self, folder: &str) -> LocalBoxFuture<'static, bool> {
        let folder = folder.to_owned();
        Box::pin(async move { tokio::fs::metadata(folder).await.is_ok() })
    }

    fn probe(
        &self,
        project_path: &str,
        tasks: Vec<ProbedTask>,
        connections: bool,
    ) -> LocalBoxFuture<'static, Result<Option<Vec<TaskProbe>>, Failure>> {
        (self.probes)(project_path, tasks, connections)
    }

    fn close_offscreen_pages(&self, task_id: &str) -> usize {
        let reason = PaneUnregisterReason::LaneDestroyed;
        self.lanes.destroy_for_owner(task_id, reason) + self.design_browser.close(task_id, reason)
    }
}

impl fmt::Debug for StopScriptComputer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StopScriptComputer")
            .finish_non_exhaustive()
    }
}
