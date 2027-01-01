//! What it takes to start a program for the app, shared by every kind of run.

use std::sync::Arc;

use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use kangentic_activity_tracking::background_shell::process_table::{
    PosixProcessTable, SystemStarter, WindowsProcessTable,
};
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{Child, Processes, SpawnOptions};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;

use super::own_executable::{OwnExecutables, SpawnKind, spawn_span_label};

/// Lists every process, with `ps` or a `PowerShell` that stays. A question that failed gives an empty list.
pub type ListProcesses = Arc<dyn Fn() -> BoxFuture<'static, Vec<ProcessInfo>> + Send + Sync>;

/// `createProcessTreeProbe()`
fn list_with_a_program(platform: Platform) -> ListProcesses {
    if platform == Platform::Windows {
        let table = Arc::new(WindowsProcessTable::new(SystemStarter));
        Arc::new(move || {
            let table = Arc::clone(&table);
            async move { table.list_all().await }.boxed()
        })
    } else {
        Arc::new(|| async { PosixProcessTable::new(SystemStarter).list_all().await }.boxed())
    }
}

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
    /// Starts programs on this computer, through `processes`.
    #[must_use]
    pub fn system(
        processes: Arc<dyn Processes>,
        main_program: Option<String>,
        monitor: Arc<LagMonitor>,
    ) -> Self {
        let platform = Platform::current();
        let program = std::env::current_exe().unwrap_or_default();
        let program = program.to_string_lossy().into_owned();
        Self {
            processes,
            platform,
            own: Arc::new(OwnExecutables::new(
                program,
                main_program,
                platform,
                Arc::new(SystemFiles),
            )),
            list: list_with_a_program(platform),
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
