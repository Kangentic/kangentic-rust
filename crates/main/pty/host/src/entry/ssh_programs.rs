//! Ends an `ssh` and what it started by the rules for every program of the app (`child-tree-stop.ts`).

use std::sync::Arc;

use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{ChildHandle, ExitStatus, Processes, Signal, SignalTarget};
use kangentic_agent_common::shared::child_tree_stop::{ChildTreeStopOptions, ChildTrees};
use kangentic_remote_link::process::StopMode;
use kangentic_remote_link::system_programs::StopTree;
use tokio::runtime::Handle;

/// A program of `remote-link`, as `ChildTrees` takes one.
struct SshProgram<HasEnded> {
    pid: u32,
    has_ended: HasEnded,
    processes: Arc<dyn Processes>,
}

impl<HasEnded: Fn() -> bool + Send + Sync> ChildHandle for SshProgram<HasEnded> {
    fn pid(&self) -> Option<u32> {
        Some(self.pid)
    }

    /// `ChildTrees` only asks whether it ended, so any code will do.
    fn exit_status(&self) -> ExitStatus {
        ExitStatus {
            code: (self.has_ended)().then_some(0),
            signal: None,
        }
    }

    fn write_stdin(&self, _: &[u8]) {}

    fn end_stdin(&self) {}

    fn kill(&self, signal: Signal) -> bool {
        // Its pid may name another process once it has ended.
        !(self.has_ended)()
            && self
                .processes
                .signal(SignalTarget::Process(self.pid), Some(signal))
                .is_ok()
    }
}

/// `runtime` waits between asking a program to end and ending it.
pub(super) fn stop_tree(
    processes: Arc<dyn Processes>,
    platform: Platform,
    runtime: Handle,
) -> StopTree {
    let trees = ChildTrees::new(Arc::clone(&processes), platform);
    Arc::new(move |tree, mode| {
        let _inside = runtime.enter();
        let leads_group = tree.leads_group;
        let program = SshProgram {
            pid: tree.pid,
            has_ended: move || tree.has_ended(),
            processes: Arc::clone(&processes),
        };
        stop(&trees, Arc::new(program), leads_group, mode);
    })
}

fn stop(trees: &ChildTrees, child: Arc<dyn ChildHandle>, leads_group: bool, mode: StopMode) {
    let options = ChildTreeStopOptions::leading_group(leads_group);
    match mode {
        StopMode::Tree => trees.stop_child_tree(&child, options),
        StopMode::TreeNow => trees.kill_child_tree_now(&*child, options),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    #[cfg(target_os = "linux")]
    use kangentic_agent_common::process::SystemProcesses;
    #[cfg(target_os = "linux")]
    use kangentic_remote_link::process::{
        ProgramEvent, ProgramExit, ProgramInput, ProgramStart, ProgramStarter as _,
    };
    #[cfg(target_os = "linux")]
    use kangentic_remote_link::system_programs::SystemPrograms;

    use super::*;
    use crate::spawn::testing::FakeProcesses;

    /// Stops a made-up `ssh` that leads no group. It ends by itself after `ends_after`.
    async fn stopped(
        platform: Platform,
        mode: StopMode,
        ends_after: Duration,
    ) -> Arc<FakeProcesses> {
        let processes = Arc::<FakeProcesses>::default();
        let trees = ChildTrees::new(Arc::clone(&processes) as Arc<dyn Processes>, platform);
        let ended = Arc::new(AtomicBool::new(ends_after.is_zero()));
        let has_ended = Arc::clone(&ended);
        let program = SshProgram {
            pid: 77,
            has_ended: move || has_ended.load(Ordering::SeqCst),
            processes: Arc::clone(&processes) as Arc<dyn Processes>,
        };
        stop(&trees, Arc::new(program), false, mode);
        tokio::time::sleep(ends_after).await;
        ended.store(true, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_secs(5)).await;
        processes
    }

    /// Real programs: a shell that leads a group, with a child that holds its output open. The end
    /// of the events shows that the child is gone too.
    #[cfg(target_os = "linux")]
    #[tokio::test]
    #[ignore = "needs the VM"]
    async fn a_real_program_and_what_it_started_are_ended_together() {
        let stop = stop_tree(
            Arc::new(SystemProcesses),
            Platform::Linux,
            Handle::current(),
        );
        let programs = SystemPrograms::new(stop);
        for (mode, signal) in [(StopMode::Tree, "SIGTERM"), (StopMode::TreeNow, "SIGKILL")] {
            let line = "sleep 60 & echo up; wait";
            let mut program = programs
                .start(ProgramStart {
                    program: "/bin/sh".to_owned(),
                    args: vec!["-c".to_owned(), line.to_owned()],
                    folder: None,
                    env: std::env::vars().collect(),
                    input: ProgramInput::Closed,
                    reads_output: true,
                    leads_group: true,
                })
                .unwrap();
            let limit = Duration::from_secs(30);
            let ended = tokio::time::timeout(limit, async {
                while let Some(event) = program.events.recv().await {
                    match event {
                        ProgramEvent::Output(_) => program.stop.stop(mode),
                        ProgramEvent::Closed(exit) => return Some(exit),
                        _ => {}
                    }
                }
                None
            });
            let expected = ProgramExit::Signal(signal.to_owned());
            assert_eq!(ended.await.unwrap(), Some(expected), "{mode:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_ssh_is_asked_to_end_and_then_made_to_and_its_number_is_not_used_after_that() {
        let to_process = |signal| (SignalTarget::Process(77), Some(signal));
        let long = Duration::from_secs(3);
        let slow = stopped(Platform::Linux, StopMode::Tree, long).await;
        assert_eq!(
            slow.signals(),
            [to_process(Signal::Terminate), to_process(Signal::Kill)]
        );
        let quick = stopped(Platform::Linux, StopMode::Tree, Duration::from_millis(500)).await;
        assert_eq!(quick.signals(), [to_process(Signal::Terminate)]);
        let now = stopped(Platform::Linux, StopMode::TreeNow, long).await;
        assert_eq!(now.signals(), [to_process(Signal::Kill)]);
        for mode in [StopMode::Tree, StopMode::TreeNow] {
            let over = stopped(Platform::Linux, mode, Duration::ZERO).await;
            assert_eq!(over.signals(), []);
            let on_windows = stopped(Platform::Windows, mode, long).await;
            assert_eq!(on_windows.lines(), ["taskkill /pid 77 /T /F"]);
            let over = stopped(Platform::Windows, mode, Duration::ZERO).await;
            assert_eq!(over.lines(), [""; 0]);
        }
    }
}
