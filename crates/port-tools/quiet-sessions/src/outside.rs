//! Everything else the manager asks of the world. None of it does anything.

use std::any::Any;
use std::io;
use std::path::Path;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Clock as TimersClock, CommandReader, TraceFiles};
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_analytics::analytics::umami::UmamiProps;
use kangentic_analytics::analytics::usage::UsageEvents;
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_pty_lifecycle::lifecycle::pty_kill::safe_kill_pty;
use kangentic_pty_lifecycle::main_thread::Tasks;
use kangentic_pty_lifecycle::pty_handle::PtyHandle;
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};
use kangentic_pty_lifecycle::readers::wsl_hook_inbox::{
    HookBridges, HookEvent, PlanApproval, PlanApprovalQuestion,
};
use kangentic_pty_output::process_tag::tag::WslShellSpec;
use kangentic_pty_output::process_tag::wsl::{WslReap, WslReapTask};
use kangentic_pty_sessions::manager::{
    AllSessions, DistroReaper, GracefulEnd, PtyKillReport, Shutdown,
};
use kangentic_pty_sessions::reports::network::{LookupError, Network};
use kangentic_shared_types::ExitSequenceStep;

const START_MS: u64 = 1_700_000_000_000;

/// Time that moves only when a test says so.
#[derive(Clone, Default)]
pub struct ManualClock(Arc<AtomicU64>);

impl ManualClock {
    pub fn milliseconds(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }

    pub fn move_to(&self, milliseconds: u64) {
        self.0.fetch_max(milliseconds, Ordering::Relaxed);
    }
}

impl TimersClock for ManualClock {
    fn now_ms(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "a moment is within 2^53")]
        let now = (START_MS + self.milliseconds()) as f64;
        now
    }

    fn elapsed(&self) -> Duration {
        Duration::from_millis(self.milliseconds())
    }
}

/// The same time, for what may be on any thread.
pub struct Time(pub ManualClock);

impl Clock for Time {
    fn now_ms(&self) -> i64 {
        i64::try_from(START_MS + self.0.milliseconds()).unwrap_or(i64::MAX)
    }
}

/// The tasks of the `LocalSet` of the test. Work for another thread runs here too.
pub struct ManualTasks;

impl Tasks for ManualTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(task);
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        tokio::task::spawn_local(async move { work() });
    }
}

/// The reports about starts of agents, each as what it is grouped by.
#[derive(Default)]
pub struct Heard(Mutex<Vec<String>>);

impl Heard {
    pub fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl ErrorReports for Heard {
    fn report_handled_error(&self, _: &Caught, details: ReportDetails) -> bool {
        let group = details.fingerprint.unwrap_or_default().join("/");
        let mut heard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        heard.push(group);
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// Whatever the manager says to it goes nowhere.
pub struct Silent;

impl Processes for Silent {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("{command} was started by a quiet session manager")
    }

    fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
        Err(SignalError::NoSuchProcess)
    }

    fn end_tree(&self, pid: u32) -> Child {
        unreachable!("the tree of {pid} was ended by a quiet session manager")
    }
}

impl ErrorReports for Silent {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

impl UsageEvents for Silent {
    fn track_event(&self, _: &str, _: Option<UmamiProps>) {}

    fn client_id(&self) -> Option<String> {
        None
    }
}

impl GapSource for Silent {
    fn mark(&self) -> GapMark {
        GapMark {
            host_run: None,
            seen: 0,
        }
    }

    fn since(&self, _: &GapMark) -> SchedulingGap {
        SchedulingGap::Unknown
    }
}

impl Network for Silent {
    fn is_offline(&self) -> bool {
        false
    }

    fn look_up(&self, _: &str) -> LocalBoxFuture<'static, Result<(), LookupError>> {
        Box::pin(std::future::ready(Ok(())))
    }
}

impl FileWatches for Silent {
    fn watch(&self, _: &str, _: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

impl TraceFiles for Silent {
    fn append_with_rotation(&self, _: &Path, _: String, _: u64) {}
    fn reset_rotation(&self, _: &Path) {}
    fn delete(&self, _: &Path) {}
}

impl CommandReader for Silent {
    fn opens_pull_request(&self, _: &str) -> bool {
        false
    }

    fn pushed_branch(&self, _: &str, _: bool) -> Option<String> {
        None
    }

    fn hook_detail_cap(&self) -> usize {
        200
    }
}

impl HookBridges for Silent {
    fn event_lines(&self, _: &HookEvent<'_>, _: &dyn Fn(&str)) -> Vec<String> {
        Vec::new()
    }

    fn background_shell_hint(&self, _: &str, _: &str) -> Option<String> {
        None
    }

    fn browser_policy(&self, _: &str, _: &str) -> Option<String> {
        None
    }

    fn design_edit(&self, _: &str, _: &str) -> Option<String> {
        None
    }

    fn plan_approval(&self, _: &PlanApprovalQuestion<'_>) -> Result<Option<PlanApproval>, Caught> {
        Ok(None)
    }
}

impl DistroReaper for Silent {
    fn reap(
        &self,
        _: WslShellSpec,
        _: Vec<WslReapTask>,
        _: Rc<dyn Fn(&str) -> bool>,
    ) -> LocalBoxFuture<'static, WslReap> {
        unreachable!("a quiet session manager has no WSL shell")
    }
}

/// A terminal ends within the call, with no time to exit by itself.
impl Shutdown for Silent {
    fn is_shutting_down(&self) -> bool {
        false
    }

    fn exit_drain_deadline(&self) -> Duration {
        Duration::from_millis(1500)
    }

    fn write_exit_sequence(&self, pty: &Rc<dyn PtyHandle>, steps: &[ExitSequenceStep]) {
        for step in steps {
            if let ExitSequenceStep::Keys(keys) = step {
                pty.write(keys);
            }
        }
    }

    fn end_gracefully(&self, end: GracefulEnd) -> LocalBoxFuture<'static, ()> {
        (end.clear_pty)();
        safe_kill_pty(&*end.pty);
        Box::pin(std::future::ready(()))
    }

    fn end_all(&self, _: AllSessions<'_>) -> PtyKillReport {
        PtyKillReport::default()
    }
}
