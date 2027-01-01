//! What the recorder cannot show of Cursor: work that overlaps, and files too large to record. The cases are the
//! original's own: `cursor-capability-discovery.test.ts`, `cursor-adapter.test.ts` and `cursor-transcript-parser.test.ts`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::agent::cli::agent_detector::DetectOptions;
use kangentic_agent_cursor::*;
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::{
    PermissionMode, SessionUsagePatch, TranscriptEntry, TranscriptPageDirection,
};
use serde_json::{Value, json};

use crate::computer::{Computer, LINUX};
use crate::fake_disk::FakeDisk;
use crate::finish;
use crate::outside::printed;

const CLI: &str = "/usr/local/bin/cursor-agent";

fn computer() -> Computer {
    let computer = Computer::with_programs(LINUX, FakeDisk::default(), |run| {
        printed(if run.contains("--list-models") {
            "gpt-5.3-codex-high - Codex 5.3 High\n"
        } else if run.contains("about") {
            r#"{"model":"Auto"}"#
        } else if run.contains("--version") {
            "2026.09.23"
        } else {
            "--model <model>"
        })
    });
    computer.with_program(CLI)
}

fn helps(computer: &Computer) -> usize {
    let runs = computer.runs.asked();
    runs.iter().filter(|run| run["run"][1] == "--help").count()
}

/// `a read that is still running`
#[test]
fn a_running_read_is_shared_unless_it_is_forced() {
    let shared = computer();
    let adapter = CursorAdapter::new(shared.services());
    let (first, second) = finish(async {
        tokio::join!(
            adapter.discover_capabilities(CLI, false),
            adapter.discover_capabilities(CLI, false)
        )
    });
    assert_eq!(first, second);
    assert_eq!(first.models, Some(vec!["gpt-5.3-codex-high".to_owned()]));
    assert_eq!(helps(&shared), 1);

    let forced = computer();
    let adapter = CursorAdapter::new(forced.services());
    finish(async {
        tokio::join!(
            adapter.discover_capabilities(CLI, false),
            adapter.discover_capabilities(CLI, true)
        )
    });
    assert_eq!(helps(&forced), 2);
    finish(adapter.discover_capabilities(CLI, false));
    assert_eq!(helps(&forced), 2);
}

/// `ensureTrust reads the model list of the CLI the spawn detected, once`
#[test]
fn a_launch_waits_for_the_models_of_the_cli_it_found() {
    let computer = computer();
    let adapter = CursorAdapter::new(computer.services());
    finish(async {
        adapter.ensure_trust().await;
        assert_eq!(helps(&computer), 0);
        adapter.detect(None, DetectOptions::default()).await;
        adapter.ensure_trust().await;
        adapter.ensure_trust().await;
    });
    assert_eq!(helps(&computer), 1);
    let model = adapter
        .configured_model_from_command("agent --model gpt-5.3-codex-high")
        .unwrap();
    assert_eq!(model.display_name, "Codex 5.3 High");
}

/// `a read still running at the bound leaves this spawn to build from what the adapter has`
#[tokio::test(start_paused = true)]
async fn a_launch_goes_on_without_a_list_of_models_that_never_comes() {
    let computer = computer();
    computer
        .off_main
        .set_executor(Some(Arc::new(|request, _budget| {
            let run = format!("{:?}", request.command);
            Box::pin(async move {
                if run.contains("--list-models") {
                    std::future::pending::<()>().await;
                }
                printed(if run.contains("--version") {
                    "2026.09.23"
                } else {
                    "--model <model>"
                })
            })
        })));
    let adapter = CursorAdapter::new(computer.services());
    adapter.detect(None, DetectOptions::default()).await;
    let started = tokio::time::Instant::now();
    adapter.ensure_trust().await;
    assert_eq!(started.elapsed(), Duration::from_secs(8));
    let command = adapter.build_command(&SpawnCommandOptions {
        model: Some("model-1".to_owned()),
        ..SpawnCommandOptions::new(CLI, "/p", PermissionMode::Default)
    });
    assert_eq!(command, format!("{CLI} --model model-1"));
}

