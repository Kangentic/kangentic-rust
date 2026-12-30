//! What the core tells the reaper of a task's processes, and what it answers without one.

use std::collections::HashMap;

use kangentic_pty_output::process_tag::reap::TaggedReaper;
use kangentic_pty_output::process_tag::scan::{
    CommitRead, KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessScan,
    ReaderError, ScanOptions, ScanStep, ScannedProcess, ToolFailureCause,
};

use super::super::TaggedProcesses;
use super::*;
use crate::spawn::testing::on_local_set;

const TASK: &str = "7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7";
const MAIN_PID: u32 = 1_000;
const GIGABYTE: u64 = 1 << 30;

fn row(pid: u32, parent_pid: u32, is_tagged: bool) -> ScannedProcess {
    ScannedProcess {
        pid,
        parent_pid,
        start_key: format!("start-{pid}"),
        tag: is_tagged.then(|| TASK.to_owned()),
        working_directory: Some("/mock/project".to_owned()),
        commit: CommitRead::Bytes(GIGABYTE),
        ..ScannedProcess::default()
    }
}

#[derive(Default)]
struct Table {
    processes: Mutex<Vec<ScannedProcess>>,
    killed: Mutex<Vec<u32>>,
    scans: AtomicI64,
    fails: bool,
}

struct Reader(Arc<Table>);

impl ProcessReader for Reader {
    fn scan(&self, _options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        self.0.scans.fetch_add(1, Ordering::Relaxed);
        if self.0.fails {
            let message = "lsappinfo list did not run: timeout";
            return Err(ReaderError::at(
                ScanStep::WindowList,
                Some(ToolFailureCause::Timeout),
                message,
            ));
        }
        Ok(ProcessScan {
            processes: lock(&self.0.processes).clone(),
            unreadable_count: 0,
        })
    }

    fn kill(&self, target: &ScannedProcess, _strength: KillStrength) -> bool {
        lock(&self.0.killed).push(target.pid);
        lock(&self.0.processes).retain(|process| process.pid != target.pid);
        true
    }

    fn describe(&self, _targets: &[&ScannedProcess]) -> HashMap<u32, String> {
        HashMap::new()
    }

    fn is_running(&self, target: &ProcessIdentity) -> Option<bool> {
        Some(target.pid == 5_000)
    }

    fn connections(
        &self,
        _listeners: &[&ScannedProcess],
        _clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        Ok(LocalConnectionRead::default())
    }
}

fn rig_over(table: &Arc<Table>, platform: Platform) -> Rig {
    let table = Arc::clone(table);
    rig_with(Setup {
        platform,
        create_reaper: Some(Box::new(move |surroundings| {
            let reader = Reader(Arc::clone(&table));
            Some(Arc::new(TaggedReaper::new(reader, surroundings)) as Arc<dyn TaggedProcesses>)
        })),
        ..Setup::default()
    })
}

fn table_of(processes: Vec<ScannedProcess>) -> Arc<Table> {
    Arc::new(Table {
        processes: Mutex::new(processes),
        ..Table::default()
    })
}

fn tasks() -> Value {
    json!([{ "taskId": TASK, "directories": ["/mock/project"], "worktreePath": null }])
}

async fn reap(rig: &Rig) -> Value {
    let reap = json!({ "tasks": tasks(), "mainPid": MAIN_PID, "stop": true });
    rig.answer("reapTaggedProcesses", reap).await
}

async fn stop(rig: &Rig, pid: u32) -> Value {
    let stop = json!({ "pid": pid, "startKey": format!("start-{pid}"), "mainPid": MAIN_PID });
    rig.answer("stopReportedProcess", stop).await
}

