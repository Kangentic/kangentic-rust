//! What a shell leaves running when it ends: asked to exit, waited for, and ended.

use std::collections::HashSet;

use super::*;
use crate::processes::dead_root_orphans::{DEAD_ROOT_ORPHAN_EXIT_GRACE_MS, OrphanApi};
use crate::processes::exited_root_wait::{
    AGENT_EXIT_WAIT_MS, EXITED_ROOT_LEDGER_MS, KILL_SNAPSHOT_CAP_MS,
};
use crate::processes::testing::{FakeProcess, ProcessTable, process};
use crate::spawn::testing::on_local_set;
use crate::test_log::Log;

const SPAWNED_AT: i64 = 10_000;
const ROOT_CREATED_AT: i64 = SPAWNED_AT + 30;
const EXITED_AT: i64 = 70_000;
const TASK: &str = "task-a";
/// How long Windows' output is quiet before an exit is told.
const QUIET_MS: u64 = 1_000;

fn agent() -> FakeProcess {
    process(600, ROOT_PID, "claude.exe", SPAWNED_AT + 2_000)
}

/// Processes on Windows, with the lifetimes of the first shells.
fn table_with(processes: &[FakeProcess]) -> ProcessTable {
    let table = ProcessTable::new(processes);
    for pid in ROOT_PID..ROOT_PID + 4 {
        table.set_root(pid, ROOT_CREATED_AT, None);
    }
    table
}

fn setup_with(table: &ProcessTable) -> Setup {
    let api: Rc<dyn OrphanApi> = Rc::new(table.clone());
    Setup {
        platform: Platform::Windows,
        start_ms: SPAWNED_AT,
        load_orphan_api: Some(Box::new(move || Ok(Rc::clone(&api)))),
        ..Setup::default()
    }
}

fn task_session(changes: Value) -> Value {
    let task = json!({ "taskId": TASK, "exitSequence": ["\x03", "/exit\r"] });
    merged(task, changes)
}

const KILL: fn(u64) -> Value = |pty_id| json!({ "type": "kill", "ptyId": pty_id });
const SHUTDOWN: fn() -> Value = || json!({ "type": "shutdown" });
const ASKED: [&str; 2] = ["write \x03", "write /exit\r"];

/// Ends the shell at [`EXITED_AT`], and waits until that is told.
async fn exit_on_its_own(rig: &Rig, table: &ProcessTable, terminal: &FakeTerminal) {
    rig.clock.set(EXITED_AT);
    table.set_root(terminal.pid, ROOT_CREATED_AT, Some(EXITED_AT));
    rig.exit(terminal, 1).await;
    after(QUIET_MS).await;
}