/// ``invokes `agent about --format json` on the detected CLI path`` and `two attachments on the same instance are
/// independent - first dispose does not affect second`
#[test]
fn attachments_end_on_their_own() {
    let computer = computer();
    let adapter = CursorAdapter::new(computer.services());
    let applied: Arc<Mutex<Vec<(&str, SessionUsagePatch)>>> = Arc::default();
    let apply = |session| {
        let heard = Arc::clone(&applied);
        Box::new(move |usage| heard.lock().unwrap().push((session, usage))) as ApplyUsage
    };
    finish(async {
        let first = adapter.attach_session("one", false, apply("one"));
        let second = adapter.attach_session("two", false, apply("two"));
        drop(first);
        // Both ask at once, so the first is answered by the time the second is.
        let is_done = || !applied.lock().unwrap().is_empty();
        for _ in 0..5_000 {
            if is_done() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        drop(second);
    });
    let applied = json!(*applied.lock().unwrap());
    assert_eq!(
        applied,
        json!([["two", { "model": { "id": "Auto", "displayName": "Auto" } }]])
    );
    let runs = computer.runs.asked();
    let about = json!([CLI, "about", "--format", "json"]);
    assert!(runs.iter().any(|run| run["run"] == about));
}

const FILE: &str = "/s/session.jsonl";
const LOOKBACK_BYTES: usize = 256 * 1024;
/// `Date.UTC(2026, 0, 1, 9, 0)` and `Date.UTC(2026, 0, 1, 10, 30)`
const CLOCK_A: i64 = 1_767_258_000_000;
const CLOCK_B: i64 = 1_767_263_400_000;

fn user(text: &str) -> Value {
    json!({ "role": "user", "message": { "content": [{ "type": "text", "text": text }] } })
}

fn clocked(time: &str) -> Value {
    let clock = format!("<timestamp>Thursday, Jan 1, 2026, {time} AM (UTC+0)</timestamp>");
    user(&format!(
        "{clock}\n<user_query>\nplease continue\n</user_query>"
    ))
}

fn reply(text: &str) -> Value {
    json!({ "role": "assistant", "message": { "content": [{ "type": "text", "text": text }] } })
}

fn bulk(count: usize, characters: usize) -> Vec<Value> {
    let text = "x".repeat(characters);
    (0..count)
        .map(|index| reply(&format!("{index} {text}")))
        .collect()
}

/// A file of the lines, with the byte each starts at.
fn written(lines: &[Value], line_ending: &str) -> (Computer, Vec<usize>) {
    let lines: Vec<String> = lines.iter().map(Value::to_string).collect();
    let mut next = 0;
    let offsets = lines.iter().map(|line| {
        let start = next;
        next += line.len() + line_ending.len();
        start
    });
    let offsets = offsets.collect();
    let disk = FakeDisk::default();
    disk.put(FILE, lines.join(line_ending));
    (Computer::new(LINUX, disk), offsets)
}

fn page_from(computer: &Computer, byte: usize) -> Vec<TranscriptEntry> {
    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::After,
        cursor: Some(format!("j:{byte}")),
        position: None,
        until_position: None,
        max_bytes: 40_000,
        source_token: None,
        probe: false,
    };
    match read_cursor_transcript_page(&computer.machine, "c", FILE, &request) {
        TranscriptPageRead::Page(page) => page.entries,
        _ => unreachable!("there is a page at {byte}"),
    }
}

fn assert_clocks(entries: &[TranscriptEntry], count: usize, clock: i64) {
    assert_eq!(entries.len(), count);
    for entry in entries {
        let entry = json!(entry);
        assert_eq!(entry["ts"], json!(clock));
        let precision = (clock > 0).then_some("minute");
        assert_eq!(entry.get("tsPrecision").and_then(Value::as_str), precision);
    }
}

