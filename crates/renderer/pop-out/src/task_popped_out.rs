use kangentic_shared_domain::pop_out::task_detail_pop_out_key;

use super::app::{AppStores, use_pop_out_app};
use kangentic_ui_stores_board::screen::use_picked;

/// Whether a window of its own shows the task. A window's
/// [`is_task_popped_out`](kangentic_ui_stores_board::sessions::SessionWindow::is_task_popped_out) is this.
#[must_use]
pub fn is_task_popped_out(stores: &dyn AppStores, project_id: &str, task_id: &str) -> bool {
    stores
        .open_pop_outs()
        .contains(&task_detail_pop_out_key(project_id, task_id))
}

/// [`is_task_popped_out`], for a component. It is false without a project.
#[must_use]
pub fn use_task_popped_out(project_id: Option<&str>, task_id: &str) -> bool {
    let app = use_pop_out_app();
    let of = (project_id.map(str::to_owned), task_id.to_owned());
    use_picked(of, move |(project_id, task_id)| {
        let project_id = project_id.as_deref();
        project_id.is_some_and(|project_id| is_task_popped_out(&*app.stores, project_id, task_id))
    })
}
