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

#[cfg(windows)]
fn run_taskkill() -> bool {
    use std::os::windows::process::CommandExt as _;
    use std::process::{Command, Stdio};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let own_id = std::process::id().to_string();
    let ended = Command::new("taskkill")
        .args(["/PID", &own_id, "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    ended.is_ok_and(|status| status.success())
}

#[cfg(not(windows))]
const fn run_taskkill() -> bool {
    false
}

impl OwnProcess for ThisProcess {
    fn kill_tree(&self) -> bool {
        run_taskkill()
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
