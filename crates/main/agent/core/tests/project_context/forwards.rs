//! What the commands say of a change reaches the app as the project's own call does.

use indexmap::IndexMap;
use kangentic_agent_commands::app::TaskChanges;
use kangentic_agent_core::project_context::ProjectContext;
use serde_json::{Value, json};

use super::bench::Log;
use super::rows::{column, task};
use super::world::World;

/// What the app was asked while `say` ran.
fn asked(say: impl FnOnce(&ProjectContext)) -> Vec<Value> {
    let log = Log::default();
    let app = World::new(&json!({}), log.clone()).app();
    let project = ProjectContext::of(app, "p1").unwrap().unwrap();
    log.take();
    say(&project);
    log.take()
}

#[test]
fn the_commands_changes_reach_the_windows_and_the_files() {
    let changed = task(&json!({ "id": "t1", "pr_url": "https://example.com/pull/4" }));
    let ordered = column(&json!({ "id": "c1", "name": "Lane" }));
    let order = ["t2".to_owned(), "t1".to_owned()];
    let colors = IndexMap::from([("bug".to_owned(), "#ff0000".to_owned())]);

    let linked = asked(|project| TaskChanges::pull_request_changed(project, &changed));
    assert_ne!(linked, Vec::<Value>::new());
    assert_eq!(
        linked,
        asked(|project| project.task_pr_link_changed(&changed))
    );

    let reordered = asked(|project| TaskChanges::reordered(project, &ordered, &order));
    assert_ne!(reordered, Vec::<Value>::new());
    assert_eq!(
        reordered,
        asked(|project| project.tasks_reordered(&ordered, &order))
    );

    let colored = asked(|project| TaskChanges::label_colors_changed(project, &colors));
    assert_ne!(colored, Vec::<Value>::new());
    assert_eq!(
        colored,
        asked(|project| project.label_colors_changed(&colors))
    );
}
