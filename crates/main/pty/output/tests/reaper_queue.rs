//! Callers of the reaper on threads of their own: who is done together, and who waits. The cases are the
//! original's (`tests/unit/task-tagged-reap.test.ts`), on a made-up computer.

use std::collections::HashMap;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use kangentic_pty_output::process_tag::census::CensusLiveRoot;
use kangentic_pty_output::process_tag::paths::Platform;
use kangentic_pty_output::process_tag::reap::{
    ReapFailureCode, ReapQueue, StopProcessRequest, Surroundings, TaggedReapRequest,
    TaggedReapResult, TaggedReapTask, TaggedReaper,
};
use kangentic_pty_output::process_tag::scan::{
    KillStrength, LocalConnectionRead, ProcessIdentity, ProcessReader, ProcessScan, ReaderError,
    ScanOptions, ScannedProcess,
};

const TASK: &str = "7a1f2c3d-4b5e-4f60-8a71-92b3c4d5e6f7";
const OTHER_TASK: &str = "0b1c2d3e-4f50-4617-8829-3a4b5c6d7e8f";
const PROJECT: &str = "/home/dev/project";
const OTHER_PROJECT: &str = "/home/dev/other";
/// Only a caller that never comes into the line takes this long.
const TOO_LONG: Duration = Duration::from_secs(30);

fn tagged(pid: u32, task_id: &str, directory: &str) -> ScannedProcess {
    ScannedProcess {
        pid,
        parent_pid: 1,
        start_key: format!("start-{pid}"),
        tag: Some(task_id.to_owned()),
        working_directory: Some(directory.to_owned()),
        ..ScannedProcess::default()
    }
}

/// What happened on the computer, in order.
#[derive(Default)]
struct Log {
    scans: usize,
    kills: Vec<String>,
    starts: Vec<ReapQueue>,
}

struct Computer {
    scans: Vec<Vec<ScannedProcess>>,
    log: Arc<Mutex<Log>>,
    /// Says that the first wait began, and holds it until something comes back.
    first_wait: Mutex<Option<(Sender<()>, Receiver<()>)>>,
    panics_on_scan: Option<usize>,
}

impl ProcessReader for &Computer {
    fn scan(&self, _options: ScanOptions) -> Result<ProcessScan, ReaderError> {
        let index = {
            let mut log = self.log.lock().unwrap();
            log.scans += 1;
            log.scans - 1
        };
        assert!(self.panics_on_scan != Some(index), "the reader broke");
        let main = ScannedProcess {
            pid: 1000,
            parent_pid: 900,
            start_key: "main".to_owned(),
            ..ScannedProcess::default()
        };
        let others = self.scans[index.min(self.scans.len() - 1)].iter().cloned();
        Ok(ProcessScan {
            processes: [main].into_iter().chain(others).collect(),
            unreadable_count: 0,
        })
    }

    fn kill(&self, target: &ScannedProcess, strength: KillStrength) -> bool {
        let kill = format!("{}:{strength:?}", target.pid);
        self.log.lock().unwrap().kills.push(kill);
        true
    }

    fn describe(&self, _targets: &[&ScannedProcess]) -> HashMap<u32, String> {
        HashMap::new()
    }

    fn is_running(&self, target: &ProcessIdentity) -> Option<bool> {
        match target.pid {
            2001 => Some(true),
            2002 => Some(false),
            _ => None,
        }
    }

    fn connections(
        &self,
        _listeners: &[&ScannedProcess],
        _clients: &[&ScannedProcess],
    ) -> Result<LocalConnectionRead, ReaderError> {
        Ok(LocalConnectionRead::default())
    }
}

impl Surroundings for &Computer {
    fn platform(&self) -> Platform {
        Platform::Linux
    }

    fn own_pid(&self) -> u32 {
        1000
    }

    fn home_directory(&self) -> Result<String, String> {
        Ok("/home/dev".to_owned())
    }

    fn live_roots(&self) -> Vec<CensusLiveRoot> {
        Vec::new()
    }

    fn wait(&self, _milliseconds: u64) {
        let gate = self.first_wait.lock().unwrap().take();
        if let Some((waiting, release)) = gate {
            waiting.send(()).unwrap();
            release.recv().unwrap();
        }
    }

    fn batch_started(&self, queue: ReapQueue) {
        self.log.lock().unwrap().starts.push(queue);
    }
}

