//! How an adapter says whether a command that was typed for the user reached its agent. A yes that is wrong
//! leaves the command unsent, and a no that is wrong types it again. The records are those the original read
//! in the recordings of the agents' crates.

use std::path::{Path, PathBuf};

use kangentic_shared_types::{SubmissionContext, SubmissionContextType};
use serde_json::{Value, json};

use super::computer::Computer;
use super::records::{cases, lines, qwen_project, text, write};

/// The adapter's verifier answers for the typed text, and says no to another one.
async fn verifies(computer: &Computer, name: &str, typed: Value) {
    let agent = computer.agents.get(name).expect("an agent");
    let paste = agent.submission_verifier(SubmissionContextType::Paste);
    assert!(paste.is_none(), "{name} looks for a paste");
    let verifier = agent.submission_verifier(SubmissionContextType::CommandInjection);
    let verifier = verifier.expect("a verifier");
    let mut other = typed.clone();
    other["text"] = json!("/never-typed");
    for (asked, expected) in [(typed, true), (other, false)] {
        let context: SubmissionContext = serde_json::from_value(asked).expect("a context");
        let said = verifier(context).await.expect("no error");
        assert_eq!(said, expected, "{name}");
    }
}

fn typed(text: &str, id: &str, cwd: &str, sent_at: i64) -> Value {
    json!({
        "type": "command-injection", "text": text, "agentSessionId": id, "cwd": cwd,
        "sentAt": sent_at, "mode": "submitted",
    })
}

/// 2026-01-01T00:00:00.000Z
const SENT_AT: i64 = 1_767_225_600_000;

// runs-here: the adapters read a temporary folder, and starting a program fails the test.
#[tokio::test]
async fn each_agent_that_keeps_what_was_typed_says_whether_a_command_arrived() {
    let computer = Computer::new();
    let home = computer.home();
    let cwd = text(&computer.beside_home("project"));

    let id = "00000000-0000-4000-8000-000000000001";
    // Codex looks for a rollout in the folders of the days around now, so the recorded one goes into today's.
    let today = kangentic_shared_domain::js::to_iso_string(jiff::Timestamp::now());
    let day = home.join(".codex").join("sessions");
    let day = day.join(&today[..4]).join(&today[5..7]).join(&today[8..10]);
    let rollout = day.join(format!("rollout-2026-01-01T00-00-00-{id}.jsonl"));
    let recorded = &cases("codex", "codex-command-submitted")[0];
    write(&rollout, recorded["input"][0].as_str().expect("a rollout"));
    verifies(&computer, "codex", typed("review it", id, &cwd, SENT_AT)).await;

    let id = "3f1c2b7e-1d2a-4c55-9a7e-0b5e1c9d8f00";
    let history = computer.beside_home("project");
    let history = history.join(format!(".aider.chat.history.{id}.md"));
    write(
        &history,
        "#### an older prompt  \n\nAnswered.\n\n#### /review  \n",
    );
    verifies(&computer, "aider", typed("/review", id, &cwd, SENT_AT)).await;

    let chat = home
        .join(".grok")
        .join("sessions/%2Fp/c-1/chat_history.jsonl");
    let said = json!({ "type": "user", "content": "<user_query>\nFix it\n</user_query>" });
    write(&chat, &lines(&[said]));
    verifies(&computer, "grok", typed("Fix it", "c-1", "/p", SENT_AT)).await;

    let id = "00000000-0000-4000-8000-000000000001";
    let recorded = &cases("qwen-code", "qwen-user-turn")[0];
    let line = recorded["input"][0].as_str().expect("a line");
    let chats = qwen_project(&computer, &cwd).join("chats");
    write(&chats.join(format!("{id}.jsonl")), &format!("{line}\n"));
    let asked = "Use a subagent to list the files here, then list them yourself.";
    // 2026-10-19T05:15:30.100Z, the time of the line.
    verifies(&computer, "qwen", typed(asked, id, &cwd, 1_792_386_930_100)).await;

    // Copilot lists the commands it was given, without their times.
    let listed = home.join(".copilot").join("command-history-state.json");
    write(&listed, r#"{"commandHistory":["/model gpt-5"]}"#);
    let command = typed(" /model gpt-5 ", id, &cwd, SENT_AT);
    verifies(&computer, "copilot", command).await;
}

// runs-here: the adapter reads a temporary folder.
#[tokio::test]
async fn opencode_finds_a_command_in_its_database() {
    let computer = Computer::new();
    let share = computer.home().join(".local").join("share");
    let file: PathBuf = share.join("opencode").join("opencode.db");
    std::fs::create_dir_all(file.parent().expect("a folder")).expect("a folder");
    let connection = rusqlite::Connection::open(&file).expect("a database");
    let recorded = &cases("opencode", "opencode-submitted-stored")[0]["input"];
    for statement in recorded[0].as_array().expect("statements") {
        let statement = statement.as_str().expect("a statement");
        connection.execute_batch(statement).expect("a statement");
    }
    drop(connection);
    let id = "ses_2349b5c91ffeKd6qajuUTR4clq";
    let typed_text = recorded[1].as_str().expect("a text");
    verifies(&computer, "opencode", typed(typed_text, id, "/repo", 2000)).await;
}

// runs-here: the adapter reads a temporary folder.
#[tokio::test]
async fn antigravity_counts_only_a_message_that_came_after_the_command() {
    let computer = Computer::new();
    let id = "7c8e9d10-1234-4abc-8def-0123456789ab";
    let brain = computer.home().join(".gemini").join("antigravity-cli");
    let logs = brain.join("brain").join(id).join(".system_generated");
    let file = logs.join("logs").join("transcript.jsonl");
    let recorded = &cases("antigravity", "agy-user-turn")[0];
    let line = recorded["input"][0].as_str().expect("a line");
    write(Path::new(&file), &format!("{line}\n"));
    // The time of the line.
    let asked = typed("Fix it \u{1F680}", id, "/repo", 1_798_106_400_000);
    verifies(&computer, "antigravity", asked.clone()).await;

    // A command without a time was sent now, so an older message is not it.
    let agent = computer.agents.get("antigravity").expect("an agent");
    let verifier = agent.submission_verifier(SubmissionContextType::CommandInjection);
    let verifier = verifier.expect("a verifier");
    let mut without_time = asked;
    without_time
        .as_object_mut()
        .expect("a context")
        .remove("sentAt");
    let context: SubmissionContext = serde_json::from_value(without_time).expect("a context");
    assert!(!verifier(context).await.expect("no error"));
}
