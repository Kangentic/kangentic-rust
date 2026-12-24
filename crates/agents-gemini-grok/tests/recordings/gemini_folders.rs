//! What the recorder's disk cannot do: folders that are renamed or locked, files with times of their own, and files
//! that come later. The cases are those of the original's own tests, each named above its test.

use std::io::ErrorKind;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agents_gemini_grok::ParsedSubagentUsage;
use kangentic_agents_gemini_grok::gemini::*;
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

use crate::computer::{Computer, LINUX};
use crate::fake_disk::FakeDisk;
use crate::finish_paused;

const ID: &str = "7d21b8e4-5a63-4f0c-b19d-3e8a2c6f4b70";
const SUBAGENT_ID: &str = "c0ffee11-2222-4333-8444-555566667777";
const CWD: &str = "/work/petclinic";
const GEMINI: &str = "/home/dev/.gemini";
const CHAT: &str = "session-2026-09-01T09-00-7d21b8e4.jsonl";

fn chats() -> String {
    format!("{GEMINI}/tmp/petclinic/chats")
}

fn subagent_folder() -> String {
    format!("{}/{ID}", chats())
}

fn lines(records: &[Value]) -> String {
    records.iter().map(|record| format!("{record}\n")).collect()
}

fn computer() -> Computer {
    Computer::new(LINUX, FakeDisk::default())
}

fn usage_of(computer: &Computer, reported: Option<&str>) -> ParsedSubagentUsage {
    parse_gemini_subagent_usage(&computer.machine, ID, CWD, None, reported)
}

fn turn_names(usage: &ParsedSubagentUsage) -> Vec<&str> {
    usage.turns.iter().map(|turn| turn.turn_uuid.as_str()).collect()
}

/// `gemini-subagent-usage.test.ts`: turns each subagent reply's last tokens into one ledger row.
#[test]
fn counts_the_last_tokens_of_each_answer_of_a_subagent() {
    let computer = computer();
    let tokens = json!({ "input": 10, "output": 1, "cached": 0, "total": 11 });
    let last = json!({ "input": 900, "output": 60, "cached": 500, "thoughts": 20, "total": 980 });
    let answer = |content: &str, tokens: Value| {
        json!({
            "id": "g1", "timestamp": "2026-10-01T09:00:05.000Z", "type": "gemini",
            "model": "gemini-2.5-flash", "content": content, "tokens": tokens,
        })
    };
    let records = [
        json!({ "sessionId": SUBAGENT_ID, "projectHash": "4c1e9a07", "kind": "subagent" }),
        json!({ "id": "u1", "type": "user", "content": [{ "text": "Investigate." }] }),
        answer("", tokens),
        answer("Found it.", last),
        json!({ "id": "g2", "type": "gemini", "tokens": { "input": 0, "output": 0, "cached": 0, "total": 0 } }),
    ];
    let file = format!("{}/{SUBAGENT_ID}.jsonl", subagent_folder());
    computer.disk.put(&file, lines(&records));
    assert_eq!(
        json!(usage_of(&computer, None)),
        json!({
            "directoryPresent": true,
            "complete": true,
            "sourcePath": subagent_folder(),
            "turns": [{
                "turnUuid": format!("{SUBAGENT_ID}:g1"),
                "subagentId": SUBAGENT_ID,
                "agentType": null,
                "spawnDepth": 1,
                "parentToolUseId": null,
                "ts": 1_790_845_205_000_i64,
                "model": "gemini-2.5-flash",
                "usage": {
                    "inputTokens": 400, "outputTokens": 80,
                    "cacheCreationInputTokens": 0, "cacheReadInputTokens": 500,
                },
            }],
            "spawnLinks": [],
        })
    );
}

/// The rest of that test, and `gemini-conversation-folder-scans.test.ts`: which files count, and what names an answer.
#[test]
fn reads_the_files_of_subagents_alone() {
    let computer = computer();
    let missing = usage_of(&computer, None);
    assert!(!missing.directory_present && missing.complete);
    let signature = || stat_gemini_subagent_transcripts(&computer.machine, ID, CWD, None, None);
    assert!(signature().is_none());

    let folder = subagent_folder();
    computer.disk.put(&format!("{folder}/notes.txt"), "x");
    assert!(signature().is_none());

    let tokens = json!({ "input": 10, "output": 5, "cached": 0, "total": 15 });
    let records = [
        json!({ "sessionId": SUBAGENT_ID, "projectHash": "4c1e9a07", "kind": "subagent" }),
        json!({ "$set": { "messages": [
            { "type": "gemini", "tokens": tokens }, { "id": "keep", "type": "gemini", "tokens": tokens },
        ] } }),
        json!({ "type": "gemini", "tokens": tokens }),
    ];
    computer
        .disk
        .put(&format!("{folder}/file-name.jsonl"), lines(&records));
    let without_header = lines(&[json!({ "id": "g1", "type": "gemini", "tokens": tokens })]);
    computer.disk.put(&format!("{folder}/one.jsonl"), without_header);
    let usage = usage_of(&computer, None);
    assert!(usage.complete);
    let named = ["1.0", "keep", "2"].map(|name| format!("{SUBAGENT_ID}:{name}"));
    assert_eq!(turn_names(&usage), [&*named[0], &*named[1], &*named[2], "one:g1"]);
}

