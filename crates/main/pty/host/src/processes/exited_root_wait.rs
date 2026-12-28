//! Lets the agent that a closed shell left running finish its own exit (`exited-root-wait.ts`).
//!
//! A terminal's exit is its shell's. The agent the shell started is often still exiting then, and a reap would
//! end it as something its task left behind. So the host keeps a list of the shells that ended lately, and a
//! reap waits first for the agent of each. That is what the shell started, looking through another shell or a
//! launcher among it, and nothing the agent started: a dev server never exits by itself.
//!
//! - On Windows the agent is found by who started it and when, as the orphan cleanup finds it.
//! - Elsewhere the shell's death gives it another parent, so it was listed just before the kill, and is
//!   watched by its pid alone. A pid that is used again can only make the wait longer.
//! - For a shell that exited on its own, on Windows, the wait lasts until the orphan cleanup is done with it.
//!
//! Nothing is asked and nothing is ended here.

use std::collections::{HashSet, VecDeque};
use std::rc::Rc;

use futures_util::future::{LocalBoxFuture, Shared, join_all};
use kangentic_activity_tracking::background_shell::process_tree::ProcessInfo;
use kangentic_agent_common::clock::Clock;
use kangentic_pty_output::process_tag::scan::ProcessIdentity;
use serde::{Deserialize, Serialize};

use super::dead_root_orphans::{
    DEAD_ROOT_ORPHAN_EXIT_GRACE_MS, DEAD_ROOT_ORPHAN_POLL, DeadRoot, OrphanApi, is_still,
    plan_dead_root_orphans,
};
use super::{ProtectedPids, by_parent};

/// The longest a reap waits for what a killed shell left running. Never less than an agent's own time for its
/// last hooks.
pub const AGENT_EXIT_WAIT_MS: u64 = 8_000;

/// How long the app waits for the answer to `awaitAgentExit`.
pub const AGENT_EXIT_REQUEST_TIMEOUT_MS: u64 =
    if AGENT_EXIT_WAIT_MS > DEAD_ROOT_ORPHAN_EXIT_GRACE_MS {
        AGENT_EXIT_WAIT_MS + 5_000
    } else {
        DEAD_ROOT_ORPHAN_EXIT_GRACE_MS + 5_000
    };

/// How long a shell that ended stays on the list. Longer than any wait for it.
pub const EXITED_ROOT_LEDGER_MS: i64 = 30_000;

/// How long a kill waits for the list of processes taken before it, away from Windows.
pub const KILL_SNAPSHOT_CAP_MS: u64 = 250;

/// How much earlier than the clock read before its start a shell may seem to be made.
pub const SPAWN_CLOCK_SLACK_MS: i64 = 1_000;

/// A process that ran under a shell just before the shell was killed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootDescendant {
    pub pid: u32,
    /// Its program, for the log.
    pub image: String,
}

/// A shell that ended, or that was sent a kill.
#[derive(Clone)]
pub struct ExitedRoot {
    /// The task its terminal ran for.
    pub task_id: String,
    pub root_pid: u32,
    /// The clock just before it was started.
    pub spawned_at_ms: i64,
    /// When Windows says it was made. `None` when the host did not hold on to it.
    pub root_started_at_ms: Option<i64>,
    /// The clock when the kill was sent, or when its exit was seen.
    pub exited_at_ms: i64,
    /// The cleanup that still runs for a shell that exited on its own.
    pub orphan_cleanup: Option<Shared<LocalBoxFuture<'static, ()>>>,
    /// The agent as listed before a kill, away from Windows.
    pub descendants: Option<Shared<LocalBoxFuture<'static, Rc<[RootDescendant]>>>>,
}

/// `AgentExitWaitResult`, with the programs by their names.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentExitWait {
    /// What the shells left running when the wait began.
    pub found: Vec<String>,
    /// What still ran when it ended.
    pub still_running: Vec<String>,
    pub waited_ms: i64,
}

