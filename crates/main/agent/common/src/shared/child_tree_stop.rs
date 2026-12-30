//! `child-tree-stop.ts`: ending a program together with everything it started.
//!
//! The original has `taskkill` for that on Windows, and [`Processes::end_tree`] stands in for it. Elsewhere a program that
//! leads a process group is ended through the group, asked first and made to a second later.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::Platform;
use crate::process::{ChildEvent, ChildHandle, Processes, Signal, SignalTarget};

/// How long a program has between being asked to end and being made to.
pub const TREE_STOP_GRACE: Duration = Duration::from_millis(1_000);

/// Lets go of a process number that was held.
pub type Unpin = Box<dyn FnOnce() + Send>;

/// Holds a process number, so that Windows gives it to no other process while `taskkill` starts.
pub type PinRoot<'a> = &'a dyn Fn(u32) -> Option<Unpin>;

/// `ChildTreeStopOptions`
#[derive(Clone, Copy, Default)]
pub struct ChildTreeStopOptions<'a> {
    /// The child leads a process group of its own.
    pub leads_group: bool,
    /// Set by the first `taskkill` for a run, so that there is no second.
    pub tree_kill_latch: Option<&'a AtomicBool>,
    /// See [`PinRoot`].
    pub pin_root: Option<PinRoot<'a>>,
}

impl ChildTreeStopOptions<'_> {
    /// Nothing but whether the child leads a group.
    #[must_use]
    pub const fn leading_group(leads_group: bool) -> Self {
        Self {
            leads_group,
            tree_kill_latch: None,
            pin_root: None,
        }
    }
}

/// `childHasExited(child)`
#[must_use]
pub fn child_has_exited(child: &dyn ChildHandle) -> bool {
    let status = child.exit_status();
    status.code.is_some() || status.signal.is_some()
}

/// The functions of the file, over the computer's processes.
#[derive(Clone)]
pub struct ChildTrees {
    processes: Arc<dyn Processes>,
    platform: Platform,
}

impl ChildTrees {
    /// `platform` is the one the processes run on.
    #[must_use]
    pub fn new(processes: Arc<dyn Processes>, platform: Platform) -> Self {
        Self {
            processes,
            platform,
        }
    }

    /// `signalChildOrGroup(child, leadsGroup, signal)`
    pub fn signal_child_or_group(
        &self,
        child: &dyn ChildHandle,
        leads_group: bool,
        signal: Signal,
    ) {
        if let Some(pid) = child.pid().filter(|_| leads_group)
            && self
                .processes
                .signal(SignalTarget::Group(pid), Some(signal))
                .is_ok()
        {
            return;
        }
        child.kill(signal);
    }

    /// `stopChildTree(child, options)`. Has to be called inside a tokio runtime.
    pub fn stop_child_tree(&self, child: &Arc<dyn ChildHandle>, options: ChildTreeStopOptions<'_>) {
        if child_has_exited(&**child) {
            return;
        }
        if let Some(pid) = child.pid().filter(|_| self.platform.is_windows()) {
            self.start_tree_kill(pid, options);
            return;
        }
        self.signal_child_or_group(&**child, options.leads_group, Signal::Terminate);
        let (trees, child) = (self.clone(), Arc::clone(child));
        tokio::spawn(async move {
            tokio::time::sleep(TREE_STOP_GRACE).await;
            if !child_has_exited(&*child) {
                trees.signal_child_or_group(&*child, options.leads_group, Signal::Kill);
            }
        });
    }

    /// `killChildTreeNow(child, options)`. Off Windows the group is ended even when the child itself is over,
    /// because the rest of it lives on. Has to be called inside a tokio runtime.
    pub fn kill_child_tree_now(&self, child: &dyn ChildHandle, options: ChildTreeStopOptions<'_>) {
        if !self.platform.is_windows() {
            self.signal_child_or_group(child, options.leads_group, Signal::Kill);
        } else if let Some(pid) = child.pid().filter(|_| !child_has_exited(child)) {
            self.start_tree_kill(pid, options);
        }
    }

