//! What the adapters of OpenCode, Kilo, Goose, Grok, Antigravity, Copilot and Aider read of a run. The
//! databases and files are those the original read in the recordings of the agents' crates, or the ones of its
//! tests, and so is what is expected of them.

use std::path::{Path, PathBuf};

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_agent_core::adapter::{AgentAdapter, Conversation, RunTranscript, WindowRequest};
use kangentic_agent_goose::goose_sessions_database_path;
use kangentic_agent_launch::conversation::{CallWindow, TranscriptPageRead};
use serde_json::{Value, json};

use super::computer::Computer;
use super::records::{calls, cases, lines, named, newest_page, reads_of, text, used, write};

/// A database of its own in place of what was there.
fn database(file: &Path, statements: &Value) {
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
    if file.exists() {
        std::fs::remove_file(file).expect("removed");
    }
    let connection = rusqlite::Connection::open(file).expect("a database");
    for statement in statements.as_array().expect("statements") {
        let statement = statement.as_str().expect("a statement");
        connection.execute_batch(statement).expect("a statement");
    }
}

fn statements(agent: &str, name: &str, case: usize) -> Value {
    cases(agent, name)[case]["input"][0].clone()
}

fn of_run(id: &str, cwd: &str) -> RunTranscript {
    RunTranscript {
        transcript_path: None,
        agent_session_id: Some(id.to_owned()),
        cwd: Some(cwd.to_owned()),
        place: None,
    }
}

/// The calls and the tokens of their results between two times.
async fn between(
    agent: &dyn AgentAdapter,
    run: RunTranscript,
    since_ms: Option<f64>,
    until_ms: Option<f64>,
) -> (Vec<(String, f64)>, Option<Value>) {
    let window = || CallWindow { since_ms, until_ms };
    let counted = agent.transcript_tool_counts(run.clone(), window());
    let counted = counted.expect("a reader").await.expect("no error");
    let counted = counted.expect("calls").tool_breakdown.into_iter();
    let counted = counted
        .map(|tool| (tool.tool_name, tool.call_count.get()))
        .collect();
    let tokens = agent.transcript_tool_result_tokens(run, window());
    let tokens = match tokens {
        Some(tokens) => {
            let tokens = tokens.await.expect("no error").expect("results");
            let tokens = tokens.into_iter();
            let tokens: serde_json::Map<String, Value> = tokens
                .map(|(name, count)| (name, json!(count.get())))
                .collect();
            Some(Value::Object(tokens))
        }
        None => None,
    };
    (counted, tokens)
}

