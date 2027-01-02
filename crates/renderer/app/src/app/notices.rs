//! What the main process tells about the computer, artifacts, agents and accounts, and a click on a notice of the
//! desktop.

use std::rc::Rc;

use crate::app::account_toasts::{
    describe_account_refused_waiting, describe_account_switched, describe_accounts_all_full,
    describe_accounts_following,
};
use kangentic_i18n::t;
use kangentic_shared_domain::notifications::COMMAND_TERMINAL_NOTIFICATION_TASK_ID;
use kangentic_shared_types::{AgentAccountContinuationReason, AgentAccountsAllFull};
use kangentic_ui_hooks::leftover_processes::describe_leftover_report;
use kangentic_ui_hooks::window::HooksWindow as _;
use kangentic_ui_stores::toasts::{Callback, NewToast, ToastAction, ToastActionIcon, ToastStay};
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::Subscription;
use kangentic_ui_utils_text::projects::project_folder_toast::toast_worktree_folder_left;
use kangentic_window_api::messages::{
    accounts, agents, config, leftover_processes, local_artifacts, notifications, projects, shell,
};

use super::toasts::{REASON_MS, lasting, opening, saying};
use crate::main_window::MainWindow;

/// Opens the Command Terminal once its project shows. The project can also stay closed, when its folder is gone.
fn open_command_terminal(app: &MainWindow, project_id: String) {
    let open = |app: &MainWindow| {
        let replica = &app.stores.replica;
        replica.set(|state| state.pending_open_command_terminal = true);
    };
    if app.project_id().as_ref() == Some(&project_id) {
        open(app);
        return;
    }
    let opened = app.stores.projects.open_project(&project_id);
    let window = app.clone();
    app.run(async move {
        opened.await;
        if window.project_id() == Some(project_id) {
            open(&window);
        }
    });
}

fn receive_click(app: &MainWindow, push: notifications::OnClicked) {
    let stores = &app.stores;
    if push.task_id == COMMAND_TERMINAL_NOTIFICATION_TASK_ID {
        open_command_terminal(app, push.project_id);
    } else if push.task_id.is_empty() {
        stores.replica.set(|state| state.request_hide_command_bar());
        stores.updater.set(|state| state.close_page());
        drop(stores.projects.open_project(&push.project_id));
    } else {
        stores.open_task(&push.project_id, &push.task_id);
    }
}

pub(super) fn follow_notifications(app: &MainWindow) -> Vec<Subscription> {
    vec![
        app.hear(|app, push: notifications::OnPlaySound| {
            app.sounds().play_event_sound(push.event_key)
        }),
        app.hear(receive_click),
    ]
}

/// A finished task's worktree that something inside keeps on this computer, whichever project is open.
fn receive_folder_left(app: &MainWindow, push: projects::OnWorktreeFolderLeft) {
    let window = app.clone();
    let show = move |path: &str| {
        let full_path = path.to_owned();
        window.run_unhandled(
            window
                .stores
                .window
                .ask(shell::ShowItemInFolder { full_path }),
        );
    };
    toast_worktree_folder_left(&push.folder_left, &app.stores, Rc::new(show));
}

/// What a task left running. Its toast opens the list.
fn receive_leftovers(app: &MainWindow, push: leftover_processes::OnReport) {
    let report = push.report;
    let Some(text) = describe_leftover_report(&report) else {
        return;
    };
    let (processes, id) = (app.stores.leftover_processes.clone(), report.id.clone());
    let open_list = Callback::new(move || drop(processes.set(|state| state.open_report(&id))));
    let toast = NewToast {
        since: text.since,
        ..NewToast::timed(text.variant, text.title, text.message)
    };
    let toast = if text.sticky {
        let action = ToastAction {
            label: t!("Review"),
            icon: Some(ToastActionIcon::Review),
            tip: None,
            on_click: open_list,
        };
        NewToast {
            stay: ToastStay::Persistent {
                action: Some(action),
                on_dismiss: None,
            },
            ..toast
        }
    } else {
        opening(toast, Some(open_list))
    };
    let toast_id = app.toast(toast);
    // The list keeps the newest ones. The toast of one it gives up would open nothing.
    let mut evicted = Vec::new();
    let processes = &app.stores.leftover_processes;
    processes.set(|state| evicted = state.add_report(report.clone(), Some(toast_id.clone())));
    for toast_id in evicted {
        app.stores
            .toasts
            .set(|state| state.dismiss_toast(&toast_id));
    }
}

