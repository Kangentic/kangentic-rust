//! Each agent's conversation, read from a real disk through its adapter. The files and what the original read in them are in
//! the recordings of the agents' own crates. Here they lie where the agent keeps them.

use std::path::{Path, PathBuf};

use kangentic_agent_core::adapter::{Conversation, WindowRequest};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::TranscriptPageDirection;
use serde_json::{Value, json};

use super::computer::Computer;

struct Kept {
    conversation: Conversation,
    file: PathBuf,
    /// What the original read in it.
    entries: Value,
    bytes: u64,
}

/// The first conversation in the recording that has an answer and was read whole.
fn recorded(agent: &str, name: &str) -> (String, Value) {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../adapters");
    let path = folder.join(agent).join(format!("fixtures/{name}.json"));
    let recording = std::fs::read_to_string(path).expect("a recording");
    let recording: Value = serde_json::from_str(&recording).expect("a recording");
    let cases = recording["cases"].as_array().expect("cases");
    let found = cases.iter().find_map(|case| {
        let output = &case["output"];
        let entries = [&output["transcript"]["entries"], &output["entries"], output]
            .into_iter()
            .find(|entries| entries.is_array())?;
        let text = entries.to_string();
        let is_whole = case["input"][1].is_null()
            && text.contains(r#""kind":"assistant""#)
            && !text.contains("$js")
            && !text.contains("kangentic-truncated");
        is_whole.then(|| {
            (
                case["input"][0].as_str().map(str::to_owned),
                entries.clone(),
            )
        })
    });
    let (text, entries) = found.expect("a whole conversation");
    (text.expect("a text"), entries)
}

/// Puts a conversation where the agent looks for it.
fn keep(computer: &Computer, name: &str) -> Kept {
    let (home, project) = (computer.home(), computer.beside_home("project"));
    let (recording, id, file) = match name {
        "aider" => {
            let id = "3f1c2b7e-1d2a-4c55-9a7e-0b5e1c9d8f00";
            let file = project.join(format!(".aider.chat.history.{id}.md"));
            ("aider-transcript", id, file)
        }
        "codex" => {
            let id = "00000000-0000-4000-8000-000000000001";
            let day = home.join(".codex/sessions/2026/01/01");
            let file = day.join(format!("rollout-2026-01-01T00-00-00-{id}.jsonl"));
            ("codex-transcript", id, file)
        }
        "copilot" => {
            let file = home.join(".copilot/session-state/c-1/events.jsonl");
            ("copilot-transcript", "c-1", file)
        }
        // A hook of Cursor said where its file is.
        "cursor" => ("cursor-transcript", "c-1", project.join("a.jsonl")),
        "kimi" => {
            let session = home.join("a-session");
            let line = json!({
                "sessionId": "c-1", "sessionDir": session.display().to_string(),
                "workDir": project.display().to_string(),
            });
            write(
                &home.join(".kimi-code/session_index.jsonl"),
                &format!("{line}\n"),
            );
            let file = session.join("agents").join("main").join("wire.jsonl");
            ("kimi-transcript", "c-1", file)
        }
        _ => unreachable!("{name} has no conversation here"),
    };
    let (text, entries) = recorded(name, recording);
    write(&file, &text);
    let mut conversation = Conversation::new(id, project.display().to_string());
    if name == "cursor" {
        conversation.reported_path = Some(file.display().to_string());
    }
    Kept {
        conversation,
        file,
        entries,
        bytes: u64::try_from(text.len()).expect("a length"),
    }
}

/// A line without a time gets the one of the clock, which is this one in the recordings.
const RECORDED_NOW: i64 = 1_767_225_600_000;

/// Leaves out the time of each entry that had none in its file.
fn without_clock(mut entries: Value, recorded: &Value) -> Value {
    let recorded = recorded.as_array().expect("entries");
    let entries_here = entries.as_array_mut().expect("entries");
    for (entry, recorded) in entries_here.iter_mut().zip(recorded) {
        if recorded["ts"] == RECORDED_NOW {
            entry["ts"] = Value::Null;
        }
    }
    entries
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
    std::fs::write(path, text).expect("a file");
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn a_conversation_is_found_and_read_where_its_agent_keeps_it() {
    for name in ["aider", "codex", "copilot", "cursor", "kimi"] {
        let computer = Computer::new();
        let agent = computer.agents.get(name).expect("an agent");
        let kept = keep(&computer, name);
        let found = agent.locate_session_history_file(kept.conversation.clone());
        let found = found.await.expect("no error").expect("a file");
        assert_eq!(Path::new(&found), kept.file, "{name}");

        let read = agent.parse_transcript(kept.conversation).expect("a reader");
        let read = read.await.expect("no error");
        let entries = without_clock(json!(read.entries), &kept.entries);
        assert_eq!(
            entries,
            without_clock(kept.entries.clone(), &kept.entries),
            "{name}"
        );
        let source = read.source_path.expect("a file");
        assert_eq!(Path::new(&source), kept.file, "{name}");
    }
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn the_newest_page_ends_with_the_last_entry() {
    for name in ["codex", "copilot", "cursor", "kimi"] {
        let computer = Computer::new();
        let agent = computer.agents.get(name).expect("an agent");
        let kept = keep(&computer, name);
        let request = TranscriptPageReadRequest {
            direction: TranscriptPageDirection::Around,
            cursor: None,
            position: Some(1_000_000_000),
            until_position: None,
            max_bytes: 1_048_576,
            source_token: None,
            probe: false,
        };
        let page = agent.read_transcript_page(kept.conversation, request);
        let page = page.expect("a reader").await.expect("no error");
        let TranscriptPageRead::Page(page) = page else {
            unreachable!("{name} has no page")
        };
        assert!(page.reached_end, "{name}");
        assert_eq!(page.total_position, kept.bytes, "{name}");
        let mut last = json!(kept.entries.as_array().expect("entries").last());
        // The record of what an answer used can be on another page, so no page has it.
        last.as_object_mut().expect("an entry").remove("usage");
        assert_eq!(json!(page.entries.last()), last, "{name}");
    }
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn a_part_of_a_conversation_says_where_the_next_begins() {
    let computer = Computer::new();
    let agent = computer.agents.get("kimi").expect("an agent");
    let kept = keep(&computer, "kimi");
    let part = |start_byte, max_bytes| {
        let window = WindowRequest {
            start_byte,
            max_bytes,
            attributed_message_ids: ["m-1".to_owned()].into_iter().collect(),
        };
        agent
            .parse_transcript_window(kept.conversation.clone(), window)
            .expect("a reader")
    };
    let read = part(0, 1_048_576).await.expect("no error");
    assert_eq!(read.total_bytes, kept.bytes);
    assert_eq!(read.first_byte_offset, 0);
    assert_eq!(
        read.source_path.as_deref().map(Path::new),
        Some(&*kept.file)
    );
    assert!(read.attributed_message_ids.contains("m-1"));
    assert!(!read.entries.is_empty());
    assert_eq!(read.next_byte_offset, kept.bytes);

    // In two parts, the second from where the first says, it is the same conversation.
    let first = part(0, kept.bytes * 2 / 3).await.expect("no error");
    assert!(first.next_byte_offset > 0 && first.next_byte_offset < kept.bytes);
    let second = part(first.next_byte_offset, 1_048_576).await;
    let second = second.expect("no error");
    // The offset is the one of the last line break, and the next part begins after it.
    assert_eq!(second.first_byte_offset, first.next_byte_offset + 1);
    assert!(!first.entries.is_empty() && !second.entries.is_empty());
    // One line of the file has no time, and such an entry gets the time at which it is read.
    let without_times = |entries| {
        let mut entries = json!(entries);
        for entry in entries.as_array_mut().expect("a list") {
            entry.as_object_mut().expect("an entry").remove("ts");
        }
        entries
    };
    let both = [first.entries, second.entries].concat();
    assert_eq!(without_times(both), without_times(read.entries));
}
