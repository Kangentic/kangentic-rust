//! `host-spawn-service.ts`: every program the host starts, except the terminals themselves.

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::process::CliStopMode;

use super::cli_runs::{CliRuns, PinRun};
use super::exec::run_host_exec;
use super::starter::ProgramStarter;
use crate::handled_errors::EmitEvent;
use crate::protocol::{CliSpawnParams, ExecAnswer, ExecRequest};

/// `HostSpawnService`. Lives on a tokio `LocalSet`, as the terminals do.
///
/// The original can also end the program that lists processes. On Windows no program does that here, and
/// elsewhere `ps` ends by itself.
pub trait SpawnService {
    /// Runs a program to its end.
    fn exec(&self, request: ExecRequest) -> LocalBoxFuture<'static, ExecAnswer>;

    /// Every process, as `ps` lists them. Empty when it did not answer.
    fn list_processes(&self) -> LocalBoxFuture<'static, Vec<ProcessInfo>>;

    fn start_cli(&self, params: CliSpawnParams);

    fn write_cli(&self, process_id: u64, data: &str);

    /// Ends the input of a run, after `data`.
    fn end_cli_input(&self, process_id: u64, data: Option<&str>);

    fn stop_cli(&self, process_id: u64, mode: CliStopMode);

    /// Stops every run that does not outlive the app.
    fn stop_all_cli(&self);

    /// The runs a shutdown waits for.
    fn live_cli_count(&self) -> usize;

    fn dispose(&self);
}

/// `LocalSpawnService`: starts them on the thread of its caller.
pub struct LocalSpawnService {
    runs: CliRuns,
    starter: ProgramStarter,
}

impl LocalSpawnService {
    #[must_use]
    pub fn new(emit: EmitEvent, pin_run: PinRun, starter: ProgramStarter) -> Self {
        Self {
            runs: CliRuns::new(emit, starter.clone(), pin_run),
            starter,
        }
    }
}

impl SpawnService for LocalSpawnService {
    fn exec(&self, request: ExecRequest) -> LocalBoxFuture<'static, ExecAnswer> {
        let starter = self.starter.clone();
        async move { run_host_exec(request, &starter).await }.boxed_local()
    }

    fn list_processes(&self) -> LocalBoxFuture<'static, Vec<ProcessInfo>> {
        (self.starter.list)()
    }

    fn start_cli(&self, params: CliSpawnParams) {
        self.runs.start(params);
    }

    fn write_cli(&self, process_id: u64, data: &str) {
        self.runs.write(process_id, data);
    }

    fn end_cli_input(&self, process_id: u64, data: Option<&str>) {
        self.runs.end_input(process_id, data);
    }

    fn stop_cli(&self, process_id: u64, mode: CliStopMode) {
        self.runs.stop(process_id, mode);
    }

    fn stop_all_cli(&self) {
        self.runs.stop_all();
    }

    fn live_cli_count(&self) -> usize {
        self.runs.live_count()
    }

    fn dispose(&self) {}
}
