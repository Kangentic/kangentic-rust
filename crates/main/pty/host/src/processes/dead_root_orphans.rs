//! Ends what a shell left running when it exited on its own, on Windows (`dead-root-orphans.ts`).
//!
//! The console stays open there, so the agent the shell started goes on with no session. The host asks the
//! agent to exit through that console, waits, and only then ends what is left.
//!
//! Windows never rewrites a parent pid, so the shell's children still name it. So may a process whose parent
//! got the same pid at another time. Only a child made while the shell ran counts, and only a descendant made
//! after its own parent.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_agent_common::clock::Clock;
use kangentic_diagnostics::lag::event_loop_lag::time_sync_work;
use kangentic_pty_output::process_tag::readers::windows::ProcessStart;
use kangentic_pty_output::process_tag::readers::windows::WindowsProcessRow;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;

use super::{ProtectedPids, by_parent};

/// How long a dead shell's agent has to exit by itself. Never less than an agent's own time for its last
/// hooks.
pub const DEAD_ROOT_ORPHAN_EXIT_GRACE_MS: u64 = 10_000;
pub const DEAD_ROOT_ORPHAN_POLL: Duration = Duration::from_millis(250);

/// `DeadRootOrphanApi`: what the search asks of Windows.
pub trait OrphanApi {
    fn list_processes(&self) -> LocalBoxFuture<'static, Vec<WindowsProcessRow>>;

    /// When a process was made. `None` for one of another user or session, and for one that is gone.
    fn identity_of(&self, pid: u32) -> Option<ProcessStart>;

    /// Ends a process if it is still the same one. Says whether it did.
    fn terminate(&self, target: &ProcessIdentity) -> bool;

    /// Holds on to a shell the host started, made no earlier than `not_before_ms`. Its pid names nothing else
    /// until the answer is dropped.
    fn pin_root(&self, pid: u32, not_before_ms: i64) -> Option<Box<dyn PinnedRoot>>;
}

/// A shell that is held on to.
pub trait PinnedRoot {
    fn started_at_ms(&self) -> i64;
    /// When it ended, or `None` while it runs.
    fn exited_at_ms(&self) -> Option<i64>;
}

/// A process the shell left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrphanTarget {
    pub image: String,
    pub ppid: u32,
    pub identity: ProcessIdentity,
    pub started_at_ms: i64,
}

/// The shell that ended.
#[derive(Debug, Clone, Copy)]
pub struct DeadRoot<'a> {
    pub pid: u32,
    pub started_at_ms: i64,
    pub exited_at_ms: i64,
    pub protected_pids: &'a ProtectedPids,
}

/// `DeadRootOrphanResult`, with the programs by their file names.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OrphanResult {
    pub found: Vec<String>,
    /// Whether the agent's keys went into the console.
    pub asked: bool,
    pub exited_by_themselves: Vec<String>,
    pub terminated: Vec<String>,
    pub not_terminated: usize,
}

/// `planDeadRootOrphans`: the shell's children and everything under them, parents first.
pub fn plan_dead_root_orphans(
    rows: &[WindowsProcessRow],
    root: DeadRoot<'_>,
    identity_of: impl Fn(u32) -> Option<ProcessStart>,
) -> Vec<OrphanTarget> {
    let children = by_parent(rows, |row| (row.pid, row.parent_pid));
    let mut visited = HashSet::from([root.pid]);
    let mut targets = Vec::new();
    // The pid of a parent, and the moments between which its children may have been made.
    let mut pending = VecDeque::from([(root.pid, root.started_at_ms, root.exited_at_ms)]);
    while let Some((parent, earliest, latest)) = pending.pop_front() {
        for row in children.get(&parent).into_iter().flatten() {
            if visited.contains(&row.pid) || root.protected_pids.contains(&row.pid) {
                continue;
            }
            let Some(start) = identity_of(row.pid) else {
                continue;
            };
            if !(earliest..=latest).contains(&start.started_at_ms) {
                continue;
            }
            visited.insert(row.pid);
            pending.push_back((row.pid, start.started_at_ms, i64::MAX));
            targets.push(OrphanTarget {
                image: row.image.clone(),
                ppid: row.parent_pid,
                identity: ProcessIdentity {
                    pid: row.pid,
                    start_key: start.start_key,
                },
                started_at_ms: start.started_at_ms,
            });
        }
    }
    targets
}

/// Whether a process still runs, and is the same one.
pub(super) fn is_still(api: &dyn OrphanApi, identity: &ProcessIdentity) -> bool {
    api.identity_of(identity.pid)
        .is_some_and(|start| start.start_key == identity.start_key)
}

