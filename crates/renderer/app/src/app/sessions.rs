//! What the main process tells about sessions: their rows, their end, and what their agents do.

use std::cell::Cell;

use crate::app::auto_focus::{AutoFocusInput, resolve_auto_focus_target};
use crate::app::idle_toast::{IdleToastInput, ends_own_call_turn, resolve_idle_toast};
use indexmap::IndexSet;
use kangentic_i18n::t;
use kangentic_shared_domain::js::first_units;
use kangentic_shared_domain::pty::{PTY_HOST_LOST_EXIT_CODE, PTY_HOST_LOST_NOTICE_WINDOW_MS};
use kangentic_shared_types::{
    ActivityState, NotificationEventKey, Session, SessionStatus, WorkflowState,
};
use kangentic_ui_stores::toasts::NewToast;
use kangentic_ui_stores::usage_dashboard::LoadStats;
use kangentic_ui_stores::window::ToastVariant;
use kangentic_ui_stores_board::sessions::idle_toast_subject;
use kangentic_ui_stores_board::window::Window as _;
use kangentic_ui_stores_board::{SessionState, Shared, Subscription};
use kangentic_ui_utils_text::tasks::workflow_refusal::board_workflow_now;
use kangentic_ui_utils_text::terminal::panel_sessions::{
    PanelSessionsInput, derive_panel_sessions,
};
use kangentic_window_api::messages::{monitor, sessions};

use super::toasts::opening;
use crate::helper_toasts::variant;
use crate::main_window::MainWindow;

/// When the numbers of a session that ended are in the database.
const USAGE_SAVED_MS: f64 = 1000.0;

fn row<'a>(state: &'a SessionState, session_id: &str) -> Option<&'a Shared<Session>> {
    state
        .sessions
        .iter()
        .find(|session| session.id == session_id)
}

/// Whether a push about `project_id` is for the board that shows. One without a project is, and with no project
/// open all are.
fn shows_here(app: &MainWindow, project_id: Option<&str>) -> bool {
    let is_set = |id: &&str| !id.is_empty();
    let open = app.project_id();
    let (Some(project_id), Some(open)) =
        (project_id.filter(is_set), open.as_deref().filter(is_set))
    else {
        return true;
    };
    project_id == open
}

fn receive_status(app: &MainWindow, push: sessions::OnStatus) {
    let stores = &app.stores;
    let session = Shared::new(push.session);
    let before = stores.replica.get();
    let before = row(&before, &push.session_id).and_then(|before| before.agent_session_id.clone());
    // The first id is no move. Only the agent's own start names another one.
    let is_moved = session.status == SessionStatus::Running
        && session.transient != Some(true)
        && before.is_some()
        && session.agent_session_id.is_some()
        && before != session.agent_session_id;
    stores.replica.upsert_session(&session);
    app.names().schedule(&session);
    if is_moved && app.project_id().as_ref() == Some(&session.project_id) {
        let task = app.task(&session.task_id);
        let on_open = task.and_then(|task| app.opens_task(Some(&session.project_id), &task.id));
        let message = t!("Resume now follows the agent's new conversation.");
        let toast = NewToast::timed(ToastVariant::Info, t!("Conversation moved"), message);
        app.toast(opening(toast, on_open));
    }
}

/// The rows of the sessions, and the line of those that wait for a place.
pub(super) fn follow_rows(app: &MainWindow) -> Vec<Subscription> {
    let following = vec![
        app.hear(receive_status),
        app.hear(|app, push: sessions::OnRemoved| {
            app.stores.replica.remove_session(&push.session_id)
        }),
        app.hear(|app, push: sessions::OnQueueChanged| {
            let snapshot = Shared::new(push.snapshot);
            let replica = &app.stores.replica;
            replica.set(|state| state.queue_snapshot = snapshot.clone());
        }),
    ];
    app.run_unhandled(app.stores.replica.sync_queue_snapshot());
    following
}

