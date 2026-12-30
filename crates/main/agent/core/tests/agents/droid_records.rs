//! Droid keeps a conversation in one file, in a folder named after where it ran. Its adapter finds that file and reads
//! it. The chat is one that the original read, in the recordings of Droid's crate.

use std::path::Path;

use kangentic_agent_core::adapter::{AgentAdapter, Conversation};
use kangentic_agent_launch::conversation::{TranscriptPageRead, TranscriptPageReadRequest};
use kangentic_shared_types::TranscriptPageDirection;
use serde_json::Value;

use super::computer::Computer;

/// The first recorded chat in which something was said.
fn recorded_chat() -> String {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../adapters/droid/fixtures/droid-transcript.json");
    let recording = std::fs::read_to_string(file).expect("a recording");
    let recording: Value = serde_json::from_str(&recording).expect("a recording");
    let cases = recording["cases"].as_array().expect("cases");
    let chat = cases.iter().find_map(|case| {
        let answered = case["output"]
            .as_array()
            .is_some_and(|said| !said.is_empty());
        case["input"][0].as_str().filter(|_| answered)
    });
    chat.expect("a chat").to_owned()
}

/// `[:\/]+` to `-`, with a `-` in front.
fn slug(cwd: &str) -> String {
    let parts: Vec<&str> = cwd
        .split([':', '\\', '/'])
        .filter(|part| !part.is_empty())
        .collect();
    format!("-{}", parts.join("-"))
}

// runs-here: the adapter reads a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn droid_reads_the_conversation_of_the_folder_it_ran_in() {
    let computer = Computer::new();
    let agent = computer.made.droid.clone();
    let cwd = computer.beside_home("project").display().to_string();
    let folder = computer.home().join(".factory/sessions").join(slug(&cwd));
    std::fs::create_dir_all(&folder).expect("a folder");
    let file = folder.join("c-1.jsonl");
    std::fs::write(&file, recorded_chat()).expect("a file");
    let conversation = Conversation::new("c-1", cwd);

    let found = agent.locate_session_history_file(conversation.clone());
    let found = found.await.expect("no error").expect("a file");
    assert_eq!(Path::new(&found), file);

    let parsed = agent
        .parse_transcript(conversation.clone())
        .expect("a reader");
    let parsed = parsed.await.expect("no error");
    assert!(!parsed.entries.is_empty());
    assert_eq!(
        parsed.source_path.as_deref().map(Path::new),
        Some(file.as_path())
    );

    let request = TranscriptPageReadRequest {
        direction: TranscriptPageDirection::Around,
        cursor: None,
        position: Some(1_000_000_000),
        until_position: None,
        max_bytes: 1_048_576,
        source_token: None,
        probe: false,
    };
    let page = agent.read_transcript_page(conversation, request);
    let page = page.expect("a reader").await.expect("no error");
    let TranscriptPageRead::Page(page) = page else {
        unreachable!("there is a page")
    };
    let length = std::fs::metadata(&file).expect("a file").len();
    assert_eq!(page.total_position, length);
    assert!(!page.entries.is_empty());
}
