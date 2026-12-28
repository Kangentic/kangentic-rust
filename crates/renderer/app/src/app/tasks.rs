//! What the main process tells about tasks: how their agents start, and what was done to them.

use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::tasks;
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AutoCommandResultNotice, AutoCommandState, NotificationEventKey, SpawnWarningKind,
};
use kangentic_ui_hooks::conversation_expired_toast::show_conversation_expired_notices;
use kangentic_ui_hooks::stop_script_toast::stop_script_failure_body;
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;

use super::notifier::{Notice, Notifier};
use super::projects::reload_board;
use super::toasts::{REASON_MS, lasting, opening, with_reason};
use crate::main_window::MainWindow;

/// Whether a push about `project_id` is for another project than the open one. One without a project is not.
pub(super) fn is_elsewhere(app: &MainWindow, project_id: Option<&str>) -> bool {
    let project_id = project_id.filter(|id| !id.is_empty());
    project_id.is_some() && project_id != app.project_id().as_deref()
}

fn receive_blocked(app: &MainWindow, push: tasks::OnSpawnBlocked) {
    if is_elsewhere(app, push.project_id.as_deref()) {
        return;
    }
    let project_id = push.project_id.or_else(|| app.project_id());
    // The reason stays as it was written: a period after a command would be copied with it.
    let message = format!("\"{}\": {}", push.task_title, js::trim(&push.message));
    let toast = NewToast::timed(ToastVariant::Error, t!("Agent didn't start"), message);
    let on_open = app.opens_task(project_id.as_deref(), &push.task_id);
    app.toast(lasting(opening(toast, on_open), REASON_MS));
}

fn receive_warning(app: &MainWindow, push: tasks::OnSpawnWarning) {
    if is_elsewhere(app, push.project_id.as_deref()) {
        return;
    }
    let title = match push.kind {
        Some(SpawnWarningKind::SetupScriptFailed) => t!("Setup script failed"),
        _ => t!("Base branch not refreshed"),
    };
    let toast = NewToast::timed(ToastVariant::Warning, title, push.message);
    app.toast(lasting(toast, REASON_MS));
}

fn receive_stop_script_failure(app: &MainWindow, push: tasks::OnStopScriptFailed) {
    let failed = push.event;
    if app.project_id().as_ref() != Some(&failed.project_id) {
        return;
    }
    let message = stop_script_failure_body(&failed.task_title, &failed.failure);
    let toast = NewToast::timed(ToastVariant::Warning, t!("Stop script failed"), message);
    let on_open = app.stores.opens_task(failed.project_id, failed.task_id);
    app.toast(lasting(opening(toast, Some(on_open)), REASON_MS));
}

/// What a command cost the person, or nothing when it cost nothing.
fn cost_of_command(result: &AutoCommandResultNotice) -> Option<String> {
    let (title, command) = (result.task_title.as_str(), result.command.as_str());
    let draft = result.discarded_draft.as_deref();
    let lost_draft = draft.is_some_and(|draft| !draft.is_empty());
    Some(
        match (result.escalated, lost_draft, result.interrupted_turn) {
            (true, true, _) => t!(
                "\"{taskTitle}\" ran {command}, cleared your unsent text and restarted the session to deliver it.",
                taskTitle = title,
                command = command
            ),
            (true, false, true) => t!(
                "\"{taskTitle}\" ran {command}, interrupted the agent mid-task and restarted the session to deliver it.",
                taskTitle = title,
                command = command
            ),
            (true, false, false) => t!(
                "\"{taskTitle}\" ran {command} and restarted the session to deliver it.",
                taskTitle = title,
                command = command
            ),
            (false, true, _) => t!(
                "\"{taskTitle}\" ran {command} and cleared your unsent text.",
                taskTitle = title,
                command = command
            ),
            (false, false, true) => t!(
                "\"{taskTitle}\" ran {command} and interrupted the agent mid-task.",
                taskTitle = title,
                command = command
            ),
            (false, false, false) => return None,
        },
    )
}