/// `follows the reported chat path to its folder`
#[test]
fn reads_subagents_beside_the_reported_chat() {
    let computer = computer();
    let moved = format!("{GEMINI}/tmp/moved-project/chats");
    let answer = json!({ "id": "g1", "type": "gemini", "tokens": { "input": 5, "output": 2, "cached": 0 } });
    computer
        .disk
        .put(&format!("{moved}/{ID}/one.jsonl"), lines(&[answer]));
    let usage = usage_of(&computer, Some(&format!("{moved}/{CHAT}")));
    assert_eq!(usage.source_path, format!("{moved}/{ID}"));
    assert_eq!(turn_names(&usage), ["one:g1"]);
}

/// `sums size over several files and reports the newest mtime`
#[test]
fn signs_the_files_of_subagents() {
    let computer = computer();
    let files = [
        ("a", "aaaa\n", 1_700_000_000_000),
        ("b", "bbbbbbbb\n", 1_800_000_000_000),
        ("c", "cc\n", 1_600_000_000_000),
    ];
    for (name, text, changed_at_ms) in files {
        let path = format!("{}/{name}.jsonl", subagent_folder());
        computer.disk.put_at(&path, text, changed_at_ms, 1);
    }
    let signature = stat_gemini_subagent_transcripts(&computer.machine, ID, CWD, None, None);
    let expected = json!({ "fileCount": 3, "totalSize": 17, "maxMtimeMs": 1_800_000_000_000_i64 });
    assert_eq!(json!(signature), expected);
}

/// `is not proof when another project's chats folder cannot be read (EACCES)`
#[test]
fn proves_nothing_from_a_locked_folder() {
    let computer = computer();
    computer.disk.put_folder(&chats());
    let locked = format!("{GEMINI}/tmp/locked-project/chats");
    computer.disk.put_folder(&locked);
    let is_gone = || {
        let reported = [format!("{}/{CHAT}", chats())];
        prove_gemini_conversation_gone(&computer.machine, ID, &reported, CWD, None)
    };
    assert!(is_gone());
    computer.disk.fail("list", &locked, ErrorKind::PermissionDenied);
    assert!(!is_gone());
}

/// `renames the slug directories and updates the registry value when the new slug is free`
#[test]
fn renames_the_folders_of_a_project_that_moved() {
    for is_taken in [false, true] {
        let computer = computer();
        let put = |path: &str, text: &str| computer.disk.put(&format!("{GEMINI}/{path}"), text);
        put("projects.json", r#"{"projects":{"/projects/old-app":"old-app"}}"#);
        put("tmp/old-app/.project_root", "/projects/old-app");
        put("tmp/old-app/chats/session-1.json", "chat");
        put("history/old-app/.project_root", "/projects/old-app");
        if is_taken {
            put("tmp/new-app/.project_root", "/projects/unrelated");
        }
        migrate_gemini_project_data(&computer.machine, "/projects/old-app", "/projects/new-app");

        // A folder keeps its name when another project has the new one. The registry names the new path in both.
        let slug = if is_taken { "old-app" } else { "new-app" };
        let files = computer.disk.files();
        let text = |path: String| files.get(&format!("{GEMINI}/{path}")).map(String::as_str);
        assert_eq!(text(format!("tmp/{slug}/chats/session-1.json")), Some("chat"));
        for root in ["tmp", "history"] {
            assert_eq!(
                text(format!("{root}/{slug}/.project_root")),
                Some("/projects/new-app")
            );
        }
        let registry: Value = serde_json::from_str(text("projects.json".to_owned()).unwrap()).unwrap();
        assert_eq!(registry, json!({ "projects": { "/projects/new-app": slug } }));
        if !is_taken {
            assert!(files.keys().all(|path| !path.contains("old-app")));
        }
    }
}

/// `gemini-session-history-parser.test.ts`: `locate() still polls when cache has no entry`. A new session is looked
/// for every half second, 60 times, as `runtime.sessionHistory.locate` asks.
#[test]
fn waits_for_the_chat_of_a_session() {
    finish_paused(async {
        let computer = computer();
        let adapter = GeminiAdapter::new(computer.services());
        let later = Arc::clone(&computer.disk);
        let path = format!("{}/{CHAT}", chats());
        let written = path.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(1_250)).await;
            later.put(&written, "{}\n");
        });
        let started = Instant::now();
        let located = adapter.locate_new_session_history(ID, CWD, None).await;
        assert_eq!(located.as_deref(), Some(path.as_str()));
        assert_eq!(started.elapsed(), Duration::from_millis(1_500));

        // One that never comes is given up on after 60 looks.
        let started = Instant::now();
        assert_eq!(
            adapter.locate_new_session_history("other-id", CWD, None).await,
            None
        );
        assert_eq!(started.elapsed(), Duration::from_secs(30));
    });
}
