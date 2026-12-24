//! Opens the task a notification or a toast is about.

use std::rc::Rc;

use futures_util::FutureExt;
use futures_util::future::LocalBoxFuture;
use kangentic_ui_helpers_board::page::Spawn;

/// The windows and stores that show a task.
pub trait TaskWindows {
    fn is_pop_out_window(&self) -> bool;
    /// Asks the main window to show the task.
    fn reveal_task(&self, project_id: &str, task_id: &str);
    fn request_hide_command_bar(&self);
    fn current_project_id(&self) -> Option<String>;
    fn set_detail_task_id(&self, task_id: &str);
    /// The task to open once its project's board is there.
    fn set_pending_open_task_id(&self, task_id: Option<&str>);
    /// Gives whether the project opened.
    fn open_project(&self, project_id: &str) -> LocalBoxFuture<'static, bool>;
}

/// Shows the task, in its own project. A window of its own hands it to the main window.
pub fn open_task_from_notification(
    windows: &Rc<dyn TaskWindows>,
    spawn: &dyn Spawn,
    project_id: &str,
    task_id: &str,
) {
    if windows.is_pop_out_window() {
        windows.reveal_task(project_id, task_id);
        return;
    }
    windows.request_hide_command_bar();
    if windows.current_project_id().as_deref() == Some(project_id) {
        windows.set_detail_task_id(task_id);
        return;
    }
    windows.set_pending_open_task_id(Some(task_id));
    let (windows, opening) = (Rc::clone(windows), windows.open_project(project_id));
    let forget_unless_opened = opening.map(move |is_open| {
        if !is_open {
            windows.set_pending_open_task_id(None);
        }
    });
    spawn.spawn(forget_unless_opened.boxed_local());
}
