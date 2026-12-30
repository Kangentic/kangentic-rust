//! What ends with a task's session, over the app's own deletion.

use serde_json::json;

use super::cleanup_world::{Cleanup, run, task};
use crate::app::ProjectContext;
use crate::task_parts::TaskEnds;

// runs-here: the only process is git, in a temp folder. The terminals are made up.
#[test]
fn all_that_runs_for_a_task_ends_with_its_session() {
    run(async {
        let world = Cleanup::new();
        let project = ProjectContext {
            project_id: None,
            project_path: Some("a project".to_owned()),
        };
        let task = task(&json!({ "id": "t-1", "worktree_path": "its worktree" }));
        TaskEnds::end_session(&world.deletion(), &project, &task)
            .await
            .unwrap();
        assert_eq!(
            world.take_asked(),
            [
                "remove by task t-1, shell panes kept: false",
                "end design agent None t-1",
                "close hidden browsers t-1",
                "stop script t-1",
                "reap task_cleanup t-1 in Some(\"its worktree\") of Some(\"a project\"), folder there: false",
            ]
        );
    });
}
