//! What it takes to start a program for the app, shared by every kind of run.

use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_activity_tracking::background_shell::process_table::{PosixProcessTable, SystemStarter};
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{Child, Processes, SpawnOptions, SystemProcesses};
use kangentic_diagnostics::event_loop_lag::LagMonitor;

use super::own_executable::{OwnExecutables, SpawnKind, spawn_span_label};

/// Lists every process, with `ps`. A question that failed gives an empty list.
pub type ListProcesses = Arc<dyn Fn() -> BoxFuture<'static, Vec<ProcessInfo>> + Send + Sync>;

/// Starts programs and measures how long each start holds its thread.
#[derive(Clone)]
pub struct ProgramStarter {
    pub processes: Arc<dyn Processes>,
    pub platform: Platform,
    pub own: Arc<OwnExecutables>,
    pub list: ListProcesses,
    /// The monitor of the thread that starts them.
    pub monitor: Arc<LagMonitor>,
}

impl ProgramStarter {
    /// Starts programs on this computer.
    #[must_use]
    pub fn system(main_program: Option<String>, monitor: Arc<LagMonitor>) -> Self {
        let platform = Platform::current();
        let program = std::env::current_exe().unwrap_or_default();
        let program = program.to_string_lossy().into_owned();
        Self {
            processes: Arc::new(SystemProcesses),
            platform,
            own: Arc::new(OwnExecutables::new(
                program,
                main_program,
                platform,
                Arc::new(SystemFiles),
            )),
            list: Arc::new(|| async { PosixProcessTable::new(SystemStarter).list_all().await }.boxed()),
            monitor,
        }
    }

    /// Starts one, as a span of the monitor that is named for `executable`.
    pub(super) fn spawn(
        &self,
        kind: SpawnKind,
        executable: &str,
        caller: Option<&str>,
        command: &str,
        args: &[String],
        options: &SpawnOptions,
    ) -> Child {
        let label = spawn_span_label(kind, executable, self.platform, caller);
        let start = || self.processes.spawn(command, args, options);
        self.monitor.time_sync_work(&label, start)
    }
}
