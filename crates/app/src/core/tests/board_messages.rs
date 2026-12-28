//! The messages about columns, the backlog, the imports and the settings of a task, asked by a window. What they
//! changed is read back from the database and the disk. What is expected is what the handlers of `board.ts`,
//! `backlog.ts` and `task-runtime-override.ts` do.

use kangentic_shared_types::TaskSetRuntimeOverrideResult;

use super::git_messages::{fill_repository, git};
use super::original::until_written;
use super::*;

/// The text in one place of the open project's database.
pub async fn cell(desktop: &Desktop, sql: &'static str) -> Option<String> {
    let read = move |desk: &Desk| {
        let project = desk.project(None)?;
        let mut found = project.database().prepare(sql).unwrap();
        let mut rows = found.query([]).unwrap();
        let first = rows.next().unwrap();
        Ok(first.and_then(|row| row.get::<_, Option<String>>(0).unwrap()))
    };
    desktop.desk.ask(read).await.unwrap()
}

// runs-here: the only process is git, in a temp folder
#[tokio::test]
async fn a_task_that_goes_to_the_backlog_leaves_no_worktree_and_no_branch() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    let task = desktop.create("work", "To Do").await;
    let checkout = desktop.give_worktree(&task, folder).await;
    assert!(checkout.is_dir());

    desktop
        .with_window(async |window| {
            let input = json!({ "taskId": task.id });
            let demote: messages::backlog::Demote =
                message(json!({ "input": input, "projectId": null }));
            assert_eq!(window.request(&demote).await.unwrap().title, "work");
            let items = window.request(&messages::backlog::List {}).await.unwrap();
            assert_eq!(items.len(), 1);

            // Asked again it is gone, in the original's words.
            let again = window.request(&demote).await.unwrap_err();
            let expected = format!("Task {} not found", task.id);
            assert!(again.to_string().contains(&expected), "{again}");
        })
        .await;
    assert!(!checkout.exists());
    assert_eq!(
        git(folder, &["branch", "--format=%(refname:short)"]),
        "main"
    );
    assert_eq!(cell(&desktop, "SELECT id FROM tasks").await, None);
    let kept = cell(&desktop, "SELECT title FROM backlog_tasks").await;
    assert_eq!(kept.as_deref(), Some("work"));
}

#[tokio::test]
async fn an_item_that_goes_to_the_board_of_a_project_without_git_gets_no_worktree() {
    let desktop = start();
    let input = json!({ "title": "later", "description": "" });
    let item = desktop
        .send::<messages::backlog::Create>(json!({ "input": input }))
        .await
        .unwrap();
    let column = desktop.column("Planning").await;
    let input = json!({ "backlogTaskIds": [item.id], "targetSwimlaneId": column });
    desktop
        .send::<messages::backlog::Promote>(json!({ "input": input }))
        .await
        .unwrap();
    assert_eq!(desktop.titles("Planning").await, ["later"]);
    assert_eq!(cell(&desktop, "SELECT id FROM backlog_tasks").await, None);
    assert_eq!(
        cell(&desktop, "SELECT worktree_path FROM tasks").await,
        None
    );
    assert_eq!(cell(&desktop, "SELECT session_id FROM tasks").await, None);
    assert_eq!(cell(&desktop, "SELECT id FROM sessions").await, None);
}

#[tokio::test]
async fn a_source_of_imports_is_kept_in_the_projects_folder() {
    let desktop = start();
    let input = json!({ "source": "github_issues", "url": "https://github.com/dev/example" });
    let added = desktop
        .send::<messages::backlog::ImportSourcesAdd>(json!({ "input": input }))
        .await
        .unwrap();
    assert_eq!(added.repository, "dev/example");
    let listed = desktop
        .send::<messages::backlog::ImportSourcesList>(json!({}))
        .await;
    assert_eq!(listed.unwrap(), std::slice::from_ref(&added));
    let config = Path::new(&desktop.project_path().await)
        .join(".kangentic")
        .join("config.json");
    until_written(&config, "dev/example").await;

    let input = json!({ "id": added.id, "taskLabel": "bug" });
    let updated = desktop
        .send::<messages::backlog::ImportSourcesUpdate>(json!({ "input": input }))
        .await;
    assert_eq!(updated.unwrap().task_label.as_deref(), Some("bug"));
    let remove = json!({ "id": added.id });
    desktop
        .send::<messages::backlog::ImportSourcesRemove>(remove)
        .await
        .unwrap();
    let gone = desktop
        .send::<messages::backlog::ImportSourcesUpdate>(json!({ "input": input }))
        .await;
    assert_eq!(gone.unwrap_err().message, "That source is no longer saved.");
}

#[tokio::test]
async fn a_task_keeps_the_model_that_was_picked_for_it() {
    let desktop = start();
    let task = desktop.create("work", "To Do").await;
    let picks = async |fields: Value| {
        let asked = json!({ "input": fields, "projectId": null });
        desktop
            .send::<task_messages::SetRuntimeOverride>(asked)
            .await
            .unwrap()
    };
    let done = picks(json!({ "taskId": task.id, "model": "opus", "effort": "high" })).await;
    let saved = json!({ "ok": true, "mode": "persisted" });
    assert_eq!(serde_json::to_value(done).unwrap(), saved);
    // What is not named stays.
    picks(json!({ "taskId": task.id, "effort": null })).await;
    let model = cell(&desktop, "SELECT model_override FROM tasks").await;
    assert_eq!(model.as_deref(), Some("opus"));
    assert_eq!(
        cell(&desktop, "SELECT effort_override FROM tasks").await,
        None
    );

    let refused: TaskSetRuntimeOverrideResult =
        picks(json!({ "taskId": "nobody", "model": "opus" })).await;
    let expected = json!({ "ok": false, "reason": "task not found" });
    assert_eq!(serde_json::to_value(refused).unwrap(), expected);
}