/// Tells that a session of the open project ended.
fn tell_end(app: &MainWindow, push: &sessions::OnExit, session: Option<&Session>) {
    let board = app.stores.board.get();
    let by_session = |id: &str| {
        let mut tasks = board.tasks.iter();
        tasks.find(|task| task.session_id.as_deref() == Some(id))
    };
    let task = by_session(&push.session_id)
        .cloned()
        .or_else(|| app.task(&session?.task_id));
    let exit_code = push.exit_code;
    let message = match &task {
        Some(task) => {
            let title = task.title.as_str();
            t!(
                "\"{taskTitle}\" exited with code {exitCode}.",
                taskTitle = title,
                exitCode = exit_code.get()
            )
        }
        None => {
            let id = first_units(&push.session_id, 8);
            t!(
                "{sessionIdShort} exited with code {exitCode}.",
                sessionIdShort = id,
                exitCode = exit_code.get()
            )
        }
    };
    let project_id = push.project_id.as_deref();
    let project_id = project_id.or(session.map(|session| session.project_id.as_str()));
    let variant = if exit_code == 0.0 {
        ToastVariant::Info
    } else {
        ToastVariant::Warning
    };
    app.sounds()
        .play_event_sound(NotificationEventKey::OnAgentCrash);
    let on_open = task.and_then(|task| app.opens_task(project_id, &task.id));
    app.toast(opening(
        NewToast::timed(variant, t!("Session ended"), message),
        on_open,
    ));
}

/// `last_host_lost` is when the last session ended because the process of all terminals did.
fn receive_exit(app: &MainWindow, push: &sessions::OnExit, last_host_lost: &Cell<i64>) {
    let stores = &app.stores;
    let state = stores.replica.get();
    let session = row(&state, &push.session_id);
    if let Some(session) = session.filter(|session| !session.task_id.is_empty()) {
        app.names().stop_waiting(&session.task_id);
    }
    // Somebody ended it on purpose. The push can come before the row says so.
    let is_paused = session.is_some_and(|session| session.status == SessionStatus::Suspended);
    if push.intentional == Some(true) || is_paused {
        return;
    }
    let exit_code = push.exit_code;
    stores.replica.update_session(&push.session_id, |session| {
        session.status = SessionStatus::Exited;
        session.exit_code = Some(exit_code);
    });
    // The main process removes the row of a Command Terminal right after this, which closes its window.
    if session.is_some_and(|session| session.transient == Some(true)) {
        return;
    }

    let tells = app.sounds().notification_config_now().toasts.on_agent_crash;
    if exit_code == f64::from(PTY_HOST_LOST_EXIT_CODE) {
        // Every terminal ends with that process, whichever project it is of. One notice is enough.
        let now = stores.window.now();
        if tells && now - last_host_lost.get() >= PTY_HOST_LOST_NOTICE_WINDOW_MS as i64 {
            app.sounds()
                .play_event_sound(NotificationEventKey::OnAgentCrash);
            let message = t!("Running agents are resuming.");
            app.toast(NewToast::timed(
                ToastVariant::Warning,
                t!("Terminals restarted"),
                message,
            ));
        }
        last_host_lost.set(now);
    } else {
        let project_id = push.project_id.clone();
        let project_id = project_id.or_else(|| session.map(|session| session.project_id.clone()));
        if tells && project_id == app.project_id() {
            tell_end(app, push, session.map(|session| &**session));
        }
    }

    let dashboard = stores.usage_dashboard.clone();
    let load = move || {
        drop(dashboard.load_dashboard_stats(LoadStats {
            force: true,
            even_if_closed: false,
        }));
    };
    let timers = &stores.window.parts.timers;
    timers.set_timeout(USAGE_SAVED_MS, Box::new(load));
}

