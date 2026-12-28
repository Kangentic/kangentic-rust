//! Whether a task's agent can be paused or resumed, and why not.
//!
//! A column's role that this version does not know counts as none, so hand over `role.known()`.

use indexmap::{IndexMap, IndexSet};
use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{SessionStatus, StringEnum, SwimlaneRole, Task};
use serde::Serialize;

use super::{SessionRow, is_live_session_status};
use crate::text_enum::text_enum;

/// The columns with no Resume.
pub const RESUME_HIDDEN_ROLES: [SwimlaneRole; 2] = [SwimlaneRole::Todo, SwimlaneRole::Done];

text_enum! {
    /// Why a task's agent cannot be resumed.
    pub enum ResumeBlockReason {
        Todo = "todo",
        Done = "done",
        Archived = "archived",
    }
}

impl ResumeBlockReason {
    /// Why, and what to do. Its `english()` is what an agent reads.
    #[must_use]
    pub const fn message(self) -> Message {
        match self {
            Self::Todo => {
                msg!("This task is in To Do. Move it to another column to start its agent.")
            }
            Self::Done => {
                msg!("This task is complete. Move it out of Done to continue working on it.")
            }
            Self::Archived => {
                msg!("This task is archived. Restore it to the board to continue working on it.")
            }
        }
    }

    /// Why, for a toast that already says what failed.
    #[must_use]
    pub const fn toast_body(self) -> Message {
        match self {
            Self::Todo => msg!("The task is in To Do."),
            Self::Done => msg!("The task is in Done."),
            Self::Archived => msg!("The task is archived."),
        }
    }

    /// The reason a [`message`](Self::message) in English gives.
    #[must_use]
    pub fn from_english(message: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|reason| reason.message().english() == message)
    }
}

#[must_use]
pub fn resume_block_reason(
    lane_role: Option<SwimlaneRole>,
    is_archived: bool,
) -> Option<ResumeBlockReason> {
    match lane_role {
        Some(SwimlaneRole::Todo) => Some(ResumeBlockReason::Todo),
        Some(SwimlaneRole::Done) => Some(ResumeBlockReason::Done),
        None => is_archived.then_some(ResumeBlockReason::Archived),
    }
}

#[must_use]
pub fn resume_block_reason_for_task(
    task: &Task,
    lane_role: Option<SwimlaneRole>,
) -> Option<ResumeBlockReason> {
    let is_archived = task.archived_at.as_ref().is_some_and(|at| !at.is_empty());
    resume_block_reason(lane_role, is_archived)
}

#[must_use]
pub fn is_paused_task_session(session: &impl SessionRow) -> bool {
    session.status() == SessionStatus::Suspended && !session.is_transient()
}

/// Which tasks have a live agent, and the paused session of those that have none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TaskSessionStates<'a> {
    pub live_task_ids: IndexSet<&'a str>,
    pub paused_session_id_by_task_id: IndexMap<&'a str, &'a str>,
}

#[must_use]
pub fn task_session_states_of<'a, Row: SessionRow + 'a>(
    sessions: impl IntoIterator<Item = &'a Row>,
) -> TaskSessionStates<'a> {
    let mut states = TaskSessionStates::default();
    for session in sessions {
        let task_id = session.task_id();
        if task_id.is_empty() {
            continue;
        }
        if is_paused_task_session(session) {
            states
                .paused_session_id_by_task_id
                .insert(task_id, session.id());
        } else if is_live_session_status(session.status()) {
            states.live_task_ids.insert(task_id);
        }
    }
    let live = &states.live_task_ids;
    states
        .paused_session_id_by_task_id
        .retain(|task_id, _| !live.contains(task_id));
    states
}

#[must_use]
pub fn is_task_paused<Row: SessionRow>(sessions: &[Row], task_id: &str) -> bool {
    let of_task = sessions
        .iter()
        .filter(|session| session.task_id() == task_id);
    !task_session_states_of(of_task)
        .paused_session_id_by_task_id
        .is_empty()
}

text_enum! {
    pub enum SessionLifecyclePhase {
        Active = "active",
        Paused = "paused",
        Ended = "ended",
    }
}

/// What the button that pauses and resumes a task's agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(
    tag = "direction",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionToggleOffer {
    Pause,
    Resume {
        /// Why the button is off.
        block_reason: Option<ResumeBlockReason>,
    },
}

impl SessionToggleOffer {
    /// Whether the button can be pressed.
    #[must_use]
    pub const fn is_live(self) -> bool {
        matches!(self, Self::Pause | Self::Resume { block_reason: None })
    }
}

/// The button of a task, when it has one.
#[must_use]
pub fn session_toggle_offer(
    phase: SessionLifecyclePhase,
    lane_role: Option<SwimlaneRole>,
    task: &Task,
) -> Option<SessionToggleOffer> {
    if lane_role == Some(SwimlaneRole::Todo) {
        return None;
    }
    match phase {
        SessionLifecyclePhase::Active => Some(SessionToggleOffer::Pause),
        SessionLifecyclePhase::Paused => Some(SessionToggleOffer::Resume {
            block_reason: resume_block_reason_for_task(task, lane_role),
        }),
        SessionLifecyclePhase::Ended => None,
    }
}

#[must_use]
pub fn is_resume_offered(
    has_paused_session: bool,
    task: &Task,
    lane_role: Option<SwimlaneRole>,
) -> bool {
    has_paused_session && resume_block_reason_for_task(task, lane_role).is_none()
}

#[must_use]
pub fn is_pause_offered(has_live_session: bool, lane_role: Option<SwimlaneRole>) -> bool {
    has_live_session && lane_role != Some(SwimlaneRole::Todo)
}
