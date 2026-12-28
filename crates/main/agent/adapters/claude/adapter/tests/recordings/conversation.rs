use std::io::ErrorKind;
use std::sync::Arc;

use indexmap::IndexSet;
use kangentic_agent_claude::claude::transcript_parser::*;
use kangentic_agent_common::Platform;
use kangentic_agent_common::agent::cli_target::{CliPlace, CliTarget, WslCliPlace, place_from_stored};
use kangentic_agent_launch::conversation::{CallWindow, TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_port_fixtures::Case;
use kangentic_shared_types::{TranscriptPageDirection, TranscriptUsage};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::fake_disk::FakeDisk;
use crate::{Computer, Step, each_case};

const FILE: &str = "/s/c-1.jsonl";

/// The place in an argument. Every recording that has one uses a distro.
pub fn place_of(case: &Case, index: usize) -> Option<CliPlace> {
    #[derive(Deserialize)]
    struct Recorded {
        distro: String,
        facts: Value,
    }
    case.argument::<Option<Recorded>>(index).map(|place| {
        CliPlace::Wsl(WslCliPlace {
            distro: place.distro,
            facts: serde_json::from_value(place.facts).unwrap(),
            linux_cli_path: None,
        })
    })
}

/// The CLI in an argument that has the place of one.
pub fn target_of(case: &Case, index: usize) -> Option<CliTarget> {
    let target: Value = case.argument(index);
    let place = if target["kind"] == "ssh" {
        place_from_stored(&serde_json::from_value(target.clone()).unwrap())
    } else {
        place_of(case, index)
    }?;
    let linux_cli_path = target["linuxCliPath"].as_str().unwrap().to_owned();
    Some(CliTarget::new(place, linux_cli_path))
}

#[test]
fn names_the_file_of_a_conversation() {
    each_case("project-slug", |case| {
        case.assert_returns(&claude_project_slug(&case.argument::<String>(0)));
    });
    each_case("transcript-file-linux", |case| {
        let (id, cwd): (String, String) = (case.argument(0), case.argument(1));
        let path = locate_claude_transcript_file(&id, &cwd, None, "/home/dev", Platform::Linux);
        case.assert_returns(&path);
    });
    each_case("transcript-file-win32", |case| {
        let (id, cwd): (String, String) = (case.argument(0), case.argument(1));
        let place = place_of(case, 2);
        let path =
            locate_claude_transcript_file(&id, &cwd, place.as_ref(), r"C:\Users\dev", Platform::Windows);
        case.assert_returns(&path);
    });
}

#[test]
fn reads_a_conversation() {
    each_case("parse-transcript", |case| {
        let transcripts = ClaudeTranscripts::new(Computer::of(case).machine);
        case.assert_returns(&*transcripts.parse(FILE));
    });
}

#[derive(Deserialize)]
#[serde(untagged)]
enum WalkStep {
    Read { read: String },
    Change(Step),
}

#[test]
fn reads_on_where_the_last_read_ended() {
    each_case("parse-transcript-again", |case| {
        let computer = Computer::of(case);
        let standard = ParseLimits::default();
        let limits = ParseLimits {
            window_bytes: case.argument::<Option<u64>>(1).unwrap_or(standard.window_bytes),
            retained_bytes: case.argument::<Option<u64>>(2).unwrap_or(standard.retained_bytes),
        };
        let transcripts = ClaudeTranscripts::with_limits(computer.machine.clone(), limits);
        let mut answers = Vec::new();
        for step in case.argument::<Vec<WalkStep>>(0) {
            match step {
                WalkStep::Read { read } => answers.push(transcripts.parse(&read)),
                WalkStep::Change(change) => change.apply(&computer.disk),
            }
        }
        let answers: Vec<_> = answers.iter().map(|entries| &**entries).collect();
        case.assert_returns(&answers);
    });
}

/// From `claude-transcript-parser-incremental.test.ts`: a read that fails starts over, and one that fails again
/// leaves nothing.
#[test]
fn a_conversation_that_cannot_be_read_has_no_entries() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let line = r#"{"type":"user","uuid":"u","message":{"content":"hi"}}"#;
    computer.disk.put(FILE, format!("{line}\n"));
    let transcripts = ClaudeTranscripts::new(computer.machine);
    let first = transcripts.parse(FILE);
    assert_eq!(first.len(), 1);
    computer.disk.put(FILE, format!("{line}\n{line}\n"));
    computer.disk.fail("read", FILE, ErrorKind::PermissionDenied);
    assert!(transcripts.parse(FILE).is_empty());
    // What a caller holds does not change under it.
    assert_eq!(first.len(), 1);
}

#[test]
fn a_read_of_new_lines_that_fails_starts_over() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let line = r#"{"type":"user","uuid":"u","message":{"content":"hi"}}"#;
    computer.disk.put(FILE, format!("{line}\n"));
    let transcripts = ClaudeTranscripts::new(computer.machine);
    assert_eq!(transcripts.parse(FILE).len(), 1);
    computer.disk.put(FILE, format!("{line}\n{line}\n"));
    computer
        .disk
        .fail_times("read", FILE, ErrorKind::PermissionDenied, 1);
    assert_eq!(transcripts.parse(FILE).len(), 2);
}

