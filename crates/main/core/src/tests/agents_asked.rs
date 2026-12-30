//! What the tools of an agent do for the agents of other tasks, in a core where none runs: what one is told waits for the
//! task's next agent, and what cannot be done is said.

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::tool_server_asked::Agent;
use super::*;

const HELD_MESSAGE: &str = "SELECT message FROM session_messages_sent WHERE status = 'held'";

impl Desktop {
    /// Gives the task the row of an agent that is paused and can go on.
    async fn give_paused_agent(&self, task: &Task) {
        let row = format!(
            "INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, status, started_at) \
             VALUES ('paused', '{}', 'claude_agent', 'conversation', 'claude', '/work', 'suspended', \
             '2026-01-01T00:00:00.000Z')",
            task.id
        );
        self.sql(row).await;
    }
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_message_sent_with_a_move_waits_for_the_next_agent_of_the_task() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("The lid", "To Do").await;
    let message = "  Look at the lid again \n";
    let asked = json!({ "taskId": task.id, "column": "Planning", "message": message });
    agent.does("kangentic_move_task", asked).await;

    let sql = "SELECT task_id || ' ' || status || ' ' || message FROM session_messages_sent";
    let expected = format!("{} held Look at the lid again", task.id);
    // The tool answers before the task has moved, and the message is kept once it has.
    let kept = async {
        loop {
            if let Some(kept) = cell(&desktop, sql).await {
                return kept;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let kept = tokio::time::timeout(Duration::from_secs(30), kept).await;
    assert_eq!(kept.expect("the message is lost"), expected);
    assert_eq!(desktop.titles("Planning").await, ["The lid"]);
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_paused_agent_hears_of_an_edit_when_it_starts_again() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("The lid", "Planning").await;
    let listed = async || {
        let asked = json!({ "column": "Planning" });
        agent.does("kangentic_list_tasks", asked).await
    };
    let before = listed().await;
    assert!(before.contains("[Planning, no agent]"), "{before}");
    desktop.give_paused_agent(&task).await;
    let paused = listed().await;
    assert!(paused.contains("[Planning, agent paused]"), "{paused}");

    let edit = json!({ "taskId": task.id, "appendDescription": "And the hinge" });
    let told = agent.does("kangentic_update_task", edit).await;
    let words = "a note about this change is held for that agent's next start";
    assert!(told.contains(words), "{told}");
    let note = cell(&desktop, HELD_MESSAGE).await.unwrap();
    assert!(note.contains("description was changed"), "{note}");
    assert!(note.contains("And the hinge"), "{note}");
}

/// The task names a session that nobody runs. The settings go to a running agent, and the look for it finds that out.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn changed_settings_of_a_task_let_go_of_a_session_that_is_gone() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("The lid", "Planning").await;
    desktop.give_paused_agent(&task).await;
    let names_it = format!(
        "UPDATE tasks SET session_id = 'paused' WHERE id = '{}'",
        task.id
    );
    desktop.sql(names_it).await;
    let session = "SELECT session_id FROM tasks";
    assert_eq!(cell(&desktop, session).await.as_deref(), Some("paused"));

    let edit = json!({ "taskId": task.id, "runMode": "agent_override" });
    agent.does("kangentic_update_task", edit).await;
    let is_let_go = async {
        while cell(&desktop, session).await.is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(30), is_let_go).await;
    assert!(
        waited.is_ok(),
        "the task still names a session that is gone"
    );
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn the_report_of_a_task_has_its_changed_files_once_the_index_answers() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("The lid", "To Do").await;
    let checkout = desktop.give_worktree(&task, folder).await;
    std::fs::write(checkout.join("lid.txt"), "round\n").unwrap();
    git(&checkout, &["add", "lid.txt"]);
    git(&checkout, &["commit", "-q", "-m", "a lid"]);

    // The index is made after the start, and there is no count before it answers.
    let reported = async {
        loop {
            let asked = json!({ "taskId": task.id });
            let text = agent.does("kangentic_get_task_report", asked).await;
            let report: Value = serde_json::from_str(&text).unwrap();
            if report["commitCount"].is_number() {
                break report;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    };
    let waited = tokio::time::timeout(Duration::from_secs(60), reported).await;
    assert!(waited.is_ok(), "the index never answers");
    let report = waited.unwrap();
    assert_eq!(report["taskId"], json!(task.id));
    // Only a commit on the default branch counts, and this one is on the branch of the task.
    assert_eq!(report["commitCount"], json!(0));
    assert_eq!(report["changesError"], Value::Null);
    assert_eq!(report["changes"]["fileCount"], json!(1));
    assert_eq!(report["changes"]["files"][0]["path"], json!("lid.txt"));
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_automation_that_needs_an_agent_says_that_none_runs() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("The lid", "Planning").await;
    let row =
        json!({ "name": "Say it", "type": "send_message", "on": "enter", "message": "Go on" });
    let rows = json!({ "column": "Planning", "automations": [row] });
    agent.does("kangentic_set_automations", rows).await;

    let asked = json!({ "column": "Planning", "automation": "Say it", "task": task.id });
    let params = json!({ "name": "kangentic_run_automation", "arguments": asked });
    let answer = agent.asks("tools/call", params).await;
    assert_eq!(answer["isError"], json!(true), "{answer}");
    let text = answer["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("The core runs no agents yet"), "{text}");
}

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_new_task_whose_branch_cannot_be_checked_out_tells_the_window_why() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    // One file in the project's folder is changed and not committed, so no other branch may come there.
    fill_repository(folder);
    git(folder, &["branch", "release"]);
    git(folder, &["push", "-q", "origin", "release"]);
    let agent = Agent::of(&desktop).await;
    let asked = json!({
        "title": "The lid", "description": "", "column": "Planning", "baseBranch": "release",
        "useWorktree": false,
    });
    let makes = async {
        agent.does("kangentic_create_task", asked).await;
    };
    let is_blocked = |push: &SentPush| push.read::<task_messages::OnSpawnBlocked>().is_some();
    let heard = desktop.heard(makes, is_blocked).await;

    let told: task_messages::OnSpawnBlocked = heard.last().unwrap().read().unwrap();
    assert_eq!(told.task_title, "The lid");
    assert_eq!(told.project_id, Some(desktop.project_id().await));
    let words = "Branch checkout failed: Cannot switch to branch 'release': you have uncommitted \
                 changes.";
    assert!(told.message.starts_with(words), "{}", told.message);
    assert_eq!(
        git(folder, &["branch", "--show-current"]),
        "main",
        "the project's folder stays where it was"
    );
}
