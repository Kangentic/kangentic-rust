//! The cases of `pty-host-spawn-worker.test.ts` for the service, with a worker the test plays. The last one runs
//! the real thread.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_common::Platform;

use super::*;
use crate::lock;
use crate::protocol::{ExecPrinted, ExecRequestOptions, Outcome};
use crate::spawn::testing::{
    DEADLY_PROGRAM, FakeProcesses, cli_params, on_local_set, settle, starter_over,
};

#[derive(Default)]
struct FakeWorker {
    sent: Mutex<Vec<ToWorker>>,
    /// Gone once it died.
    news: Mutex<Option<UnboundedSender<FromWorker>>>,
    was_ended: AtomicBool,
}

struct FakeHandle(Arc<FakeWorker>);

impl SpawnWorker for FakeHandle {
    fn post(&self, message: ToWorker) {
        lock(&self.0.sent).push(message);
    }
}

impl Drop for FakeHandle {
    fn drop(&mut self) {
        self.0.was_ended.store(true, Ordering::SeqCst);
    }
}

fn line_of(message: &ToWorker) -> String {
    match message {
        ToWorker::Exec { .. } => "exec".to_owned(),
        ToWorker::ListProcesses { .. } => "list".to_owned(),
        ToWorker::CliSpawn(params) => format!("spawn {}", params.process_id),
        ToWorker::CliWrite { process_id, data } => format!("write {process_id} {data}"),
        ToWorker::CliEndInput { process_id, data } => format!("end {process_id} {data:?}"),
        ToWorker::CliStop { process_id, mode } => format!("stop {process_id} {mode}"),
        ToWorker::CliStopAll => "stop all".to_owned(),
    }
}

struct Bench {
    service: WorkerSpawnService,
    workers: Arc<Mutex<Vec<Arc<FakeWorker>>>>,
    events: Arc<Mutex<Vec<HostEvent>>>,
    /// Each pin that was taken, with how many messages the worker had then.
    pins: Arc<Mutex<Vec<(u32, usize)>>>,
    released: Arc<Mutex<Vec<u32>>>,
    /// What this thread starts.
    processes: Arc<FakeProcesses>,
}

/// `starts` says whether a worker can start.
fn bench_that(starts: bool) -> Bench {
    let processes = Arc::new(FakeProcesses::default());
    let workers = Arc::new(Mutex::new(Vec::<Arc<FakeWorker>>::new()));
    let events = Arc::new(Mutex::new(Vec::new()));
    let (pins, released) = (Arc::new(Mutex::new(Vec::new())), Arc::default());
    let emit: EmitEvent = {
        let events = Arc::clone(&events);
        Arc::new(move |event| lock(&events).push(event))
    };
    let pin_run: PinRun = {
        let (workers, pins, released) = (
            Arc::clone(&workers),
            Arc::clone(&pins),
            Arc::clone(&released),
        );
        Arc::new(move |pid| {
            let sent = lock(&workers)
                .last()
                .map_or(0, |worker| lock(&worker.sent).len());
            lock(&pins).push((pid, sent));
            let released: Arc<Mutex<Vec<u32>>> = Arc::clone(&released);
            Some(Box::new(move || lock(&released).push(pid)))
        })
    };
    let start_worker: StartWorker = {
        let workers = Arc::clone(&workers);
        Box::new(move |news| {
            if !starts {
                return Err(io::Error::other("no thread left"));
            }
            let worker = Arc::new(FakeWorker {
                news: Mutex::new(Some(news)),
                ..FakeWorker::default()
            });
            lock(&workers).push(Arc::clone(&worker));
            Ok(Box::new(FakeHandle(worker)))
        })
    };
    let service = WorkerSpawnService::new(WorkerSpawnOptions {
        emit,
        pin_run,
        start_worker,
        starter: starter_over(&processes, Platform::Windows),
    });
    Bench {
        service,
        workers,
        events,
        pins,
        released,
        processes,
    }
}

fn bench() -> Bench {
    bench_that(true)
}

impl Bench {
    fn worker(&self) -> Arc<FakeWorker> {
        Arc::clone(lock(&self.workers).last().unwrap())
    }

    async fn tells(&self, news: FromWorker) {
        let sender = lock(&self.worker().news).clone().unwrap();
        sender.send(news).unwrap();
        settle().await;
    }

    async fn dies(&self) {
        lock(&self.worker().news).take();
        settle().await;
    }

    /// Lets the worker die until it is given up.
    async fn gives_the_worker_up(&self) {
        for crash in 0..MAX_WORKER_CRASHES {
            if crash > 0 {
                drop(self.service.exec(git()));
            }
            self.dies().await;
        }
    }

