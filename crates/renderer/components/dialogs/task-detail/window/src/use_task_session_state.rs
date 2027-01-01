//! What a task's window knows of the task's session: `useTaskSessionState.ts`.

use std::cell::RefCell;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_shared_domain::activity_engine::{is_active, requires_user_interaction};
use kangentic_shared_domain::sessions::{
    SessionToggleOffer, is_live_session_status, session_toggle_offer,
};
use kangentic_shared_types::{
    ActivityState, Session, SessionDisplayState, SessionStatus, SwimlaneRole, Task,
};
use kangentic_ui_stores::{Shared, Subscription};
use kangentic_ui_stores_board::SessionState;
use kangentic_ui_stores_board::screen::{SESSIONS, use_effect_on, use_shown};
use kangentic_ui_stores_board::sessions::{find_session_for_task, shown_activity_session_id};
use kangentic_ui_utils_board::board::task_progress::{
    SessionDisplayKind, TaskProgressInputs, get_task_progress, has_session_lifecycle,
    is_active_kind, lane_holds_session, session_lifecycle_phase,
};

use crate::app::use_task_detail_app;
use crate::task_detail_host::use_task_detail_host;

/// How long a terminal waits before it takes its size: once its session runs, and once the window shows another
/// one or its form.
const REFIT_AFTER_START_MS: u32 = 300;
const REFIT_AFTER_CHANGE_MS: u32 = 100;

/// What the window shows, and where.
#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "the original's question")]
pub struct TaskSessionInput {
    pub task: Shared<Task>,
    pub is_editing: bool,
    pub is_archived: bool,
    pub is_in_todo: bool,
    pub current_swimlane_role: Option<SwimlaneRole>,
    /// The window is kept but not shown, so it leaves the terminal to whoever shows it.
    pub dormant: bool,
}

#[derive(Debug, Clone, PartialEq)]
#[expect(clippy::struct_excessive_bools, reason = "the original's answer")]
pub struct TaskSessionState {
    pub session: Option<Shared<Session>>,
    pub display_state: SessionDisplayState,
    /// Whether the button that pauses or resumes does anything.
    pub can_toggle: bool,
    pub is_session_active: bool,
    pub is_queued: bool,
    pub is_suspended: bool,
    /// The task's own agent works. The button pauses that one, so it never shows the Designer's work as its own.
    pub is_thinking: bool,
    /// The task's own agent waits for the person.
    pub is_idle: bool,
    /// It waits because its turn ended, and not because it asks something.
    pub turn_ended: bool,
    pub has_session_context: bool,
    pub is_in_done: bool,
    pub can_show_changes: bool,
}

/// What the stores say, without anything being drawn.
#[must_use]
pub fn task_session_state(state: &SessionState, input: &TaskSessionInput) -> TaskSessionState {
    let role = input.current_swimlane_role;
    let session = find_session_for_task(&state.sessions, &input.task.id)
        // A card that is back in To Do can have the row of its old session.
        .filter(|session| lane_holds_session(role) || is_live_session_status(session.status));
    let session_id = session.map(|session| session.id.as_str());
    let shown =
        shown_activity_session_id(state, &input.task.id, session_id).filter(|id| !id.is_empty());
    let display_state = get_task_progress(TaskProgressInputs {
        session: session.map(|session| &**session),
        usage: session_id
            .and_then(|id| state.session_usage.get(id))
            .map(|usage| &**usage),
        activity: shown.and_then(|id| state.session_activity.get(id).copied()),
        spawn_progress_label: state.spawn_progress.get(&input.task.id).map(String::as_str),
    });
    let kind = SessionDisplayKind::from(&display_state);
    // `display_state` can show the Designer's activity, as the card does. An agent that has told nothing yet is idle.
    let activity = matches!(display_state, SessionDisplayState::Running { .. }).then(|| {
        let own = session_id.and_then(|id| state.session_activity.get(id).copied());
        own.unwrap_or(ActivityState::Idle)
    });
    let is_in_done = role == Some(SwimlaneRole::Done);
    TaskSessionState {
        session: session.cloned(),
        can_toggle: session_toggle_offer(session_lifecycle_phase(kind), role, &input.task)
            .is_some_and(SessionToggleOffer::is_live),
        is_session_active: is_active_kind(kind),
        is_queued: kind == SessionDisplayKind::Queued,
        is_suspended: kind == SessionDisplayKind::Suspended,
        is_thinking: is_active(activity),
        is_idle: requires_user_interaction(activity),
        turn_ended: activity == Some(ActivityState::Idle),
        has_session_context: !input.is_archived && has_session_lifecycle(kind),
        is_in_done,
        can_show_changes: !input.is_archived && !input.is_in_todo && !is_in_done,
        display_state,
    }
}

/// [`task_session_state`], and what the window does about the session while it shows it: it takes the terminal,
/// has it take its size, and asks once whether a paused session runs after all.
#[must_use]
pub fn use_task_session_state(input: TaskSessionInput) -> TaskSessionState {
    let app = use_task_detail_app();
    let project_id = use_task_detail_host().project_id;
    let state = use_shown(&SESSIONS, input.clone(), task_session_state);
    let session_id = state.session.as_ref().map(|session| session.id.clone());
    let status = state.session.as_ref().map(|session| session.status);

    use_effect_on((session_id.clone(), input.dormant), {
        let replica = app.replica.clone();
        move |(session_id, dormant)| {
            let session_id = session_id.clone().filter(|id| !id.is_empty() && !dormant)?;
            replica.claim_dialog_session(&session_id);
            Some(Subscription::new(move || {
                replica.release_dialog_session(&session_id)
            }))
        }
    });
    use_effect_on(status, {
        let app = app.clone();
        move |status| {
            let page = Rc::clone(&app.page);
            (*status == Some(SessionStatus::Running))
                .then(|| app.after(REFIT_AFTER_START_MS, move || page.refit_terminals()))
        }
    });
    use_effect_on((input.is_editing, session_id.clone()), {
        let app = app.clone();
        move |(_, session_id)| {
            let page = Rc::clone(&app.page);
            let has_session = session_id.is_some();
            has_session.then(|| app.after(REFIT_AFTER_CHANGE_MS, move || page.refit_terminals()))
        }
    });
    let probed = use_hook(|| Rc::new(RefCell::new(None::<(String, String)>)));
    let task_id = input.task.id.clone();
    use_effect_on(
        (session_id, status, task_id, project_id),
        move |(session_id, status, task_id, project_id)| {
            let session_id = session_id
                .as_ref()
                .filter(|_| *status == Some(SessionStatus::Suspended));
            let Some(session_id) = session_id else {
                return;
            };
            let key = (task_id.clone(), session_id.clone());
            if probed.borrow().as_ref() == Some(&key) {
                return;
            }
            probed.replace(Some(key));
            let reconciled = app.replica.reconcile_session(task_id, Some(project_id));
            drop(app.start(async move {
                if let Err(error) = reconciled.await {
                    tracing::warn!(
                        "[useTaskSessionState] reconcile probe failed {}",
                        error.message
                    );
                }
            }));
        },
    );
    state
}
