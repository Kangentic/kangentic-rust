//! What the main process tells about workflows.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::{tasks, workflows};
use kangentic_i18n::t;
use kangentic_shared_types::{NotificationEventKey, WorkflowReopenNoticeEventKind};
use kangentic_ui_stores::toasts::{Callback, NewToast};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::workflow_refusal::WorkflowStores as _;

use super::notifier::{Notice, Notifier};
use super::toasts::opening;
use crate::main_window::MainWindow;

fn receive_completed(app: &MainWindow, notifier: &Rc<Notifier>, push: tasks::OnWorkflowCompleted) {
    let completed = push.event;
    let settings = app.sounds().notification_config_now();
    let title = completed.title.as_str();
    if app.project_id().as_ref() == Some(&completed.project_id)
        && settings.toasts.on_workflow_complete
    {
        app.sounds()
            .play_event_sound(NotificationEventKey::OnWorkflowComplete);
        let message = t!(
            "{taskCount, plural, one {The task of \"{workflowTitle}\" is in Done.} other {All # tasks of \"{workflowTitle}\" are in Done.}}",
            taskCount = completed.task_count.get(),
            workflowTitle = title
        );
        // A workflow that is done has left every list, so there is nothing to open.
        app.toast(NewToast::timed(
            ToastVariant::Success,
            t!("Workflow complete"),
            message,
        ));
    }
    if settings.desktop.on_workflow_complete {
        notifier.notify(Notice {
            key: format!("workflow-complete:{}", completed.workflow_id),
            event: NotificationEventKey::OnWorkflowComplete,
            title: t!("Workflow complete: {workflowTitle}", workflowTitle = title),
            project_id: completed.project_id,
            task_id: String::new(),
        });
    }
}

/// The main process shows the notice of the desktop itself.
fn receive_stalled(app: &MainWindow, push: tasks::OnWorkflowStalled) {
    let stalled = push.event;
    let settings = app.sounds().notification_config_now();
    if app.project_id().as_ref() != Some(&stalled.project_id)
        || !settings.toasts.on_workflow_stalled
    {
        return;
    }
    app.sounds()
        .play_event_sound(NotificationEventKey::OnWorkflowStalled);
    let message = if stalled.task_title.is_empty() {
        stalled.reason
    } else {
        format!("\"{}\": {}", stalled.task_title, stalled.reason)
    };
    let on_open = app.stores.opens_task(stalled.project_id, stalled.task_id);
    let toast = NewToast::timed(ToastVariant::Warning, t!("Workflow stalled"), message);
    app.toast(opening(toast, Some(on_open)));
}

/// Somebody took a task out of Done, which paused its workflow, or it is back there. It shows in every project.
fn receive_reopen_notice(app: &MainWindow, push: tasks::OnWorkflowReopenNotice) {
    let notice = push.event;
    let count = notice.task_display_ids.len();
    if count == 0 {
        return;
    }
    let labels: Vec<String> = notice
        .task_display_ids
        .iter()
        .map(|id| format!("#{id}"))
        .collect();
    let labels = labels.join(", ");
    let (title, message) = if notice.kind == WorkflowReopenNoticeEventKind::Paused {
        let message = t!(
            "{taskCount, plural, one {It resumes automatically when Task {taskLabels} is moved to Done.} other {It resumes automatically when Tasks {taskLabels} are moved to Done.}}",
            taskCount = count,
            taskLabels = labels
        );
        (t!("Workflow paused"), message)
    } else {
        let message = t!(
            "{taskCount, plural, one {Task {taskLabels} was moved to Done.} other {Tasks {taskLabels} were moved to Done.}}",
            taskCount = count,
            taskLabels = labels
        );
        (t!("Workflow resumed"), message)
    };
    let stores = app.stores.clone();
    let open = move || stores.open_workflow(&notice.project_id, &notice.workflow_id, None);
    let toast = NewToast::timed(ToastVariant::Info, title, message);
    app.toast(opening(toast, Some(Callback::new(open))));
}

pub(super) fn follow(app: &MainWindow, notifier: &Rc<Notifier>) -> Vec<Subscription> {
    let notifier = Rc::clone(notifier);
    vec![
        app.hear(move |app, push: tasks::OnWorkflowCompleted| {
            receive_completed(app, &notifier, push)
        }),
        app.hear(receive_stalled),
        app.hear(receive_reopen_notice),
        app.hear(|app, push: workflows::OnChanged| {
            app.stores.workflows.handle_changed(&push.event)
        }),
    ]
}