    /// `killChildTreeByPid(pid)`, for a child whose handle is lost. Has to be called inside a tokio runtime.
    pub fn kill_child_tree_by_pid(&self, pid: u32) {
        if self.platform.is_windows() {
            self.spawn_tree_kill(pid, None);
            return;
        }
        let kill = |target| self.processes.signal(target, Some(Signal::Kill));
        if kill(SignalTarget::Group(pid)).is_err() {
            // One that is gone already is what was asked for. One that the system does not let go is left, because there
            // is no harder way to end it.
            let _ = kill(SignalTarget::Process(pid));
        }
    }

    fn start_tree_kill(&self, pid: u32, options: ChildTreeStopOptions<'_>) {
        if let Some(latch) = options.tree_kill_latch
            && latch.swap(true, Ordering::SeqCst)
        {
            return;
        }
        self.spawn_tree_kill(pid, options.pin_root.and_then(|pin| pin(pid)));
    }

    fn spawn_tree_kill(&self, pid: u32, unpin: Option<Unpin>) {
        let mut kill = self.processes.end_tree(pid);
        let Some(unpin) = unpin else {
            return;
        };
        tokio::spawn(async move {
            while let Some(event) = kill.events.recv().await {
                if matches!(event, ChildEvent::Failed(_) | ChildEvent::Exit(_)) {
                    break;
                }
            }
            unpin();
        });
    }
}

