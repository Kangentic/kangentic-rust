//! What the main process tells about the automations of a column that went wrong.

use std::cell::RefCell;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::automations;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_types::{
    AutomationRunAgainResult, AutomationRunFailure, AutomationRunStatus, OrUnknown,
};
use kangentic_ui_hooks::ipc_error::{as_sentence, ipc_failure_toast_fields_or};
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastActionIcon, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;

use super::tasks::is_elsewhere;
use super::toasts::{lasting, opening, with_reason};
use crate::main_window::MainWindow;

const RESULT_MS: i32 = 8000;
const INTERRUPTED_MS: i32 = 10_000;

/// How the second run ended, one whole sentence for each way, so that each can be translated. A bug of the
/// original, kept: a status it does not know reads as "undefined".
fn outcome_sentence(status: &OrUnknown<AutomationRunStatus>, name: &str) -> String {
    let Some(status) = status.known() else {
        return "undefined".to_owned();
    };
    match status {
        AutomationRunStatus::Succeeded => t!(
            "\"{automationName}\" succeeded against the task's current state.",
            automationName = name
        ),
        AutomationRunStatus::Failed => t!(
            "\"{automationName}\" failed against the task's current state.",
            automationName = name
        ),
        AutomationRunStatus::Skipped => t!(
            "\"{automationName}\" was skipped against the task's current state.",
            automationName = name
        ),
        AutomationRunStatus::Interrupted => t!(
            "\"{automationName}\" was interrupted against the task's current state.",
            automationName = name
        ),
        AutomationRunStatus::Running => t!(
            "\"{automationName}\" is still running against the task's current state.",
            automationName = name
        ),
    }
}

fn result_toast(result: Result<AutomationRunAgainResult, CaughtError>) -> NewToast {
    let toast = match result {
        Ok(AutomationRunAgainResult::Ok {
            automation_name,
            status,
            detail,
            ..
        }) => {
            let succeeded = status.known() == Some(AutomationRunStatus::Succeeded);
            let sentence = outcome_sentence(&status, &automation_name);
            let detail = detail.filter(|_| !succeeded);
            let message = with_reason(sentence, detail.as_deref());
            let variant = if succeeded {
                ToastVariant::Success
            } else {
                ToastVariant::Warning
            };
            NewToast::timed(variant, t!("Ran again"), message)
        }
        // It did not even start: the automation is gone, or its project is closed.
        Ok(AutomationRunAgainResult::Failed { error, .. }) => NewToast::timed(
            ToastVariant::Error,
            t!("Couldn't run again"),
            as_sentence(&error),
        ),
        Err(error) => {
            let fallback = t!("The automation did not start.");
            let fields = ipc_failure_toast_fields_or(&error, Some(""), Some(&fallback));
            NewToast {
                reported: fields.reported,
                ..NewToast::timed(
                    ToastVariant::Error,
                    t!("Couldn't run again"),
                    fields.message,
                )
            }
        }
    };
    lasting(toast, RESULT_MS)
}

/// A click that runs the automation again, on the task as it is now.
fn runs_again(
    app: &MainWindow,
    failure: &AutomationRunFailure,
    project_id: Option<String>,
    toast_id: Rc<RefCell<String>>,
) -> Callback {
    let (app, automation_id, task_id) = (
        app.clone(),
        failure.automation_id.clone(),
        failure.task_id.clone(),
    );
    Callback::new(move || {
        // Beside its result, the failure would invite another run.
        let toasts = &app.stores.toasts;
        toasts.set(|state| state.dismiss_toast(&toast_id.borrow()));
        let board = &app.stores.board;
        let result = board.run_automation_again(&automation_id, &task_id, project_id.as_deref());
        let window = app.clone();
        app.run(async move {
            window.toast(result_toast(result.await));
        });
    })
}

fn receive_failure(app: &MainWindow, push: automations::OnRunFailed) {
    let failure = push.notice;
    if is_elsewhere(app, Some(&failure.project_id)) {
        return;
    }
    // The toast can outlast the project, so both its clicks name the project of the failure.
    let is_set = |id: &String| !id.is_empty();
    let project_id = Some(failure.project_id.clone()).filter(is_set);
    let project_id = project_id.or_else(|| app.project_id().filter(is_set));
    let sentence = t!(
        "\"{taskTitle}\": \"{automationName}\" failed on {columnName}.",
        taskTitle = failure.task_title.as_str(),
        automationName = failure.automation_name.as_str(),
        columnName = failure.column_name.as_str()
    );
    let message = with_reason(sentence, failure.detail.as_deref());
    let on_open = app.opens_task(project_id.as_deref(), &failure.task_id);
    let toast = NewToast::timed(ToastVariant::Warning, t!("Automation failed"), message);
    let toast = opening(toast, on_open);
    // Some runs cannot be repeated: the message would reach the agent of the next column.
    if failure.run_again_offered == Some(false) {
        app.toast(toast);
        return;
    }
    let toast_id = Rc::new(RefCell::new(String::new()));
    let action = ToastAction {
        label: t!("Run again"),
        icon: Some(ToastActionIcon::Retry),
        on_click: runs_again(app, &failure, project_id, Rc::clone(&toast_id)),
    };
    let shown = app.toast(NewToast {
        stay: ToastStay::Persistent {
            action: Some(action),
            on_dismiss: None,
        },
        ..toast
    });
    toast_id.replace(shown);
}

/// The app closed while they ran. One notice for all of them.
fn receive_interrupted(app: &MainWindow, push: automations::OnRunsInterrupted) {
    if is_elsewhere(app, Some(&push.summary.project_id)) {
        return;
    }
    let count = push.summary.count;
    let title = t!(
        "{interruptedCount, plural, one {Automation interrupted} other {Automations interrupted}}",
        interruptedCount = count.get()
    );
    let message = t!(
        "{interruptedCount, plural, one {# automation didn't finish before Kangentic closed.} other {# automations didn't finish before Kangentic closed.}}",
        interruptedCount = count.get()
    );
    app.toast(lasting(
        NewToast::timed(ToastVariant::Info, title, message),
        INTERRUPTED_MS,
    ));
}

pub(super) fn follow(app: &MainWindow) -> Vec<Subscription> {
    vec![app.hear(receive_failure), app.hear(receive_interrupted)]
}