#[tokio::test(start_paused = true)]
async fn an_agent_whose_shell_is_gone_is_asked_to_exit_and_its_console_stays_until_it_did() {
    on_local_set(async {
        let table = table_with(&[agent()]);
        let rig = rig_with(setup_with(&table));
        let terminal = rig.spawn(task_session(json!({}))).await;
        exit_on_its_own(&rig, &table, &terminal).await;
        assert_eq!(rig.of("exit").len(), 1);
        assert_eq!(terminal.called(), ASKED);
        after(750).await;
        assert_eq!(terminal.called(), ASKED);
        table.exit(600);
        after(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS * 2).await;
        assert_eq!(terminal.called(), [ASKED[0], ASKED[1], "release"]);
        assert_eq!(table.terminated(), [0; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_pause_in_the_exit_keys_is_kept() {
    on_local_set(async {
        let table = table_with(&[agent()]);
        let rig = rig_with(setup_with(&table));
        let keys = json!({ "exitSequence": ["\x03", { "delayMs": 400 }, "/exit\r"] });
        let terminal = rig.spawn(task_session(keys)).await;
        exit_on_its_own(&rig, &table, &terminal).await;
        after(300).await;
        assert_eq!(terminal.written(), ["\x03"]);
        after(200).await;
        assert_eq!(terminal.written(), ["\x03", "/exit\r"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn after_the_grace_only_what_the_shell_itself_started_is_ended() {
    on_local_set(async {
        let live_shell = ROOT_PID + 1;
        // The shell ended two seconds before it was told.
        let ended_at = EXITED_AT - 2_000;
        let table = table_with(&[
            agent(),
            process(610, 600, "node.exe", SPAWNED_AT + 3_000),
            process(620, ROOT_PID, "later.exe", EXITED_AT + 1_000),
            process(630, ROOT_PID, "earlier.exe", SPAWNED_AT - 5_000),
            process(640, ROOT_PID, "newcomer-child.exe", ended_at + 500),
            process(live_shell, ROOT_PID, "pwsh.exe", SPAWNED_AT + 1_000),
        ]);
        let rig = rig_with(setup_with(&table));
        let dead = rig
            .spawn(task_session(json!({ "sessionId": "dead" })))
            .await;
        rig.spawn(task_session(json!({ "ptyId": 2, "sessionId": "alive" })))
            .await;
        rig.clock.set(EXITED_AT);
        table.set_root(ROOT_PID, ROOT_CREATED_AT, Some(ended_at));
        rig.exit(&dead, 1).await;
        after(QUIET_MS + DEAD_ROOT_ORPHAN_EXIT_GRACE_MS - 500).await;
        assert_eq!(table.terminated(), [0; 0]);
        after(1_000).await;
        assert_eq!(table.terminated(), [600, 610]);
        assert_eq!(dead.count("release"), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_shell_is_held_on_to_from_its_start_to_its_exit() {
    on_local_set(async {
        for before_exit in [None, Some(KILL(1)), Some(SHUTDOWN())] {
            let table = table_with(&[]);
            let rig = rig_with(setup_with(&table));
            let terminal = rig.spawn(task_session(json!({}))).await;
            if let Some(command) = before_exit {
                rig.command(command).await;
            }
            assert_eq!(table.pins(), [(ROOT_PID, true)]);
            exit_on_its_own(&rig, &table, &terminal).await;
            assert_eq!(table.pins(), [(ROOT_PID, false)]);
        }
        let table = table_with(&[]);
        let rig = rig_with(setup_with(&table));
        let raw = rig.spawn_raw(json!({})).await;
        assert_eq!(table.pins(), [(ROOT_PID, true)]);
        exit_on_its_own(&rig, &table, &raw).await;
        assert_eq!(table.pins(), [(ROOT_PID, false)]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn what_a_shell_ran_is_left_alone_when_its_lifetime_is_not_known() {
    on_local_set(async {
        let log = Log::default();
        let _heard = log.hear();
        // The process with its pid was there long before.
        let another = table_with(&[agent()]);
        another.set_root(ROOT_PID, SPAWNED_AT - 5_000, None);
        // Windows does not say when the shell ended.
        let endless = table_with(&[agent()]);
        for (table, pins) in [(another, 0), (endless, 1)] {
            let rig = rig_with(setup_with(&table));
            let terminal = rig.spawn(task_session(json!({}))).await;
            assert_eq!(table.pins().len(), pins);
            rig.clock.set(EXITED_AT);
            rig.exit(&terminal, 1).await;
            after(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS * 2).await;
            assert_eq!(terminal.called(), ["release"]);
            assert_eq!((table.lists(), table.terminated()), (0, vec![]));
        }
        // Once for each of the two.
        let said = concat!(
            "WARN [pty-host] session session-'s shell exited on its own, but its lifetime could not ",
            "be read; what it ran is left running"
        );
        assert_eq!(log.about("lifetime"), [said, said]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_searched_for_after_a_kill_in_a_quit_under_wsl_or_without_the_calls() {
    on_local_set(async {
        let wsl = json!({ "file": r"C:\Windows\System32\wsl.exe" });
        for (before_exit, changes, has_calls) in [
            (Some(KILL(1)), json!({}), true),
            (Some(SHUTDOWN()), json!({}), true),
            (None, wsl, true),
            (None, json!({}), false),
        ] {
            let table = table_with(&[agent()]);
            let mut setup = setup_with(&table);
            if !has_calls {
                setup.load_orphan_api = None;
            }
            let rig = rig_with(setup);
            let terminal = rig.spawn(task_session(changes)).await;
            if let Some(command) = before_exit {
                rig.command(command).await;
            }
            exit_on_its_own(&rig, &table, &terminal).await;
            after(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS * 2).await;
            assert_eq!((table.lists(), terminal.written().len()), (0, 0));
            assert_eq!(terminal.count("release"), 1);
        }

        let table = table_with(&[agent()]);
        let rig = rig_with(Setup {
            platform: Platform::Linux,
            ..setup_with(&table)
        });
        let terminal = rig
            .spawn(task_session(json!({ "file": "/bin/bash" })))
            .await;
        exit_on_its_own(&rig, &table, &terminal).await;
        assert_eq!(table.pins(), []);
        assert_eq!(terminal.called(), [""; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn calls_that_did_not_load_are_tried_again_at_the_next_start_and_reported_once() {
    on_local_set(async {
        let table = table_with(&[]);
        let loads = Rc::new(Cell::new(0));
        let (api, counted): (Rc<dyn OrphanApi>, _) = (Rc::new(table.clone()), Rc::clone(&loads));
        let rig = rig_with(Setup {
            load_orphan_api: Some(Box::new(move || {
                counted.set(counted.get() + 1);
                if counted.get() <= 2 {
                    return Err(RemoteError::new("the library did not load"));
                }
                Ok(Rc::clone(&api))
            })),
            ..setup_with(&table)
        });
        // The first try is made before any terminal starts.
        assert_eq!(loads.get(), 1);
        let first = rig.spawn(json!({})).await;
        assert_eq!((loads.get(), table.pins()), (2, vec![]));
        rig.spawn(json!({ "ptyId": 2, "sessionId": "second" }))
            .await;
        rig.spawn(json!({ "ptyId": 3, "sessionId": "third" })).await;
        assert_eq!(loads.get(), 3);
        assert_eq!(table.pins(), [(ROOT_PID + 1, true), (ROOT_PID + 2, true)]);
        let reported = rig.of("handledError");
        assert_eq!(reported.len(), 1);
        assert_eq!(reported[0]["code"], "orphan_api_load");
        exit_on_its_own(&rig, &table, &first).await;
        assert_eq!(first.called(), ["release"]);
    })
    .await;
}

type Waited = tokio::task::JoinHandle<Value>;

/// Asks for the wait, and lets it start.
async fn wait_for(rig: &Rig, task_id: &str) -> Waited {
    let ask = json!({ "taskIds": [task_id] });
    let waited = rig.handle.handle_request("awaitAgentExit", ask);
    let waited = tokio::task::spawn_local(async move { waited.await.unwrap().unwrap() });
    settle().await;
    waited
}

fn no_wait() -> Value {
    json!({ "found": [], "stillRunning": [], "waitedMs": 0 })
}

#[tokio::test(start_paused = true)]
async fn after_a_kill_the_agent_of_the_shell_is_waited_for() {
    on_local_set(async {
        for exits_first in [true, false] {
            // An earlier process with the shell's pid started the other one.
            let earlier = process(650, ROOT_PID, "earlier-owner-child.exe", SPAWNED_AT - 500);
            let table = table_with(&[earlier, agent()]);
            let rig = rig_with(setup_with(&table));
            let terminal = rig.spawn(task_session(json!({}))).await;
            rig.clock.set(EXITED_AT);
            rig.command(KILL(1)).await;
            if exits_first {
                rig.exit(&terminal, 1).await;
                after(QUIET_MS).await;
            }
            let waited = wait_for(&rig, TASK).await;
            after(500).await;
            assert!(!waited.is_finished());
            table.exit(600);
            after(500).await;
            assert!(waited.is_finished());
            let waited = waited.await.unwrap();
            assert_eq!(waited["found"], json!(["claude.exe"]));
            assert_eq!(waited["stillRunning"], json!([]));
            assert_eq!(table.terminated(), [0; 0]);
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_wait_is_over_at_once_for_another_task_and_for_a_shell_that_ended_long_ago() {
    on_local_set(async {
        let table = table_with(&[agent()]);
        let rig = rig_with(setup_with(&table));
        rig.spawn(task_session(json!({}))).await;
        rig.clock.set(EXITED_AT);
        rig.command(KILL(1)).await;
        assert_eq!(
            wait_for(&rig, "another-task").await.await.unwrap(),
            no_wait()
        );
        rig.clock.set(EXITED_AT + EXITED_ROOT_LEDGER_MS);
        assert_eq!(wait_for(&rig, TASK).await.await.unwrap(), no_wait());
        assert_eq!(table.lists(), 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_waited_for_after_the_kill_of_a_wsl_shell() {
    on_local_set(async {
        let table = table_with(&[agent()]);
        let rig = rig_with(setup_with(&table));
        let terminal = rig.spawn(task_session(json!({ "file": "wsl.exe" }))).await;
        rig.command(KILL(1)).await;
        assert_eq!(terminal.count("kill"), 1);
        assert_eq!(wait_for(&rig, TASK).await.await.unwrap(), no_wait());
        assert_eq!(table.lists(), 0);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn after_an_exit_the_wait_lasts_as_long_as_the_agent_has_to_exit_by_itself() {
    on_local_set(async {
        let table = table_with(&[agent()]);
        let rig = rig_with(setup_with(&table));
        let terminal = rig.spawn(task_session(json!({}))).await;
        exit_on_its_own(&rig, &table, &terminal).await;
        let waited = wait_for(&rig, TASK).await;
        // Longer than a wait after a kill.
        after(AGENT_EXIT_WAIT_MS + 1_000).await;
        assert!(!waited.is_finished());
        table.exit(600);
        after(500).await;
        assert_eq!(waited.await.unwrap()["stillRunning"], json!([]));
        assert_eq!(table.terminated(), [0; 0]);
    })
    .await;
}

/// A list of processes that is there when the test says so.
#[derive(Clone, Default)]
struct Listing(Rc<RefCell<Vec<oneshot::Sender<Vec<ProcessInfo>>>>>);

impl Listing {
    fn list(&self) -> ListAll {
        let asked = Rc::clone(&self.0);
        Box::new(move || {
            let (listed, is_listed) = oneshot::channel();
            asked.borrow_mut().push(listed);
            is_listed.map(Result::unwrap_or_default).boxed_local()
        })
    }

    fn asked(&self) -> usize {
        self.0.borrow().len()
    }

    async fn answers(&self, rows: &[(u32, u32, &str)]) {
        let rows = rows.iter().map(|(pid, ppid, comm)| ProcessInfo {
            pid: *pid,
            ppid: *ppid,
            comm: (*comm).to_owned(),
        });
        let listed = self.0.borrow_mut().pop().unwrap();
        listed.send(rows.collect()).unwrap();
        settle().await;
    }
}

const UNDER_THE_SHELL: [(u32, u32, &str); 4] = [
    (ROOT_PID, 1, "bash"),
    (700, ROOT_PID, "claude"),
    (710, 700, "node"),
    (900, 1, "unrelated"),
];

struct Posix {
    rig: Rig,
    /// Asked for by the app.
    whole: Listing,
    before_kill: Listing,
    alive: Rc<RefCell<HashSet<u32>>>,
}

fn posix() -> Posix {
    let (whole, before_kill) = (Listing::default(), Listing::default());
    let alive = Rc::new(RefCell::new(HashSet::from([700, 710])));
    let is_alive = Rc::clone(&alive);
    let rig = rig_with(Setup {
        start_ms: SPAWNED_AT,
        list_processes: whole.list(),
        list_before_kill: Some(before_kill.list()),
        is_alive: Rc::new(move |pid| is_alive.borrow().contains(&pid)),
        ..Setup::default()
    });
    Posix {
        rig,
        whole,
        before_kill,
        alive,
    }
}

#[tokio::test(start_paused = true)]
async fn away_from_windows_the_agent_is_looked_up_before_the_kill() {
    on_local_set(async {
        let posix = posix();
        let rig = &posix.rig;
        let terminal = rig
            .spawn(task_session(json!({ "file": "/bin/bash" })))
            .await;
        rig.command(KILL(1)).await;
        assert_eq!(terminal.count("kill"), 0);
        posix.before_kill.answers(&UNDER_THE_SHELL).await;
        assert_eq!(terminal.count("kill"), 1);
        rig.exit(&terminal, 129).await;
        let waited = wait_for(rig, TASK).await;
        after(500).await;
        assert!(!waited.is_finished());
        posix.alive.borrow_mut().clear();
        after(500).await;
        let waited = waited.await.unwrap();
        assert_eq!(
            (&waited["found"], &waited["stillRunning"]),
            (&json!(["claude"]), &json!([]))
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_kill_does_not_wait_long_for_the_list() {
    on_local_set(async {
        let posix = posix();
        let terminal = posix.rig.spawn(task_session(json!({}))).await;
        posix.rig.command(KILL(1)).await;
        after(KILL_SNAPSHOT_CAP_MS - 1).await;
        assert_eq!(terminal.count("kill"), 0);
        after(1).await;
        assert_eq!(terminal.count("kill"), 1);
        posix.rig.exit(&terminal, 129).await;
        assert_eq!(
            wait_for(&posix.rig, TASK).await.await.unwrap()["found"],
            json!([])
        );
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn kills_and_the_app_share_a_list_that_is_being_made() {
    on_local_set(async {
        let posix = posix();
        let rig = &posix.rig;
        let first = rig.spawn(task_session(json!({}))).await;
        let second = json!({ "ptyId": 2, "sessionId": "session-2" });
        let second = rig.spawn(task_session(second)).await;
        rig.command(KILL(1)).await;
        rig.command(KILL(2)).await;
        assert_eq!(posix.before_kill.asked(), 1);
        posix.before_kill.answers(&UNDER_THE_SHELL).await;
        assert_eq!((first.count("kill"), second.count("kill")), (1, 1));

        // The app's own list serves a kill too.
        let third = rig
            .spawn(task_session(
                json!({ "ptyId": 3, "sessionId": "session-3" }),
            ))
            .await;
        let listed = rig.handle.handle_request("listProcesses", json!({}));
        settle().await;
        rig.command(KILL(3)).await;
        assert_eq!((third.count("kill"), posix.before_kill.asked()), (0, 0));
        posix.whole.answers(&UNDER_THE_SHELL).await;
        assert_eq!(third.count("kill"), 1);
        assert_eq!(listed.await.unwrap().unwrap().as_array().unwrap().len(), 4);

        // Once it has answered, the next kill asks for its own.
        rig.spawn(task_session(
            json!({ "ptyId": 4, "sessionId": "session-4" }),
        ))
        .await;
        rig.command(KILL(4)).await;
        assert_eq!(posix.before_kill.asked(), 1);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_list_for_the_app_leaves_the_one_a_kill_waits_for_alone() {
    on_local_set(async {
        let posix = posix();
        let rig = &posix.rig;
        let first = rig.spawn(task_session(json!({}))).await;
        let second = json!({ "ptyId": 2, "sessionId": "session-2" });
        let second = rig.spawn(task_session(second)).await;
        rig.command(KILL(1)).await;
        let listed = rig.handle.handle_request("listProcesses", json!({}));
        settle().await;
        rig.command(KILL(2)).await;
        assert_eq!((posix.whole.asked(), posix.before_kill.asked()), (1, 1));
        posix.whole.answers(&UNDER_THE_SHELL).await;
        assert_eq!(listed.await.unwrap().unwrap().as_array().unwrap().len(), 4);
        assert_eq!((first.count("kill"), second.count("kill")), (0, 0));
        posix.before_kill.answers(&UNDER_THE_SHELL).await;
        assert_eq!((first.count("kill"), second.count("kill")), (1, 1));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_shell_that_ends_while_its_kill_waits_is_not_killed() {
    on_local_set(async {
        let posix = posix();
        let terminal = posix.rig.spawn(task_session(json!({}))).await;
        posix.rig.command(KILL(1)).await;
        posix.rig.exit(&terminal, 0).await;
        posix.before_kill.answers(&UNDER_THE_SHELL).await;
        assert_eq!(terminal.called(), [""; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn on_windows_the_children_of_a_named_shell_are_marked() {
    on_local_set(async {
        let early = process(600, ROOT_PID, "claude.exe", ROOT_CREATED_AT - 1);
        for (agent, asked, has_calls, is_marked) in [
            (agent(), json!({ "shellPid": ROOT_PID }), true, true),
            // An earlier process with the shell's pid started it.
            (early, json!({ "shellPid": ROOT_PID }), true, false),
            (agent(), json!({ "shellPid": ROOT_PID }), false, false),
            (agent(), json!({}), true, false),
            (agent(), json!({ "shellPid": 999 }), true, false),
        ] {
            let table = table_with(&[agent]);
            let whole = Listing::default();
            let mut setup = Setup {
                list_processes: whole.list(),
                ..setup_with(&table)
            };
            if !has_calls {
                setup.load_orphan_api = None;
            }
            let rig = rig_with(setup);
            let terminal = rig.spawn(task_session(json!({}))).await;
            let listed = rig.handle.handle_request("listProcesses", asked);
            settle().await;
            // The kill waits for no list here.
            rig.command(KILL(1)).await;
            assert_eq!(terminal.count("kill"), 1);
            whole.answers(&[(600, ROOT_PID, "claude")]).await;
            let mut expected = json!({ "pid": 600, "ppid": ROOT_PID, "comm": "claude" });
            if is_marked {
                expected["startedByShell"] = json!(true);
            }
            assert_eq!(listed.await.unwrap().unwrap(), json!([expected]));
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn nothing_is_waited_for_without_a_task_without_a_list_or_in_a_quit() {
    on_local_set(async {
        let windows = |has_calls: bool| {
            let mut setup = setup_with(&table_with(&[agent()]));
            if !has_calls {
                setup.load_orphan_api = None;
            }
            rig_with(setup)
        };
        let no_list = rig_with(Setup {
            start_ms: SPAWNED_AT,
            ..Setup::default()
        });
        let posix = posix();
        for (rig, task_id, command) in [
            (&no_list, json!(TASK), KILL(1)),
            (&windows(false), json!(TASK), KILL(1)),
            (&windows(true), Value::Null, KILL(1)),
            (&posix.rig, Value::Null, KILL(1)),
            (&windows(true), json!(TASK), SHUTDOWN()),
        ] {
            let terminal = rig.spawn(task_session(json!({ "taskId": task_id }))).await;
            rig.command(command).await;
            rig.exit(&terminal, 1).await;
            after(QUIET_MS).await;
            assert_eq!(wait_for(rig, TASK).await.await.unwrap(), no_wait());
        }
        assert_eq!(posix.before_kill.asked(), 0);
    })
    .await;
}

/// What a person reads in the log when an agent was left behind.
#[tokio::test(start_paused = true)]
async fn the_log_says_what_a_shell_left_running_and_how_each_part_of_it_ended() {
    on_local_set(async {
        let log = Log::default();
        let _heard = log.hear();
        let table = table_with(&[
            agent(),
            process(610, ROOT_PID, "node.exe", SPAWNED_AT + 3_000),
        ]);
        // Its pid names another program by the time it is to be ended.
        table.reuse_pid_before_terminate(process(610, 1, "other.exe", EXITED_AT + 5_000));
        let rig = rig_with(setup_with(&table));
        let terminal = rig.spawn(task_session(json!({}))).await;
        // The console takes no keys.
        let refused = io::Error::other("the pipe is closed");
        terminal.write_error.set(Some(refused));
        exit_on_its_own(&rig, &table, &terminal).await;
        after(DEAD_ROOT_ORPHAN_EXIT_GRACE_MS * 2).await;

        assert_eq!(
            log.about("exited on its own"),
            [
                "INFO [pty-host] session session-'s shell exited on its own, leaving claude.exe, node.exe \
                 running; could not ask it to exit; exited by themselves: 0; terminated after the grace: \
                 1 (claude.exe)"
            ]
        );
        assert_eq!(
            log.about("could not be terminated"),
            [
                "WARN [pty-host] session session-: 1 process(es) its exited shell left running could not \
                 be terminated"
            ]
        );
        assert_eq!(terminal.called(), ["release"]);
    })
    .await;
}
