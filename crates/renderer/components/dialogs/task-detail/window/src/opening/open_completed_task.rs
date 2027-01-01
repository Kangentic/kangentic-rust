//! Opens a finished task on one of its tabs: `open-completed-task.ts`.

use kangentic_ui_stores::sessions::DetailOptions;
use kangentic_ui_stores_board::sessions::{CompletedTab, CompletedViewRequest};

use crate::app::TaskDetailApp;

pub fn open_completed_task(app: &TaskDetailApp, task_id: &str, tab: CompletedTab) {
    let request = CompletedViewRequest {
        task_id: task_id.to_owned(),
        tab,
        conversation_tab: None,
    };
    app.replica
        .set(|state| state.request_completed_view(request));
    app.replica
        .set_detail_task_id(Some(task_id), DetailOptions::default());
}
