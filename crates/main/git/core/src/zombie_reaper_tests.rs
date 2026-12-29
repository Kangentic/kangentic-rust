//! Recordings of the original for what is worked out from a scan, and the cases of
//! `tests/unit/zombie-reaper.test.ts` and `zombie-reaper-command-runner.test.ts` for the rest. No process is
//! read, started or ended here.

use super::*;
use crate::error::PlainError;
use crate::test_log::Log;
use crate::test_support::{FakeChild, FakeGit, RunAnswer, fake_git_on, printed};
use kangentic_agent_common::process::{ExitStatus, NodeError};
use kangentic_agent_common::utility_process::off_main_exec::{ExecCommand, ExecFailure};
use kangentic_port_fixtures::load;
use serde_json::json;
use tokio::sync::{mpsc, oneshot};

const OWN_PID: u32 = 5000;
const PROJECT: &str = "/p";
const WORKTREE: &str = "/p/.kangentic/worktrees/24";
const ELECTRON: &str = "/p/.kangentic/worktrees/24/node_modules/electron/dist/electron";
const CREATED_AT: i64 = 1_792_057_142_367;
const LIMIT: Duration = Duration::from_millis(4321);

fn sorted(pids: HashSet<u32>) -> Vec<u32> {
    let mut pids: Vec<u32> = pids.into_iter().collect();
    pids.sort_unstable();
    pids
}

fn pids(reaped: &[ReapedProcess]) -> Vec<u32> {
    reaped.iter().map(|process| process.pid).collect()
}

const PLATFORMS: [(&str, Platform); 2] = [("win32", Platform::Windows), ("linux", Platform::Linux)];

#[test]
fn reads_what_the_programs_print() {
    let folder = env!("CARGO_MANIFEST_DIR");
    for case in load(folder, "cim-creation-date") {
        case.assert_returns(&parse_cim_creation_date(&case.argument::<Value>(0)));
    }
    for case in load(folder, "live-pids-json") {
        let stdout: String = case.argument(0);
        case.assert_returns(&sorted(parse_live_pids_from_json(&stdout)));
    }
    for case in load(folder, "live-pids-ps") {
        let stdout: String = case.argument(0);
        case.assert_returns(&sorted(parse_live_pids_from_ps(&stdout)));
    }
    for case in load(folder, "process-rows-json") {
        let stdout: String = case.argument(0);
        case.assert_returns(&parse_process_rows_from_json(&stdout));
    }
}

const PIECES_OF_A_LIST: [&str; 30] = [
    "\n 41 5000 node x.js",
    "\n 5000 1 sh",
    "[{\"ProcessId\":41,\"ParentProcessId\":5000,\"CommandLine\":\"x\"}]",
    "{\"ProcessId\":5000}",
    "[",
    "]",
    "{",
    "}",
    "[{",
    "},{",
    "}]",
    ",",
    ":",
    "\"",
    "\\",
    "\"ProcessId\":",
    "\"ProcessId\":",
    "\"ParentProcessId\":",
    "\"CommandLine\":",
    "\"CreationDate\":",
    "\"/Date(17)/\"",
    "41",
    "5000",
    "99999999999",
    "-7",
    "null",
    " ",
    "\n",
    "\u{1}",
    "node x.js",
];

proptest::proptest! {
    #![proptest_config(proptest::prelude::ProptestConfig::with_cases(5_000))]

    /// A process is ended by its number. So a list that is cut or mixed up may lose some, and never gives a number
    /// that it does not hold.
    #[test]
    fn a_broken_list_of_processes_gives_no_number_that_is_not_in_it(
        pieces in proptest::collection::vec(proptest::sample::select(&PIECES_OF_A_LIST[..]), 0..24),
        noise in proptest::collection::vec(proptest::num::u8::ANY, 0..12),
    ) {
        let text = pieces.concat() + &String::from_utf8_lossy(&noise);
        // As numbers, because `07` is 7.
        let runs = text.split(|character: char| !character.is_ascii_digit());
        let held: HashSet<u32> = runs.filter_map(|run| run.parse().ok()).collect();
        let is_held = |pid: u32| held.contains(&pid);
        let rows = [parse_process_rows_from_json(&text), parse_process_rows_from_ps(&text)].concat();
        for row in rows {
            proptest::prop_assert!(is_held(row.pid) && (row.ppid == 0 || is_held(row.ppid)), "{row:?} of {text}");
        }
        for pid in parse_live_pids_from_json(&text) {
            proptest::prop_assert!(is_held(pid), "{pid} of {text}");
        }
        // Of a line `ps` prints, the number it starts with counts.
        for pid in parse_live_pids_from_ps(&text) {
            proptest::prop_assert!(is_held(pid), "{pid} of {text}");
        }
    }
}

