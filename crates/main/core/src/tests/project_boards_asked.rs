//! The messages about a project's boards, asked of the running core over a real database and a real file.

use kangentic_window_api::messages::project_boards::{
    Create, Delete, List, OnChanged, Rename, Reorder,
};
use kangentic_window_api::messages::{board_config, workflows};

use super::*;

impl Desktop {
    async fn open_project(&self) -> String {
        let current = self.send::<project_messages::GetCurrent>(json!({})).await;
        current.unwrap().unwrap().id
    }

    /// Each board of the open project, in order, with the number of its tasks.
    async fn boards(&self) -> Value {
        let (project, listed) = (
            self.open_project().await,
            self.send::<List>(json!({})).await.unwrap(),
        );
        let boards = listed[&project].boards.iter();
        boards
            .map(|board| json!([board.name, board.task_count]))
            .collect()
    }
}

#[tokio::test]
async fn a_board_is_made_copied_renamed_and_put_first_from_the_sidebar() {
    let desktop = start();
    let project = desktop.open_project().await;
    desktop.create("Stays", "Planning").await;
    assert_eq!(desktop.boards().await, json!([[null, 1]]));
    let home = desktop.send::<List>(json!({})).await.unwrap()[&project].boards[0]
        .id
        .clone();

    let create = |input: Value| {
        let asked = json!({ "projectId": project, "input": input });
        desktop.send::<Create>(asked)
    };
    let made = create(json!({ "name": "Bugfix", "sourceBoardId": "" })).await;
    let made = made.unwrap();
    assert!(made.named_first_board);
    assert_eq!(made.not_saved_reason, None);
    let copied = create(json!({ "name": "Copy", "sourceBoardId": home })).await;
    let copied = copied.unwrap();
    let refused = create(json!({ "name": "bugfix" })).await.unwrap_err();
    assert_eq!(
        (&*refused.name, &*refused.message),
        ("RefusalError", "A board named \"Bugfix\" already exists.")
    );

    let asked = json!({ "projectId": project, "boardId": made.board.id, "name": "Bugs" });
    let renamed = desktop.send::<Rename>(asked).await.unwrap();
    assert_eq!(renamed.board.name.as_deref(), Some("Bugs"));
    let order = json!([copied.board.id, home, made.board.id]);
    let asked = json!({ "projectId": project, "boardIds": order });
    let reordered = desktop.send::<Reorder>(asked).await.unwrap();
    assert_eq!(reordered.not_saved_reason, None);
    let all = json!([["Copy", 0], ["Default", 1], ["Bugs", 0]]);
    assert_eq!(desktop.boards().await, all);

    // The team gets them too.
    let file = desktop.team_file().await;
    let team: Value = serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap();
    assert_eq!(team["board"]["name"], "Default");
    assert_eq!(team["boards"][0]["name"], "Copy");
    assert_eq!(team["boards"][1]["name"], "Bugs");
}