    fn sent(&self) -> Vec<String> {
        lock(&self.worker().sent).iter().map(line_of).collect()
    }

    fn take_sent(&self) -> Vec<ToWorker> {
        std::mem::take(&mut lock(&self.worker().sent))
    }

    fn events(&self) -> Vec<HostEvent> {
        lock(&self.events).clone()
    }

    fn pins(&self) -> Vec<(u32, usize)> {
        lock(&self.pins).clone()
    }

    fn released(&self) -> Vec<u32> {
        lock(&self.released).clone()
    }

    /// Starts a run whose process is known.
    async fn starts(&self, process_id: u64, pid: u32) {
        self.service.start_cli(cli_params(process_id));
        self.tells(FromWorker::CliStarted { process_id, pid }).await;
    }
}

fn git() -> ExecRequest {
    ExecRequest::ExecFile {
        file: "git".to_owned(),
        args: vec!["status".to_owned()],
        options: ExecRequestOptions::default(),
        caller: None,
    }
}

fn printed(stdout: &str) -> ExecAnswer {
    Outcome(Ok(ExecPrinted {
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }))
}

fn exit(process_id: u64) -> FromWorker {
    FromWorker::CliEvent(HostEvent::CliExit {
        process_id,
        code: Some(0),
        signal: None,
    })
}

fn close(process_id: u64) -> FromWorker {
    FromWorker::CliEvent(HostEvent::CliClose {
        process_id,
        code: Some(0),
        signal: None,
    })
}

fn spawned(process_id: u64, pid: Option<u32>) -> FromWorker {
    FromWorker::CliEvent(HostEvent::CliSpawned { process_id, pid })
}

/// How the app hears of a run the worker took with it.
fn lost(process_id: u64) -> [HostEvent; 2] {
    [
        HostEvent::CliError {
            process_id,
            error: RemoteError::new(EXITED).into(),
        },
        HostEvent::CliClose {
            process_id,
            code: None,
            signal: None,
        },
    ]
}

const TREE: CliStopMode = CliStopMode::Tree;
const TREE_NOW: CliStopMode = CliStopMode::TreeNow;

#[tokio::test]
async fn each_answer_goes_to_its_request() {
    on_local_set(async {
        let bench = bench();
        let runs = (bench.service.exec(git()), bench.service.exec(git()));
        let lists = (
            bench.service.list_processes(),
            bench.service.list_processes(),
        );
        let row = |pid| ProcessInfo {
            pid,
            ppid: 1,
            comm: "node".to_owned(),
        };
        let mut sent = bench.take_sent();
        while let Some(message) = sent.pop() {
            let index = sent.len();
            match message {
                ToWorker::Exec { answer, .. } => answer.send(printed(&index.to_string())).unwrap(),
                ToWorker::ListProcesses { answer } => {
                    answer
                        .send(vec![row(u32::try_from(index).unwrap())])
                        .unwrap();
                }
                other => panic!("{}", line_of(&other)),
            }
        }
        assert_eq!((runs.0.await, runs.1.await), (printed("0"), printed("1")));
        assert_eq!((lists.0.await, lists.1.await), (vec![row(2)], vec![row(3)]));
    })
    .await;
}

#[tokio::test]
async fn events_are_passed_on_and_a_run_is_live_until_it_exits() {
    on_local_set(async {
        let bench = bench();
        for process_id in [1, 2] {
            bench.service.start_cli(cli_params(process_id));
        }
        assert_eq!(bench.service.live_cli_count(), 2);
        let told = [spawned(1, Some(4242)), exit(1)];
        for news in told.clone() {
            bench.tells(news).await;
        }
        assert_eq!(bench.service.live_cli_count(), 1);
        // One that did not start is over with its close.
        bench.tells(close(2)).await;
        assert_eq!(bench.service.live_cli_count(), 0);
        let passed: Vec<_> = bench
            .events()
            .into_iter()
            .map(FromWorker::CliEvent)
            .collect();
        assert_eq!(passed, [&told[..], &[close(2)]].concat());
    })
    .await;
}

#[tokio::test]
async fn a_pin_is_taken_before_the_stop_and_held_until_the_tree_kill_is_over() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 4242).await;
        bench.service.stop_cli(1, TREE);
        // Only the start had been sent.
        assert_eq!(bench.pins(), [(4242, 1)]);
        assert_eq!(bench.sent(), ["spawn 1", "stop 1 tree"]);
        bench.tells(FromWorker::TreeKillStarted(4242)).await;
        bench.tells(close(1)).await;
        assert_eq!(bench.released(), [0_u32; 0]);
        bench.tells(FromWorker::TreeKillEnded(4242)).await;
        assert_eq!(bench.released(), [4242]);

        // A stop that started no tree kill is over with the run.
        bench.starts(2, 5151).await;
        bench.service.stop_cli(2, TREE);
        bench.tells(close(2)).await;
        assert_eq!(bench.released(), [4242, 5151]);
    })
    .await;
}

