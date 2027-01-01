//! What the port reads from Codex's rollouts.
//!
//! The recorder has no file streams. So what the original streams is tested with the cases of its own tests:
//! `codex-transcript-usage.test.ts` and `codex-subagent-usage.test.ts`.

use std::io::ErrorKind;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use kangentic_agent_codex::codex::command_injection_verifier::{
    CodexRolloutPaths, extract_codex_user_turn,
};
use kangentic_agent_codex::codex::session_history_parser::*;
use kangentic_agent_codex::codex::subagent_usage::{CodexSubagentRollouts, ParsedSubagentUsage};
use kangentic_agent_codex::codex::transcript_parser::*;
use kangentic_agent_codex::codex::transcript_usage::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli::cli_target::{CliPlace, CliTarget};
use kangentic_agent_launch::conversation::{
    CallWindow, MAX_PARSE_SOURCE_BYTES, TranscriptPageRead, TranscriptPageReadRequest,
    TranscriptTailCache,
};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{
    SessionIdStoreEvidence, StoredCliTarget, SubmissionContext, TranscriptPageDirection,
};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::fake_disk::{FakeDisk, RECORDED_AT_MS};
use crate::{Computer, each_case, target_named, target_with};

const ID: &str = "00000000-0000-4000-8000-000000000001";
pub const SESSION_ID: &str = ID;
const ROLLOUT: &str = "/home/dev/.codex/sessions/2026/01/01/rollout-2026-01-01T00-00-00-00000000-0000-4000-8000-000000000001.jsonl";
const CWD: &str = "/home/dev/project";

fn linux() -> Computer {
    Computer::with(FakeDisk::default(), Platform::Linux)
}

fn stored(name: &str) -> Option<StoredCliTarget> {
    let target = match name {
        "ssh" => {
            json!({ "kind": "ssh", "hostId": "host-1", "home": "/home/dev", "shellName": "bash", "localHome": "/home/dev/hosts/host-1", "roots": [], "linuxCliPath": "codex" })
        }
        "wsl" => {
            json!({ "kind": "wsl", "distro": "Ubuntu", "homeLinux": "/home/dev", "homeUnc": r"\\wsl.localhost\Ubuntu\home\dev", "uncRoot": r"\\wsl.localhost\Ubuntu", "env": {}, "linuxCliPath": "/home/dev/.local/bin/codex" })
        }
        _ => return None,
    };
    serde_json::from_value(target).unwrap()
}

/// One change of the disk, with the second after the start of 2026 it is made in.
#[derive(Debug, Clone, Deserialize)]
struct Step(String, String, String, f64);

fn apply(disk: &FakeDisk, steps: &[Step]) {
    for Step(kind, path, text, seconds) in steps {
        assert_eq!(kind, "put");
        disk.put_at(path, text, RECORDED_AT_MS + (seconds * 1000.0) as i64, 1);
    }
}

