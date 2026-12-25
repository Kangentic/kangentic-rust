//! The workflow a canvas shows and the tasks of the board, for what is drawn deep inside it.

use std::collections::HashMap;

use dioxus::prelude::*;
use kangentic_shared_types::{Task, WorkflowDetail};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::{BOARD, use_picked};

#[derive(Clone, Copy)]
struct WorkflowDetailContext(Memo<Shared<WorkflowDetail>>);

/// Gives the workflow to everything inside this component.
pub fn use_workflow_detail_provider(detail: &Shared<WorkflowDetail>) {
    let detail = detail.clone();
    let detail = use_memo(use_reactive!(|detail| detail));
    use_context_provider(|| WorkflowDetailContext(detail));
}

/// The workflow of the canvas around this component. Reading it draws the component again when it changes.
pub fn use_workflow_detail() -> Option<Memo<Shared<WorkflowDetail>>> {
    use_hook(|| try_consume_context::<WorkflowDetailContext>().map(|context| context.0))
}

/// The tasks of the board by their id. When an id is there twice, the last one counts.
type TasksById = Shared<HashMap<String, Shared<Task>>>;

#[derive(Clone, Copy)]
struct BoardTasksContext(Memo<TasksById>);

/// Gives the tasks of the board to every card inside this component, so no card searches the whole list.
pub fn use_board_tasks_provider() {
    let tasks = use_memo(|| BOARD.read().tasks.clone());
    let by_id = use_memo(move || {
        let tasks = tasks.read();
        let by_id = tasks.iter().map(|task| (task.id.clone(), task.clone()));
        Shared::new(by_id.collect())
    });
    use_context_provider(|| BoardTasksContext(by_id));
}

/// The task as the board has it now.
pub fn use_board_task(task_id: Option<String>) -> Option<Shared<Task>> {
    let context = use_hook(try_consume_context::<BoardTasksContext>);
    use_picked(task_id, move |task_id| {
        context?.0.read().get(task_id.as_ref()?).cloned()
    })
}
