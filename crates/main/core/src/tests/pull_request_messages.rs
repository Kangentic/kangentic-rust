//! The messages about a task's pull request, and what a person sends to its agent. What is expected is what the handlers of
//! `sessions.ts` do for a task that no agent works on. The project's remote is a folder, which no platform answers for.

use kangentic_artifact_viewer::bridge::messages::board_config;
use kangentic_shared_types::{
    BoardPromptSendResultOutcome, ChangesCommentResultOutcome, PRLinkStatus,
    PrChecksSendResultOutcome,
};

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::*;

const HELD: &str =
    "SELECT message FROM session_messages_sent WHERE status = 'held' ORDER BY rowid DESC";

async fn write(desktop: &Desktop, sql: &'static str) {
    let write = move |desk: &Desk| {
        assert_eq!(desk.project(None)?.database().execute(sql, []).unwrap(), 1);
        Ok(())
    };
    desktop.desk.ask(write).await.unwrap();
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_pull_request_is_looked_for_and_the_head_is_written_down() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    let task = desktop.create("work", "To Do").await;
    let asked = json!({ "taskId": task.id, "projectId": null });
    let found = desktop
        .send::<task_messages::ResolvePr>(asked.clone())
        .await
        .unwrap();
    assert_eq!(
        (found.linked, found.reason),
        (false, PRLinkStatus::NoAnchor)
    );
    assert_eq!(found.task.map(|task| task.id), Some(task.id.clone()));

    fill_repository(folder);
    desktop.give_worktree(&task, folder).await;
    let found = desktop
        .send::<task_messages::ResolvePr>(asked.clone())
        .await
        .unwrap();
    assert!(!found.linked, "{found:?}");
    let head = cell(&desktop, "SELECT head_sha FROM tasks").await;
    assert_eq!(head, Some(git(folder, &["rev-parse", "work"])));
    assert_eq!(cell(&desktop, "SELECT pr_url FROM tasks").await, None);

    let checks = desktop
        .send::<task_messages::ListPrChecks>(asked)
        .await
        .unwrap();
    assert_eq!(checks, None, "it has no pull request");
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_pull_request_that_conflicts_is_told_to_the_next_agent() {
    let desktop = start();
    let project = desktop.project_path().await;
    fill_repository(Path::new(&project));
    let task = desktop.create("work", "To Do").await;
    let asked = json!({ "taskId": task.id, "projectId": null });
    let refused = desktop
        .send::<task_messages::SendPrChecks>(asked.clone())
        .await
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("This task has no pull request"),
        "{refused}"
    );

    write(&desktop, "UPDATE tasks SET pr_number = 7").await;
    let refused = desktop
        .send::<task_messages::SendPrChecks>(asked.clone())
        .await
        .unwrap_err();
    let expected = "Nothing on this pull request needs fixing";
    assert!(refused.to_string().contains(expected), "{refused}");

    let conflicts = "UPDATE tasks SET pr_merge_readiness = 'conflicting', base_branch = 'main'";
    write(&desktop, conflicts).await;
    let sent = desktop
        .send::<task_messages::SendPrChecks>(asked)
        .await
        .unwrap();
    assert_eq!(sent.outcome, PrChecksSendResultOutcome::Held);
    assert_eq!(sent.count, kangentic_shared_types::Number::from(1_u32));
    let expected =
        "PR #7 conflicts with main. Merge main into this branch and resolve the conflicts.";
    assert_eq!(cell(&desktop, HELD).await.as_deref(), Some(expected));
}

#[tokio::test]
async fn a_comment_on_lines_waits_for_the_next_agent() {
    let desktop = start();
    let task = desktop.create("work", "To Do").await;
    let comment = |text: &str| {
        let input = json!({ "file": "a.txt", "lines": "1-2", "view": "working", "diff": "+one <b>", "comment": text });
        json!({ "taskId": task.id, "input": input, "projectId": null })
    };
    let empty = desktop
        .send::<task_messages::SendChangesComment>(comment(" "))
        .await;
    let refused = empty.unwrap_err().to_string();
    assert!(refused.contains("Write a message first"), "{refused}");

    let sent = desktop
        .send::<task_messages::SendChangesComment>(comment(" Why? "))
        .await;
    assert_eq!(sent.unwrap().outcome, ChangesCommentResultOutcome::Held);
    let held = cell(&desktop, HELD).await.unwrap();
    assert!(held.starts_with("Why?\n\n<changes_context>\n"), "{held}");
    let picked = "  <picked_lines file=\"a.txt\" lines=\"1-2\">\n+one &lt;b&gt;\n  </picked_lines>";
    assert!(held.contains(picked), "{held}");

    desktop.move_to(&task, "Done", None).await;
    let refused = desktop
        .send::<task_messages::SendChangesComment>(comment("Why?"))
        .await
        .unwrap_err();
    assert!(
        refused
            .to_string()
            .contains("is in Done, where no agent runs"),
        "{refused}"
    );
}

#[tokio::test]
async fn a_saved_prompt_waits_with_its_variables_for_the_next_agent() {
    let desktop = start();
    let path = desktop.project_path().await;
    let task = desktop.create("work", "To Do").await;
    let prompt = json!({ "id": "p", "name": "Say it", "body": "Look at {{title}}.\r\nThen say it.", "icon": "code" });
    let change = json!({ "kind": "create", "prompt": prompt, "scope": "team" });
    let asked = json!({ "projectPath": path, "change": change });
    desktop
        .send::<board_config::ApplyPromptChange>(asked)
        .await
        .unwrap();
    let saved = desktop
        .send::<board_config::GetPrompts>(json!({ "projectPath": path }))
        .await
        .unwrap();
    let saved = serde_json::to_value(saved).unwrap()["team"][0]["id"].clone();
    let send = |prompt_id: Value, task_id: &str| {
        let asked = json!({ "taskId": task_id, "promptId": prompt_id, "projectId": null });
        desktop.send::<task_messages::SendBoardPrompt>(asked)
    };

    let refused = send(json!("gone"), &task.id).await.unwrap_err();
    let expected = "That prompt is no longer saved in this project.";
    assert_eq!(refused.message, expected);
    let refused = send(saved.clone(), "nobody").await.unwrap_err();
    assert_eq!(refused.message, "Task not found");

    let sent = send(saved.clone(), &task.id).await.unwrap();
    assert_eq!(sent.outcome, BoardPromptSendResultOutcome::Held);
    let held = cell(&desktop, HELD).await;
    assert_eq!(held.as_deref(), Some("Look at {{title}}.\nThen say it."));
    let template = "SELECT CAST(template AS TEXT) FROM session_messages_sent WHERE status = 'held'";
    assert_eq!(cell(&desktop, template).await.as_deref(), Some("1"));

    let done = desktop.create("over", "To Do").await;
    desktop.move_to(&done, "Done", None).await;
    let refused = send(saved, &done.id).await.unwrap_err().message;
    let expected = "is in Done, where no agent runs, so nothing is held for it.";
    assert!(refused.contains(expected), "{refused}");
}