/// The conversation is located, read whole and read by page, each from the database.
async fn reads_of_database(
    agent: &dyn AgentAdapter,
    conversation: Conversation,
    file: &Path,
    located: Option<&Path>,
    total: u64,
    uuids: &[&str],
) {
    let found = agent.locate_session_history_file(conversation.clone());
    let found = found.await.expect("no error");
    assert_eq!(found.as_deref().map(Path::new), located);

    let parsed = agent
        .parse_transcript(conversation.clone())
        .expect("a reader");
    let parsed = parsed.await.expect("no error");
    let entries = json!(&parsed.entries[..]);
    let entries = entries.as_array().expect("entries");
    let read: Vec<&str> = entries
        .iter()
        .filter_map(|entry| entry["uuid"].as_str())
        .collect();
    assert_eq!(read, uuids);
    assert_eq!(parsed.source_path.as_deref().map(Path::new), Some(file));
    assert_eq!(json!(parsed.total_position), json!(total));

    let page = agent.read_transcript_page(conversation, newest_page());
    let page = page.expect("a reader").await.expect("no error");
    let TranscriptPageRead::Page(page) = page else {
        unreachable!("there is a page")
    };
    assert_eq!(page.total_position, total);
    assert!(!page.entries.is_empty());
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn opencode_and_kilo_answer_from_their_databases() {
    let computer = Computer::new();
    let share = computer.home().join(".local").join("share");
    let cwd = "/repo";
    // The uuids of the whole conversation, as the recorded windows have them.
    let uuids = [
        "msg_user",
        "msg_a0",
        "msg_a1",
        "msg_a1",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_a2",
        "msg_user2",
    ];
    for (name, file) in [
        ("opencode", share.join("opencode").join("opencode.db")),
        ("kilo", share.join("kilo").join("kilo.db")),
    ] {
        let agent = &**computer.agents.get(name).expect("an agent");
        database(&file, &statements("opencode", "opencode-windows", 0));
        let conversation = Conversation::new("ses_main", cwd.to_owned());
        reads_of_database(
            agent,
            conversation.clone(),
            &file,
            Some(&file),
            2024,
            &uuids,
        )
        .await;

        // A part that starts inside the conversation, and is too small for more than one message.
        let asked = WindowRequest {
            start_byte: 1,
            max_bytes: 600,
            ..WindowRequest::default()
        };
        let part = agent.parse_transcript_window(conversation.clone(), asked);
        let part = part.expect("a reader").await.expect("no error");
        assert_eq!(part.entries.len(), 1, "{name}");
        assert_eq!(json!(&part.entries[0])["uuid"], "msg_a0", "{name}");
        let places = (
            part.first_byte_offset,
            part.next_byte_offset,
            part.end_byte,
            part.total_bytes,
        );
        assert_eq!(places, (66, 208, 208, 2024), "{name}");
        assert_eq!(part.source_path.as_deref().map(Path::new), Some(&*file));

        let spent = used(agent, of_run("ses_main", cwd)).await;
        assert_eq!(spent, Some((20000.0, 1253.0)), "{name}");

        database(&file, &statements("opencode", "opencode-tool-counts", 22));
        let (counted, tokens) = between(agent, of_run("ses_main", cwd), None, Some(5200.0)).await;
        assert_eq!(counted, [named("bash", 1.0), named("edit", 1.0)], "{name}");
        assert_eq!(
            tokens,
            Some(json!({ "bash": 101.0, "edit": 2.0 })),
            "{name}"
        );

        database(&file, &statements("opencode", "opencode-subagents", 8));
        let signature = agent.stat_subagent_transcripts(&conversation);
        let signature = signature.expect("files of subagents");
        assert_eq!(
            json!([
                signature.file_count,
                signature.total_size,
                signature.max_mtime_ms
            ]),
            json!([1, 95, 6]),
            "{name}"
        );
        let usage = agent.parse_subagent_usage(conversation).expect("a reader");
        let usage = usage.await.expect("no error");
        assert!(usage.directory_present && usage.complete, "{name}");
        let turns: Vec<_> = usage.turns.iter().map(|turn| &*turn.turn_uuid).collect();
        assert_eq!(turns, ["m"], "{name}");
        assert_eq!(Path::new(&usage.source_path), file, "{name}");
    }
}

// runs-here: the adapter reads a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn goose_answers_from_its_database() {
    let computer = Computer::new();
    let agent = &**computer.agents.get("goose").expect("an agent");
    let home = text(&computer.home());
    let file = goose_sessions_database_path(&Environment::default(), Platform::current(), &home);
    let file = PathBuf::from(file);
    database(&file, &statements("goose", "goose-tool-counts", 0));
    let id = "6f0c1a52-4c1e-4b6e-9d7f-0a1b2c3d4e5f";
    let cwd = "/projects/my-app";
    let uuids = [
        "goose:2",
        "goose:3",
        "goose:4:call_1",
        "goose:5",
        "goose:6:call_2",
        "goose:8",
        "goose:9:call_3",
        "goose:10",
    ];
    let conversation = Conversation::new(id, cwd.to_owned());
    // Goose keeps every conversation in one database, so no file is this one's own.
    reads_of_database(agent, conversation, &file, None, 1095, &uuids).await;
    let spent = used(agent, of_run(id, cwd)).await;
    assert_eq!(spent, Some((30000.0, 2500.0)));
    let since = Some(1_800_000_020_000.0);
    let until = Some(1_800_000_040_000.0);
    let (counted, tokens) = between(agent, of_run(id, cwd), since, until).await;
    assert_eq!(counted, [named("edit", 1.0)]);
    assert_eq!(tokens, Some(json!({ "edit": 2.0 })));
}

/// A line of Grok's `updates.jsonl`.
fn update(update: &Value) -> Value {
    json!({ "method": "session/update", "params": { "sessionId": "old", "update": update } })
}