#[tokio::test(start_paused = true)]
async fn an_open_terminal_and_what_it_runs_are_never_reaped() {
    on_local_set(async {
        for is_raw in [false, true] {
            let processes = || {
                vec![
                    row(MAIN_PID, 900, false),
                    row(ROOT_PID, 7_777, true),
                    row(4_300, ROOT_PID, true),
                    row(5_000, 1, true),
                ]
            };
            let table = table_of(processes());
            let rig = rig_over(&table, Platform::Linux);
            let terminal = if is_raw {
                rig.spawn_raw(json!({ "file": "bash" })).await
            } else {
                rig.spawn(json!({})).await
            };
            assert_eq!(reap(&rig).await["killedPids"], json!([5_000]));
            assert_eq!(*lock(&table.killed), [5_000]);
            // Not even when the user names it.
            assert_eq!(stop(&rig, ROOT_PID).await["outcome"], "failed");
            assert_eq!(*lock(&table.killed), [5_000]);

            // It is told to end, and is still there when another terminal opens.
            let pty_id = if is_raw { 9 } else { 1 };
            rig.command(json!({ "type": "kill", "ptyId": pty_id }))
                .await;
            after(1_000).await;
            assert_eq!(terminal.count("kill"), 1);
            rig.spawn(json!({ "ptyId": 2, "sessionId": "session-2" }))
                .await;
            *lock(&table.processes) = processes();
            assert_eq!(reap(&rig).await["killedPids"], json!([5_000]));
            assert_eq!(stop(&rig, ROOT_PID).await["outcome"], "failed");

            rig.exit(&terminal, 0).await;
            *lock(&table.processes) = processes();
            assert_eq!(
                reap(&rig).await["killedPids"],
                json!([ROOT_PID, 4_300, 5_000])
            );
        }
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_app_hears_when_a_reap_and_a_stop_start_and_nothing_of_a_check() {
    on_local_set(async {
        let table = table_of(vec![row(MAIN_PID, 900, false)]);
        let rig = rig_over(&table, Platform::Linux);
        let identities = json!([
            { "pid": 5_000, "startKey": "start-5000" }, { "pid": 5_001, "startKey": "start-5001" },
        ]);
        let checked = rig
            .answer(
                "checkReportedProcesses",
                json!({ "identities": identities }),
            )
            .await;
        assert_eq!(checked, json!([true, false]));
        assert_eq!(table.scans.load(Ordering::Relaxed), 0);
        assert_eq!(*lock(&rig.batches), []);
        reap(&rig).await;
        stop(&rig, 5_000).await;
        let batches = [
            QueuedMethod::ReapTaggedProcesses,
            QueuedMethod::StopReportedProcess,
        ];
        assert_eq!(*lock(&rig.batches), batches);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn the_app_hears_why_a_reap_or_a_stop_failed() {
    on_local_set(async {
        let table = Arc::new(Table {
            fails: true,
            ..Table::default()
        });
        let rig = rig_over(&table, Platform::MacOs);
        for answer in [reap(&rig).await, stop(&rig, 5_000).await] {
            assert_eq!(answer["failureCode"], "window_list");
            assert_eq!(answer["failurePass"], "first");
            assert_eq!(answer["failureCause"], "timeout");
            assert_eq!(
                answer["failureReason"],
                "lsappinfo list did not run: timeout"
            );
        }
    })
    .await;
}

fn probe() -> Value {
    json!({ "tasks": tasks(), "mainPid": MAIN_PID, "readConnections": false })
}

#[tokio::test(start_paused = true)]
async fn the_app_hears_of_a_probe_and_a_census_that_could_not_look() {
    on_local_set(async {
        let table = Arc::new(Table {
            fails: true,
            ..Table::default()
        });
        let rig = rig_over(&table, Platform::Windows);
        let probed = rig.answer("probeTaskProcesses", probe()).await;
        let counted = rig.answer("censusHostMemory", census()).await;
        assert_eq!(
            (&probed["failed"], &counted["failed"]),
            (&json!(true), &json!(true))
        );
        let codes: Vec<String> = rig
            .of("handledError")
            .iter()
            .map(|event| text(&event["code"]))
            .collect();
        assert_eq!(codes, ["task_tree_probe", "host_memory_census"]);
        assert_eq!(*lock(&table.killed), [0; 0]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_probe_says_what_a_task_runs_and_ends_nothing() {
    on_local_set(async {
        let table = table_of(vec![row(MAIN_PID, 900, false), row(5_000, 1, true)]);
        let rig = rig_over(&table, Platform::Linux);
        let probed = rig.answer("probeTaskProcesses", probe()).await;
        assert_eq!(probed["failed"], false);
        assert_eq!(probed["entries"].as_array().unwrap().len(), 1);
        let entry = &probed["entries"][0];
        assert_eq!(
            (&entry["taskId"], &entry["connected"]),
            (&json!(TASK), &json!(false))
        );
        assert_eq!(entry["processes"][0]["pid"], 5_000);
        assert_eq!(*lock(&table.killed), [0; 0]);
        assert_eq!(table.scans.load(Ordering::Relaxed), 1);
    })
    .await;
}

fn census() -> Value {
    json!({ "electronPids": [], "agentProcessNames": [] })
}

#[tokio::test(start_paused = true)]
async fn a_census_counts_every_open_terminal_and_none_that_ended() {
    on_local_set(async {
        let [session, raw, ended, detached] = [ROOT_PID, ROOT_PID + 1, ROOT_PID + 2, 700_000];
        let table = table_of(vec![
            row(session, 1, true),
            row(raw, 1, false),
            row(ended, 1, false),
            row(detached, 1, true),
        ]);
        let rig = rig_over(&table, Platform::Windows);
        rig.spawn(json!({ "taskId": TASK })).await;
        rig.spawn_raw(json!({})).await;
        let gone = rig
            .spawn(json!({ "ptyId": 3, "sessionId": "session-gone" }))
            .await;
        rig.exit(&gone, 0).await;
        after(1_000).await;
        let census = rig.answer("censusHostMemory", census()).await;
        let used = |count: u64| json!({ "bytes": count * GIGABYTE, "count": count });
        assert_eq!(
            (&census["supported"], &census["failed"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(census["livePty"], used(2));
        assert_eq!(census["otherSameUser"], used(1));
        let tagged = &census["tagged"][0];
        assert_eq!(
            (&tagged["taskId"], &tagged["hasLiveSession"]),
            (&json!(TASK), &json!(true))
        );
        assert_eq!(tagged["detail"][0]["linkBroken"], true);
        assert!(!census.to_string().contains(&detached.to_string()));
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_computer_whose_processes_cannot_be_read_ends_nothing() {
    on_local_set(async {
        let rig = rig_with(Setup {
            platform: Platform::Windows,
            create_reaper: Some(Box::new(|_| None)),
            ..Setup::default()
        });
        let nothing = json!({
            "killedPids": [], "unreadableCount": 0, "failureReason": null, "failureCode": null,
            "failurePass": null, "failureCause": null, "entries": [],
        });
        assert_eq!(reap(&rig).await, nothing);
        let failed = json!({
            "outcome": "failed", "failureCode": null, "failurePass": null, "failureCause": null,
            "failureReason": null,
        });
        assert_eq!(stop(&rig, 5_000).await, failed);
        let probed = rig.answer("probeTaskProcesses", probe()).await;
        assert_eq!(probed, json!({ "entries": [], "failed": true }));
        let identities = json!([{ "pid": 5_000, "startKey": "start-5000" }]);
        let checked = rig
            .answer("checkReportedProcesses", json!({ "identities": identities }))
            .await;
        assert_eq!(checked, json!([null]));
        let none = json!({ "bytes": 0, "count": 0 });
        let census = rig.answer("censusHostMemory", census()).await;
        let empty = json!({
            "supported": true, "failed": true, "kangentic": none, "livePty": none, "kangenticChildren": none,
            "tagged": [], "otherSameUser": none, "unmeasuredCount": 0,
        });
        assert_eq!(census, empty);

        // Elsewhere there is no census at all.
        let rig = rig_with(Setup {
            create_reaper: Some(Box::new(|_| None)),
            ..Setup::default()
        });
        let census = rig.answer("censusHostMemory", self::census()).await;
        assert_eq!(census, merged(empty, json!({ "supported": false })));
    })
    .await;
}