#[tokio::test]
async fn a_second_stop_pins_nothing_more_and_a_dead_worker_lets_its_pins_go() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 4242).await;
        bench.service.stop_cli(1, TREE);
        bench.service.stop_cli(1, TREE_NOW);
        assert_eq!(bench.pins(), [(4242, 1)]);
        assert_eq!(bench.sent()[1..], ["stop 1 tree", "stop 1 treeNow"]);
        bench.tells(FromWorker::TreeKillStarted(4242)).await;
        bench.dies().await;
        assert_eq!(bench.released(), [4242]);
    })
    .await;
}

#[tokio::test]
async fn a_stop_of_a_run_the_service_does_not_have_ends_nothing() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 4242).await;
        bench.service.stop_cli(2, TREE);
        assert_eq!(bench.pins(), [(0_u32, 0_usize); 0]);
        assert_eq!(bench.sent(), ["spawn 1"]);
    })
    .await;
}

#[tokio::test(start_paused = true)]
async fn a_pin_is_let_go_after_half_a_minute() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 9001).await;
        bench.service.stop_cli(1, TREE);
        bench.tells(FromWorker::TreeKillStarted(9001)).await;
        tokio::time::sleep(Duration::from_millis(29_990)).await;
        assert_eq!(bench.released(), [0_u32; 0]);
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(bench.released(), [9001]);
        bench.tells(FromWorker::TreeKillEnded(9001)).await;
        assert_eq!(bench.released(), [9001]);
    })
    .await;
}

#[tokio::test]
async fn a_stop_waits_until_the_process_is_known() {
    on_local_set(async {
        for news in [
            FromWorker::CliStarted {
                process_id: 1,
                pid: 7001,
            },
            spawned(1, Some(7001)),
        ] {
            let bench = bench();
            bench.service.start_cli(cli_params(1));
            bench.service.stop_cli(1, TREE_NOW);
            bench.tells(spawned(1, None)).await;
            assert_eq!(bench.sent(), ["spawn 1"]);
            bench.tells(news).await;
            assert_eq!(bench.pins(), [(7001, 1)]);
            assert_eq!(bench.sent(), ["spawn 1", "stop 1 treeNow"]);
        }
    })
    .await;
}

#[tokio::test]
async fn nothing_is_pinned_for_one_process_or_for_a_run_that_exited() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 7101).await;
        bench.service.stop_cli(1, CliStopMode::Process);
        bench.tells(exit(1)).await;
        bench.service.stop_cli(1, TREE_NOW);
        assert_eq!(
            bench.sent(),
            ["spawn 1", "stop 1 process", "stop 1 treeNow"]
        );
        assert_eq!(bench.pins(), []);
    })
    .await;
}

#[tokio::test]
async fn a_stop_of_all_pins_what_it_stops_first() {
    on_local_set(async {
        let bench = bench();
        bench.starts(1, 8101).await;
        bench.starts(2, 8102).await;
        bench.starts(4, 8104).await;
        bench.tells(exit(4)).await;
        bench.service.start_cli(cli_params(3));
        bench.service.start_cli(CliSpawnParams {
            outlives_app: Some(true),
            ..cli_params(5)
        });
        let started = FromWorker::CliStarted {
            process_id: 5,
            pid: 8105,
        };
        bench.tells(started).await;
        // The third has no process yet, and the fifth is not waited for.
        assert_eq!(bench.service.live_cli_count(), 3);
        bench.service.stop_all_cli();
        assert_eq!(bench.pins(), [(8101, 5), (8102, 5)]);
        assert_eq!(bench.sent()[5..], ["stop all"]);
        bench.service.stop_cli(5, TREE_NOW);
        assert_eq!(bench.service.live_cli_count(), 4);
    })
    .await;
}

#[tokio::test]
async fn a_dead_worker_takes_its_work_along_and_a_new_one_starts() {
    on_local_set(async {
        let bench = bench();
        let run = bench.service.exec(git());
        let list = bench.service.list_processes();
        bench.starts(1, 6161).await;
        bench.starts(2, 6262).await;
        bench.tells(exit(2)).await;
        bench.service.start_cli(cli_params(3));
        bench.service.start_cli(CliSpawnParams {
            outlives_app: Some(true),
            ..cli_params(4)
        });
        let started = FromWorker::CliStarted {
            process_id: 4,
            pid: 6464,
        };
        bench.tells(started).await;
        bench.dies().await;

        assert_eq!((run.await, list.await), (not_run(EXITED), Vec::new()));
        // Only the first runs, has a process and ends with the app.
        assert_eq!(bench.processes.lines(), ["taskkill /pid 6161 /T /F"]);
        assert_eq!(
            bench.events()[1..],
            [lost(1), lost(2), lost(3), lost(4)].concat()
        );
        assert_eq!(bench.service.live_cli_count(), 0);

        drop(bench.service.exec(git()));
        let workers = lock(&bench.workers).len();
        assert_eq!((workers, bench.sent()), (2, vec!["exec".to_owned()]));
    })
    .await;
}