fn receive_usage(app: &MainWindow, push: sessions::OnUsage) {
    let stores = &app.stores;
    let session_id = push.session_id;
    let state = stores.replica.get();
    let is_transient = state
        .transient_sessions
        .values()
        .any(|entry| entry.session_id == session_id);
    if !is_transient && !shows_here(app, push.project_id.as_deref()) {
        return;
    }
    let model = push.data.model.id.clone();
    let context_window_size = push.data.context_window.context_window_size;
    app.updates.enqueue_usage(&session_id, push.data);
    if model.is_empty() {
        return;
    }
    // The lists of models learn each one that somebody uses.
    let board = stores.board.get();
    let mut tasks = board.tasks.iter();
    let task = tasks.find(|task| task.session_id.as_deref() == Some(&session_id));
    let agent = task.and_then(|task| task.agent.as_deref());
    if let Some(agent) = agent.filter(|agent| !agent.is_empty()) {
        stores.configs.remember_discovered_model(agent, &model);
        stores
            .configs
            .remember_model_context_window(agent, &model, context_window_size);
    }
}

/// The sessions whose terminal shows somewhere else than in the bottom panel.
fn owned_sessions(state: &SessionState) -> IndexSet<String> {
    // Only these count for it, and every push of an agent asks.
    let elsewhere =
        |session: &&Shared<Session>| state.remote_detail_task_ids.contains(&session.task_id);
    let sessions: Vec<Session> = state
        .sessions
        .iter()
        .filter(elsewhere)
        .map(|session| Session::clone(session))
        .collect();
    let owned = derive_panel_sessions(&PanelSessionsInput {
        sessions: &sessions,
        current_project_id: None,
        dialog_session_ids: &state.dialog_session_ids,
        remote_detail_task_ids: &state.remote_detail_task_ids,
        mobile_terminal_streamed_session_ids: &state.mobile_terminal_streamed_session_ids,
        // It changes which sessions have a tab, and not which ones are owned.
        other_board_task_ids: None,
    })
    .owned;
    owned.into_iter().map(str::to_owned).collect()
}

fn receive_activity(app: &MainWindow, push: sessions::OnActivity) {
    let stores = &app.stores;
    let session_id = push.session_id.as_str();
    // Before the change: a push can also bring only another reason.
    let before = stores
        .replica
        .get()
        .session_activity
        .get(session_id)
        .copied();
    let (activity, reason) = (push.state, push.reason);
    stores
        .replica
        .update_activity(session_id, activity, Some(reason.clone()));
    stores
        .monitor
        .apply_activity(session_id, activity, Some(reason.clone()));

    let open = app.project_id();
    let state = stores.replica.get();
    let owned = owned_sessions(&state);
    // The turn in which the agent moved its own task, or paused its workflow, belongs to that call.
    let ends_own_call = ends_own_call_turn(Some(&reason));

    // The bottom panel goes to the agent that waits.
    let config = &stores.configs.get().config;
    let mut sessions = state.sessions.iter();
    let idle = sessions.find(|session| session.id == session_id);
    // A session of another board has no tab to go to.
    let has_panel_tab = || {
        let other_boards = stores.board.get().other_board_task_ids();
        idle.is_none_or(|session| !other_boards.contains(&session.task_id))
    };
    if shows_here(app, push.project_id.as_deref())
        && config.auto_focus_idle_session
        && !ends_own_call
        && has_panel_tab()
    {
        let of_project = state
            .sessions
            .iter()
            .filter(|session| Some(&session.project_id) == open.as_ref());
        let sessions: Vec<Session> = of_project.map(|session| Session::clone(session)).collect();
        let target = resolve_auto_focus_target(&AutoFocusInput {
            session_id,
            new_state: activity,
            previous_state: before,
            current_active_session_id: state.active_session_id.as_deref(),
            owned_session_ids: &owned,
            session_activity: &state.session_activity,
            sessions: &sessions,
        });
        if let Some(target) = target {
            // Not `select_active_session`: that keeps the choice, and this one is not the user's.
            stores
                .replica
                .set(|state| state.active_session_id = Some(target.to_owned()));
        }
    }

    tell_idle(
        app,
        &state,
        session_id,
        activity,
        before,
        Shared::new(reason),
        &owned,
    );
}