fn follow_artifacts(app: &MainWindow) -> [Subscription; 4] {
    [
        app.hear(|app, push: local_artifacts::OnChanged| {
            app.outside.artifacts_changed(&push.event)
        }),
        app.hear(|app, push: local_artifacts::OnPublishEnded| {
            let artifacts = &app.stores.local_artifacts;
            artifacts.set(|state| state.apply_publish_ended(&push.event));
            app.outside.publish_ended(&push.event);
        }),
        app.hear(|app, push: local_artifacts::OnDesignGuideChanged| {
            app.outside.design_guide_changed(&push.event);
        }),
        app.hear(|app, push: local_artifacts::OnBuildEnded| {
            let artifacts = &app.stores.local_artifacts;
            artifacts.set(|state| state.apply_build_ended(&push.event));
        }),
    ]
}

fn receive_switched(app: &MainWindow, push: accounts::OnSwitched) {
    let switched = push.switched;
    let task = app.task(&switched.task_id);
    let text = describe_account_switched(&switched, task.as_ref().map(|task| task.title.as_str()));
    // Somebody may want to renew a plan. A limit is nothing special.
    let variant = match switched.reason {
        AgentAccountContinuationReason::NoSubscription => ToastVariant::Warning,
        _ => ToastVariant::Info,
    };
    let on_open = app.stores.opens_task(switched.project_id, switched.task_id);
    app.toast(opening(saying(variant, text), Some(on_open)));
}

fn receive_all_full(app: &MainWindow, push: accounts::OnAllFull) {
    let toast = match push.all_full {
        AgentAccountsAllFull::NoSubscription {
            project_id,
            task_id,
            ..
        } => {
            let task = app.task(&task_id);
            let text =
                describe_account_refused_waiting(task.as_ref().map(|task| task.title.as_str()));
            let on_open = app.stores.opens_task(project_id, task_id);
            opening(saying(ToastVariant::Warning, text), Some(on_open))
        }
        all_full @ AgentAccountsAllFull::Limit { .. } => {
            let text = describe_accounts_all_full(&all_full, &app.stores.local_time());
            saying(ToastVariant::Warning, text)
        }
    };
    app.toast(toast);
}

fn follow_accounts(app: &MainWindow) -> [Subscription; 5] {
    // The bar of a session names its account, so they load at once.
    drop(app.stores.accounts.load_accounts());
    [
        app.hear(|app, _: accounts::OnChanged| drop(app.stores.accounts.load_accounts())),
        app.hear(|app, push: accounts::OnLoginEnded| {
            app.stores.accounts.receive_login_ended(push.ended);
        }),
        app.hear(receive_switched),
        app.hear(receive_all_full),
        app.hear(|app, push: accounts::OnFollowing| {
            let text = describe_accounts_following(&push.following);
            app.toast(saying(ToastVariant::Info, text));
        }),
    ]
}

pub(super) fn follow(app: &MainWindow) -> Vec<Subscription> {
    let mut following = vec![
        app.hear(|app, push: config::OnWriteFailed| {
            let title = t!("Change not saved to disk");
            let toast = NewToast::timed(ToastVariant::Error, title, push.message);
            app.toast(lasting(toast, REASON_MS));
        }),
        app.hear(receive_folder_left),
        app.hear(receive_leftovers),
        // The main process gave up on a Stop that ended well after all.
        app.hear(|app, push: leftover_processes::OnStopSettled| {
            let settled = push.settled;
            let processes = &app.stores.leftover_processes;
            processes.set(|state| state.settle_stop(&settled.process_id, settled.outcome));
        }),
        app.hear(|app, _: agents::OnListChanged| {
            app.run_unhandled(app.stores.configs.load_agent_list(None));
        }),
    ];
    following.extend(follow_artifacts(app));
    following.extend(follow_accounts(app));
    following
}