/// The cases of `tests/unit/child-tree-stop.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::process::fake::{Asked, FakeChild, FakeProcesses};
    use crate::process::{ChildStdio, ExitStatus, NodeError, SpawnOptions};
    use std::sync::Mutex;

    struct Bench {
        processes: Arc<FakeProcesses>,
        trees: ChildTrees,
    }

    fn bench(platform: Platform) -> Bench {
        let processes = Arc::new(FakeProcesses::default());
        let trees = ChildTrees::new(processes.clone(), platform);
        Bench { processes, trees }
    }

    fn child(pid: Option<u32>) -> (Arc<FakeChild>, Arc<dyn ChildHandle>) {
        let (fake, child) = FakeChild::start("agent", &[], &SpawnOptions::default(), pid, false);
        (fake, child.handle)
    }

    const PLAIN: ChildTreeStopOptions<'_> = ChildTreeStopOptions::leading_group(false);
    const LEADER: ChildTreeStopOptions<'_> = ChildTreeStopOptions::leading_group(true);
    const TASKKILL: &str = "taskkill /pid 500 /T /F";

    #[test]
    fn reads_the_end_from_the_child_and_not_from_a_signal() {
        let (fake, handle) = child(None);
        handle.kill(Signal::Terminate);
        assert!(!child_has_exited(&*handle));
        fake.tell(ChildEvent::Exit(ExitStatus {
            code: None,
            signal: Some("SIGKILL".to_owned()),
        }));
        assert!(child_has_exited(&*handle));
    }

    #[test]
    fn takes_the_whole_tree_with_taskkill_on_windows() {
        let Bench { processes, trees } = bench(Platform::Windows);
        let (fake, handle) = child(Some(500));
        trees.stop_child_tree(&handle, LEADER);
        trees.kill_child_tree_now(&*handle, LEADER);
        trees.kill_child_tree_by_pid(500);
        assert_eq!(processes.lines(), [TASKKILL; 3]);
        let options = processes.last().options.clone();
        assert!(options.windows_hide && options.stdio == ChildStdio::Ignore);
        fake.exits(0);
        trees.stop_child_tree(&handle, LEADER);
        trees.kill_child_tree_now(&*handle, LEADER);
        assert_eq!(processes.lines().len(), 3);
        assert!(processes.signals().is_empty() && fake.asked().is_empty());
    }

    #[test]
    fn starts_one_taskkill_for_a_run_with_a_latch() {
        let Bench { processes, trees } = bench(Platform::Windows);
        let (_, handle) = child(Some(500));
        let latch = AtomicBool::new(false);
        let options = ChildTreeStopOptions {
            tree_kill_latch: Some(&latch),
            ..PLAIN
        };
        trees.stop_child_tree(&handle, options);
        trees.stop_child_tree(&handle, options);
        assert_eq!(processes.lines(), [TASKKILL]);
    }

    #[tokio::test]
    async fn holds_the_number_until_taskkill_is_done_or_did_not_start() {
        let failed = ChildEvent::Failed(NodeError {
            message: "spawn EAGAIN".to_owned(),
            code: None,
        });
        for ending in [ChildEvent::Exit(ExitStatus::default()), failed] {
            let Bench { processes, trees } = bench(Platform::Windows);
            let (_, handle) = child(Some(500));
            let order = Arc::new(Mutex::new(Vec::new()));
            let pin = |pid: u32| {
                crate::lock(&order)
                    .push(format!("pin {pid}, {} started", processes.started().len()));
                let order = Arc::clone(&order);
                Some(Box::new(move || crate::lock(&order).push("release".to_owned())) as Unpin)
            };
            let options = ChildTreeStopOptions {
                pin_root: Some(&pin),
                ..PLAIN
            };
            trees.stop_child_tree(&handle, options);
            tokio::task::yield_now().await;
            // That `taskkill` has started is not that it is done.
            processes.last().tell(ChildEvent::Spawned);
            tokio::task::yield_now().await;
            assert_eq!(*crate::lock(&order), ["pin 500, 0 started"]);
            processes.last().tell(ending);
            tokio::task::yield_now().await;
            assert_eq!(*crate::lock(&order), ["pin 500, 0 started", "release"]);
        }
    }

    const GROUP: SignalTarget = SignalTarget::Group(500);
    const TERMINATE: Option<Signal> = Some(Signal::Terminate);
    const KILL: Option<Signal> = Some(Signal::Kill);

    #[tokio::test(start_paused = true)]
    async fn asks_the_group_and_makes_it_end_after_the_grace() {
        let Bench { processes, trees } = bench(Platform::Linux);
        let (fake, handle) = child(Some(500));
        trees.stop_child_tree(&handle, LEADER);
        tokio::time::sleep(TREE_STOP_GRACE - Duration::from_millis(1)).await;
        assert_eq!(processes.signals(), [(GROUP, TERMINATE)]);
        tokio::time::sleep(Duration::from_millis(2)).await;
        assert_eq!(processes.signals(), [(GROUP, TERMINATE), (GROUP, KILL)]);
        assert!(processes.started().is_empty() && fake.asked().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn leaves_a_child_alone_that_ended_within_the_grace() {
        let Bench { processes, trees } = bench(Platform::MacOs);
        let (fake, handle) = child(Some(500));
        trees.stop_child_tree(&handle, LEADER);
        fake.exits(0);
        tokio::time::sleep(TREE_STOP_GRACE * 2).await;
        trees.stop_child_tree(&handle, LEADER);
        assert_eq!(processes.signals(), [(GROUP, TERMINATE)]);
    }

    #[tokio::test(start_paused = true)]
    async fn signals_the_child_itself_when_it_leads_no_group() {
        let Bench { processes, trees } = bench(Platform::Linux);
        let (fake, handle) = child(Some(500));
        trees.stop_child_tree(&handle, PLAIN);
        tokio::time::sleep(TREE_STOP_GRACE * 2).await;
        assert!(processes.signals().is_empty());
        assert_eq!(
            fake.asked(),
            [Asked::Kill(Signal::Terminate), Asked::Kill(Signal::Kill)]
        );
    }

    #[test]
    fn falls_back_to_the_process_when_there_is_no_group() {
        let Bench { processes, trees } = bench(Platform::Linux);
        processes.is_gone(500);
        let (fake, handle) = child(Some(500));
        trees.signal_child_or_group(&*handle, true, Signal::Terminate);
        assert_eq!(fake.asked(), [Asked::Kill(Signal::Terminate)]);
        trees.kill_child_tree_by_pid(500);
        trees.kill_child_tree_by_pid(77);
        assert_eq!(
            processes.signals()[1..],
            [
                (GROUP, KILL),
                (SignalTarget::Process(500), KILL),
                (SignalTarget::Group(77), KILL),
            ]
        );
    }

    #[test]
    fn ends_the_group_at_once_even_when_its_leader_is_over() {
        let Bench { processes, trees } = bench(Platform::Linux);
        let (fake, handle) = child(Some(500));
        trees.kill_child_tree_now(&*handle, LEADER);
        fake.exits(0);
        trees.kill_child_tree_now(&*handle, LEADER);
        assert_eq!(processes.signals(), [(GROUP, KILL), (GROUP, KILL)]);
    }
}