#[test]
fn reads_what_a_running_session_wrote() {
    each_case("codex-history-parse", |case| {
        let machine = linux().machine;
        let reader = CodexHistoryReader::default();
        let answers = case.argument::<Vec<String>>(0).into_iter().map(|chunk| {
            let parse = reader.parse(&machine, &chunk);
            json!({ "usage": parse.usage, "events": parse.events, "activity": parse.activity })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

#[test]
fn reads_a_conversation() {
    each_case("codex-transcript", |case| {
        let machine = Computer::of(case).machine;
        let window_bytes = case
            .argument::<Option<u64>>(1)
            .unwrap_or(MAX_PARSE_SOURCE_BYTES);
        case.assert_returns(&parse_codex_transcript(&machine, ID, ROLLOUT, window_bytes));
    });
}

#[test]
fn reads_a_conversation_page_by_page() {
    each_case("codex-transcript-pages", |case| {
        let machine = Computer::of(case).machine;
        let mut request = TranscriptPageReadRequest {
            direction: TranscriptPageDirection::Around,
            cursor: None,
            position: Some(1_000_000_000),
            until_position: None,
            max_bytes: case.argument(1),
            source_token: None,
            probe: false,
        };
        let mut pages = Vec::new();
        while pages.len() < 60 {
            match read_codex_transcript_page(&machine, ID, ROLLOUT, &request) {
                TranscriptPageRead::Page(page) => {
                    pages.push(json!({
                        "status": "ok",
                        "entries": page.entries,
                        "start": page.start_cursor,
                        "end": page.end_cursor,
                        "reachedStart": page.reached_start,
                    }));
                    if page.reached_start {
                        break;
                    }
                    request.direction = TranscriptPageDirection::Before;
                    request.cursor = Some(page.start_cursor);
                    request.position = None;
                }
                TranscriptPageRead::Reset => {
                    pages.push(json!({ "status": "reset" }));
                    break;
                }
                TranscriptPageRead::Unavailable(reason) => {
                    pages.push(json!({ "status": "unavailable", "reason": reason }));
                    break;
                }
            }
        }
        case.assert_returns(&pages);
    });
}

#[test]
fn names_files_tools_and_tokens() {
    each_case("codex-patch-paths", |case| {
        case.assert_returns(&patch_file_paths(&case.argument::<String>(0)));
    });
    each_case("codex-hook-tool-name", |case| {
        let (name, namespace): (String, Option<String>) = (case.argument(0), case.argument(1));
        case.assert_returns(&codex_hook_tool_name(&name, namespace.as_deref()));
    });
    each_case("codex-turn-usage", |case| {
        case.assert_returns(&codex_turn_usage(case.raw_argument(0)));
    });
}

#[test]
fn finds_the_rollout_of_a_session() {
    let check = |case: &Case, platform: Platform| {
        let machine = Computer::with(FakeDisk::of(case), platform).machine;
        let (id, name): (String, String) = (case.argument(0), case.argument(1));
        let target = target_with(&name, "codex", platform, &Default::default());
        let place = target.as_ref().map(CliTarget::place);
        case.assert_returns(&json!({
            "newest": locate_codex_transcript_file(&machine, &id, place),
            "found": FoundCodexRollouts::default().find(&machine, &id, place),
            "recent": CodexRolloutPaths::default().resolve(&machine, &id, place),
            "search": place.map(|place| codex_host_rollout_search(&machine, &id, place)),
        }));
    };
    each_case("codex-locate-rollout-linux", |case| {
        check(case, Platform::Linux)
    });
    each_case("codex-locate-rollout-win32", |case| {
        check(case, Platform::Windows)
    });
    each_case("codex-recent-folders", |case| {
        let computer = linux();
        // The recording is made on the first of March.
        computer.clock.move_by(59 * 24 * 60 * 60 * 1000);
        let target = target_named(&case.argument::<String>(0), "codex");
        let place = target.as_ref().map(CliTarget::place);
        case.assert_returns(&codex_recent_sessions_dirs(&computer.machine, place));
    });
}

/// The same conversation lies in both folders, and the folder the user set is the one Codex writes to.
#[test]
fn finds_the_rollout_in_the_folder_codex_home_names() {
    let mut computer = linux();
    let set = ("CODEX_HOME".to_owned(), "/home/dev/other".to_owned());
    computer.machine.environment = Arc::new(move || [set.clone()].into_iter().collect());
    let rollout = ROLLOUT.replace("/home/dev/.codex", "/home/dev/other");
    computer.disk.put(ROLLOUT, "x");
    computer.disk.put(&rollout, "x");
    let machine = &computer.machine;
    assert_eq!(
        FoundCodexRollouts::default().find(machine, ID, None),
        Some(rollout.clone())
    );
    assert_eq!(
        locate_codex_transcript_file(machine, ID, None),
        Some(rollout)
    );
}

/// `codex-find-transcript.test.ts`
#[test]
fn a_rollout_that_was_found_is_not_searched_again() {
    let computer = linux();
    let (disk, machine) = (&computer.disk, &computer.machine);
    let rollouts = FoundCodexRollouts::default();
    assert_eq!(rollouts.find(machine, ID, None), None);
    disk.put(ROLLOUT, "x");
    assert_eq!(rollouts.find(machine, ID, None).as_deref(), Some(ROLLOUT));
    let lists = disk.count("list");
    assert_eq!(rollouts.find(machine, ID, None).as_deref(), Some(ROLLOUT));
    assert_eq!(disk.count("list"), lists);
    let target = target_named("wsl", "codex").unwrap();
    assert_eq!(rollouts.find(machine, ID, Some(target.place())), None);
    disk.remove(ROLLOUT);
    let moved = ROLLOUT.replace("2026/01/01", "2026/01/02");
    disk.put(&moved, "x");
    assert_eq!(rollouts.find(machine, ID, None), Some(moved));
}

/// The answer, and how many milliseconds it waited.
async fn timed<Answer>(work: impl Future<Output = Answer>) -> (Answer, u64) {
    let start = tokio::time::Instant::now();
    let answer = work.await;
    (answer, start.elapsed().as_millis() as u64)
}

/// Runs it with a clock that jumps to the end of each wait.
fn in_paused_time<Answer>(work: impl Future<Output = Answer>) -> (Answer, u64) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()
        .unwrap();
    runtime.block_on(timed(work))
}

#[test]
fn waits_for_the_rollout_of_a_running_session() {
    each_case("codex-locate-running", |case| {
        let machine = Computer::of(case).machine;
        let (id, name): (String, String) = (case.argument(0), case.argument(1));
        let target = stored(&name);
        let (answer, waited) = in_paused_time(locate_codex_rollout(&machine, &id, target.as_ref()));
        case.assert_returns(&json!({ "answer": answer, "waited": waited }));
    });
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Scan {
    steps: Vec<Vec<Step>>,
    claimed: Option<Vec<Vec<String>>>,
    ran_at: Option<Vec<Option<i64>>>,
    doubted: Option<Vec<Vec<String>>>,
    attempts: Option<u32>,
    #[serde(default)]
    spawned: i64,
    place: Option<String>,
    cwd: Option<String>,
}

/// What this pass sees, of a list with an item for each pass.
fn of_pass<Item: Clone>(items: &[Item], pass: usize) -> Item {
    items[pass.min(items.len() - 1)].clone()
}

#[test]
fn finds_the_session_a_start_made() {
    each_case("codex-capture-scan", |case| {
        check_scan(case, Platform::Linux)
    });
    each_case("codex-capture-scan-win32", |case| {
        check_scan(case, Platform::Windows)
    });
}

fn check_scan(case: &Case, platform: Platform) {
    let scan: Scan = case.argument(0);
    let computer = Computer::with(FakeDisk::default(), platform);
    apply(&computer.disk, &scan.steps[0]);
    let pass = Arc::new(AtomicUsize::new(0));
    let candidates = Arc::new(Mutex::new(Vec::new()));
    let mut options = CaptureOptions::new(
        RECORDED_AT_MS + scan.spawned * 1000,
        scan.cwd.as_deref().unwrap_or(CWD),
        5 * 60_000,
    );
    options.cli_target = scan.place.as_deref().and_then(stored);
    options.max_attempts = scan.attempts;
    options.should_continue = {
        let (pass, disk, steps) = (Arc::clone(&pass), Arc::clone(&computer.disk), scan.steps);
        Some(Arc::new(move || {
            let next = pass.fetch_add(1, Ordering::SeqCst) + 1;
            if let Some(steps) = steps.get(next) {
                apply(&disk, steps);
            }
            next < steps.len()
        }))
    };
    if let Some(claimed) = scan.claimed {
        let pass = Arc::clone(&pass);
        options.claimed_session_ids = Some(Arc::new(move || {
            of_pass(&claimed, pass.load(Ordering::SeqCst))
                .into_iter()
                .collect()
        }));
    }
    if let Some(ran_at) = scan.ran_at {
        let pass = Arc::clone(&pass);
        options.typed_line_ran_at_ms = Some(Arc::new(move || {
            of_pass(&ran_at, pass.load(Ordering::SeqCst))
                .map(|seconds| RECORDED_AT_MS + seconds * 1000)
        }));
    }
    if let Some(doubted) = scan.doubted {
        let (pass, candidates) = (Arc::clone(&pass), Arc::clone(&candidates));
        options.may_be_another_sessions = Some(Arc::new(move |candidate| {
            let pass = pass.load(Ordering::SeqCst);
            candidates.lock().unwrap().push(json!({
                "pass": pass,
                "id": candidate.agent_session_id,
                "startedAt": candidate.started_at_ms,
            }));
            of_pass(&doubted, pass).contains(&candidate.agent_session_id)
        }));
    }
    let (answer, waited) = in_paused_time(capture_codex_session_id(&computer.machine, &options));
    let candidates = std::mem::take(&mut *candidates.lock().unwrap());
    case.assert_returns(&json!({ "answer": answer, "waited": waited, "candidates": candidates }));
}

#[test]
fn says_whether_codex_wrote_a_rollout() {
    #[derive(Deserialize)]
    struct Asked {
        steps: Vec<Step>,
        spawned: Option<i64>,
        #[serde(default)]
        claimed: Vec<String>,
        place: Option<String>,
        cwd: Option<String>,
    }
    let check = |case: &Case, platform: Platform| {
        let asked: Asked = case.argument(0);
        let computer = Computer::with(FakeDisk::default(), platform);
        apply(&computer.disk, &asked.steps);
        let options = StoreEvidenceOptions {
            cwd: asked.cwd.unwrap_or_else(|| CWD.to_owned()),
            cli_target: asked.place.as_deref().and_then(stored),
            spawned_at_ms: asked.spawned.map(|seconds| RECORDED_AT_MS + seconds * 1000),
            claimed_session_ids: asked.claimed.into_iter().collect(),
        };
        case.assert_returns(&codex_store_evidence(&computer.machine, &options));
    };
    each_case("codex-store-evidence", |case| check(case, Platform::Linux));
    each_case("codex-store-evidence-win32", |case| {
        check(case, Platform::Windows)
    });
}

/// `codex-session-id-store-evidence.test.ts`: a folder that cannot be read may hold it.
#[test]
fn a_folder_that_cannot_be_read_leaves_the_answer_open() {
    let computer = linux();
    let yesterday = "/home/dev/.codex/sessions/2025/12/31";
    computer.disk.put_folder(yesterday);
    computer
        .disk
        .fail("stat", yesterday, ErrorKind::PermissionDenied);
    let mut options = StoreEvidenceOptions {
        cwd: CWD.to_owned(),
        ..StoreEvidenceOptions::default()
    };
    let evidence =
        |options: &StoreEvidenceOptions| codex_store_evidence(&computer.machine, options);
    assert_eq!(evidence(&options), SessionIdStoreEvidence::Unknown);
    computer
        .disk
        .put_folder("/home/dev/.codex/sessions/2026/01/01");
    assert_eq!(evidence(&options), SessionIdStoreEvidence::Present);
    options.spawned_at_ms = Some(RECORDED_AT_MS);
    assert_eq!(evidence(&options), SessionIdStoreEvidence::Unknown);
}

#[test]
fn sees_that_a_command_was_taken() {
    each_case("codex-user-turn", |case| {
        let turn = extract_codex_user_turn(&case.argument::<String>(0), &jiff::tz::TimeZone::UTC);
        let turn = turn.map(
            |turn| json!({ "timestampMs": turn.timestamp_ms.map(|time| time as i64), "text": turn.text }),
        );
        case.assert_returns(&turn);
    });
    each_case("codex-command-submitted", |case| {
        let machine = Computer::of(case).machine;
        let context: SubmissionContext = case.argument(1);
        let tails = TranscriptTailCache::default();
        let submitted = CodexRolloutPaths::default().is_submitted(&machine, &tails, &context);
        case.assert_returns(&submitted);
    });
}

/// `codex-command-injection-verifier.test.ts`: the app looks every 25 ms.
#[test]
fn a_rollout_that_does_not_change_is_read_once() {
    let computer = linux();
    let said = json!({ "type": "event_msg", "payload": { "type": "user_message", "message": "something else" } });
    computer.disk.put(ROLLOUT, format!("{said}\n"));
    let context = json!({ "type": "command-injection", "text": "review it", "agentSessionId": ID, "cwd": CWD, "sentAt": RECORDED_AT_MS, "mode": "submitted" });
    let context: SubmissionContext = serde_json::from_value(context).unwrap();
    let (paths, tails) = (CodexRolloutPaths::default(), TranscriptTailCache::default());
    assert!(!paths.is_submitted(&computer.machine, &tails, &context));
    let (reads, lists) = (computer.disk.count("read"), computer.disk.count("list"));
    for _ in 0..11 {
        assert!(!paths.is_submitted(&computer.machine, &tails, &context));
    }
    assert_eq!(
        (computer.disk.count("read"), computer.disk.count("list")),
        (reads, lists)
    );
}

#[test]
fn looks_again_for_a_rollout_that_moved() {
    let computer = linux();
    let paths = CodexRolloutPaths::default();
    computer.disk.put(ROLLOUT, "x");
    assert_eq!(
        paths.resolve(&computer.machine, ID, None).as_deref(),
        Some(ROLLOUT)
    );
    computer.disk.remove(ROLLOUT);
    assert_eq!(paths.resolve(&computer.machine, ID, None), None);
    let moved = ROLLOUT.replace("2026/01/01", "2026/01/02");
    computer.disk.put(&moved, "x");
    assert_eq!(paths.resolve(&computer.machine, ID, None), Some(moved));
}

const FIXTURE: &str = "/r/rollout.jsonl";

fn at_time(time: &str) -> String {
    format!("2026-10-20T{time}.000Z")
}

fn utc(time: &str) -> i64 {
    time.parse::<jiff::Timestamp>().unwrap().as_millisecond()
}

fn ms(time: &str) -> f64 {
    utc(&at_time(time)) as f64
}

fn session_meta() -> Value {
    json!({ "timestamp": at_time("10:00:00"), "type": "session_meta", "payload": { "id": ID, "cwd": r"C:\Users\dev\repo" } })
}

fn usage_record(thread: Option<&str>, response: &str, input: u32, output: u32) -> Value {
    let mut record = json!({ "timestamp": at_time("10:01:00"), "type": "token_usage_record", "payload": { "session_id": ID, "response_id": response, "usage": { "input_tokens": input, "output_tokens": output } } });
    if let Some(thread) = thread {
        record["payload"]["thread_id"] = thread.into();
    }
    record
}

fn token_count(input: u32, output: u32) -> Value {
    json!({ "type": "event_msg", "payload": { "type": "token_count", "info": { "total_token_usage": { "input_tokens": input, "output_tokens": output } } } })
}

fn called(id: &str, name: &str, time: Option<&str>) -> Value {
    let kind = if name == "apply_patch" {
        "custom_tool_call"
    } else {
        "function_call"
    };
    let mut line = json!({ "type": "response_item", "payload": { "type": kind, "name": name, "call_id": id } });
    if let Some(time) = time {
        line["timestamp"] = at_time(time).into();
    }
    line
}

fn answered(id: &str, output: impl Into<Value>, time: &str) -> Value {
    json!({ "timestamp": at_time(time), "type": "response_item", "payload": { "type": "function_call_output", "call_id": id, "output": output.into() } })
}

fn jsonl(lines: &[Value]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

const SHAPE: &str =
    include_str!("../../../../../../../tests/fixtures/codex-0.163.0-rollout-shape.jsonl");
const REAL: &str = include_str!("../../../../../../../tests/fixtures/codex-real-rollout.jsonl");
const BACKGROUND: &str =
    include_str!("../../../../../../../tests/fixtures/codex-rollout-background-session.jsonl");
const EVENT_MESSAGES: &str =
    include_str!("../../../../../../../tests/fixtures/codex-rollout-event-msg.jsonl");

#[test]
fn adds_up_the_tokens_of_a_session() {
    let usage = |text: &str| {
        let computer = linux();
        computer.disk.put(FIXTURE, text);
        codex_transcript_usage(&computer.machine, FIXTURE)
            .map(|usage| (usage.input_tokens.get(), usage.output_tokens.get()))
    };
    let (own, other) = (Some(ID), Some("00000000-0000-4000-8000-000000000002"));
    let once = [
        session_meta(),
        usage_record(own, "resp-1", 1_000, 10),
        usage_record(own, "resp-1", 1_000, 10),
        usage_record(own, "resp-2", 2_000, 20),
        usage_record(other, "resp-3", 50_000, 500),
        token_count(9, 9),
    ];
    assert_eq!(usage(&jsonl(&once)), Some((3_000.0, 30.0)));
    let totals = [
        session_meta(),
        token_count(1_000, 10),
        token_count(2_500, 40),
    ];
    assert_eq!(usage(&jsonl(&totals)), Some((2_500.0, 40.0)));
    let resumed = [
        session_meta(),
        token_count(4_000, 40),
        token_count(5_000, 50),
        usage_record(own, "resp-1", 1_000, 10),
        token_count(6_000, 60),
        usage_record(own, "resp-2", 2_000, 20),
        token_count(8_000, 80),
    ];
    assert_eq!(usage(&jsonl(&resumed)), Some((8_000.0, 80.0)));
    assert_eq!(usage(&jsonl(&[session_meta()])), None);
    assert_eq!(codex_transcript_usage(&linux().machine, FIXTURE), None);
    let unnamed = [
        session_meta(),
        usage_record(None, "resp-1", 700, 7),
        usage_record(other, "resp-2", 50_000, 500),
    ];
    assert_eq!(usage(&jsonl(&unnamed)), Some((700.0, 7.0)));
    let early = [
        usage_record(other, "resp-1", 300, 3),
        session_meta(),
        usage_record(own, "resp-2", 400, 4),
        usage_record(other, "resp-3", 50_000, 500),
    ];
    assert_eq!(usage(&jsonl(&early)), Some((700.0, 7.0)));
    // A record without an id counts each time.
    let mut nameless = usage_record(own, "", 100, 1);
    nameless["payload"]
        .as_object_mut()
        .unwrap()
        .remove("response_id");
    let twice = [session_meta(), nameless.clone(), nameless];
    assert_eq!(usage(&jsonl(&twice)), Some((200.0, 2.0)));
    // One without its tokens takes the id all the same.
    let mut empty = usage_record(own, "resp-1", 0, 0);
    empty["payload"]["usage"] = Value::Null;
    let taken = [
        session_meta(),
        empty,
        usage_record(own, "resp-1", 700, 7),
        token_count(2_500, 40),
    ];
    assert_eq!(usage(&jsonl(&taken)), Some((2_500.0, 40.0)));
    assert_eq!(usage(EVENT_MESSAGES), Some((21_122.0, 334.0)));
    assert_eq!(usage(SHAPE), Some((2_500.0, 100.0)));
}

fn counts_of(text: &str, window: CallWindow) -> Value {
    let computer = linux();
    computer.disk.put(FIXTURE, text);
    json!(codex_transcript_tool_counts(
        &computer.machine,
        FIXTURE,
        window
    ))
}

fn counted(tools: &[(&str, u32)]) -> Value {
    let breakdown = tools.iter().map(|(name, count)| {
        json!({ "toolName": name, "callCount": count, "totalDurationMs": 0, "interruptedCount": 0 })
    });
    json!({
        "toolCallCount": tools.iter().map(|(_, count)| count).sum::<u32>(),
        "toolBreakdown": breakdown.collect::<Vec<_>>(),
    })
}

fn window(since: Option<&str>, until: Option<&str>) -> CallWindow {
    CallWindow {
        since_ms: since.map(ms),
        until_ms: until.map(ms),
    }
}

#[test]
fn counts_the_tool_calls_of_a_session() {
    let all = window(None, None);
    assert_eq!(
        counts_of(SHAPE, all),
        counted(&[("apply_patch", 1), ("Bash", 1)])
    );
    assert_eq!(counts_of(REAL, all), counted(&[("shell", 1)]));
    assert_eq!(counts_of(BACKGROUND, all), counted(&[("Bash", 3)]));
    let mut listed = called("call-4", "kangentic_list_tasks", Some("11:00:00"));
    listed["payload"]["namespace"] = "mcp__kangentic__".into();
    let lines = jsonl(&[
        session_meta(),
        called("call-1", "exec_command", Some("10:00:10")),
        answered("call-1", "ok", "10:00:11"),
        called("call-1", "exec_command", Some("10:00:10")),
        called("call-2", "apply_patch", Some("10:00:20")),
        called("call-3", "write_stdin", Some("10:00:30")),
        listed,
        json!({ "timestamp": at_time("11:00:10"), "type": "response_item", "payload": { "type": "local_shell_call", "call_id": "call-5" } }),
        called("call-6", "exec_command", None),
    ]);
    let every = [
        ("Bash", 3),
        ("apply_patch", 1),
        ("mcp__kangentic__kangentic_list_tasks", 1),
    ];
    assert_eq!(counts_of(&lines, all), counted(&every));
    let first_run = counts_of(&lines, window(Some("10:00:00"), Some("10:30:00")));
    assert_eq!(first_run["toolCallCount"], 2);
    let later_run = counts_of(&lines, window(Some("10:30:00"), None));
    assert_eq!(later_run["toolCallCount"], 3);
    let edges = window(Some("10:00:10"), Some("10:00:20"));
    assert_eq!(counts_of(&lines, edges), counted(&[("Bash", 1)]));
    // Only a call that counted hides the same call later on.
    let again = ["10:00:10", "11:00:10"].map(|time| called("call-1", "exec_command", Some(time)));
    let late = window(Some("10:30:00"), None);
    assert_eq!(counts_of(&jsonl(&again), late), counted(&[("Bash", 1)]));
    assert_eq!(counts_of(&jsonl(&[session_meta()]), all), Value::Null);
    let missing = codex_transcript_tool_counts(&linux().machine, FIXTURE, all);
    assert!(missing.is_none());
}

struct Tokens {
    computer: Computer,
    cursors: CodexResultCursors,
}

impl Tokens {
    fn new() -> Self {
        Self {
            computer: linux(),
            cursors: CodexResultCursors::default(),
        }
    }

    fn put(&self, path: &str, text: &str) {
        self.computer.disk.put(path, text);
    }

    fn append(&self, text: &str) {
        let before = self
            .computer
            .disk
            .files()
            .remove(FIXTURE)
            .unwrap_or_default();
        self.put(FIXTURE, &format!("{before}{text}"));
    }

    fn of(&self, path: &str, window: CallWindow) -> Value {
        json!(
            self.cursors
                .result_tokens(&self.computer.machine, path, window)
        )
    }

    fn all(&self) -> Value {
        self.of(FIXTURE, window(None, None))
    }
}

#[test]
fn estimates_the_tokens_of_results() {
    for (text, expected) in [
        (SHAPE, json!({ "apply_patch": 14, "Bash": 10 })),
        (REAL, json!({ "shell": 5 })),
        (BACKGROUND, json!({ "Bash": 99 })),
    ] {
        let tokens = Tokens::new();
        tokens.put(FIXTURE, text);
        assert_eq!(tokens.all(), expected);
    }
    let tokens = Tokens::new();
    assert_eq!(tokens.all(), Value::Null);
    let parts = json!([{ "type": "input_text", "text": "z".repeat(8) }, { "type": "input_image", "image_url": "data:image/png;base64,AAAA" }]);
    tokens.append(&jsonl(&[
        session_meta(),
        called("call-1", "exec_command", Some("10:00:10")),
        answered("call-1", "x".repeat(40), "10:00:11"),
        called("call-2", "apply_patch", Some("10:00:20")),
        answered("call-2", "y".repeat(9), "10:00:21"),
        called("call-3", "exec_command", Some("11:00:10")),
        answered("call-3", parts, "11:00:11"),
    ]));
    assert_eq!(tokens.all(), json!({ "Bash": 12, "apply_patch": 3 }));
    let early = tokens.of(FIXTURE, window(None, Some("10:30:00")));
    assert_eq!(early, json!({ "Bash": 10, "apply_patch": 3 }));
    let edges = tokens.of(FIXTURE, window(Some("10:00:11"), Some("10:00:21")));
    assert_eq!(edges, json!({ "Bash": 10 }));
    // A token is four UTF-16 units, and each text of a result is rounded up.
    for (output, expected) in [
        (json!("\u{e9}".repeat(4)), 1),
        (json!("\u{1f600}".repeat(5)), 3),
        (json!([{ "text": "a" }, { "text": "a" }]), 2),
    ] {
        let tokens = Tokens::new();
        let call = called("call-1", "exec_command", Some("10:00:10"));
        tokens.append(&jsonl(&[call, answered("call-1", output, "10:00:11")]));
        assert_eq!(tokens.all(), json!({ "Bash": expected }));
    }
    let tokens = Tokens::new();
    tokens.append(&jsonl(&[
        called("call-1", "constructor", Some("10:00:10")),
        answered("call-1", "x".repeat(20), "10:00:11"),
        called("call-2", "__proto__", Some("10:00:12")),
        answered("call-2", "y".repeat(8), "10:00:13"),
    ]));
    assert_eq!(
        tokens.all().to_string(),
        r#"{"constructor":5,"__proto__":2}"#
    );
}

#[test]
fn reads_only_the_results_that_were_added() {
    let tokens = Tokens::new();
    tokens.append(&jsonl(&[
        session_meta(),
        called("call-1", "exec_command", Some("10:00:10")),
    ]));
    assert_eq!(tokens.all(), json!({}));
    tokens.append(&jsonl(&[answered("call-1", "a".repeat(20), "10:00:11")]));
    assert_eq!(tokens.all(), json!({ "Bash": 5 }));
    let next = answered("call-2", "b".repeat(4), "10:00:13").to_string();
    let (start, rest) = next.split_at(20);
    tokens.append(&format!(
        "{}{start}",
        jsonl(&[called("call-2", "exec_command", Some("10:00:12"))])
    ));
    assert_eq!(tokens.all(), json!({ "Bash": 5 }));
    tokens.append(&format!("{rest}\n"));
    assert_eq!(tokens.all(), json!({ "Bash": 6 }));
    tokens.put(
        FIXTURE,
        &jsonl(&[
            called("call-9", "apply_patch", None),
            answered("call-9", "c".repeat(4), "10:00:01"),
        ]),
    );
    assert_eq!(tokens.all(), json!({ "apply_patch": 1 }));
}

fn one_result(length: usize) -> String {
    jsonl(&[
        called("call-1", "exec_command", Some("10:00:10")),
        answered("call-1", "x".repeat(length), "10:00:11"),
    ])
}

#[test]
fn a_failed_read_forgets_what_was_read() {
    let tokens = Tokens::new();
    tokens.put(FIXTURE, &one_result(40));
    assert_eq!(tokens.all(), json!({ "Bash": 10 }));
    let whole = tokens.computer.disk.files().remove(FIXTURE).unwrap();
    tokens.computer.disk.remove(FIXTURE);
    assert_eq!(tokens.all(), Value::Null);
    // As long as before. A place that was kept would add nothing.
    tokens.put(FIXTURE, &whole.replace("exec_command", "exec_commanx"));
    assert_eq!(tokens.all(), json!({ "exec_commanx": 10 }));
}

#[test]
fn remembers_the_sixteen_newest_rollouts() {
    let path_of = |index: usize| format!("/r/rollout-{index}.jsonl");
    let tokens = Tokens::new();
    let all = window(None, None);
    for index in 0..=16 {
        tokens.put(&path_of(index), &one_result(40));
        assert_eq!(tokens.of(&path_of(index), all), json!({ "Bash": 10 }));
    }
    // Written again and longer. Only a rollout that was forgotten is read from its start.
    tokens.put(&path_of(0), &one_result(80));
    assert_eq!(tokens.of(&path_of(0), all), json!({ "Bash": 20 }));
    tokens.put(&path_of(16), &one_result(80));
    assert_ne!(tokens.of(&path_of(16), all), json!({ "Bash": 20 }));
}

#[test]
fn reads_that_overlap_count_a_result_once() {
    let tokens = Tokens::new();
    tokens.append(&jsonl(&[session_meta()]));
    assert_eq!(tokens.all(), json!({}));
    tokens.append(&one_result(40));
    std::thread::scope(|scope| {
        let reads: Vec<_> = (0..8).map(|_| scope.spawn(|| tokens.all())).collect();
        for read in reads {
            assert_eq!(read.join().unwrap(), json!({ "Bash": 10 }));
        }
    });
}

#[test]
fn finds_the_rollouts_of_a_sessions_agents() {
    each_case("codex-subagent-signature", |case| {
        let computer = linux();
        apply(&computer.disk, &case.argument::<Vec<Step>>(0));
        let target = target_named(&case.argument::<String>(2), "codex");
        let place = target.as_ref().map(CliTarget::place);
        let id: String = case.argument(1);
        case.assert_returns(&CodexSubagentRollouts::default().signature(
            &computer.machine,
            &id,
            place,
        ));
    });
}

pub const FIRST_AGENT: &str = "00000000-0000-4000-8000-000000000010";
const SECOND_AGENT: &str = "00000000-0000-4000-8000-000000000021";
pub const SESSION_LINES: &str = include_str!(
    "../../../../../../../tests/fixtures/codex-0.174.0-subagents/rollout-2026-12-07T02-56-51-00000000-0000-4000-8000-000000000001.jsonl"
);
pub const FIRST_LINES: &str = include_str!(
    "../../../../../../../tests/fixtures/codex-0.174.0-subagents/rollout-2026-12-07T02-56-53-00000000-0000-4000-8000-000000000010.jsonl"
);
const SECOND_LINES: &str = include_str!(
    "../../../../../../../tests/fixtures/codex-0.174.0-subagents/rollout-2026-12-07T02-56-53-00000000-0000-4000-8000-000000000021.jsonl"
);
const COLLABORATION_SESSION: &str = include_str!(
    "../../../../../../../tests/fixtures/codex-0.174.0-subagents-collaboration/rollout-2026-12-07T03-24-16-00000000-0000-4000-8000-000000000001.jsonl"
);
const COLLABORATION_AGENT: &str = include_str!(
    "../../../../../../../tests/fixtures/codex-0.174.0-subagents-collaboration/rollout-2026-12-07T03-24-20-00000000-0000-4000-8000-000000000015.jsonl"
);
const SESSIONS: &str = "/home/dev/.codex/sessions";

/// The rollouts of a session and its agents.
struct Family {
    computer: Computer,
    rollouts: CodexSubagentRollouts,
}

fn edited(text: &str, edit: impl FnOnce(&mut Vec<Value>)) -> String {
    let mut lines = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    edit(&mut lines);
    jsonl(&lines)
}

/// The rollout with its first line changed.
fn with_head(text: &str, change: impl FnOnce(&mut Map<String, Value>)) -> String {
    edited(text, |lines| {
        change(lines[0]["payload"].as_object_mut().unwrap())
    })
}

impl Family {
    /// The session with these agents, each with the time in its name.
    fn of(session: &str, agents: &[(&str, &str, &str)]) -> Self {
        let family = Self {
            computer: linux(),
            rollouts: CodexSubagentRollouts::default(),
        };
        family.put("02-56-51", ID, session);
        for (time, id, text) in agents {
            family.put(time, id, text);
        }
        family
    }

    fn path(time: &str, id: &str) -> String {
        format!("{SESSIONS}/2026/12/07/rollout-2026-12-07T{time}-{id}.jsonl")
    }

    fn put(&self, time: &str, id: &str, text: &str) {
        self.computer
            .disk
            .put_at(&Self::path(time, id), text, utc("2026-12-07T12:00:00Z"), 1);
    }

    fn usage(&self) -> ParsedSubagentUsage {
        self.rollouts.usage(&self.computer.machine, ID, None)
    }

    fn file_count(&self) -> Option<f64> {
        let signature = self.rollouts.signature(&self.computer.machine, ID, None);
        signature.map(|signature| signature.file_count.get())
    }
}

fn turns(usage: &ParsedSubagentUsage) -> Vec<Value> {
    let turn = |turn: &kangentic_agent_codex::codex::subagent_usage::SubagentUsageTurn| {
        json!([turn.turn_uuid, turn.spawn_depth, turn.parent_tool_use_id])
    };
    usage.turns.iter().map(turn).collect()
}

const WHOLE: [(&str, &str, &str); 2] = [
    ("02-56-53", FIRST_AGENT, FIRST_LINES),
    ("02-56-53", SECOND_AGENT, SECOND_LINES),
];

#[test]
fn adds_up_the_tokens_of_a_sessions_agents() {
    let usage = Family::of(SESSION_LINES, &WHOLE).usage();
    assert!(usage.directory_present && usage.complete);
    assert_eq!(usage.source_path, SESSIONS);
    let expected = [
        json!([format!("{FIRST_AGENT}:resp_sub_3"), 1, "call_spawn_1"]),
        json!([format!("{FIRST_AGENT}:resp_sub_6"), 1, "call_spawn_1"]),
        json!([format!("{FIRST_AGENT}:resp_sub_7"), 1, "call_spawn_1"]),
        json!([format!("{SECOND_AGENT}:resp_sub_5"), 2, "call_spawn_3"]),
    ];
    assert_eq!(turns(&usage), expected);
    let first = json!({
        "turnUuid": format!("{FIRST_AGENT}:resp_sub_3"),
        "subagentId": FIRST_AGENT,
        "agentType": null,
        "spawnDepth": 1,
        "parentToolUseId": "call_spawn_1",
        "ts": utc("2026-12-07T07:56:53.939Z"),
        "model": "stub-model",
        "usage": { "inputTokens": 903, "outputTokens": 53, "cacheCreationInputTokens": 0, "cacheReadInputTokens": 100 },
    });
    assert_eq!(json!(usage.turns[0]), first);
    let link =
        json!([{ "toolUseId": "call_spawn_3", "turnUuid": format!("{FIRST_AGENT}:resp_sub_3") }]);
    assert_eq!(json!(usage.spawn_links), link);
}

#[test]
fn reads_only_the_agents_of_the_session() {
    let other_session = "00000000-0000-4000-8000-000000000500";
    let other_agent = "00000000-0000-4000-8000-000000000501";
    let family = Family::of(SESSION_LINES, &WHOLE);
    let session = with_head(SESSION_LINES, |head| {
        head["id"] = other_session.into();
        head["session_id"] = other_session.into();
    });
    let agent = with_head(FIRST_LINES, |head| {
        head["id"] = other_agent.into();
        head["session_id"] = other_session.into();
        head["parent_thread_id"] = other_session.into();
        head["source"] = json!({ "subagent": { "thread_spawn": { "parent_thread_id": other_session, "depth": 1, "agent_role": null } } });
    });
    family.put("02-56-52", other_session, &session);
    family.put("02-56-54", other_agent, &agent);
    assert_eq!(family.file_count(), Some(2.0));
    assert_eq!(family.usage().turns.len(), 4);
}

#[test]
fn says_what_kind_of_agent_it_was() {
    let explorer = with_head(FIRST_LINES, |head| {
        head["source"]["subagent"]["thread_spawn"]["agent_role"] = "explorer".into();
    });
    let review = with_head(SECOND_LINES, |head| {
        head["source"] = json!({ "subagent": "review" });
        head["parent_thread_id"] = ID.into();
    });
    let agents = [
        ("02-56-53", FIRST_AGENT, explorer.as_str()),
        ("02-56-53", SECOND_AGENT, review.as_str()),
    ];
    let usage = Family::of(SESSION_LINES, &agents).usage();
    let kinds = usage
        .turns
        .iter()
        .map(|turn| json!([turn.subagent_id, turn.agent_type, turn.spawn_depth]));
    let kinds: Vec<Value> = kinds.collect();
    assert_eq!(kinds[0], json!([FIRST_AGENT, "explorer", 1]));
    assert_eq!(kinds[3], json!([SECOND_AGENT, "review", null]));
}

#[test]
fn a_response_of_an_agent_counts_once() {
    let repeated = edited(SECOND_LINES, |lines| {
        let record = lines
            .iter()
            .find(|line| line["type"] == "token_usage_record")
            .unwrap()
            .clone();
        let copy = |changes: Value| {
            let mut record = record.clone();
            for (key, value) in changes.as_object().unwrap() {
                record["payload"][key] = value.clone();
            }
            record
        };
        lines.push(copy(json!({})));
        lines.push(copy(
            json!({ "response_id": "resp_other_thread", "thread_id": FIRST_AGENT }),
        ));
        lines.push(copy(
            json!({ "response_id": "resp_empty", "usage": { "input_tokens": 0, "output_tokens": 0 } }),
        ));
    });
    let usage = Family::of(SESSION_LINES, &[("02-56-53", SECOND_AGENT, &repeated)]).usage();
    let uuids: Vec<_> = usage
        .turns
        .iter()
        .map(|turn| turn.turn_uuid.clone())
        .collect();
    assert_eq!(uuids, [format!("{SECOND_AGENT}:resp_sub_5")]);

    // One without an id is named by its line, counted from 0.
    let nameless = SECOND_LINES.replace(r#""response_id":"resp_sub_5","#, "");
    let usage = Family::of(SESSION_LINES, &[("02-56-53", SECOND_AGENT, &nameless)]).usage();
    assert_eq!(usage.turns[0].turn_uuid, format!("{SECOND_AGENT}:line-11"));
}

/// Codex names the folder of a day by the local date.
#[test]
fn looks_for_agents_up_to_the_local_day_after_the_last_write() {
    let mut family = Family::of(SESSION_LINES, &[]);
    let path = Family::path("02-56-53", FIRST_AGENT).replace("2026/12/07", "2026/12/09");
    family.computer.disk.put(&path, FIRST_LINES);
    assert_eq!(family.file_count(), None);
    family.computer.machine.zone = jiff::tz::TimeZone::fixed(jiff::tz::offset(13));
    assert_eq!(family.file_count(), Some(1.0));
}

#[test]
fn keeps_the_link_of_a_call_without_tokens() {
    let is_first = |line: &Value| line["payload"]["response_id"] == "resp_sub_3";
    let empty = edited(FIRST_LINES, |lines| {
        for line in lines.iter_mut().filter(|line| is_first(line)) {
            line["payload"]["usage"] = json!({ "input_tokens": 0, "output_tokens": 0 });
        }
    });
    let usage = Family::of(SESSION_LINES, &[("02-56-53", FIRST_AGENT, &empty)]).usage();
    let uuid = format!("{FIRST_AGENT}:resp_sub_3");
    assert_eq!(
        json!(usage.spawn_links),
        json!([{ "toolUseId": "call_spawn_3", "turnUuid": uuid }])
    );
    assert!(usage.turns.iter().all(|turn| turn.turn_uuid != uuid));
    let cut = edited(FIRST_LINES, |lines| {
        let call = lines
            .iter()
            .position(|line| line["payload"]["call_id"] == "call_spawn_3")
            .unwrap();
        lines.truncate(call + 1);
    });
    let usage = Family::of(SESSION_LINES, &[("02-56-53", FIRST_AGENT, &cut)]).usage();
    let uuid = format!("{FIRST_AGENT}:call-call_spawn_3");
    assert_eq!(
        json!(usage.spawn_links),
        json!([{ "toolUseId": "call_spawn_3", "turnUuid": uuid }])
    );
    assert!(usage.turns.is_empty());
}

#[test]
fn says_when_an_agents_rollout_was_not_read_whole() {
    let family = Family::of(SESSION_LINES, &WHOLE[..1]);
    assert!(family.usage().complete);
    // Its first line is remembered.
    family.computer.disk.fail(
        "read",
        &Family::path("02-56-53", FIRST_AGENT),
        ErrorKind::PermissionDenied,
    );
    let usage = family.usage();
    assert!(usage.directory_present && !usage.complete);
    assert!(usage.turns.is_empty() && usage.spawn_links.is_empty());
    // The session's own rollout holds the calls that started its agents.
    let family = Family::of(SESSION_LINES, &WHOLE);
    let session = Family::path("02-56-51", ID);
    family
        .computer
        .disk
        .fail("read", &session, ErrorKind::PermissionDenied);
    let usage = family.usage();
    assert!(!usage.complete);
    let parents: Vec<_> = usage
        .turns
        .iter()
        .map(|turn| turn.parent_tool_use_id.as_deref())
        .collect();
    assert_eq!(parents, [None, None, None, Some("call_spawn_3")]);
    let first_line = FIRST_LINES.lines().next().unwrap();
    let family = Family::of(SESSION_LINES, &[("02-56-53", FIRST_AGENT, first_line)]);
    assert_eq!(family.file_count(), None);
    family.put("02-56-53", FIRST_AGENT, &format!("{first_line}\n"));
    assert_eq!(family.file_count(), Some(1.0));
}

#[test]
fn a_session_without_agents_has_no_usage_of_them() {
    let computer = linux();
    let usage = CodexSubagentRollouts::default().usage(&computer.machine, ID, None);
    let nothing = json!({ "directoryPresent": false, "complete": true, "sourcePath": SESSIONS, "turns": [], "spawnLinks": [] });
    assert_eq!(json!(usage), nothing);
    assert_eq!(json!(Family::of(SESSION_LINES, &[]).usage()), nothing);
    let family = Family::of(SESSION_LINES, &WHOLE);
    let host = target_named("ssh", "codex").unwrap();
    let usage = family
        .rollouts
        .usage(&family.computer.machine, ID, Some(host.place()));
    assert!(!usage.directory_present && usage.turns.is_empty());
}

#[test]
fn reads_the_agents_of_a_session_in_a_distro() {
    let family = Family::of(SESSION_LINES, &WHOLE);
    let distro = target_named("wsl", "codex").unwrap();
    let place: &CliPlace = distro.place();
    for (path, text) in family.computer.disk.files() {
        let there = path.replace("/home/dev", "//wsl.localhost/Ubuntu/home/dev");
        family.computer.disk.remove(&path);
        family
            .computer
            .disk
            .put_at(&there, text, utc("2026-12-07T12:00:00Z"), 1);
    }
    let usage = family
        .rollouts
        .usage(&family.computer.machine, ID, Some(place));
    assert_eq!((usage.directory_present, usage.turns.len()), (true, 4));
}

/// The other set of tools names an agent by a path, which can be used again.
#[test]
fn finds_the_call_of_an_agent_by_its_path() {
    let agent = "00000000-0000-4000-8000-000000000015";
    let usage = Family::of(
        COLLABORATION_SESSION,
        &[("03-24-20", agent, COLLABORATION_AGENT)],
    )
    .usage();
    let expected = json!([{
        "turnUuid": format!("{agent}:resp_real_10"),
        "subagentId": agent,
        "agentType": null,
        "spawnDepth": 1,
        "parentToolUseId": "call_real_2",
        "ts": utc("2026-12-07T08:24:21.053Z"),
        "model": "gpt-6-luna",
        "usage": { "inputTokens": 46, "outputTokens": 5, "cacheCreationInputTokens": 13906, "cacheReadInputTokens": 0 },
    }]);
    assert_eq!(json!(usage.turns), expected);
    let later = "00000000-0000-4000-8000-000000000600";
    let session = edited(COLLABORATION_SESSION, |lines| {
        let again = |line: &Value| {
            let mut line = line.clone();
            line["payload"]["call_id"] = "call_again".into();
            line
        };
        let call = again(
            lines
                .iter()
                .find(|line| line["payload"]["name"] == "spawn_agent")
                .unwrap(),
        );
        let is_output = |line: &&Value| {
            line["payload"]["type"] == "function_call_output"
                && line["payload"]["call_id"] == "call_real_2"
        };
        let output = again(lines.iter().find(is_output).unwrap());
        lines.extend([call, output]);
    });
    let second = edited(COLLABORATION_AGENT, |lines| {
        for line in lines {
            match line["type"].as_str().unwrap() {
                "session_meta" => line["payload"]["id"] = later.into(),
                "token_usage_record" => line["payload"]["thread_id"] = later.into(),
                _ => {}
            }
        }
    });
    let agents = [
        ("03-24-20", agent, COLLABORATION_AGENT),
        ("03-24-30", later, second.as_str()),
    ];
    let usage = Family::of(&session, &agents).usage();
    let parents = usage
        .turns
        .iter()
        .map(|turn| json!([turn.subagent_id, turn.parent_tool_use_id]));
    let expected = [json!([agent, "call_real_2"]), json!([later, "call_again"])];
    assert_eq!(parents.collect::<Vec<_>>(), expected);
}

/// A rollout that cannot be looked at, read or ever be a session does not hide the one of this start.
#[test]
fn passes_over_rollouts_that_say_nothing() {
    let computer = linux();
    let id = |last: u8| format!("00000000-0000-4000-8000-00000000000{last}");
    let path = |last: u8| ROLLOUT.replace(ID, &id(last));
    computer.disk.put(&path(1), "x");
    computer
        .disk
        .fail("stat", &path(1), ErrorKind::PermissionDenied);
    computer.disk.put(&path(2), "x");
    computer
        .disk
        .fail("read", &path(2), ErrorKind::PermissionDenied);
    // Longer than a first line may be.
    computer.disk.put(&path(3), vec![b'x'; 5 * 1024 * 1024]);
    let meta = json!({ "type": "session_meta", "payload": {
        "id": id(4), "cwd": CWD, "timestamp": "2026-01-01T00:00:00.000Z",
    } });
    computer.disk.put(&path(4), format!("{meta}\n"));
    let mut options = CaptureOptions::new(RECORDED_AT_MS, CWD, 60_000);
    options.max_attempts = Some(3);
    let (answer, _) = in_paused_time(capture_codex_session_id(&computer.machine, &options));
    assert_eq!(answer, Some(id(4)));
}

/// Among the agents of a session, a file that is none and a line without a body count for nothing.
#[test]
fn passes_over_what_is_no_agent_and_no_record() {
    let lines = format!("{FIRST_LINES}{{}}\n");
    let agents = [
        ("02-56-53", FIRST_AGENT, lines.as_str()),
        ("02-56-53", SECOND_AGENT, SECOND_LINES),
        (
            "02-56-54",
            "00000000-0000-4000-8000-000000000099",
            "{\"type\":\"event_msg\",\"payload\":{}}\n",
        ),
    ];
    let family = Family::of(SESSION_LINES, &agents);
    assert_eq!(family.file_count(), Some(2.0));
    assert_eq!(family.usage().turns.len(), 4);
}

/// Without the time of the session's last write there is no span of days to look through.
#[test]
fn looks_for_no_agents_of_a_session_whose_rollout_cannot_be_looked_at() {
    let family = Family::of(SESSION_LINES, &WHOLE);
    family.computer.disk.fail(
        "stat",
        &Family::path("02-56-51", ID),
        ErrorKind::PermissionDenied,
    );
    let usage = family.usage();
    assert!(usage.turns.is_empty() && !usage.directory_present);
}

#[test]
fn adds_up_the_tokens_past_a_line_without_a_body() {
    let computer = linux();
    let used = json!({
        "type": "token_usage_record",
        "payload": {
            "thread_id": ID, "session_id": ID, "response_id": "resp-1",
            "usage": { "input_tokens": 900, "output_tokens": 9 },
        },
    });
    computer.disk.put(ROLLOUT, format!("{{}}\n{used}\n"));
    let usage = codex_transcript_usage(&computer.machine, ROLLOUT);
    assert_eq!(
        json!(usage),
        json!({ "inputTokens": 900, "outputTokens": 9 })
    );
}

/// A result with no output counts no tokens, and a line with no body counts for nothing.
#[test]
fn counts_no_tokens_for_a_result_without_output() {
    let computer = linux();
    let line = |payload: Value| json!({ "timestamp": "2026-01-01T00:00:00.000Z", "type": "response_item", "payload": payload });
    let call = |id: &str| {
        line(
            json!({ "type": "function_call", "name": "exec_command", "arguments": "{}", "call_id": id }),
        )
    };
    let lines = [
        call("c1"),
        line(json!({ "type": "function_call_output", "call_id": "c1" })),
        json!({ "type": "response_item" }),
        call("c2"),
        line(json!({ "type": "function_call_output", "call_id": "c2", "output": "xxxxxxxx" })),
    ];
    computer.disk.put(ROLLOUT, jsonl(&lines));
    let tokens = CodexResultCursors::default().result_tokens(
        &computer.machine,
        ROLLOUT,
        CallWindow::default(),
    );
    assert_eq!(tokens.map(Value::from), Some(json!({ "Bash": 2 })));
}

/// The kept first lines are bounded. After more rollouts than that, an early one is read again.
#[test]
fn keeps_no_more_first_lines_than_its_limit() {
    let family = Family::of(SESSION_LINES, &WHOLE);
    let other = "{\"type\":\"event_msg\",\"payload\":{}}\n";
    for number in 0..4096 {
        family.put(
            "02-57-00",
            &format!("00000000-0000-4000-8000-{number:012x}"),
            other,
        );
    }
    assert_eq!(family.file_count(), Some(2.0));
    let reads = family.computer.disk.count("read");
    assert_eq!(family.file_count(), Some(2.0));
    assert!(family.computer.disk.count("read") > reads);
}