fn receive_command_result(app: &MainWindow, push: tasks::OnAutoCommandResult) {
    let result = push.result;
    if is_elsewhere(app, result.project_id.as_deref()) {
        return;
    }
    let toast = if result.state.known() == Some(AutoCommandState::Failed) {
        let (title, command) = (result.task_title.as_str(), result.command.as_str());
        let sentence = t!(
            "\"{taskTitle}\" did not run {command}.",
            taskTitle = title,
            command = command
        );
        let message = with_reason(sentence, result.reason.as_deref());
        NewToast::timed(ToastVariant::Warning, t!("Command didn't run"), message)
    } else {
        let Some(message) = cost_of_command(&result) else {
            return;
        };
        NewToast::timed(ToastVariant::Info, t!("Command ran"), message)
    };
    let project_id = result.project_id.or_else(|| app.project_id());
    let on_open = app.opens_task(project_id.as_deref(), &result.task_id);
    app.toast(lasting(opening(toast, on_open), REASON_MS));
}

/// The end of a plan moved the task to the next column.
fn receive_auto_move(app: &MainWindow, notifier: &Rc<Notifier>, push: tasks::OnAutoMoved) {
    let is_elsewhere = is_elsewhere(app, push.project_id.as_deref());
    let pushed_id = push.project_id.as_deref();
    match pushed_id.filter(|_| is_elsewhere) {
        Some(project_id) => app.stores.configs.project_cache().invalidate(project_id),
        None => reload_board(app),
    }

    let settings = app.sounds().notification_config_now();
    let title = push.task_title.as_str();
    if !is_elsewhere && settings.toasts.on_plan_complete {
        let board = app.stores.board.get();
        let mut lanes = board.swimlanes.iter();
        let message = match lanes.find(|lane| lane.id == push.target_swimlane_id) {
            Some(lane) => {
                let column = lane.name.as_str();
                t!(
                    "Moved \"{taskTitle}\" to {columnName}.",
                    taskTitle = title,
                    columnName = column
                )
            }
            None => t!(
                "Moved \"{taskTitle}\" to the next column.",
                taskTitle = title
            ),
        };
        let project_id = push.project_id.clone().or_else(|| app.project_id());
        app.sounds()
            .play_event_sound(NotificationEventKey::OnPlanComplete);
        let toast = NewToast::timed(ToastVariant::Success, t!("Plan complete"), message);
        let on_open = app.opens_task(project_id.as_deref(), &push.task_id);
        app.toast(opening(toast, on_open));
    }
    let project_id = pushed_id.filter(|id| !id.is_empty() && settings.desktop.on_plan_complete);
    if let Some(project_id) = project_id {
        notifier.notify(Notice {
            key: format!("automove:{}", push.task_id),
            event: NotificationEventKey::OnPlanComplete,
            title: t!("Plan complete: {taskTitle}", taskTitle = title),
            project_id: project_id.to_owned(),
            task_id: push.task_id.clone(),
        });
    }
}

pub(super) fn follow(app: &MainWindow, notifier: &Rc<Notifier>) -> Vec<Subscription> {
    let notifier = Rc::clone(notifier);
    vec![
        app.hear(|app, push: tasks::OnSpawnProgress| {
            let replica = &app.stores.replica;
            replica.set_spawn_progress(&push.task_id, push.label.as_deref());
        }),
        app.hear(receive_blocked),
        app.hear(receive_stop_script_failure),
        // The main process keeps the notice, and the switch to another project takes from there too.
        app.hear(|app, push: tasks::OnConversationExpired| {
            let project_id = app.project_id().filter(|id| !id.is_empty());
            if let Some(project_id) = project_id.filter(|id| *id == push.notice.project_id) {
                drop(show_conversation_expired_notices(
                    &app.notices(),
                    &project_id,
                ));
            }
        }),
        app.hear(receive_warning),
        app.hear(receive_command_result),
        app.hear(move |app, push: tasks::OnAutoMoved| receive_auto_move(app, &notifier, push)),
    ]
}
