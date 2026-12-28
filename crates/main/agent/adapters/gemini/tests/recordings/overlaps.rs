//! What two threads do to the same files. The original does each of these things in one go, so nothing else happens
//! in the middle of one.

use std::sync::Arc;

use kangentic_agent_gemini::gemini::{GeminiAdapter, GeminiUsageCursors};
use serde_json::{Value, json};

use crate::finish;
use crate::overlapping::*;

#[test]
fn keeps_the_gemini_hooks_of_a_starting_session_when_another_ends() {
    let computer = computer();
    let disk = &computer.disk;

    let gemini = Arc::new(GeminiAdapter::new(computer.services()));
    let settings = "/p/.gemini/settings.json";
    gemini.build_command(&session("a", "/p")).unwrap();
    let (starting, ending) = (Arc::clone(&gemini), Arc::clone(&gemini));
    let start = move || drop(starting.build_command(&session("b", "/p")).unwrap());
    let end = move || ending.remove_hooks("/p", Some("a"));
    assert!(!overtakes(disk, ("write", settings), start, end));
    assert!(disk.files()[settings].contains("SessionStart"));
    gemini.remove_hooks("/p", Some("b"));
    assert!(!disk.files().contains_key(settings));
}

#[test]
fn keeps_the_gemini_trust_of_a_folder_while_a_project_moves() {
    let computer = computer();
    let disk = &computer.disk;

    let trusted = "/home/dev/.gemini/trustedFolders.json";
    disk.put(trusted, json!({ OLD: "TRUST_FOLDER" }).to_string());
    let gemini = Arc::new(GeminiAdapter::new(computer.services()));
    let (starting, moving) = (Arc::clone(&gemini), Arc::clone(&gemini));
    let trust = move || finish(starting.ensure_trust(WORKTREE, None));
    let relocate = move || moving.on_project_relocated(OLD, NEW);
    assert!(!overtakes(disk, ("read", trusted), trust, relocate));
    let entries: Value = serde_json::from_str(&disk.files()[trusted]).unwrap();
    assert_eq!(
        entries,
        json!({ NEW: "TRUST_FOLDER", WORKTREE: "TRUST_FOLDER" })
    );
}

/// `withCursor`: two reads of one chat come after one another, the first two included.
#[test]
fn reads_a_chat_once_for_two_at_a_time() {
    let computer = computer();
    let path = "/s/chat.jsonl";
    let answer = json!({ "type": "gemini", "tokens": { "input": 5, "output": 2, "cached": 0 } });
    computer.disk.put(path, format!("{answer}\n"));
    let cursors = Arc::new(GeminiUsageCursors::new());
    let (first, second) = (Arc::clone(&cursors), Arc::clone(&cursors));
    let (one, other) = (computer.machine.clone(), computer.machine.clone());
    let read = move || assert!(first.usage(&one, path).is_some());
    let read_again = move || assert!(second.usage(&other, path).is_some());
    assert!(!overtakes(&computer.disk, ("read", path), read, read_again));
    let usage = json!(cursors.usage(&computer.machine, path));
    assert_eq!(usage, json!({ "inputTokens": 5, "outputTokens": 2 }));
}