/// Holds the first caller in its first wait, as long as the test wants.
struct Gate {
    waiting: Receiver<()>,
    release: Sender<()>,
}

impl Gate {
    /// Waits until that many callers are in line behind the first one, which this gate holds.
    fn until_in_line(
        &self,
        reaper: &TaggedReaper<&Computer, &Computer>,
        queue: ReapQueue,
        count: usize,
    ) {
        let started = Instant::now();
        loop {
            let waiting = reaper.waiting(queue);
            if waiting == count {
                return;
            }
            if started.elapsed() > TOO_LONG {
                // The threads of a test end before it does, so the first one has to go on.
                self.release.send(()).unwrap();
                assert_eq!(waiting, count, "callers in line");
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn computer(scans: Vec<Vec<ScannedProcess>>) -> (Computer, Gate) {
    let (waiting_sender, waiting) = channel();
    let (release, release_receiver) = channel();
    let computer = Computer {
        scans,
        log: Arc::default(),
        first_wait: Mutex::new(Some((waiting_sender, release_receiver))),
        panics_on_scan: None,
    };
    (computer, Gate { waiting, release })
}

fn reap_request(task_id: &str, directory: &str, stop: bool) -> TaggedReapRequest {
    TaggedReapRequest {
        tasks: vec![TaggedReapTask {
            task_id: task_id.to_owned(),
            directories: vec![directory.to_owned()],
            worktree_path: None,
        }],
        main_pid: 1000,
        stop,
    }
}

fn stop_request(pid: u32) -> StopProcessRequest {
    StopProcessRequest {
        pid,
        start_key: format!("start-{pid}"),
        started_at_ms: None,
        main_pid: 1000,
    }
}

fn entries(result: &TaggedReapResult) -> Vec<String> {
    let entries = result.entries.iter();
    entries
        .map(|entry| format!("{}:{}:{}", entry.task_id, entry.pid, entry.outcome.as_str()))
        .collect()
}

/// Runs the first request, then the others while it waits, each on a thread of its own and in order.
fn overlapping(
    computer: &Computer,
    gate: &Gate,
    first: TaggedReapRequest,
    others: Vec<TaggedReapRequest>,
) -> Vec<TaggedReapResult> {
    let reaper = TaggedReaper::new(computer, computer);
    let reaper = &reaper;
    thread::scope(|scope| {
        let mut threads = vec![scope.spawn(move || reaper.request(first))];
        gate.waiting.recv().unwrap();
        for (ahead, other) in others.into_iter().enumerate() {
            threads.push(scope.spawn(move || reaper.request(other)));
            gate.until_in_line(reaper, ReapQueue::Reap, ahead + 1);
        }
        assert_eq!(computer.log.lock().unwrap().starts, [ReapQueue::Reap]);
        gate.release.send(()).unwrap();
        threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect()
    })
}

#[test]
fn requests_that_come_in_during_a_reap_are_done_together() {
    let (computer, gate) = computer(vec![vec![
        tagged(2001, TASK, PROJECT),
        tagged(3001, OTHER_TASK, OTHER_PROJECT),
        tagged(3002, OTHER_TASK, PROJECT),
    ]]);
    let other = || reap_request(OTHER_TASK, OTHER_PROJECT, true);
    let first = reap_request(TASK, PROJECT, true);
    let results = overlapping(&computer, &gate, first, vec![other(), other()]);
    assert_eq!(results[0].killed_pids, [2001]);
    assert_eq!(entries(&results[0]), [format!("{TASK}:2001:failed")]);
    assert_eq!(results[1].killed_pids, [3001]);
    assert_eq!(results[1], results[2]);
    let log = computer.log.lock().unwrap();
    assert_eq!(log.scans, 6);
    assert_eq!(log.starts, [ReapQueue::Reap, ReapQueue::Reap]);
}

#[test]
fn each_caller_hears_only_of_its_own_tasks() {
    let both = vec![
        tagged(2001, TASK, PROJECT),
        tagged(3001, OTHER_TASK, OTHER_PROJECT),
    ];
    let (computer, gate) = computer(vec![both.clone(), Vec::new(), both]);
    let results = overlapping(
        &computer,
        &gate,
        reap_request(TASK, PROJECT, true),
        vec![
            reap_request(TASK, PROJECT, false),
            reap_request(OTHER_TASK, OTHER_PROJECT, false),
        ],
    );
    assert_eq!(entries(&results[0]), [format!("{TASK}:2001:stopped")]);
    assert_eq!(entries(&results[1]), [format!("{TASK}:2001:kept")]);
    assert_eq!(entries(&results[2]), [format!("{OTHER_TASK}:3001:kept")]);
    let log = computer.log.lock().unwrap();
    assert_eq!(
        (log.scans, &log.kills[..]),
        (3, &["2001:Graceful".to_owned()][..])
    );
}

#[test]
fn a_request_that_only_asks_never_joins_one_that_kills() {
    let (computer, gate) = computer(vec![vec![
        tagged(2001, TASK, PROJECT),
        tagged(3001, OTHER_TASK, OTHER_PROJECT),
    ]]);
    let killing = || reap_request(OTHER_TASK, OTHER_PROJECT, true);
    let results = overlapping(
        &computer,
        &gate,
        killing(),
        vec![reap_request(TASK, PROJECT, false), killing()],
    );
    assert_eq!(results[0].killed_pids, [3001]);
    assert_eq!(results[1].killed_pids, [0; 0]);
    assert_eq!(entries(&results[1]), [format!("{TASK}:2001:kept")]);
    assert_eq!(results[2].killed_pids, [3001]);
    let kills = &computer.log.lock().unwrap().kills;
    assert!(
        kills.iter().all(|kill| kill.starts_with("3001")),
        "{kills:?}"
    );
}

#[test]
fn stops_run_one_at_a_time() {
    let (computer, gate) = computer(vec![
        vec![tagged(2001, TASK, PROJECT), tagged(2002, TASK, PROJECT)],
        vec![tagged(2002, TASK, PROJECT)],
        vec![tagged(2002, TASK, PROJECT)],
        Vec::new(),
    ]);
    let reaper = &TaggedReaper::new(&computer, &computer);
    thread::scope(|scope| {
        let first = scope.spawn(|| reaper.stop(&stop_request(2001)));
        gate.waiting.recv().unwrap();
        let second = scope.spawn(|| reaper.stop(&stop_request(2002)));
        gate.until_in_line(reaper, ReapQueue::Stop, 1);
        {
            let log = computer.log.lock().unwrap();
            assert_eq!((log.scans, log.starts.len()), (1, 1));
        }
        gate.release.send(()).unwrap();
        for stop in [first, second] {
            assert_eq!(stop.join().unwrap().outcome.as_str(), "stopped");
        }
    });
    let log = computer.log.lock().unwrap();
    assert_eq!(log.scans, 4);
    assert_eq!(log.kills, ["2001:Graceful", "2002:Graceful"]);
    assert_eq!(log.starts, [ReapQueue::Stop, ReapQueue::Stop]);
}

#[test]
fn stops_run_in_the_order_they_were_asked_for() {
    let pids = 2001..=2006;
    let everybody = pids.clone().map(|pid| tagged(pid, TASK, PROJECT)).collect();
    let (computer, gate) = computer(vec![everybody]);
    let reaper = &TaggedReaper::new(&computer, &computer);
    thread::scope(|scope| {
        for (ahead, pid) in pids.clone().enumerate() {
            scope.spawn(move || reaper.stop(&stop_request(pid)));
            if ahead == 0 {
                gate.waiting.recv().unwrap();
            }
            gate.until_in_line(reaper, ReapQueue::Stop, ahead);
        }
        gate.release.send(()).unwrap();
    });
    let kills = &computer.log.lock().unwrap().kills;
    let asked: Vec<&String> = kills
        .iter()
        .filter(|kill| kill.ends_with("Graceful"))
        .collect();
    let expected: Vec<String> = pids.map(|pid| format!("{pid}:Graceful")).collect();
    assert_eq!(asked, expected.iter().collect::<Vec<_>>());
}

#[test]
fn a_stop_does_not_wait_for_a_reap() {
    let (computer, gate) = computer(vec![vec![
        tagged(2001, TASK, PROJECT),
        tagged(3001, OTHER_TASK, OTHER_PROJECT),
    ]]);
    let reaper = &TaggedReaper::new(&computer, &computer);
    let (sender, stopped) = channel();
    thread::scope(|scope| {
        scope.spawn(|| reaper.request(reap_request(TASK, PROJECT, true)));
        gate.waiting.recv().unwrap();
        scope.spawn(move || sender.send(reaper.stop(&stop_request(3001))));
        let stopped = stopped.recv_timeout(Duration::from_secs(10));
        gate.release.send(()).unwrap();
        assert!(stopped.is_ok());
    });
}

/// The original turns every failure into an answer. A panic is Rust's own, and no caller may hang on it.
#[test]
fn a_reap_that_panics_leaves_nobody_waiting() {
    let (mut computer, gate) = computer(vec![vec![tagged(2001, TASK, PROJECT)]]);
    // The second look of the first reap, and the first of the batch after it.
    computer.panics_on_scan = Some(1);
    let reaper = &TaggedReaper::new(&computer, &computer);
    thread::scope(|scope| {
        let request = || reaper.request(reap_request(TASK, PROJECT, true));
        let first = scope.spawn(request);
        gate.waiting.recv().unwrap();
        let second = scope.spawn(request);
        gate.until_in_line(reaper, ReapQueue::Reap, 1);
        gate.release.send(()).unwrap();
        assert_eq!(
            first.join().unwrap().failure_code,
            Some(ReapFailureCode::ReapError)
        );
        assert_eq!(second.join().unwrap().killed_pids, [2001]);
    });
    assert!(
        reaper
            .request(reap_request(TASK, PROJECT, true))
            .failure_code
            .is_none()
    );
}

/// Whoever wakes first runs the first batch in line, also when it is another caller's.
#[test]
fn a_batch_that_panics_leaves_the_other_batches_to_their_callers() {
    let (mut computer, gate) = computer(vec![vec![
        tagged(2001, TASK, PROJECT),
        tagged(3001, OTHER_TASK, OTHER_PROJECT),
    ]]);
    // The first reap looks three times. The next look is that of the batch that came in first.
    computer.panics_on_scan = Some(3);
    let reaper = &TaggedReaper::new(&computer, &computer);
    thread::scope(|scope| {
        let first = scope.spawn(|| reaper.request(reap_request(TASK, PROJECT, true)));
        gate.waiting.recv().unwrap();
        let asking = scope.spawn(|| reaper.request(reap_request(TASK, PROJECT, false)));
        gate.until_in_line(reaper, ReapQueue::Reap, 1);
        let killing = scope.spawn(|| reaper.request(reap_request(OTHER_TASK, OTHER_PROJECT, true)));
        gate.until_in_line(reaper, ReapQueue::Reap, 2);
        gate.release.send(()).unwrap();
        assert_eq!(first.join().unwrap().killed_pids, [2001]);
        let asked = asking.join().unwrap();
        assert_eq!(asked.failure_code, Some(ReapFailureCode::ReapError));
        assert_eq!(killing.join().unwrap().killed_pids, [3001]);
    });
    let kills = || computer.log.lock().unwrap().kills.len();
    let before = kills();
    let later = reaper.request(reap_request(TASK, PROJECT, false));
    assert_eq!(entries(&later), [format!("{TASK}:2001:kept")]);
    assert_eq!(kills(), before);
}

#[test]
fn asks_the_reader_about_each_process() {
    let (computer, _gate) = computer(vec![Vec::new()]);
    let reaper = TaggedReaper::new(&computer, &computer);
    let identities = [2001, 2002, 2003].map(|pid| ProcessIdentity {
        pid,
        start_key: "a".to_owned(),
    });
    assert_eq!(
        reaper.check_running(&identities),
        [Some(true), Some(false), None]
    );
    assert_eq!(computer.log.lock().unwrap().scans, 0);
}

#[test]
fn a_computer_with_no_home_folder_reaps_nothing() {
    struct Homeless(Computer);

    impl Surroundings for &Homeless {
        fn platform(&self) -> Platform {
            Platform::Linux
        }

        fn own_pid(&self) -> u32 {
            1000
        }

        fn home_directory(&self) -> Result<String, String> {
            Err("no home".to_owned())
        }

        fn live_roots(&self) -> Vec<CensusLiveRoot> {
            Vec::new()
        }

        fn wait(&self, _milliseconds: u64) {
            panic!("nothing was asked to stop");
        }
    }

    let homeless = Homeless(computer(vec![vec![tagged(2001, TASK, PROJECT)]]).0);
    let result =
        TaggedReaper::new(&homeless.0, &homeless).request(reap_request(TASK, PROJECT, true));
    assert_eq!(result.failure_code, Some(ReapFailureCode::ReapError));
    assert_eq!(result.failure_reason.as_deref(), Some("no home"));
    assert_eq!(homeless.0.log.lock().unwrap().scans, 0);
}