/// `endDeadRootOrphans`. `ask_to_exit` writes the agent's exit keys into the dead shell's console, and says
/// whether it took them. Nothing is ended once `is_stopping` says that the host quits.
pub async fn end_dead_root_orphans(
    api: &dyn OrphanApi,
    root: DeadRoot<'_>,
    clock: &dyn Clock,
    ask_to_exit: impl FnOnce() -> bool,
    is_stopping: impl Fn() -> bool,
) -> OrphanResult {
    let listing = api.list_processes().await;
    let targets = time_sync_work("orphans:plan", || {
        plan_dead_root_orphans(&listing, root, |pid| api.identity_of(pid))
    });
    let mut result = OrphanResult {
        found: targets.iter().map(|target| target.image.clone()).collect(),
        ..OrphanResult::default()
    };
    if targets.is_empty() {
        return result;
    }

    result.asked = ask_to_exit();
    let deadline = clock
        .now_ms()
        .saturating_add_unsigned(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS);
    let mut remaining: Vec<&OrphanTarget> = targets.iter().collect();
    while !remaining.is_empty() && clock.now_ms() < deadline && !is_stopping() {
        tokio::time::sleep(DEAD_ROOT_ORPHAN_POLL).await;
        time_sync_work("orphans:poll", || {
            remaining.retain(|target| is_still(api, &target.identity))
        });
    }
    let left: HashSet<u32> = remaining.iter().map(|target| target.identity.pid).collect();
    result.exited_by_themselves = targets
        .iter()
        .filter(|target| !left.contains(&target.identity.pid))
        .map(|target| target.image.clone())
        .collect();
    if is_stopping() {
        return result;
    }
    for target in remaining {
        if api.terminate(&target.identity) {
            result.terminated.push(target.image.clone());
        } else {
            result.not_terminated += 1;
        }
    }
    result
}

/// The orphan calls of this computer.
#[cfg(windows)]
pub use system::SystemOrphans;

#[cfg(windows)]
mod system {
    use std::sync::Arc;

    use futures_util::FutureExt;
    use kangentic_agent_common::shared::child_tree_stop::Unpin;
    use kangentic_pty_output::process_tag::readers::system::{SystemTerminator, SystemWindows};
    use kangentic_pty_output::process_tag::readers::windows::{RootPin, WindowsOrphans};
    use kangentic_pty_output::process_tag::scan::ReaderError;

    use super::{
        LocalBoxFuture, OrphanApi, PinnedRoot, ProcessIdentity, ProcessStart, WindowsProcessRow,
    };
    use crate::processes::process_table::list_windows_processes;

    /// The processes of this computer.
    #[derive(Debug, Clone)]
    pub struct SystemOrphans(Arc<WindowsOrphans<SystemWindows, SystemTerminator>>);

    impl SystemOrphans {
        /// # Errors
        /// The host's own user or session could not be read.
        pub fn load() -> Result<Self, ReaderError> {
            let orphans = WindowsOrphans::new(SystemWindows, SystemTerminator)?;
            Ok(Self(Arc::new(orphans)))
        }

        /// Holds the pid of a program the host started, from any thread, until the answer is called.
        #[must_use]
        pub fn pin_run(&self, pid: u32) -> Option<Unpin> {
            let pin = self.0.pin_root(pid, 0)?;
            Some(Box::new(move || drop(pin)))
        }
    }

    impl OrphanApi for SystemOrphans {
        fn list_processes(&self) -> LocalBoxFuture<'static, Vec<WindowsProcessRow>> {
            list_windows_processes().boxed_local()
        }

        fn identity_of(&self, pid: u32) -> Option<ProcessStart> {
            self.0.identity_of(pid)
        }

        fn terminate(&self, target: &ProcessIdentity) -> bool {
            self.0.terminate(target)
        }

        fn pin_root(&self, pid: u32, not_before_ms: i64) -> Option<Box<dyn PinnedRoot>> {
            let pin = self.0.pin_root(pid, not_before_ms)?;
            Some(Box::new(pin))
        }
    }

    impl PinnedRoot for RootPin<SystemWindows> {
        fn started_at_ms(&self) -> i64 {
            self.started_at_ms
        }

        fn exited_at_ms(&self) -> Option<i64> {
            Self::exited_at_ms(self)
        }
    }
}

