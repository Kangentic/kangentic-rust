//! Whether a workflow keeps a phone from moving a card, asked of the real workflows.

use std::rc::Rc;

use kangentic_quiet_sessions::play;
use kangentic_workflows::{PlanInput, PlannedTaskInput};

use crate::app::PhoneWorkflows as _;
use crate::desktop::DesktopWorkflows;
use crate::tests::workflow_app::Boards;

fn planned(key: &str, title: &str) -> PlannedTaskInput {
    PlannedTaskInput {
        key: Some(key.to_owned()),
        title: Some(title.to_owned()),
        ..PlannedTaskInput::default()
    }
}

/// A move to Done that is allowed is looked at for unsaved work first. One that is refused is not.
#[test]
fn a_running_workflow_refuses_a_phones_move_to_done_and_a_paused_one_allows_it() {
    play(async {
        let boards = Boards::new();
        let plan = PlanInput {
            title: Some("Export".to_owned()),
            tasks: Some(vec![
                planned("one", "Add the button"),
                planned("two", "Write the file"),
            ]),
            links: Some(Vec::new()),
            revision: None,
        };
        let made = boards.workflows.create_workflow_with_plan("a", None, &plan);
        let id = made.unwrap().id;
        boards
            .workflows
            .start_workflow("a", &id, &[])
            .await
            .unwrap();
        let task = boards.task("a", "Add the button");
        let done = boards.column_id("a", "Done");
        let workflows = DesktopWorkflows(Rc::clone(&boards.workflows));

        assert!(workflows.refuses_move("a", &task, &done).unwrap());

        boards.sql("a", "UPDATE workflows SET state = 'paused'");
        assert!(!workflows.refuses_move("a", &task, &done).unwrap());
    })
    .unwrap();
}