/// `pruneExitedRoots`: forgets the shells that ended too long ago to be waited for.
pub fn prune_exited_roots(roots: &mut Vec<ExitedRoot>, now_ms: i64) {
    roots.retain(|root| now_ms - root.exited_at_ms < EXITED_ROOT_LEDGER_MS);
}

const LAUNCHERS: [&str; 10] = [
    "bash",
    "cmd",
    "dash",
    "env",
    "fish",
    "nu",
    "powershell",
    "pwsh",
    "sh",
    "zsh",
];

fn is_launcher(image: &str) -> bool {
    let name = image
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(image)
        .to_lowercase();
    LAUNCHERS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// `agentProcessesUnder`: what a shell started, and what a launcher among that started, nearest first.
fn agent_processes_under<Row>(
    rows: &[Row],
    root_pid: u32,
    pid_and_parent: impl Fn(&Row) -> (u32, u32),
    image_of: impl Fn(&Row) -> &str,
) -> Vec<&Row> {
    let children = by_parent(rows, &pid_and_parent);
    let mut found = Vec::new();
    let mut seen = HashSet::from([root_pid]);
    let mut pending = VecDeque::from([root_pid]);
    while let Some(parent) = pending.pop_front() {
        for child in children.get(&parent).into_iter().flatten() {
            let (pid, _) = pid_and_parent(child);
            if seen.insert(pid) {
                found.push(*child);
                if is_launcher(image_of(child)) {
                    pending.push_back(pid);
                }
            }
        }
    }
    found
}

/// `agentDescendantsOf`: the agent of a shell, from a list of processes.
#[must_use]
pub fn agent_descendants_of(rows: &[ProcessInfo], root_pid: u32) -> Vec<RootDescendant> {
    agent_processes_under(rows, root_pid, |row| (row.pid, row.ppid), |row| &row.comm)
        .into_iter()
        .map(|row| RootDescendant {
            pid: row.pid,
            image: row.comm.clone(),
        })
        .collect()
}

/// What the wait asks of the host around it.
pub trait WaitSteps {
    fn clock(&self) -> &dyn Clock;
    /// Whether the host quits, which ends the wait.
    fn is_stopping(&self) -> bool;
    fn is_alive(&self, pid: u32) -> bool;
}

/// A process the wait watches.
struct Watched {
    image: String,
    by: WatchedBy,
}

enum WatchedBy {
    Identity(ProcessIdentity),
    Pid(u32),
}

/// `waitForExitedRootTrees`: waits until the agents of `roots` are gone, for `bound_ms` at most. `api` is there on
/// Windows only.
pub async fn wait_for_exited_root_trees(
    api: Option<&dyn OrphanApi>,
    roots: &[ExitedRoot],
    protected_pids: &ProtectedPids,
    steps: &dyn WaitSteps,
    bound_ms: u64,
) -> AgentExitWait {
    let started_at = steps.clock().now_ms();
    let mut watched = Vec::new();

    let by_parentage: Vec<&ExitedRoot> = roots
        .iter()
        .filter(|root| root.orphan_cleanup.is_none() && root.descendants.is_none())
        .collect();
    if let Some(api) = api
        && !by_parentage.is_empty()
    {
        let rows = api.list_processes().await;
        for root in by_parentage {
            let window = DeadRoot {
                pid: root.root_pid,
                started_at_ms: root
                    .root_started_at_ms
                    .unwrap_or(root.spawned_at_ms - SPAWN_CLOCK_SLACK_MS),
                exited_at_ms: root.exited_at_ms,
                protected_pids,
            };
            let tree = plan_dead_root_orphans(&rows, window, |pid| api.identity_of(pid));
            let agent = agent_processes_under(
                &tree,
                root.root_pid,
                |target| (target.identity.pid, target.ppid),
                |target| &target.image,
            );
            watched.extend(agent.into_iter().map(|target| Watched {
                image: target.image.clone(),
                by: WatchedBy::Identity(target.identity.clone()),
            }));
        }
    }
    for root in roots {
        let Some(descendants) = root.descendants.clone() else {
            continue;
        };
        for descendant in descendants.await.iter() {
            if !protected_pids.contains(&descendant.pid) {
                watched.push(Watched {
                    image: descendant.image.clone(),
                    by: WatchedBy::Pid(descendant.pid),
                });
            }
        }
    }

    let runs = |watched: &&Watched| match &watched.by {
        WatchedBy::Identity(identity) => api.is_some_and(|api| is_still(api, identity)),
        WatchedBy::Pid(pid) => steps.is_alive(*pid),
    };
    let mut remaining: Vec<&Watched> = watched.iter().filter(runs).collect();
    let deadline = started_at.saturating_add_unsigned(bound_ms);
    while !remaining.is_empty() && steps.clock().now_ms() < deadline && !steps.is_stopping() {
        tokio::time::sleep(DEAD_ROOT_ORPHAN_POLL).await;
        remaining.retain(runs);
    }
    join_all(roots.iter().filter_map(|root| root.orphan_cleanup.clone())).await;

    let images = |watched: &Watched| watched.image.clone();
    AgentExitWait {
        found: watched.iter().map(images).collect(),
        still_running: remaining.into_iter().map(images).collect(),
        waited_ms: steps.clock().now_ms() - started_at,
    }
}

/// The cases of `exited-root-wait.test.ts` that need no host.
#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::time::Duration;

    use futures_util::FutureExt;

    use super::*;
    use crate::processes::testing::{FakeProcess, ProcessTable, TokioClock, process};

    const ROOT: u32 = 500;
    const SPAWNED_AT: i64 = 10_000;
    const ROOT_CREATED_AT: i64 = SPAWNED_AT + 30;
    const EXITED_AT: i64 = 70_000;
    const POLL_MS: i64 = 250;
    const BOUND_MS: i64 = 8_000;

    fn killed_root() -> ExitedRoot {
        ExitedRoot {
            task_id: "task-a".to_owned(),
            root_pid: ROOT,
            spawned_at_ms: SPAWNED_AT,
            root_started_at_ms: None,
            exited_at_ms: EXITED_AT,
            orphan_cleanup: None,
            descendants: None,
        }
    }

    fn listed_before_the_kill(descendants: &[(u32, &str)]) -> ExitedRoot {
        let descendants: Rc<[RootDescendant]> = descendants
            .iter()
            .map(|(pid, image)| RootDescendant {
                pid: *pid,
                image: (*image).to_owned(),
            })
            .collect();
        ExitedRoot {
            descendants: Some(async move { descendants }.boxed_local().shared()),
            ..killed_root()
        }
    }

    struct Steps {
        clock: TokioClock,
        stopping: Cell<bool>,
        alive: RefCell<Vec<u32>>,
    }

    impl Steps {
        fn new(alive: &[u32]) -> Self {
            Self {
                clock: TokioClock::from(EXITED_AT),
                stopping: Cell::new(false),
                alive: RefCell::new(alive.to_vec()),
            }
        }
    }

    impl WaitSteps for Steps {
        fn clock(&self) -> &dyn Clock {
            &self.clock
        }

        fn is_stopping(&self) -> bool {
            self.stopping.get()
        }

        fn is_alive(&self, pid: u32) -> bool {
            self.alive.borrow().contains(&pid)
        }
    }

    /// Waits, and runs `then` beside it after a time.
    async fn wait_while(
        table: Option<&ProcessTable>,
        root: ExitedRoot,
        protected: &[u32],
        steps: &Steps,
        after_ms: u64,
        then: impl FnOnce(),
    ) -> AgentExitWait {
        let api = table.map(|table| table as &dyn OrphanApi);
        let protected = protected.iter().copied().collect();
        let roots = [root];
        let wait = wait_for_exited_root_trees(api, &roots, &protected, steps, AGENT_EXIT_WAIT_MS);
        let event = async {
            tokio::time::sleep(Duration::from_millis(after_ms)).await;
            then();
        };
        futures_util::future::join(wait, event).await.0
    }

    #[tokio::test(start_paused = true)]
    async fn ends_as_soon_as_the_agent_is_gone_whatever_the_agent_left_running() {
        let table = ProcessTable::new(&[
            process(600, ROOT, "claude.exe", SPAWNED_AT + 2_000),
            process(610, 600, "node.exe", SPAWNED_AT + 3_000),
        ]);
        let result = wait_while(
            Some(&table),
            killed_root(),
            &[],
            &Steps::new(&[]),
            300,
            || {
                table.exit(600);
            },
        )
        .await;
        assert_eq!(result.found, ["claude.exe"]);
        assert_eq!(result.still_running, Vec::<String>::new());
        assert_eq!(result.waited_ms, 2 * POLL_MS);
    }

    #[tokio::test(start_paused = true)]
    async fn looks_through_a_launcher_that_exits_first() {
        let table = ProcessTable::new(&[
            process(600, ROOT, "cmd.exe", SPAWNED_AT + 2_000),
            process(601, 600, "node.exe", SPAWNED_AT + 2_100),
        ]);
        let after_launcher = {
            let table = table.clone();
            async move {
                tokio::time::sleep(Duration::from_millis(100)).await;
                table.exit(600);
            }
        };
        let steps = Steps::new(&[]);
        let wait = wait_while(Some(&table), killed_root(), &[], &steps, 900, || {
            table.exit(601)
        });
        let (result, ()) = futures_util::future::join(wait, after_launcher).await;
        assert_eq!(result.found, ["cmd.exe", "node.exe"]);
        assert_eq!(result.still_running, Vec::<String>::new());
        assert_eq!(result.waited_ms, 4 * POLL_MS);
    }

    #[tokio::test(start_paused = true)]
    async fn gives_up_at_the_bound() {
        let table = ProcessTable::new(&[process(600, ROOT, "claude.exe", SPAWNED_AT + 2_000)]);
        let result = wait_while(Some(&table), killed_root(), &[], &Steps::new(&[]), 0, || {}).await;
        assert_eq!(result.still_running, ["claude.exe"]);
        assert_eq!(result.waited_ms, BOUND_MS);
        assert_eq!(table.terminated(), [0_u32; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_for_nothing_another_owner_of_the_pid_started_and_for_nothing_protected() {
        let table = ProcessTable::new(&[
            process(620, ROOT, "later.exe", EXITED_AT + 1_000),
            process(630, ROOT, "earlier.exe", SPAWNED_AT - 5_000),
            process(640, ROOT, "pwsh.exe", SPAWNED_AT + 1_000),
        ]);
        let result = wait_while(
            Some(&table),
            killed_root(),
            &[640],
            &Steps::new(&[]),
            0,
            || {},
        )
        .await;
        assert_eq!(result, AgentExitWait::default());
    }

    #[tokio::test(start_paused = true)]
    async fn counts_from_the_shells_own_start_or_from_a_second_before_the_clock() {
        // Made just before the shell, so by what had its pid before.
        let processes: [FakeProcess; 2] = [
            process(650, ROOT, "earlier-owner-child.exe", SPAWNED_AT - 500),
            process(600, ROOT, "claude.exe", SPAWNED_AT + 2_000),
        ];
        let pinned = ExitedRoot {
            root_started_at_ms: Some(ROOT_CREATED_AT),
            ..killed_root()
        };
        let both = vec!["earlier-owner-child.exe", "claude.exe"];
        for (root, found) in [(pinned, vec!["claude.exe"]), (killed_root(), both)] {
            let table = ProcessTable::new(&processes);
            let result = wait_while(Some(&table), root, &[], &Steps::new(&[]), 100, || {
                table.exit(600);
                table.exit(650);
            })
            .await;
            assert_eq!(result.found, found);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn waits_past_the_bound_for_an_orphan_cleanup_and_lists_nothing_for_it() {
        let table = ProcessTable::default();
        let cleanup = tokio::time::sleep(Duration::from_millis(2 * AGENT_EXIT_WAIT_MS));
        let root = ExitedRoot {
            orphan_cleanup: Some(cleanup.boxed_local().shared()),
            ..killed_root()
        };
        let result = wait_while(Some(&table), root, &[], &Steps::new(&[]), 0, || {}).await;
        assert_eq!(result.found, Vec::<String>::new());
        assert_eq!(result.waited_ms, 2 * BOUND_MS);
        assert_eq!(table.lists(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn stops_once_the_host_quits() {
        let table = ProcessTable::new(&[process(600, ROOT, "claude.exe", SPAWNED_AT + 2_000)]);
        let steps = Steps::new(&[]);
        let result = wait_while(Some(&table), killed_root(), &[], &steps, 300, || {
            steps.stopping.set(true)
        })
        .await;
        assert_eq!(result.still_running, ["claude.exe"]);
        assert_eq!(result.waited_ms, 2 * POLL_MS);
    }

    #[tokio::test(start_paused = true)]
    async fn waits_by_pid_for_what_was_listed_before_the_kill() {
        let steps = Steps::new(&[700, 710]);
        let root = listed_before_the_kill(&[(700, "claude"), (710, "node"), (720, "gone")]);
        let result = wait_while(None, root, &[], &steps, 300, || {
            steps.alive.borrow_mut().clear()
        })
        .await;
        assert_eq!(result.found, ["claude", "node", "gone"]);
        assert_eq!(result.still_running, Vec::<String>::new());
        assert_eq!(result.waited_ms, 2 * POLL_MS);

        let steps = Steps::new(&[700, 800]);
        let root = listed_before_the_kill(&[(700, "claude"), (800, "bash")]);
        let result = wait_while(None, root, &[800], &steps, 0, || {}).await;
        assert_eq!(result.found, ["claude"]);
        assert_eq!(result.still_running, ["claude"]);
    }

    #[test]
    fn forgets_a_shell_that_ended_long_ago() {
        let old = ExitedRoot {
            exited_at_ms: EXITED_AT - EXITED_ROOT_LEDGER_MS,
            ..killed_root()
        };
        let mut roots = vec![old, killed_root()];
        prune_exited_roots(&mut roots, EXITED_AT);
        let left: Vec<i64> = roots.iter().map(|root| root.exited_at_ms).collect();
        assert_eq!(left, [EXITED_AT]);
    }

    fn info(pid: u32, ppid: u32, comm: &str) -> ProcessInfo {
        ProcessInfo {
            pid,
            ppid,
            comm: comm.to_owned(),
        }
    }

    #[test]
    fn a_shell_is_a_launcher_by_its_file_name_in_any_case() {
        for image in [
            "bash",
            "cmd.exe",
            "dash",
            "env",
            "fish",
            "nu.exe",
            "powershell.exe",
            "PwSh.EXE",
            "sh",
            "/bin/zsh",
            r"C:\Windows\System32\cmd.exe",
        ] {
            assert!(is_launcher(image), "{image}");
        }
        for image in [
            "claude.exe",
            "node",
            "bash.cmd",
            "zsh.exe.exe",
            "",
            "cmd.exe/tool",
        ] {
            assert!(!is_launcher(image), "{image}");
        }
    }

    #[test]
    fn the_agent_is_what_the_shell_started_through_a_launcher() {
        let rows = [
            info(ROOT, 1, "bash"),
            // What a shell leaves when it starts a program in its own place, and then the agent.
            info(700, ROOT, "bash"),
            info(705, 700, "claude"),
            info(710, 705, "node"),
            info(711, 710, "sh"),
            info(900, 1, "unrelated"),
            info(1, 1, "init"),
        ];
        let pids = |rows: &[ProcessInfo]| -> Vec<u32> {
            let agent = agent_descendants_of(rows, ROOT);
            agent.iter().map(|row| row.pid).collect()
        };
        assert_eq!(pids(&rows), [700, 705]);

        // A list taken while processes changed can go in a circle.
        let circle = [
            info(700, ROOT, "sh"),
            info(710, 700, "bash"),
            info(700, 710, "sh"),
        ];
        assert_eq!(pids(&circle), [700, 710]);
    }
}