/// The cases of `dead-root-orphans.test.ts` that need no host.
#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use crate::processes::testing::{FakeProcess, ProcessTable, TokioClock, process};

    const ROOT: u32 = 500;
    const SPAWNED_AT: i64 = 10_000;
    const ROOT_CREATED_AT: i64 = SPAWNED_AT + 30;
    const EXITED_AT: i64 = 70_000;
    const GRACE: Duration = Duration::from_millis(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS);

    fn root(protected_pids: &ProtectedPids) -> DeadRoot<'_> {
        DeadRoot {
            pid: ROOT,
            started_at_ms: ROOT_CREATED_AT,
            exited_at_ms: EXITED_AT,
            protected_pids,
        }
    }

    fn plan(processes: &[FakeProcess], protected: &[u32]) -> Vec<u32> {
        let table = ProcessTable::new(processes);
        let protected = protected.iter().copied().collect();
        let rows: Vec<_> = processes.iter().map(FakeProcess::row).collect();
        let targets = plan_dead_root_orphans(&rows, root(&protected), |pid| table.identity_of(pid));
        targets.iter().map(|target| target.identity.pid).collect()
    }

    #[test]
    fn takes_the_shells_child_and_everything_under_it_parents_first() {
        let processes = [
            process(600, ROOT, "claude.exe", 12_000),
            process(610, 600, "cmd.exe", 13_000),
            process(620, 610, "node.exe", 13_500),
            process(630, 600, "conhost.exe", 13_100),
            process(900, 1, "explorer.exe", 1_000),
        ];
        assert_eq!(plan(&processes, &[]), [600, 610, 630, 620]);
    }

    #[test]
    fn spares_a_child_made_when_the_pid_was_not_the_shells() {
        let processes = [
            process(601, ROOT, "old.exe", SPAWNED_AT - 60_000),
            process(605, ROOT, "earlier-owner-child.exe", ROOT_CREATED_AT - 1),
            process(606, ROOT, "claude.exe", ROOT_CREATED_AT),
            process(608, ROOT, "claude.exe", EXITED_AT),
            process(607, ROOT, "later-owner-child.exe", EXITED_AT + 1),
        ];
        assert_eq!(plan(&processes, &[]), [606, 608]);
    }

    #[test]
    fn spares_a_descendant_older_than_its_own_parent_and_all_under_it() {
        let processes = [
            process(600, ROOT, "claude.exe", 20_000),
            process(640, 600, "unrelated.exe", 15_000),
            process(650, 640, "unrelated-child.exe", 16_000),
            process(660, 600, "at-once.exe", 20_000),
        ];
        assert_eq!(plan(&processes, &[]), [600, 660]);
    }

    #[test]
    fn never_touches_or_walks_through_a_protected_or_unreadable_process() {
        let unreadable = FakeProcess {
            started_at_ms: None,
            ..process(670, 600, "elevated.exe", 0)
        };
        let processes = [
            process(600, ROOT, "claude.exe", 12_000),
            process(660, 600, "held-pty-root.exe", 12_500),
            process(661, 660, "under-held.exe", 12_600),
            unreadable,
            process(671, 670, "under-elevated.exe", 13_000),
        ];
        assert_eq!(plan(&processes, &[660]), [600]);
    }

    fn agent_tree() -> ProcessTable {
        ProcessTable::new(&[
            process(600, ROOT, "claude.exe", 12_000),
            process(610, 600, "node.exe", 13_000),
        ])
    }

    /// Runs `then` after a time, beside the wait.
    fn after(milliseconds: u64, table: &ProcessTable, then: impl FnOnce(&ProcessTable) + 'static) {
        let table = table.clone();
        tokio::task::spawn_local(async move {
            tokio::time::sleep(Duration::from_millis(milliseconds)).await;
            then(&table);
        });
    }

    async fn end(
        table: &ProcessTable,
        ask: impl FnOnce() -> bool,
        is_stopping: impl Fn() -> bool,
    ) -> OrphanResult {
        let protected = ProtectedPids::new();
        end_dead_root_orphans(
            table,
            root(&protected),
            &TokioClock::from(EXITED_AT),
            ask,
            is_stopping,
        )
        .await
    }

    async fn locally<T>(work: impl Future<Output = T>) -> T {
        tokio::task::LocalSet::new().run_until(work).await
    }

    #[tokio::test(start_paused = true)]
    async fn asks_first_and_ends_nothing_when_the_agent_exits_in_time() {
        locally(async {
            let table = agent_tree();
            let ask = || {
                after(600, &table, |table| {
                    table.exit(600);
                    table.exit(610);
                });
                true
            };
            let result = end(&table, ask, || false).await;
            let both = vec!["claude.exe".to_owned(), "node.exe".to_owned()];
            let expected = OrphanResult {
                found: both.clone(),
                asked: true,
                exited_by_themselves: both,
                ..OrphanResult::default()
            };
            assert_eq!(result, expected);
            assert_eq!(table.terminated(), [0_u32; 0]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn ends_only_what_is_left_once_the_grace_runs_out_whether_or_not_the_console_took_the_keys()
     {
        for asked in [true, false] {
            locally(async {
                let table = agent_tree();
                after(5_000, &table, |table| table.exit(600));
                after(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS - 250, &table, |table| {
                    assert_eq!(table.terminated(), [0_u32; 0], "the grace is not over");
                });
                let started = tokio::time::Instant::now();
                let result = end(&table, || asked, || false).await;
                assert!(started.elapsed() >= GRACE);
                assert_eq!(result.asked, asked);
                assert_eq!(result.exited_by_themselves, ["claude.exe"]);
                assert_eq!(result.terminated, ["node.exe"]);
                assert_eq!(table.terminated(), [610]);
            })
            .await;
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_pid_that_changed_hands_counts_as_exited_and_its_new_owner_is_left_alone() {
        locally(async {
            let table = agent_tree();
            after(600, &table, |table| {
                table.start(process(600, 1, "unrelated.exe", EXITED_AT + 5_000));
            });
            let result = end(&table, || true, || false).await;
            assert_eq!(result.exited_by_themselves, ["claude.exe"]);
            assert_eq!(result.terminated, ["node.exe"]);
            assert_eq!(result.not_terminated, 0);
            assert_eq!(table.terminated(), [610]);
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn a_pid_that_changes_hands_just_before_the_end_is_not_ended() {
        locally(async {
            let table = agent_tree();
            let newcomer = process(600, 1, "unrelated.exe", EXITED_AT + 5_000);
            table.reuse_pid_before_terminate(newcomer);
            let result = end(&table, || true, || false).await;
            assert_eq!(result.exited_by_themselves, Vec::<String>::new());
            assert_eq!(result.terminated, ["node.exe"]);
            assert_eq!(result.not_terminated, 1);
            assert_eq!(table.terminated(), [600, 610]);
            assert!(table.identity_of(600).is_some());
        })
        .await;
    }

    #[tokio::test(start_paused = true)]
    async fn asks_nobody_when_the_shell_left_nothing() {
        let table = ProcessTable::new(&[process(900, 1, "explorer.exe", 1_000)]);
        let result = end(&table, || panic!("asked"), || false).await;
        assert_eq!(result, OrphanResult::default());
    }

    #[tokio::test(start_paused = true)]
    async fn stops_waiting_and_ends_nothing_once_the_host_quits() {
        let table = agent_tree();
        let polls = Cell::new(0);
        let is_stopping = || polls.replace(polls.get() + 1) > 3;
        let started = tokio::time::Instant::now();
        let result = end(&table, || true, is_stopping).await;
        assert!(started.elapsed() < GRACE);
        assert_eq!(result.terminated, Vec::<String>::new());
        assert_eq!(table.terminated(), [0_u32; 0]);
    }
}

#[cfg(all(test, windows))]
mod system_tests {
    use kangentic_pty_output::process_tag::scan::ProcessIdentity;

    use super::{OrphanApi, SystemOrphans};

    // runs-here: it looks at its own process and at a child that ends by itself, and asks to end a
    // process that is not there.
    #[tokio::test]
    async fn the_real_calls_name_this_program_and_end_nothing_that_is_not_there() {
        let orphans = SystemOrphans::load().unwrap();
        let own = std::process::id();

        let start = orphans.identity_of(own).unwrap();
        assert!(start.started_at_ms > 0);
        // Only a program that this one started is held: a shell of somebody else is not ours to follow.
        assert!(orphans.pin_root(own, 0).is_none());
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--list")
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        child.wait().unwrap();
        let pin = orphans.pin_root(child.id(), 0).unwrap();
        assert!(pin.started_at_ms() >= start.started_at_ms);
        assert!(pin.exited_at_ms().is_some());
        // Made before the moment that was asked for, so it is another program with its pid.
        let later = pin.started_at_ms() + 60_000;
        assert!(orphans.pin_root(child.id(), later).is_none());
        let unpin = orphans.pin_run(child.id()).unwrap();
        unpin();
        let listed = orphans.list_processes().await;
        assert!(listed.iter().any(|process| process.pid == own));
        let gone = ProcessIdentity {
            pid: u32::MAX - 3,
            start_key: start.start_key,
        };
        assert!(!orphans.terminate(&gone));
    }
}