#[tokio::test]
async fn a_worker_that_keeps_dying_is_done_without() {
    on_local_set(async {
        let bench = bench();
        bench.gives_the_worker_up().await;
        let error = RemoteError::named(
            "SpawnWorkerExitedError",
            "The spawn worker exited with code 1",
        );
        let told = HostEvent::HandledError {
            code: HandledErrorCode::SpawnWorkerFallback,
            error: error.into(),
        };
        assert_eq!(bench.events(), [told]);
        assert_eq!(bench.service.list_processes().await, []);

        let run = tokio::task::spawn_local(bench.service.exec(git()));
        settle().await;
        bench.processes.last().exits(0);
        assert_eq!(run.await.unwrap(), printed(""));

        bench.service.start_cli(cli_params(20));
        let child = bench.processes.last();
        bench.service.write_cli(20, "hello");
        bench.service.end_cli_input(20, Some("tail"));
        assert_eq!(
            (child.asked().len(), bench.service.live_cli_count()),
            (3, 1)
        );
        bench.service.stop_cli(20, TREE);
        bench.service.start_cli(cli_params(21));
        bench.service.stop_all_cli();
        assert_eq!(
            bench.processes.lines(),
            [
                "git status",
                "agent-cli",
                "taskkill /pid 4322 /T /F",
                "agent-cli",
                "taskkill /pid 4324 /T /F",
            ]
        );
        assert_eq!(lock(&bench.workers).len(), 3);
    })
    .await;
}

#[tokio::test]
async fn a_worker_that_cannot_start_is_done_without_at_once() {
    on_local_set(async {
        let bench = bench_that(false);
        bench.service.start_cli(cli_params(1));
        assert_eq!(bench.processes.lines(), ["agent-cli"]);
        assert!(matches!(
            bench.events()[..],
            [HostEvent::HandledError { .. }]
        ));
    })
    .await;
}

#[tokio::test]
async fn a_disposed_service_answers_what_waits_and_ends_its_worker() {
    on_local_set(async {
        let bench = bench();
        let run = bench.service.exec(git());
        let list = bench.service.list_processes();
        bench.starts(1, 9101).await;
        bench.service.stop_cli(1, TREE);
        bench.tells(FromWorker::TreeKillStarted(9101)).await;
        let worker = bench.worker();
        assert!(!worker.was_ended.load(Ordering::SeqCst));

        bench.service.dispose();
        assert_eq!((run.await, list.await), (not_run(DISPOSED), Vec::new()));
        assert_eq!(bench.released(), [9101]);
        assert!(worker.was_ended.load(Ordering::SeqCst));
        assert_eq!(bench.service.live_cli_count(), 0);
        bench.dies().await;
        assert_eq!(bench.events(), []);
        assert!(bench.processes.started().is_empty());
    })
    .await;
}

/// Waits for another thread to do its part.
async fn until(done: impl Fn() -> bool) {
    let waiting = async {
        while !done() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(30), waiting)
        .await
        .unwrap();
}

#[tokio::test]
async fn the_real_worker_starts_programs_on_its_own_thread_until_it_dies() {
    on_local_set(async {
        let processes = Arc::new(FakeProcesses::default());
        let events = Arc::new(Mutex::new(Vec::new()));
        let told = Arc::clone(&events);
        let service = WorkerSpawnService::on_a_thread(
            Arc::new(move |event| lock(&told).push(event)),
            Arc::new(|_pid| None),
            starter_over(&processes, Platform::Linux),
            None,
        );
        let run = tokio::task::spawn_local(service.exec(git()));
        until(|| !processes.started().is_empty()).await;
        let child = processes.last();
        assert_eq!(child.thread.as_deref(), Some("pty-host-spawn-worker"));
        child.exits(0);
        assert_eq!(run.await.unwrap(), printed(""));

        service.start_cli(cli_params(1));
        service.start_cli(CliSpawnParams {
            command: DEADLY_PROGRAM.to_owned(),
            ..cli_params(2)
        });
        until(|| lock(&events).len() == 4).await;
        assert_eq!(*lock(&events), [lost(1), lost(2)].concat());
        // Its process was known, so nothing of it is left behind.
        assert_eq!(processes.signals().len(), 1);
    })
    .await;
}
