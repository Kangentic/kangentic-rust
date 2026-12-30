//! A backlog item that was imported from a pull request, made a task by an agent: the app's own platforms, database
//! and git look at it. What is expected is what `linkPromotedPullRequest` of 0.74.0 writes.

use super::board_messages::cell;
use super::git_messages::{fill_repository, git};
use super::tool_server_asked::Agent;
use super::*;

// runs-here: it listens on 127.0.0.1 alone, and the only process is git, in a temp folder
#[tokio::test]
async fn a_promoted_pull_request_of_the_repository_keeps_its_link() {
    let desktop = start();
    let project = desktop.project_path().await;
    let folder = Path::new(&project);
    fill_repository(folder);
    // Only git's own settings are read for the address, and nothing is fetched from it.
    let remote = "https://github.com/acme/app.git";
    git(folder, &["remote", "set-url", "origin", remote]);
    let agent = Agent::of(&desktop).await;

    let item = json!({ "title": "Review it", "description": "", "column": "Backlog" });
    agent.does("kangentic_create_task", item).await;
    let imported = "UPDATE backlog_tasks SET external_url = 'https://github.com/acme/app/pull/7'";
    desktop.sql(imported).await;
    let id = cell(&desktop, "SELECT id FROM backlog_tasks")
        .await
        .unwrap();
    let asked = json!({ "itemIds": [id] });
    agent.does("kangentic_promote_backlog", asked).await;

    // The tool answers before the platform has looked at the address.
    let sql = "SELECT pr_url || ' ' || pr_number FROM tasks";
    let linked = async {
        loop {
            if let Some(linked) = cell(&desktop, sql).await {
                return linked;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    let linked = tokio::time::timeout(Duration::from_secs(30), linked).await;
    assert_eq!(
        linked.expect("the task never gets its link"),
        "https://github.com/acme/app/pull/7 7"
    );
}
