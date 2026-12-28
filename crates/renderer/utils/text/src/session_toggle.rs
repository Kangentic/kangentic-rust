//! Pausing and resuming a task's agent from a menu: what the row says, and what a failure says.

use futures_util::future::LocalBoxFuture;
use kangentic_i18n::t;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use kangentic_shared_domain::sessions::{
    ResumeBlockReason, SessionToggleOffer, session_toggle_offer,
};
use kangentic_shared_types::{Session, SessionDisplayState, SessionStatus, SwimlaneRole, Task};
use kangentic_ui_utils_board::open::{TimedToastInput, ToastVariant, Toasts};
use kangentic_ui_utils_board::task_progress::session_lifecycle_phase;
use serde::{Deserialize, Serialize};

use crate::open::IpcErrorTexts;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionToggleDirection {
    Pause,
    Resume,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionToggleState {
    Active,
    Queued,
    Suspended,
}

/// The Pause or Resume row of a task's menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionToggleRow {
    pub direction: SessionToggleDirection,
    pub session_state: SessionToggleState,
    /// Why the row is off.
    pub refusal: Option<String>,
}

/// The row of a task, when it has one.
#[must_use]
pub fn session_toggle_row_for(
    state: &SessionDisplayState,
    lane_role: Option<SwimlaneRole>,
    task: &Task,
) -> Option<SessionToggleRow> {
    let row = match session_toggle_offer(session_lifecycle_phase(state.into()), lane_role, task)? {
        SessionToggleOffer::Pause => SessionToggleRow {
            direction: SessionToggleDirection::Pause,
            session_state: match state {
                SessionDisplayState::Queued => SessionToggleState::Queued,
                _ => SessionToggleState::Active,
            },
            refusal: None,
        },
        SessionToggleOffer::Resume { block_reason } => SessionToggleRow {
            direction: SessionToggleDirection::Resume,
            session_state: SessionToggleState::Suspended,
            refusal: block_reason.map(|reason| reason.message().show()),
        },
    };
    Some(row)
}

/// Why a session did not pause or resume, as a toast's body.
#[must_use]
pub fn session_failure_body(error: &CaughtError, texts: &IpcErrorTexts) -> String {
    let reason = (texts.describe)(error, Some(""));
    match ResumeBlockReason::from_english(&reason) {
        Some(refusal) => refusal.toast_body().show(),
        None => (texts.as_sentence)(&reason),
    }
}

#[must_use]
pub fn session_toggle_failure_toast(
    direction: SessionToggleDirection,
    error: &CaughtError,
    texts: &IpcErrorTexts,
) -> TimedToastInput {
    TimedToastInput {
        title: match direction {
            SessionToggleDirection::Pause => t!("Couldn't pause session"),
            SessionToggleDirection::Resume => t!("Couldn't resume session"),
        },
        message: Some(session_failure_body(error, texts)),
        reported: Some((texts.was_reported)(error)),
        variant: ToastVariant::Warning,
    }
}

/// Says that a resume found the session still running, which is one the app had lost sight of.
pub fn toast_if_reconnected_resume(
    prior_session_id: Option<&str>,
    returned: Option<&Session>,
    toasts: &dyn Toasts,
) {
    let is_same = |session: &Session| {
        session.status == SessionStatus::Running && prior_session_id == Some(session.id.as_str())
    };
    if returned.is_some_and(is_same) {
        toasts.add_toast(TimedToastInput {
            title: t!("Reconnected"),
            message: Some(t!("The session was already running.")),
            reported: None,
            variant: ToastVariant::Info,
        });
    }
}

/// The sessions of the window (`useSessionStore`). A project id says which project's task it is, for one that is
/// not open.
pub trait TaskSessions {
    fn session_id_of_task(&self, task_id: &str) -> Option<String>;
    fn suspend_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<(), CaughtError>>;
    /// Gives the session that runs now.
    fn resume_session(
        &self,
        task_id: &str,
        project_id: Option<&str>,
    ) -> LocalBoxFuture<'static, Result<Option<Session>, CaughtError>>;
}

/// Pauses or resumes a task's agent, and shows a toast when that fails. `on_succeeded` runs when it did not.
pub async fn run_session_toggle(
    task_id: &str,
    direction: SessionToggleDirection,
    project_id: Option<&str>,
    sessions: &dyn TaskSessions,
    toasts: &dyn Toasts,
    texts: &IpcErrorTexts,
    on_succeeded: impl FnOnce(),
) {
    let toggled = match direction {
        SessionToggleDirection::Pause => sessions.suspend_session(task_id, project_id).await,
        SessionToggleDirection::Resume => {
            let prior_session_id = sessions.session_id_of_task(task_id);
            let returned = sessions.resume_session(task_id, project_id).await;
            returned.map(|returned| {
                toast_if_reconnected_resume(prior_session_id.as_deref(), returned.as_ref(), toasts);
            })
        }
    };
    match toggled {
        Ok(()) => on_succeeded(),
        Err(error) => {
            tracing::error!("Toggle session failed: {}", error.message);
            toasts.add_toast(session_toggle_failure_toast(direction, &error, texts));
        }
    }
}