#[test]
fn follows_parents_and_reads_command_lines() {
    let folder = env!("CARGO_MANIFEST_DIR");
    for case in load(folder, "self-skip-set") {
        let rows: Vec<ProcessRow> = case.argument(0);
        case.assert_returns(&sorted(build_self_skip_set(&rows, case.argument(1))));
    }
    for case in load(folder, "descends-from") {
        let rows: Vec<ProcessRow> = case.argument(0);
        case.assert_returns(&descends_from(&rows, case.argument(1), case.argument(2)));
    }
    for case in load(folder, "references-path") {
        let (haystack, needle): (String, String) = (case.argument(0), case.argument(1));
        case.assert_returns(&command_line_references_path(&haystack, &needle));
    }
    for case in load(folder, "process-image-name") {
        case.assert_returns(&process_image_name(&case.argument::<String>(0)));
    }
}

#[test]
fn picks_the_processes_the_original_picks() {
    let folder = env!("CARGO_MANIFEST_DIR");
    for (name, platform) in PLATFORMS {
        for case in load(folder, &format!("zombies-{name}")) {
            let (rows, project): (Vec<ProcessRow>, String) = (case.argument(0), case.argument(1));
            let (skip, live) = (case.argument(2), case.argument(3));
            case.assert_returns(&find_zombies(&rows, &project, &skip, &live, platform));
        }
        for case in load(folder, &format!("worktree-pinners-{name}")) {
            let (rows, worktree): (Vec<ProcessRow>, String) = (case.argument(0), case.argument(1));
            let skip = case.argument(2);
            case.assert_returns(&find_worktree_path_processes(
                &rows, &worktree, &skip, platform,
            ));
        }
        for case in load(folder, &format!("worktree-holders-{name}")) {
            let (rows, worktree): (Vec<ProcessRow>, String) = (case.argument(0), case.argument(1));
            let holders =
                find_worktree_path_holders(&rows, &worktree, &case.argument(2), u32::MAX, platform);
            let holders: Vec<Value> = holders
                .iter()
                .map(|holder| {
                    json!({
                        "pid": holder.pid,
                        "image": holder.image,
                        "commandLine": holder.command_line,
                        "label": describe_holder(holder),
                    })
                })
                .collect();
            case.assert_returns(&holders);
        }
    }
}

fn reaper_on(platform: Platform) -> (FakeGit, ZombieReaper) {
    let fake = fake_git_on(platform);
    let reaper = ZombieReaper::new(&fake.git, OWN_PID);
    (fake, reaper)
}

fn failed(code: Option<&str>, exit_code: Option<i64>, killed: bool, stderr: &str) -> RunAnswer {
    Err(ExecError::Failed(Box::new(ExecFailure {
        message: "Command failed".to_owned(),
        code: code.map(str::to_owned),
        exit_code,
        killed,
        signal: killed.then(|| "SIGTERM".to_owned()),
        stdout: String::new(),
        stderr: stderr.to_owned(),
        cmd: None,
    })))
}

/// What `ConvertTo-Json` prints for these processes, each with no parent.
fn windows_rows(rows: &[(u32, &str, Option<i64>)]) -> RunAnswer {
    let rows: Vec<Value> = rows
        .iter()
        .map(|(pid, command_line, created)| {
            let created = created.map(|time| format!("/Date({time})/"));
            json!({ "ProcessId": pid, "ParentProcessId": 1, "CommandLine": command_line, "CreationDate": created })
        })
        .collect();
    printed(&json!(rows).to_string())
}

