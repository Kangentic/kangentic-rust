//! What a tool waits for before it writes to two boards, and which issue it means when it names only a number.

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::tool_server_asked::Agent;
use super::*;

/// The move writes to two boards, so it goes after what a window asked of their files before.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_move_to_another_project_waits_for_the_board_files() {
    let desktop = start();
    let agent = Agent::of(&desktop).await;
    let other = Path::new(&desktop.project_path().await).with_file_name("other");
    std::fs::create_dir_all(&other).unwrap();
    fill_repository(&other);
    let asked = json!({ "path": other.display().to_string(), "name": "Other" });
    agent.does("kangentic_register_project", asked).await;
    let task = desktop.create("Goes over", "To Do").await;

    let release = desktop.hold_board_files(|_| {}).await;
    let asked = json!({ "taskId": task.id, "targetProject": "Other" });
    let mut moves = std::pin::pin!(agent.does("kangentic_move_task_to_project", asked));
    let waits = tokio::time::timeout(Duration::from_millis(300), &mut moves).await;
    assert!(
        waits.is_err(),
        "a window's work with the files is not done: {waits:?}"
    );
    drop(release);
    moves.await;
    assert!(desktop.titles("To Do").await.is_empty());
}

/// A number alone is an issue of the repository that the project comes from.
// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn an_issue_named_by_its_number_is_one_of_the_projects_repository() {
    let desktop = start();
    let project = desktop.project_path().await;
    let project = Path::new(&project);
    fill_repository(project);
    // Nothing goes there: linking only reads the address.
    let origin = "https://github.com/acme/app.git";
    git(project, &["remote", "set-url", "origin", origin]);
    let agent = Agent::of(&desktop).await;
    let task = desktop.create("Has an issue", "To Do").await;
    let asked = json!({ "taskId": task.id, "issue": "#12" });
    agent.does("kangentic_link_issue", asked).await;
    let linked = cell(&desktop, "SELECT url FROM task_issue_links").await;
    let expected = "https://github.com/acme/app/issues/12";
    assert_eq!(linked.as_deref(), Some(expected));
}
