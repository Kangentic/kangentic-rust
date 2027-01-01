//! Ends the app by force when a quit takes too long (`startHardShutdownFailsafe` of `shutdown.ts`).

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::Timers;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{Processes, Signal, SignalTarget};

use super::HARD_SHUTDOWN_DEADLINE;

/// The process this app runs in, and its end. Each answers whether it was done, for whoever is still there to ask.
pub trait OwnProcess {
    /// `taskkill /PID <own> /T /F`: this process and all it started. Waits for it.
    fn kill_tree(&self) -> bool;

    /// `SIGKILL` for the process group that this process leads. There is none when it leads none.
    fn kill_group(&self) -> bool;

    /// `SIGKILL` for this process.
    fn kill_self(&self) -> bool;

    /// `process.exit(code)`
    fn exit(&self, code: i32);
}

/// The real one.
pub struct ThisProcess {
    processes: Arc<dyn Processes>,
}

impl ThisProcess {
    #[must_use]
    pub fn new(processes: Arc<dyn Processes>) -> Self {
        Self { processes }
    }

    fn kill(&self, target: SignalTarget) -> bool {
        self.processes.signal(target, Some(Signal::Kill)).is_ok()
    }
}

/// All that this process started, then this process. It does it on this thread, because no other one may get to it any more.
#[cfg(windows)]
fn end_own_tree() -> bool {
    use kangentic_run_guard::Fence;

    let own_tree = Fence::here().hold_tree(std::process::id());
    own_tree.is_ok_and(|tree| tree.end().is_root_gone)
}

#[cfg(not(windows))]
const fn end_own_tree() -> bool {
    false
}

impl OwnProcess for ThisProcess {
    fn kill_tree(&self) -> bool {
        end_own_tree()
    }

    fn kill_group(&self) -> bool {
        self.kill(SignalTarget::Group(std::process::id()))
    }

    fn kill_self(&self) -> bool {
        self.kill(SignalTarget::Process(std::process::id()))
    }

    fn exit(&self, code: i32) {
        std::process::exit(code);
    }
}