/// Tells that an agent of the open project waits, which nobody may see. The main process tells who is away.
fn tell_idle(
    app: &MainWindow,
    state: &SessionState,
    session_id: &str,
    activity: ActivityState,
    before: Option<ActivityState>,
    reason: Shared<kangentic_shared_types::ActivityReason>,
    owned: &IndexSet<String>,
) {
    let ends_own_call = ends_own_call_turn(Some(&reason));
    // A turn that is over waits while the task's Design agent works.
    let Some(subject) = idle_toast_subject(state, session_id, activity, Some(reason)) else {
        return;
    };
    let session = &subject.session;
    let open = app.project_id().filter(|id| !id.is_empty());
    let task = app.task(&session.task_id);
    let workflow = task
        .as_ref()
        .and_then(|task| board_workflow_now(task, &app.stores));
    let toast = resolve_idle_toast(
        &IdleToastInput {
            state: subject.state,
            previous_state: before,
            enabled: app.sounds().notification_config_now().toasts.on_agent_idle,
            is_current_project: open.as_ref() == Some(&session.project_id),
            transient: session.transient == Some(true),
            owned_by_detail_surface: owned.contains(&session.id),
            task_title: task.as_ref().map(|task| task.title.as_str()),
            session_id_short: first_units(&session.id, 8),
            ends_own_call,
            reason: subject.reason.as_deref(),
            in_running_workflow: workflow
                .is_some_and(|workflow| workflow.state == WorkflowState::Running),
        },
        app.outside.agent_wait_kind(),
    );
    let Some(toast) = toast else {
        return;
    };
    let opens = || {
        let stores = &app.stores;
        stores.opens_task(session.project_id.clone(), session.task_id.clone())
    };
    let on_open = toast.has_task.then(opens);
    app.sounds()
        .play_event_sound(NotificationEventKey::OnAgentIdle);
    let toast = NewToast::timed(variant(toast.variant), toast.title, toast.message);
    app.toast(opening(toast, on_open));
}

fn receive_idle_timeout(app: &MainWindow, push: &sessions::OnIdleTimeout) {
    let replica = &app.stores.replica;
    replica.update_session(&push.session_id, |session| {
        session.status = SessionStatus::Suspended
    });
    // This toast has no setting of its own.
    let is_here =
        app.project_id().as_deref() == Some(push.project_id.as_deref().unwrap_or_default());
    if !is_here || app.sounds().notification_config_now().muted {
        return;
    }
    let minutes = push.timeout_minutes.get();
    let task = app.task(&push.task_id);
    let message = match &task {
        Some(task) => t!(
            "\"{taskTitle}\" was idle for {timeoutMinutes, plural, one {# minute} other {# minutes}}.",
            taskTitle = task.title.as_str(),
            timeoutMinutes = minutes
        ),
        None => t!(
            "{sessionIdShort} was idle for {timeoutMinutes, plural, one {# minute} other {# minutes}}.",
            sessionIdShort = first_units(&push.session_id, 8),
            timeoutMinutes = minutes
        ),
    };
    let on_open = task.and_then(|task| app.opens_task(push.project_id.as_deref(), &task.id));
    let toast = NewToast::timed(ToastVariant::Info, t!("Agent paused"), message);
    app.toast(opening(toast, on_open));
}

/// What the agents do, and their end.
pub(super) fn follow_agents(app: &MainWindow) -> Vec<Subscription> {
    let last_host_lost = Cell::new(0);
    vec![
        app.hear(move |app, push: sessions::OnExit| receive_exit(app, &push, &last_host_lost)),
        app.hear(|app, push: sessions::OnFirstOutput| {
            app.stores.replica.mark_first_output(&push.session_id);
        }),
        app.hear(receive_usage),
        app.hear(|app, push: monitor::OnChanged| app.stores.monitor.apply_snapshot(push.snapshot)),
        app.hear(|app, push: sessions::OnMessageTrail| {
            let replica = &app.stores.replica;
            replica.update_message_trail(&push.session_id, push.entries);
        }),
        app.hear(receive_activity),
        app.hear(|app, push: sessions::OnIdleTimeout| receive_idle_timeout(app, &push)),
        app.hear(|app, push: sessions::OnEvent| {
            if shows_here(app, push.project_id.as_deref()) {
                app.updates.enqueue_event(&push.session_id, push.event);
            }
        }),
    ]
}