#[tokio::test]
async fn asks_the_system_for_its_processes() {
    let (fake, reaper) = reaper_on(Platform::Windows);
    fake.answer(windows_rows(&[(123, "node worker.js", None)]));
    fake.answer(printed("[]"));
    fake.answer(printed("[7,8]"));
    let rows = reaper.scan_all_processes(LIMIT).await.unwrap();
    assert_eq!(rows[0].command_line, "node worker.js");
    assert!(reaper.scan_processes(LIMIT).await.unwrap().is_empty());
    assert_eq!(sorted(reaper.scan_live_pids(LIMIT).await), [7, 8]);
    let shell = "powershell -NoProfile -NonInteractive -Command Get-CimInstance Win32_Process";
    assert_eq!(
        fake.lines(),
        [
            format!(
                "{shell} | Select-Object ProcessId,ParentProcessId,CommandLine,ExecutablePath,CreationDate \
                 | ConvertTo-Json -Compress"
            ),
            format!(
                "{shell} -Filter \"Name='electron.exe' OR Name='node.exe'\" | Select-Object \
                 ProcessId,ParentProcessId,CommandLine,CreationDate | ConvertTo-Json -Compress"
            ),
            format!("{shell} | Select-Object ProcessId | ConvertTo-Json -Compress"),
        ]
    );
    let options = &fake.requests()[0].options;
    assert_eq!(
        (options.timeout, options.max_buffer, options.windows_hide),
        (Some(LIMIT), Some(64 * 1024 * 1024), true)
    );

    let (fake, reaper) = reaper_on(Platform::Linux);
    fake.answer(printed(
        "  123     1 node worker.js\n\n abc\n 9 8\n  7 6 a\rb\n  5  4   x  y \n",
    ));
    fake.answer(printed("  123\n"));
    let rows = reaper.scan_processes(LIMIT).await.unwrap();
    let rows: Vec<_> = rows
        .iter()
        .map(|row| (row.pid, row.ppid, &*row.command_line))
        .collect();
    assert_eq!(rows, [(123, 1, "node worker.js"), (5, 4, "x  y")]);
    assert_eq!(sorted(reaper.scan_live_pids(LIMIT).await), [123]);
    assert_eq!(
        fake.lines(),
        ["ps -ax -o pid=,ppid=,command=", "ps -ax -o pid="]
    );
}