/// `startHardShutdownFailsafe(onFired)`. `on_fired` runs right before the end, to leave a record of it.
pub fn start_hard_failsafe(
    timers: &Timers,
    process: Rc<dyn OwnProcess>,
    platform: Platform,
    on_fired: impl FnOnce() + 'static,
) {
    timers.after(HARD_SHUTDOWN_DEADLINE, move || {
        tracing::error!("[SHUTDOWN] hard-failsafe:fired");
        // The original catches what this throws: the end comes whatever happens here.
        let _ = catch_unwind(AssertUnwindSafe(on_fired));
        if platform.is_windows() {
            if process.kill_tree() {
                tracing::error!("[SHUTDOWN] taskkill:done");
            }
        } else if !process.kill_group() {
            // This process leads no group, so the first one reached nobody.
            process.kill_self();
        }
        process.exit(1);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::ManualClock;
    use kangentic_port_fixtures::load;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Noted {
        refuses: Vec<String>,
        done: RefCell<Vec<String>>,
    }

    impl Noted {
        fn end(&self, name: &str) -> bool {
            self.done.borrow_mut().push(name.to_owned());
            !self.refuses.iter().any(|refused| refused == name)
        }
    }

    impl OwnProcess for Noted {
        fn kill_tree(&self) -> bool {
            self.end("tree")
        }

        fn kill_group(&self) -> bool {
            self.end("group SIGKILL")
        }

        fn kill_self(&self) -> bool {
            self.end("self SIGKILL")
        }

        fn exit(&self, code: i32) {
            self.end(&format!("exit {code}"));
        }
    }

    fn run(refuses: Vec<String>, platform: Platform, after_ms: u64) -> Vec<String> {
        let clock = ManualClock::at(0);
        let timers = Timers::new(clock.clone());
        let process = Rc::new(Noted {
            refuses,
            ..Noted::default()
        });
        let told = process.clone();
        start_hard_failsafe(&timers, process.clone(), platform, move || {
            told.end("told");
        });
        clock.pass(&timers, after_ms);
        process.done.take()
    }

    // runs-here: its process only takes notes, and `run` shares its name with a function the scan suspects
    #[test]
    fn ends_the_app_as_the_original_after_six_seconds() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "failsafe-linux") {
            case.assert_returns(&run(case.argument(0), Platform::Linux, case.argument(1)));
        }
    }

    // runs-here: its process only takes notes, and `run` shares its name with a function the scan suspects
    #[test]
    fn a_record_that_breaks_does_not_stop_the_end() {
        let clock = ManualClock::at(0);
        let timers = Timers::new(clock.clone());
        let process = Rc::new(Noted::default());
        start_hard_failsafe(&timers, process.clone(), Platform::Windows, || {
            panic!("no record")
        });
        clock.pass(&timers, 6000);
        assert_eq!(process.done.take(), ["tree", "exit 1"]);
    }

    /// Holds the file for the number of the program that the hung app has started.
    #[cfg(target_os = "linux")]
    const HUNG_APP: &str = "KANGENTIC_TEST_HUNG_APP";

    /// What the test below runs this program for once more: an app that has started a program and hangs.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs the VM"]
    fn hangs_until_it_ends_itself() {
        use kangentic_agent_common::process::SystemProcesses;

        let Some(file) = std::env::var_os(HUNG_APP) else {
            return;
        };
        let started = std::process::Command::new("sleep").arg("300").spawn();
        std::fs::write(file, started.unwrap().id().to_string()).unwrap();
        let clock = ManualClock::at(0);
        let timers = Timers::new(clock.clone());
        let process = Rc::new(ThisProcess::new(Arc::new(SystemProcesses)));
        start_hard_failsafe(&timers, process, Platform::current(), || {});
        clock.pass(&timers, 6000);
    }

    /// The app of a desktop leads a group of its own, and one that a shell script started does not.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs the VM"]
    fn a_hung_app_ends_with_its_group_and_alone_when_it_leads_none() {
        use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};

        let runs = |pid: &str| {
            let command = std::fs::read(format!("/proc/{pid}/cmdline"));
            command.is_ok_and(|command| !command.is_empty())
        };
        for leads_a_group in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("program");
            let mut app = std::process::Command::new(std::env::current_exe().unwrap());
            // What it printed would land in the middle of the lines by which the container counts the tests.
            app.args(["quit::failsafe::tests::hangs_until_it_ends_itself"])
                .args(["--exact", "--ignored"])
                .env(HUNG_APP, &file)
                .stdout(std::process::Stdio::null());
            if leads_a_group {
                app.process_group(0);
            }
            let ended = app.status().unwrap();
            assert_eq!(ended.signal(), Some(9), "leads a group: {leads_a_group}");
            let program = std::fs::read_to_string(&file).unwrap();
            if leads_a_group {
                // The signal went to both at once, and this one can take a moment longer.
                let start = std::time::Instant::now();
                while runs(&program) {
                    assert!(start.elapsed().as_secs() < 30, "its program still runs");
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            } else {
                assert!(runs(&program), "somebody else of that group was ended too");
                let end = std::process::Command::new("kill").arg(&program).status();
                assert!(end.unwrap().success());
            }
        }
    }

    // The recorder refuses `child_process`, so this is read from the original.
    // runs-here: its process only takes notes, and `run` shares its name with a function the scan suspects
    #[test]
    fn ends_the_whole_tree_on_windows() {
        let all = ["told", "tree", "exit 1"];
        assert_eq!(run(Vec::new(), Platform::Windows, 6000), all);
        assert_eq!(run(vec!["tree".to_owned()], Platform::Windows, 6000), all);
        assert!(run(Vec::new(), Platform::Windows, 5999).is_empty());
    }
}
