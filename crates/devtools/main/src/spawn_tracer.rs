//! Times every start of a program, so the lag report counts the starts by who wanted them.
//!
//! On Windows a start holds the thread that makes it until the process is there. The original patches the one
//! method every start of Node goes through. Here the app gives [`TracedProcesses`] to whatever starts
//! programs. The span is `spawn:<program>:<callers>`.

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_common::utility_process::off_main_cli::DescribeSpawnCaller;
use kangentic_diagnostics::clock::MeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;

/// `installSpawnTracer()`
pub struct TracedProcesses {
    pub inner: Arc<dyn Processes>,
    pub monitor: Arc<LagMonitor>,
    pub clock: Arc<dyn MeasuringClock>,
    pub describe_caller: DescribeSpawnCaller,
    pub platform: Platform,
}

impl Processes for TracedProcesses {
    fn spawn(&self, command: &str, args: &[String], options: &SpawnOptions) -> Child {
        let started = self.clock.elapsed_ms();
        let child = self.inner.spawn(command, args, options);
        let program = program_name(command, options.shell, self.platform);
        let caller = (self.describe_caller)().unwrap_or_else(|| "unknown".to_owned());
        // The original too counts the time it takes to find the caller.
        let elapsed = self.clock.elapsed_ms() - started;
        (self.monitor).record_sync_span(&format!("spawn:{program}:{caller}"), elapsed);
        child
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        self.inner.signal(target, signal)
    }

    fn end_tree(&self, pid: u32) -> Child {
        self.inner.end_tree(pid)
    }
}

/// The program without its folder and ending. Behind a shell that is the shell.
fn program_name(command: &str, shell: bool, platform: Platform) -> &str {
    if shell {
        return if platform.is_windows() { "cmd" } else { "sh" };
    }
    let name = platform.basename(command);
    let ending = (name.len().checked_sub(4)).and_then(|at| name.split_at_checked(at));
    let name = match ending {
        Some((stem, ending))
            if [".exe", ".cmd", ".bat"]
                .iter()
                .any(|known| ending.eq_ignore_ascii_case(known)) =>
        {
            stem
        }
        _ => name,
    };
    if name.is_empty() { "unknown" } else { name }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_diagnostics::clock::SystemMeasuringClock;
    use std::sync::Mutex;

    /// Starts nothing.
    #[derive(Default)]
    struct NoProcesses(Mutex<Vec<String>>);

    impl Processes for NoProcesses {
        fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
            crate::lock(&self.0).push(command.to_owned());
            crate::testing::silent_child()
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            Err(SignalError::NotPermitted)
        }
    }

    /// Ends trees its own way, as the system's processes do, and ends none here.
    #[derive(Default)]
    struct HeldTrees(Mutex<Vec<u32>>);

    impl Processes for HeldTrees {
        fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
            panic!("{command} was started to end a tree")
        }

        fn signal(&self, _: SignalTarget, _: Option<Signal>) -> Result<(), SignalError> {
            Ok(())
        }

        fn end_tree(&self, pid: u32) -> Child {
            crate::lock(&self.0).push(pid);
            crate::testing::silent_child()
        }
    }

    #[tokio::test]
    async fn ends_a_tree_the_way_the_processes_behind_it_do() {
        let clock: Arc<dyn MeasuringClock> = Arc::new(SystemMeasuringClock::default());
        let inner = Arc::new(HeldTrees::default());
        let traced = TracedProcesses {
            inner: Arc::clone(&inner) as Arc<dyn Processes>,
            monitor: Arc::new(LagMonitor::new(Arc::clone(&clock))),
            clock,
            describe_caller: Arc::new(|| None),
            platform: Platform::Windows,
        };
        traced.end_tree(7);
        assert_eq!(*crate::lock(&inner.0), [7]);
    }

    #[test]
    fn names_the_program() {
        let windows = |command| program_name(command, false, Platform::Windows);
        assert_eq!(windows(r"C:\Program Files\Git\cmd\git.EXE"), "git");
        assert_eq!(windows("claude.cmd"), "claude");
        assert_eq!(windows(".exe"), "unknown");
        assert_eq!(windows(""), "unknown");
        assert_eq!(windows("é.x"), "é.x");
        assert_eq!(
            program_name("/usr/bin/node", false, Platform::Linux),
            "node"
        );
        assert_eq!(program_name("git status", true, Platform::Windows), "cmd");
        assert_eq!(program_name("git status", true, Platform::MacOs), "sh");
    }

    #[tokio::test]
    async fn counts_a_start_under_its_program_and_its_caller() {
        let clock: Arc<dyn MeasuringClock> = Arc::new(SystemMeasuringClock::default());
        let monitor = Arc::new(LagMonitor::new(Arc::clone(&clock)));
        let inner = Arc::new(NoProcesses::default());
        let traced = |describe_caller: DescribeSpawnCaller| TracedProcesses {
            inner: Arc::clone(&inner) as Arc<dyn Processes>,
            monitor: Arc::clone(&monitor),
            clock: Arc::clone(&clock),
            describe_caller,
            platform: Platform::Linux,
        };
        monitor.start();
        traced(Arc::new(|| Some("refresh<load".to_owned()))).spawn(
            "git",
            &[],
            &SpawnOptions::default(),
        );
        traced(Arc::new(|| None)).spawn("git", &[], &SpawnOptions::default());
        monitor.stop();
        let labels = monitor.sync_work_by_label();
        assert!(labels.contains_key("spawn:git:refresh<load"));
        assert!(labels.contains_key("spawn:git:unknown"));
        assert_eq!(*crate::lock(&inner.0), ["git", "git"]);
        let signalled = traced(Arc::new(|| None)).signal(SignalTarget::Process(1), None);
        assert_eq!(signalled, Err(SignalError::NotPermitted));
    }
}
