//! The switch in a task's menu that pauses its column's automations.

use std::rc::Rc;

use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::Task;
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant};
use kangentic_ui_utils_board::page::Spawn;

use crate::open::{IpcErrorTexts, OpeningToast, OpeningToasts};
use crate::open_task_from_notification::{TaskWindows, open_task_from_notification};

/// A task in a workflow that is not done has no switch to pause them. One that is paused can always go on.
#[must_use]
pub const fn offers_automations_switch(task: &Task, in_open_workflow: bool) -> bool {
    task.automations_disabled || !in_open_workflow
}

/// Where a task's switch is saved.
pub trait TaskAutomationWrites {
    /// Through the open project's board, which shows it at once.
    fn update_on_board(
        &self,
        task_id: &str,
        disabled: bool,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
    /// In a project that is not open.
    fn update_in_project(
        &self,
        task_id: &str,
        disabled: bool,
        project_id: &str,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
    /// `resyncBoardAfterMonitorWrite`: no board is told of such a write.
    fn resync_board(&self, project_id: &str);
}

/// What the switch works with.
#[derive(Clone, Copy)]
pub struct TaskAutomationsContext<'a> {
    pub writes: &'a dyn TaskAutomationWrites,
    pub windows: &'a Rc<dyn TaskWindows>,
    pub spawn: &'a Rc<dyn Spawn>,
    pub toasts: &'a dyn OpeningToasts,
    pub texts: &'a IpcErrorTexts,
}

/// Pauses or resumes a task's automations. False when it failed, which a toast says. `project_id` is `None` for
/// the open project.
pub async fn toggle_task_automations(
    task: &Task,
    project_id: Option<&str>,
    context: TaskAutomationsContext<'_>,
) -> bool {
    let pause = !task.automations_disabled;
    let open_project_id = context.windows.current_project_id();
    let written =
        match project_id.filter(|project_id| Some(*project_id) != open_project_id.as_deref()) {
            None => context.writes.update_on_board(&task.id, pause).await,
            Some(project_id) => {
                let written = context
                    .writes
                    .update_in_project(&task.id, pause, project_id)
                    .await;
                context.writes.resync_board(project_id);
                written
            }
        };
    let Err(error) = written else {
        return true;
    };
    let reason = (context.texts.as_sentence)(&(context.texts.describe)(&error, None));
    let toast = TimedToastInput {
        title: if pause {
            t!("Couldn't pause automations")
        } else {
            t!("Couldn't resume automations")
        },
        message: Some(format!("\"{}\": {reason}", task.title)),
        reported: Some((context.texts.was_reported)(&error)),
        variant: ToastVariant::Warning,
    };
    let Some(project_id) = project_id.map(str::to_owned).or(open_project_id) else {
        context.toasts.add_toast(toast);
        return false;
    };
    let (windows, spawn, task_id) = (
        Rc::clone(context.windows),
        Rc::clone(context.spawn),
        task.id.clone(),
    );
    context.toasts.add_opening_toast(OpeningToast {
        toast,
        is_persistent: false,
        on_open: Rc::new(move || {
            open_task_from_notification(&windows, &*spawn, &project_id, &task_id)
        }),
    });
    false
}
