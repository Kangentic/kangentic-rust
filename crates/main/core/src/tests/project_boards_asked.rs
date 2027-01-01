//! The messages about a project's boards, asked of the running core over a real database and a real file.

use kangentic_window_api::messages::board_config;
use kangentic_window_api::messages::project_boards::{Create, List, OnChanged, Rename, Reorder};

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