#[tokio::test]
async fn words_a_scan_that_failed() {
    let (fake, reaper) = reaper_on(Platform::Windows);
    let answers = [
        (
            failed(None, None, true, ""),
            "powershell timed out after 4321ms",
        ),
        (
            failed(None, Some(3), false, "  access denied\n"),
            "powershell exited with code 3: access denied",
        ),
        (failed(Some("ENOENT"), None, false, ""), "Command failed"),
        (
            Err(ExecError::HostExited("The host stopped".to_owned())),
            "The host stopped",
        ),
    ];
    for (answer, message) in answers {
        fake.answer(answer.clone());
        let error = reaper.scan_all_processes(LIMIT).await.unwrap_err();
        assert_eq!(error.to_string(), message);
        if !matches!(error, ScanError::Run(_)) {
            let cause = error
                .source()
                .and_then(|cause| cause.downcast_ref::<ExecError>());
            assert_eq!(cause, answer.as_ref().err());
        }
        fake.answer(answer);
        assert!(reaper.scan_live_pids(LIMIT).await.is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn sweeps_nothing_without_a_whole_picture() {
    let (fake, reaper) = reaper_on(Platform::Linux);
    let orphan = format!("200 1 {ELECTRON}\n");
    let own = format!("{OWN_PID} 9999 {ELECTRON}\n9999 1 {ELECTRON}\n");
    let scans = [
        (failed(None, Some(1), false, ""), printed("1\n")),
        (printed(&orphan), failed(None, Some(1), false, "")),
        (printed(""), printed("1\n")),
        (printed(&orphan), printed("")),
        (printed(&own), printed("1\n")),
    ];
    for (rows, live) in scans {
        fake.answer(rows);
        fake.answer(live);
        assert!(
            reaper
                .reap_worktree_electron_zombies(PROJECT, None)
                .await
                .is_empty()
        );
    }
    assert!(fake.processes.signals().is_empty());
    assert_eq!(
        fake.requests()[0].options.timeout,
        Some(DEFAULT_SCAN_TIMEOUT)
    );

    fake.answer(failed(None, Some(1), false, ""));
    assert!(
        reaper
            .reap_processes_for_worktree(WORKTREE, None)
            .await
            .is_empty()
    );
    fake.answer(failed(None, Some(1), false, ""));
    assert!(
        reaper
            .describe_worktree_holders(WORKTREE, None)
            .await
            .is_empty()
    );
    let last = fake.requests().pop().unwrap();
    assert_eq!(last.options.timeout, Some(DEFAULT_WORKTREE_SCAN_TIMEOUT));
}

/// A process under the worktree that is this app, or one that started it, is never ended.
#[tokio::test(start_paused = true)]
async fn spares_itself_and_its_parents_in_a_worktree() {
    for platform in [Platform::Linux, Platform::Windows] {
        let (fake, reaper) = reaper_on(platform);
        let command_line = format!("node {WORKTREE}/a.js");
        fake.answer(if platform == Platform::Windows {
            let row = |pid: u32, parent: u32| {
                json!({ "ProcessId": pid, "ParentProcessId": parent, "CommandLine": command_line })
            };
            printed(&json!([row(OWN_PID, 9999), row(9999, 1), row(200, 1)]).to_string())
        } else {
            printed(&format!(
                "{OWN_PID} 9999 {command_line}\n9999 1 {command_line}\n200 1 {command_line}\n"
            ))
        });
        fake.answer(printed(""));
        let reaped = reaper.reap_processes_for_worktree(WORKTREE, None).await;
        assert_eq!(pids(&reaped), [200]);
        let signalled: Vec<_> = fake
            .processes
            .signals()
            .into_iter()
            .map(|(target, _)| target)
            .collect();
        if platform == Platform::Windows {
            assert_eq!(fake.processes.lines(), ["taskkill /pid 200 /T /F"]);
            // Nobody answered, so it only looked whether that one is still there.
            assert_eq!(signalled, [SignalTarget::Process(200)]);
        } else {
            assert_eq!(signalled, [SignalTarget::Process(200); 2]);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn ends_an_orphan_with_two_signals_off_windows() {
    let (fake, reaper) = reaper_on(Platform::Linux);
    // Off Windows a pid is enough, so this is never asked.
    reaper.set_identity_tree_stop(Some(Arc::new(|_| unreachable!("this is not Windows"))));
    fake.answer(printed(&format!(
        "200 1 {ELECTRON}\n300 1 /p/node_modules/electron/dist/electron --type=gpu-process\n"
    )));
    fake.answer(printed("1\n"));
    let start = tokio::time::Instant::now();
    let reaped = reaper.reap_worktree_electron_zombies(PROJECT, None).await;
    let reasons: Vec<_> = reaped
        .iter()
        .map(|process| (process.pid, process.reason.as_str()))
        .collect();
    assert_eq!(
        reasons,
        [(200, "worktree-orphan"), (300, "main-checkout-orphan")]
    );
    let signals = [200, 300].map(|pid| {
        [Signal::Terminate, Signal::Kill].map(|signal| (SignalTarget::Process(pid), Some(signal)))
    });
    assert_eq!(fake.processes.signals(), signals.concat());
    assert_eq!(start.elapsed(), TERMINATE_GRACE * 2);
}

/// Without a stop by identity, which only a process outside the app has.
#[tokio::test(start_paused = true)]
async fn ends_a_tree_by_its_pid_on_windows_without_the_host() {
    let (fake, reaper) = reaper_on(Platform::Windows);
    fake.answer(windows_rows(&[
        (200, WORKTREE, Some(CREATED_AT)),
        (201, WORKTREE, None),
    ]));
    let start = tokio::time::Instant::now();
    let reaped = reaper.reap_processes_for_worktree(WORKTREE, None).await;
    assert_eq!(pids(&reaped), [200, 201]);
    assert_eq!(
        fake.processes.lines(),
        ["taskkill /pid 200 /T /F", "taskkill /pid 201 /T /F"]
    );
    // Neither answered in its time, so it only looked whether they are still there.
    assert_eq!(start.elapsed(), TASKKILL_TIMEOUT * 2);
    let looked = [200, 201].map(|pid| (SignalTarget::Process(pid), None));
    assert_eq!(fake.processes.signals(), looked);
}

/// 0 says that it is gone. After any other answer it looks whether the process is still there, for the log.
#[tokio::test(start_paused = true)]
async fn takes_the_answer_of_an_end_by_pid_on_windows() {
    for (code, looked) in [(0, 0), (1, 1), (128, 1)] {
        let (fake, reaper) = reaper_on(Platform::Windows);
        let start = tokio::time::Instant::now();
        // The end is asked for first, and answered then.
        tokio::join!(reaper.kill_process(200), async {
            fake.processes.last().exits(code);
        });
        assert_eq!(start.elapsed(), std::time::Duration::ZERO);
        assert_eq!(fake.processes.signals().len(), looked, "{code}");
    }
}

#[tokio::test]
async fn asks_for_every_stop_before_one_answers() {
    let (fake, reaper) = reaper_on(Platform::Windows);
    let (asked, mut asks) = mpsc::unbounded_channel();
    reaper.set_identity_tree_stop(Some(Arc::new(move |target| {
        let (answer, answered) = oneshot::channel();
        asked.send((target, answer)).unwrap();
        Box::pin(async move { answered.await.unwrap() })
    })));
    fake.answer(windows_rows(&[
        (200, WORKTREE, Some(CREATED_AT)),
        (203, WORKTREE, None),
        (201, WORKTREE, Some(CREATED_AT + 1)),
        (202, WORKTREE, Some(CREATED_AT + 2)),
        (204, WORKTREE, Some(CREATED_AT + 3)),
    ]));
    let reaping =
        tokio::spawn(async move { reaper.reap_processes_for_worktree(WORKTREE, None).await });
    let mut answers = Vec::new();
    for (pid, later) in [(200, 0), (201, 1), (202, 2), (204, 3)] {
        let (target, answer) = asks.recv().await.unwrap();
        let expected = StopTarget {
            pid,
            started_at_ms: CREATED_AT + later,
        };
        assert_eq!(target, expected);
        answers.push(answer);
    }
    let told: [Result<LeftoverStopOutcome, Cause>; 4] = [
        Err(Arc::new(PlainError::new("the host is gone"))),
        Ok(LeftoverStopOutcome::Ended),
        Ok(LeftoverStopOutcome::Failed),
        Ok(LeftoverStopOutcome::Stopped),
    ];
    for (answer, outcome) in answers.into_iter().rev().zip(told) {
        answer.send(outcome).unwrap();
    }
    assert_eq!(pids(&reaping.await.unwrap()), [200, 202]);
    assert_eq!(fake.lines().len(), 1);
    assert!(fake.processes.signals().is_empty());
}

#[tokio::test]
async fn says_which_holders_are_its_own() {
    let (fake, reaper) = reaper_on(Platform::Linux);
    fake.answer(printed(&format!(
        "{OWN_PID} 1 kangentic\n5001 {OWN_PID} pty-host\n5002 5001 node {WORKTREE}/a.js\n5003 1 node {WORKTREE}/a.js\n"
    )));
    let holders = reaper.describe_worktree_holders(WORKTREE, None).await;
    let holders: Vec<_> = holders
        .iter()
        .map(|holder| (holder.pid, &*holder.image, holder.from_kangentic))
        .collect();
    assert_eq!(holders, [(5002, "node", true), (5003, "node", false)]);
}

const INIT: &str = "1 0 init\n";

fn with_orphan() -> RunAnswer {
    printed(&format!("{INIT}200 1 {ELECTRON}\n"))
}

#[tokio::test(start_paused = true)]
async fn keeps_a_scan_for_five_seconds_and_never_an_empty_one() {
    let (fake, reaper) = reaper_on(Platform::Linux);
    fake.answer(printed(""));
    fake.answer(printed(INIT));
    assert!(
        reaper
            .scan_processes_cached(LIMIT)
            .await
            .unwrap()
            .is_empty()
    );
    let first = reaper.scan_processes_cached(LIMIT).await.unwrap();
    fake.clock.advance(SCAN_CACHE_TTL_MS - 1);
    let second = reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(fake.lines().len(), 2);
    // The scan of everything is another one.
    fake.answer(printed("2 0 func.exe start\n"));
    assert_eq!(
        reaper.scan_all_processes_cached(LIMIT).await.unwrap()[0].pid,
        2
    );
    fake.clock.advance(1);
    fake.answer(printed(INIT));
    let third = reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert!(!Arc::ptr_eq(&first, &third));
    assert_eq!(fake.lines().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn reads_the_processes_again_after_it_ended_one() {
    let (fake, reaper) = reaper_on(Platform::Linux);
    fake.answer(printed(INIT));
    fake.answer(printed(INIT));
    reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert!(
        reaper
            .reap_processes_for_worktree(WORKTREE, None)
            .await
            .is_empty()
    );
    assert!(
        reaper
            .describe_worktree_holders(WORKTREE, None)
            .await
            .is_empty()
    );
    reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert_eq!(
        fake.lines().len(),
        2,
        "nothing ended, so nothing is read again"
    );

    fake.clock.advance(SCAN_CACHE_TTL_MS);
    for answer in [printed(INIT), with_orphan(), printed(INIT), printed(INIT)] {
        fake.answer(answer);
    }
    reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert_eq!(
        pids(&reaper.reap_processes_for_worktree(WORKTREE, None).await),
        [200]
    );
    assert!(
        reaper
            .describe_worktree_holders(WORKTREE, None)
            .await
            .is_empty()
    );
    reaper.scan_processes_cached(LIMIT).await.unwrap();
    assert_eq!(fake.lines().len(), 6);
}

/// A scan that began before a process was ended still shows it, so it is not kept.
#[tokio::test(start_paused = true)]
async fn does_not_keep_a_scan_from_before_it_ended_one() {
    for scan in [Scan::Filtered, Scan::All] {
        let (fake, reaper) = reaper_on(Platform::Linux);
        let (asked, mut asks) = mpsc::unbounded_channel();
        let executor =
            move |request: kangentic_agent_common::utility_process::off_main_exec::HostExecRequest, _| {
                assert!(matches!(&request.command, ExecCommand::File { file, .. } if file == "ps"));
                let (answer, answered) = oneshot::channel::<RunAnswer>();
                asked.send(answer).unwrap();
                Box::pin(async move { answered.await.unwrap() }) as BoxFuture<'static, RunAnswer>
            };
        fake.git
            .parts()
            .off_main
            .set_executor(Some(Arc::new(executor)));
        let reaper = Arc::new(reaper);
        let start = |reaper: &Arc<ZombieReaper>| {
            let reaper = Arc::clone(reaper);
            tokio::spawn(async move { reaper.scan_cached(scan, LIMIT).await.unwrap() })
        };
        let stale = start(&reaper);
        let stale_answer = asks.recv().await.unwrap();
        let reaping = {
            let reaper = Arc::clone(&reaper);
            tokio::spawn(async move { reaper.reap_processes_for_worktree(WORKTREE, None).await })
        };
        asks.recv().await.unwrap().send(with_orphan()).unwrap();
        assert_eq!(pids(&reaping.await.unwrap()), [200]);
        stale_answer.send(with_orphan()).unwrap();
        assert_eq!(stale.await.unwrap().len(), 2);
        let fresh = start(&reaper);
        asks.recv().await.unwrap().send(printed(INIT)).unwrap();
        assert_eq!(fresh.await.unwrap().len(), 1);
    }
}

/// It is written down only when the process is still there.
#[tokio::test(start_paused = true)]
async fn writes_why_an_end_by_pid_did_not_work_on_windows() {
    type Play = fn(&FakeChild);
    let missing = |child: &FakeChild| {
        child.tell(ChildEvent::Failed(NodeError {
            message: "spawn taskkill ENOENT".to_owned(),
            code: Some("ENOENT".to_owned()),
        }));
    };
    let plays: [(Play, &str); 5] = [
        (missing, "spawn taskkill ENOENT"),
        (|child| child.falls_silent(), "taskkill gave no exit code"),
        (
            |child| {
                child.tell(ChildEvent::Spawned);
                child.exits(128);
            },
            "taskkill exited with code 128",
        ),
        (
            |child| child.tell(ChildEvent::Exit(ExitStatus::default())),
            "taskkill exited with code -1",
        ),
        (|_| {}, "taskkill timed out after 0ms"),
    ];
    for (play, reason) in plays {
        let (fake, reaper) = reaper_on(Platform::Windows);
        let log = Log::listen();
        tokio::join!(reaper.kill_process(200), async {
            play(&fake.processes.last());
        });
        let line = format!("WARN [REAPER] taskkill failed for pid=200: {reason}");
        assert_eq!(log.take(), [line]);
    }
}