// runs-here: the adapter reads a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn grok_answers_from_its_own_records() {
    let computer = Computer::new();
    let agent = &**computer.agents.get("grok").expect("an agent");
    // A recorded computer on which only the older file of the conversation is there.
    let recorded = &cases("grok", "grok-reads-linux")[6];
    let cwd = "/shop/App";
    let sessions = computer.home().join(".grok").join("sessions");
    let folder = sessions.join("%2Fshop%2FApp").join("old");
    let file = folder.join("chat_history.jsonl");
    let chat = "/home/dev/.grok/sessions/%2Fshop%2FApp/old/chat_history.jsonl";
    write(&file, recorded["files"][chat].as_str().expect("a chat"));
    let conversation = Conversation::new("old", cwd.to_owned());
    reads_of(agent, conversation.clone(), &file, "Fix it").await;

    let asked = WindowRequest {
        start_byte: 0,
        max_bytes: 1500,
        ..WindowRequest::default()
    };
    let part = agent.parse_transcript_window(conversation, asked);
    let part = part.expect("a reader").await.expect("no error");
    let places = json!([
        part.entries.len(),
        part.next_byte_offset,
        part.total_bytes,
        part.first_byte_offset,
        part.end_byte,
    ]);
    let window = &recorded["output"]["window"];
    let expected = window.as_array().expect("a window")[1..].to_vec();
    assert_eq!(places, Value::Array(expected));

    // What a run used and called is in another file.
    let call = |id: &str, name: &str| {
        update(&json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": name }))
    };
    let usage = json!({ "inputTokens": 100, "outputTokens": 20 });
    let done = update(&json!({ "sessionUpdate": "turn_completed", "usage": usage }));
    let updates = [
        call("call-1", "read_file"),
        call("call-1", "read_file"),
        call("call-3", "grep"),
        call("call-4", "grep"),
        done,
    ];
    write(&folder.join("updates.jsonl"), &lines(&updates));
    let spent = used(agent, of_run("old", cwd)).await;
    assert_eq!(spent, Some((100.0, 20.0)));
    let counted = calls(agent, of_run("old", cwd)).await;
    assert_eq!(counted, [named("grep", 2.0), named("read_file", 1.0)]);
}

// runs-here: the adapter reads a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn antigravity_answers_from_its_own_records() {
    let computer = Computer::new();
    let agent = &**computer.agents.get("antigravity").expect("an agent");
    let id = "5d0e1f2a-6b3c-4d4e-9f5a-1234567890ab";
    let cwd = text(&computer.beside_home("project"));
    let brain = computer.home().join(".gemini").join("antigravity-cli");
    let logs = brain.join("brain").join(id).join(".system_generated");
    let file = logs.join("logs").join("transcript.jsonl");
    let asked = json!({
        "step_index": 0, "type": "USER_INPUT", "created_at": "2026-08-16T16:09:01Z",
        "content": "<USER_REQUEST>\nwrite a file\n</USER_REQUEST>",
    });
    let wrote = json!({
        "step_index": 1, "type": "PLANNER_RESPONSE", "created_at": "2026-08-16T16:09:05Z",
        "tool_calls": [{ "name": "write_to_file", "args": { "TargetFile": "a.txt" } }],
    });
    write(&file, &lines(&[asked, wrote]));
    let conversation = Conversation::new(id, cwd.clone());
    reads_of(agent, conversation, &file, "write a file").await;
    let counts = agent.transcript_tool_counts(of_run(id, &cwd), CallWindow::default());
    let counts = counts.expect("a reader").await.expect("no error");
    let counts = counts.expect("calls").tool_breakdown;
    assert_eq!(counts.len(), 1);
    assert_eq!(counts[0].tool_name, "write_to_file");
}

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn copilot_and_aider_say_what_a_run_used() {
    let computer = Computer::new();
    let copilot = &**computer.agents.get("copilot").expect("an agent");
    let id = "8f1d2c3b-4a59-4e6f-8b7a-9c0d1e2f3a4b";
    let cwd = text(&computer.beside_home("project"));
    let state = computer.home().join(".copilot").join("session-state");
    let file = state.join(id).join("events.jsonl");
    let usage = json!({ "inputTokens": 10, "outputTokens": 2 });
    let done = json!({
        "type": "session.shutdown",
        "data": { "modelMetrics": { "model-a": { "usage": usage } } },
    });
    let called = |call: &str, name: &str| {
        json!({
            "type": "tool.execution_start",
            "data": { "toolCallId": call, "toolName": name },
        })
    };
    write(
        &file,
        &lines(&[called("c1", "view"), called("c2", "view"), done]),
    );
    let spent = used(copilot, of_run(id, &cwd)).await;
    assert_eq!(spent, Some((10.0, 2.0)));
    assert_eq!(calls(copilot, of_run(id, &cwd)).await, [named("view", 2.0)]);
    // A file the agent named is read, wherever it is.
    let elsewhere = computer.beside_home("runs").join("events.jsonl");
    std::fs::rename(&file, &elsewhere).expect("moved");
    let mut run = of_run(id, &cwd);
    run.transcript_path = Some(text(&elsewhere));
    assert_eq!(used(copilot, run).await, Some((10.0, 2.0)));

    let aider = &**computer.agents.get("aider").expect("an agent");
    let history = &cases("aider", "aider-history-summary")[1]["input"][0];
    let project = computer.beside_home("project");
    let file = project.join(format!(".aider.chat.history.{id}.md"));
    write(&file, history.as_str().expect("a chat"));
    let spent = used(aider, of_run(id, &cwd)).await;
    assert_eq!(spent, Some((7100.0, 879.0)));
}
