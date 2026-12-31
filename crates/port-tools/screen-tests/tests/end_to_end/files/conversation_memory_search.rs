//! What an agent and its user said to each other is found by the search. When it breaks, a user no longer finds an old conversation.
//!
//! The mock writes no transcript of the conversation, so the test writes one where Claude does. Opening the project again makes the program
//! read it into its index.
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};

use crate::agents::{Desk, settings};
use crate::board::project_id;
use crate::counted::present;
use crate::expect::poll;
use crate::folders::Data;
use crate::page::Page;
use crate::runner::File;
use crate::sessions::{session_of_task, wait_for_task_scrollback, wait_for_task_session};
use crate::steps::set_timeout;
use crate::terminal_text::id_after;

pub const FILE: File = File::free(&[(
    "Conversation memory search > indexed session transcript is found via search:everything",
    finds_what_was_said,
)]);

/// Only the transcript has this word, so whatever is found by it comes from there. The index takes letters and digits as one word.
const WORD: &str = "memoryquokka1649";

/// The folder of a conversation below Claude's own, which it names after the folder it runs in.
fn slug(folder: &str) -> String {
    let letters = folder.chars();
    letters
        .map(|letter| match letter {
            letter if letter.is_ascii_alphanumeric() => letter,
            _ => '-',
        })
        .collect()
}

/// A question and its answer, as Claude writes them down.
fn write_transcript(file: PathBuf, now: &Value) {
    let question = json!({
        "type": "user",
        "uuid": "6f1c2a34-5b6d-4e7f-8a90-1b2c3d4e5f60",
        "timestamp": now,
        "message": {
            "role": "user",
            "content": format!("Investigate the {WORD} retrieval pipeline and explain how conversation memory search is wired."),
        },
    });
    let answer = json!({
        "type": "assistant",
        "uuid": "7a2d3b45-6c7e-4f80-9ba1-2c3d4e5f6071",
        "timestamp": now,
        "message": {
            "role": "assistant",
            "model": "claude-opus-4-8",
            "content": [{ "type": "text", "text": format!("The {WORD} pipeline indexes each session transcript.") }],
        },
    });
    fs::create_dir_all(file.parent().expect("a file in a folder")).expect("Claude's folder");
    fs::write(file, format!("{question}\n{answer}\n")).expect("a transcript");
}

/// What the search finds of this session's conversation.
fn found(page: &Page, project: &str, session: &str) -> Option<Value> {
    page.read(
        "async ({ query, currentProjectId, session }) => {
          const hits = await window.electronAPI.search.everything({ query, scope: 'current', currentProjectId, mode: 'keyword' });
          return hits.find((hit) => hit.kind === 'conversation' && hit.sessionId === session) ?? null;
        }",
        json!({ "query": WORD, "currentProjectId": project, "session": session }),
    )
}

fn finds_what_was_said() {
    set_timeout(90_000);
    let name = "conversation-memory-search";
    let data = Data::new(name);
    // The program looks for the transcripts in the home folder of its user. Beside the data folder, because the port refuses to start
    // when its data is around the place where the real app of that user would have its own.
    let home =
        Data::in_folder(&std::env::temp_dir().join(format!("{name}-home-{}", std::process::id())));
    let place = home.path().display().to_string();
    let desk = Desk::open(
        data,
        name,
        &settings(&["claude"], "default"),
        &[("HOME", place.as_str())],
    );
    let page = &desk.page;
    let task = desk.plan("Remembered", "Seed a transcript for the memory index");
    let session = wait_for_task_session(page, &task, 15_000);
    let text = wait_for_task_scrollback(page, &task, "MOCK_CLAUDE_SESSION:", 15_000).text;
    let conversation = present(id_after(&text, "MOCK_CLAUDE_SESSION:"), "conversation");

    let row = session_of_task(page, &task).expect("the session of the task");
    let folder = row["cwd"].as_str().expect("the folder of the session");
    let transcript = home
        .path()
        .join(".claude/projects")
        .join(slug(folder))
        .join(format!("{conversation}.jsonl"));
    write_transcript(transcript, &page.evaluate("() => new Date().toISOString()"));

    let project = project_id(page);
    page.evaluate_with("(id) => window.electronAPI.projects.open(id)", &project);
    let hit = poll(|| found(page, &project, &session))
        .timeout(25_000)
        .pauses(&[500, 1_000])
        .until(Option::is_some)
        .expect("a hit");
    assert_eq!(hit["agentName"], "Claude Code");
    let snippet = hit["snippet"].as_str().unwrap_or_default();
    assert!(snippet.to_lowercase().contains(WORD), "{snippet}");
}