/// Reads of one conversation at once give each line one entry.
#[test]
fn reads_of_one_conversation_take_turns() {
    let computer = Computer::with(FakeDisk::default(), Platform::Linux);
    let line = r#"{"type":"user","uuid":"u","message":{"content":"hi"}}"#;
    computer.disk.put(FILE, format!("{line}\n"));
    let transcripts = Arc::new(ClaudeTranscripts::new(computer.machine));
    assert_eq!(transcripts.parse(FILE).len(), 1);
    computer.disk.put(FILE, format!("{line}\n").repeat(300));
    let readers: Vec<_> = (0..8)
        .map(|_| {
            let transcripts = Arc::clone(&transcripts);
            std::thread::spawn(move || transcripts.parse(FILE).len())
        })
        .collect();
    for reader in readers {
        assert_eq!(reader.join().unwrap(), 300);
    }
}

#[test]
fn reads_a_part_of_a_conversation() {
    each_case("parse-transcript-window", |case| {
        let transcripts = ClaudeTranscripts::new(Computer::of(case).machine);
        let mut seen = IndexSet::new();
        let asked: Vec<(f64, f64)> = case.argument(1);
        let answers = asked.into_iter().map(|(start, length)| {
            let window = transcripts.parse_window(FILE, start as u64, length as u64, &mut seen);
            json!({
                "window": {
                    "entries": window.entries,
                    "nextByteOffset": window.next_byte_offset,
                    "totalBytes": window.total_bytes,
                    "firstByteOffset": window.first_byte_offset,
                    "endByte": window.end_byte,
                },
                "seen": seen,
            })
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

/// Compares the pages of conversation `c-1` that the case asks for in its second argument.
pub fn assert_pages(case: &Case, read: impl Fn(&TranscriptPageReadRequest) -> TranscriptPageRead) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Asked {
        direction: TranscriptPageDirection,
        cursor: Option<String>,
        position: Option<u64>,
        max_bytes: u64,
    }
    let answers = case.argument::<Vec<Asked>>(1).into_iter().map(|asked| {
        let request = TranscriptPageReadRequest {
            direction: asked.direction,
            cursor: asked.cursor,
            position: asked.position,
            until_position: None,
            max_bytes: asked.max_bytes,
            source_token: None,
            probe: false,
        };
        match read(&request) {
            TranscriptPageRead::Reset => json!({ "status": "reset" }),
            TranscriptPageRead::Unavailable(reason) => {
                json!({ "status": "unavailable", "reason": reason })
            }
            TranscriptPageRead::Page(page) => {
                let page = page.of_conversation("c-1".to_owned());
                let mut page = serde_json::to_value(page).unwrap();
                page.as_object_mut().unwrap().shift_remove("conversationId");
                json!({ "status": "ok", "page": page })
            }
        }
    });
    case.assert_returns(&answers.collect::<Vec<_>>());
}

#[test]
fn reads_a_page_of_a_conversation() {
    each_case("read-transcript-page", |case| {
        let transcripts = ClaudeTranscripts::new(Computer::of(case).machine);
        assert_pages(case, |request| transcripts.read_page(FILE, request));
    });
}

#[test]
fn counts_the_tools_a_conversation_used() {
    each_case("transcript-tool-counts", |case| {
        let transcripts = ClaudeTranscripts::new(Computer::of(case).machine);
        let spans: Vec<(Option<f64>, Option<f64>)> = case.argument(1);
        let answers = spans.into_iter().map(|(since_ms, until_ms)| {
            let window = CallWindow { since_ms, until_ms };
            (
                transcripts.parse_tool_counts(FILE, window),
                transcripts.parse_tool_result_tokens(FILE, window),
            )
        });
        case.assert_returns(&answers.collect::<Vec<_>>());
    });
}

/// Not recorded, because the recorder has no file streams. The cases are those of
/// `claude-transcript-usage.test.ts`.
#[test]
fn adds_up_the_tokens_of_a_conversation() {
    let usage_of = |text: Option<&str>| {
        let computer = Computer::with(FakeDisk::default(), Platform::Linux);
        if let Some(text) = text {
            computer.disk.put(FILE, text);
        }
        ClaudeTranscripts::new(computer.machine).parse_usage(FILE)
    };
    let sample = include_str!("../../../../../../../../tests/fixtures/transcripts/claude-usage-sample.jsonl");
    let expected = TranscriptUsage {
        input_tokens: (150.0 + 1200.0).into(),
        output_tokens: (50.0 + 80.0).into(),
    };
    assert_eq!(usage_of(Some(sample)), Some(expected));
    assert_eq!(usage_of(None), None);
    let without_usage = concat!(
        r#"{"type":"user","message":{"content":"hi"}}"#,
        "\n",
        r#"{"type":"system","subtype":"compact_boundary"}"#,
        "\n",
    );
    assert_eq!(usage_of(Some(without_usage)), None);
}