/// With the app's own delete of a task and its own workflows. What an agent does to it is played in the container.
#[tokio::test]
async fn a_board_goes_with_its_tasks_unless_a_workflow_or_a_task_keeps_it() {
    let desktop = start();
    let project = desktop.open_project().await;
    desktop.create("Stays", "Planning").await;
    let home = desktop.send::<List>(json!({})).await.unwrap()[&project].boards[0]
        .id
        .clone();
    let asked = json!({ "projectId": project, "input": { "name": "Bugs", "sourceBoardId": home } });
    let board = desktop.send::<Create>(asked).await.unwrap().board.id;
    let columns = desktop.columns().await.into_iter();
    let mut columns = columns.filter(|column| column.board_id == board);
    let column = columns.find(|column| column.name == "Planning").unwrap().id;
    let create = async |title: &str| {
        let input = json!({ "title": title, "description": "", "swimlane_id": column });
        let asked = json!({ "input": input, "projectId": project });
        let made = desktop.send::<task_messages::Create>(asked).await;
        made.unwrap()
    };
    let tasks = [create("First").await, create("Second").await];
    let delete = async || {
        let asked = json!({ "projectId": project, "boardId": board });
        json!(desktop.send::<Delete>(asked).await.unwrap())
    };
    let kept = |block: Value, count: u8| json!({ "deleted": false, "block": block, "deletedTaskCount": count });

    // A plan that only names the board, and then a card in a workflow.
    let asked = json!({ "projectId": project, "sourceTaskId": null });
    let workflow = desktop.send::<workflows::Create>(asked).await.unwrap().id;
    let input = json!({ "title": "Planned", "boardId": board });
    let asked = json!({ "projectId": project, "workflowId": workflow, "input": input });
    desktop.send::<workflows::AddTask>(asked).await.unwrap();
    let in_workflow = kept(
        json!({ "kind": "workflows", "titles": ["Untitled workflow"] }),
        0,
    );
    assert_eq!(delete().await, in_workflow);
    let first = &tasks[0];
    let state = async |state: &str| {
        let sql = format!(
            "UPDATE workflows SET state = '{state}', draft_json = NULL;
             UPDATE tasks SET workflow_id = '{workflow}' WHERE id = '{}'",
            first.id
        );
        desktop.sql(sql).await;
    };
    state("paused").await;
    assert_eq!(delete().await, in_workflow);
    // Nobody knows whether a workflow that cannot be read has ended.
    desktop
        .sql("ALTER TABLE workflows RENAME TO elsewhere")
        .await;
    let asked = json!({ "projectId": project, "boardId": board });
    let unread = desktop.send::<Delete>(asked).await.unwrap_err();
    assert!(unread.message.contains("no such table"), "{unread:?}");
    desktop
        .sql("ALTER TABLE elsewhere RENAME TO workflows")
        .await;
    let boards = desktop.boards().await;
    assert_eq!(boards, json!([["Default", 1], ["Bugs", 2]]));
    state("done").await;

    let sql = format!(
        "CREATE TRIGGER keeps BEFORE DELETE ON tasks WHEN OLD.id = '{}' BEGIN SELECT RAISE(ABORT, 'in use'); END",
        first.id
    );
    desktop.sql(sql).await;
    let failed =
        json!({ "kind": "task-failed", "displayId": first.display_id, "reason": "in use" });
    assert_eq!(delete().await, kept(failed, 1));
    let boards = desktop.boards().await;
    assert_eq!(boards, json!([["Default", 1], ["Bugs", 1]]));

    desktop.sql("DROP TRIGGER keeps").await;
    // One goes to the other board while the two before it are deleted. It is not this board's any more.
    for title in ["Third", "Moved"] {
        create(title).await;
    }
    let moves = format!(
        "CREATE TRIGGER moves AFTER DELETE ON tasks BEGIN UPDATE tasks SET position = 1, swimlane_id =
         (SELECT id FROM swimlanes WHERE name = 'Planning' AND board_id <> '{board}') WHERE title = 'Moved'; END"
    );
    desktop.sql(moves).await;
    let told = async {
        let gone = json!({ "deleted": true, "notSavedReason": null });
        assert_eq!(delete().await, gone);
    };
    let is_told = |push: &SentPush| {
        let changed = push.read::<OnChanged>();
        changed.is_some_and(|changed| changed.boards[&project].boards.len() == 1)
    };
    desktop.heard(told, is_told).await;
    assert_eq!(desktop.boards().await, json!([["Default", 2]]));
    let mut left = desktop.titles("Planning").await;
    left.sort();
    assert_eq!(left, ["Moved", "Stays"]);
}

/// A new task, and a colleague's board that came with a pull. Nobody asks for the list again.
#[tokio::test]
async fn the_sidebar_hears_of_a_new_task_and_of_a_board_that_came_with_the_file() {
    let desktop = start();
    let project = desktop.open_project().await;
    desktop.boards().await;
    let count_of = |push: &SentPush| {
        let changed = push.read::<OnChanged>()?;
        let boards = &changed.boards[&project].boards;
        Some((boards.len(), boards[0].task_count.get()))
    };
    let creates = async {
        desktop.create("New", "Planning").await;
    };
    let is_told = |push: &SentPush| count_of(push) == Some((1, 1.0));
    desktop.heard(creates, is_told).await;

    let file = desktop.team_file().await;
    let mut team: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    team["version"] = json!(7);
    team["boards"] = json!([{ "id": "bugs", "name": "Bugfix", "columns": [
        { "id": "bugs-todo", "name": "To Do", "role": "todo" }, { "id": "bugs-done", "name": "Done", "role": "done" },
    ] }]);
    std::fs::write(&file, team.to_string()).unwrap();
    let applies = async {
        let asked = json!({ "projectId": project });
        let applied = desktop.send::<board_config::Apply>(asked).await;
        assert!(applied.unwrap().is_empty());
    };
    let is_told = |push: &SentPush| count_of(push) == Some((2, 1.0));
    desktop.heard(applies, is_told).await;
}