/// `the clock a page opening mid-turn gets from before its window`
#[test]
fn a_page_takes_the_clock_before_it() {
    let (early, late) = (|| vec![clocked("9:00")], || vec![clocked("10:30")]);
    let page = |lines: Vec<Vec<Value>>, line_ending: &str, line: usize| {
        let (computer, offsets) = written(&lines.concat(), line_ending);
        page_from(&computer, offsets[line])
    };
    let nearest = page(
        vec![early(), bulk(20, 20_000), late(), bulk(10, 2_000)],
        "\n",
        22,
    );
    assert_clocks(&nearest, 10, CLOCK_B);

    let no_clock = vec![
        user("a follow up that carries no clock"),
        user("<available_subagent_types>\n- generalPurpose\n</available_subagent_types>"),
    ];
    let passed_over = page(vec![early(), bulk(2, 200), no_clock, bulk(5, 200)], "\n", 5);
    assert_clocks(&passed_over, 5, CLOCK_A);

    let too_far = page(vec![early(), bulk(15, 20_000), bulk(5, 2_000)], "\n", 16);
    assert_clocks(&too_far, 5, 0);

    let windows_lines = page(vec![early(), bulk(3, 200)], "\r\n", 2);
    assert_clocks(&windows_lines, 2, CLOCK_A);

    let follow_up = vec![user("a follow up that carries no clock")];
    let from_user = page(
        vec![early(), bulk(2, 200), follow_up, bulk(2, 200)],
        "\n",
        3,
    );
    assert_clocks(&from_user, 3, CLOCK_A);
}

/// `keeps a user line that starts exactly where the lookback starts`, and one a byte further is not found.
#[test]
fn looks_back_for_a_clock_just_so_far() {
    let clocked_bytes = clocked("9:00").to_string().len() + 1;
    let around = reply("").to_string().len() + 1;
    for (further, clock) in [(0, CLOCK_A), (1, 0)] {
        let padding = reply(&"x".repeat(LOOKBACK_BYTES - clocked_bytes - around + further));
        let lines = [
            vec![reply("opening reply"), clocked("9:00"), padding],
            bulk(2, 200),
        ]
        .concat();
        let (computer, offsets) = written(&lines, "\n");
        assert_eq!(offsets[3] - offsets[1], LOOKBACK_BYTES + further);
        assert_clocks(&page_from(&computer, offsets[3]), 2, clock);
    }
}

/// `reads the earlier clock for the tail window of a truncated transcript`
#[test]
fn the_end_of_a_long_conversation_takes_the_clock_before_it() {
    let lines = [
        vec![clocked("9:00")],
        bulk(12, 2_000),
        vec![clocked("10:30")],
        bulk(8, 2_000),
    ];
    let (computer, _) = written(&lines.concat(), "\n");
    let parsed = parse_cursor_transcript(&computer.machine, "c", FILE, 5_000);
    let is_turn = |entry: &TranscriptEntry| !matches!(entry, TranscriptEntry::System { .. });
    let turns: Vec<_> = parsed.entries.into_iter().filter(is_turn).collect();
    assert!(matches!(turns[0], TranscriptEntry::Assistant { .. }));
    assert_clocks(&turns, turns.len(), CLOCK_B);
}

/// `never reads back when the window opens on a user line that has its own clock`
#[test]
fn a_page_with_a_clock_of_its_own_looks_no_further() {
    let lines = [
        vec![clocked("9:00")],
        bulk(3, 200),
        vec![clocked("10:30")],
        bulk(3, 200),
    ];
    let (computer, offsets) = written(&lines.concat(), "\n");
    let reads = |line: usize, count: usize| {
        let before = computer.disk.count("read");
        assert_clocks(&page_from(&computer, offsets[line]), count, CLOCK_B);
        computer.disk.count("read") - before
    };
    let on_user = reads(4, 4);
    assert_eq!(reads(5, 3), on_user + 1);
}
