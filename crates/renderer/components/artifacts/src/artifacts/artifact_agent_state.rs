//! What the agent that works on a task's artifacts does now.

use dioxus::prelude::*;
use kangentic_shared_domain::activity_engine::is_active;
use kangentic_shared_types::{ActivityReason, ActivityState, Session, SessionStatus};
use kangentic_ui_board::activity::agent_wait::{agent_activity_mark, agent_wait_kind};
use kangentic_ui_common::marks::ActivityMarkName;
use kangentic_ui_common::page::Timeout;
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores::local_artifacts::{ArtifactBuilding, local_artifacts_key};
use kangentic_ui_stores_board::Shared;
use kangentic_ui_stores_board::screen::use_effect_on;
use kangentic_ui_stores_board::sessions::{find_session_for_task, select_design_agent_session};

use super::view::agent::artifact_agent::use_design_agent;
use crate::app::use_artifacts_app;

/// How long a message that arrived counts as being taken up.
const TAKING_UP_MS: i64 = 5_000;

/// Whether the session is a Design agent's.
pub(crate) fn is_design_session(session: &Session) -> bool {
    session
        .design_agent_for
        .iter()
        .flatten()
        .any(|task_id| !task_id.is_empty())
}

/// The session of the agent that takes messages: the Design agent's, else the task's own while it runs.
#[must_use]
pub fn select_artifact_agent_session(
    sessions: &[Shared<Session>],
    project_id: &str,
    task_id: &str,
    design_agent: Option<&str>,
) -> Option<Shared<Session>> {
    let design_session = select_design_agent_session(sessions, project_id, task_id);
    if design_session.is_some() || design_agent.is_some() {
        return design_session.cloned();
    }
    find_session_for_task(sessions, task_id)
        .filter(|own| own.status == SessionStatus::Running && own.project_id == project_id)
        .cloned()
}

/// A message that arrived. The next one to the same agent starts at another time.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Delivered {
    session_id: String,
    artifact_id: String,
    started_at: i64,
}

impl From<&ArtifactBuilding> for Delivered {
    fn from(building: &ArtifactBuilding) -> Self {
        Self {
            session_id: building.session_id.clone(),
            artifact_id: building.artifact_id.clone(),
            started_at: building.started_at,
        }
    }
}

fn use_message_on_its_way(
    project_id: Option<&str>,
    task_id: &str,
    session_id: Option<&str>,
) -> bool {
    let app = use_artifacts_app();
    let task_key = project_id.map(|project_id| local_artifacts_key(project_id, task_id));
    let (sending, delivered) = use_store(app.local_artifacts.store(), move |state| {
        let Some(task_key) = &task_key else {
            return (false, None);
        };
        let of_task = format!("{task_key}:");
        (
            state.sends.keys().any(|key| key.starts_with(&of_task)),
            state.building.get(task_key).map(Delivered::from),
        )
    });
    let mut settled = use_signal(|| None::<Delivered>);
    let ids = app.ids.clone();
    use_effect_on(delivered.clone(), move |delivered| {
        let delivered = delivered.clone()?;
        let left = (delivered.started_at + TAKING_UP_MS - ids.now()).max(0);
        Timeout::new(i32::try_from(left).unwrap_or(i32::MAX), move || {
            settled.set(Some(delivered))
        })
    });
    let Some(session_id) = session_id else {
        return false;
    };
    let is_taken_up = |delivered: &Delivered| {
        settled.read().as_ref() != Some(delivered) && delivered.session_id == session_id
    };
    sending || delivered.as_ref().is_some_and(is_taken_up)
}

/// The agent that takes messages about a task's artifacts, and what it does.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ArtifactAgentSession {
    pub session: Option<Shared<Session>>,
    pub activity: Option<ActivityState>,
    /// A message was sent, and the agent has not started on it.
    pub message_on_its_way: bool,
    /// The agent goes on only once a person answers.
    pub waits_on_person: bool,
}

/// [`ArtifactAgentSession`] of a task, kept up to date.
#[must_use]
pub fn use_artifact_agent_session(
    project_id: Option<&str>,
    task_id: &str,
    design_agent: Option<&str>,
) -> ArtifactAgentSession {
    let app = use_artifacts_app();
    let of = (
        project_id.map(str::to_owned),
        task_id.to_owned(),
        design_agent.map(str::to_owned),
    );
    let (session, activity) = use_store(app.sessions.store(), move |state| {
        let (project_id, task_id, design_agent) = &of;
        let session = project_id.as_ref().and_then(|project_id| {
            select_artifact_agent_session(
                &state.sessions,
                project_id,
                task_id,
                design_agent.as_deref(),
            )
        });
        let activity = session
            .as_ref()
            .and_then(|session| state.session_activity.get(&session.id).copied());
        (session, activity)
    });
    let takes_messages = session
        .as_ref()
        .filter(|session| is_design_session(session) == design_agent.is_some());
    let message_on_its_way = use_message_on_its_way(
        project_id,
        task_id,
        takes_messages.map(|session| session.id.as_str()),
    );
    let waits_on_person = session.as_ref().is_some_and(|session| {
        agent_wait_kind(activity, None).is_some() || session.start_stalled == Some(true)
    });
    ArtifactAgentSession {
        session,
        activity,
        message_on_its_way,
        waits_on_person,
    }
}

/// What a task's Design agent does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignerState {
    Working,
    /// It stopped at something only a person can answer.
    Asking,
    /// Its turn ended, or it never had one.
    Waiting,
}

/// What the Design agent does, or nothing where there is none at work.
#[must_use]
pub fn designer_state_of(agent: &ArtifactAgentSession) -> Option<DesignerState> {
    let session = agent
        .session
        .as_ref()
        .filter(|session| is_design_session(session))?;
    // A message on its way lies behind the question, so the person is still the one it waits for.
    if agent.waits_on_person {
        return Some(DesignerState::Asking);
    }
    if agent.message_on_its_way {
        return Some(DesignerState::Working);
    }
    if session.status != SessionStatus::Running {
        return None;
    }
    Some(if is_active(agent.activity) {
        DesignerState::Working
    } else {
        DesignerState::Waiting
    })
}

/// The mark in the Designer's bar.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DesignerMark<'a> {
    pub mark: ActivityMarkName,
    pub tone_class: &'static str,
    /// Why the agent does what it does, where that is about this state.
    pub reason: Option<&'a ActivityReason>,
}

/// The state decides, because the activity alone is wrong twice. It still says idle while a message is on its way, and
/// still says thinking when the start met a sign-in and asks.
#[must_use]
pub fn designer_mark(
    state: DesignerState,
    activity: Option<ActivityState>,
    reason: Option<&ActivityReason>,
) -> DesignerMark<'_> {
    if state == DesignerState::Working {
        return DesignerMark {
            mark: ActivityMarkName::AgentWorking,
            tone_class: "text-active",
            reason: reason.filter(|_| is_active(activity)),
        };
    }
    if state == DesignerState::Asking && agent_wait_kind(activity, reason).is_none() {
        return DesignerMark {
            mark: ActivityMarkName::AgentQuestion,
            tone_class: "text-attention",
            reason: None,
        };
    }
    DesignerMark {
        mark: agent_activity_mark(activity, reason),
        tone_class: "text-attention",
        reason,
    }
}

/// [`designer_state_of`] a task, kept up to date.
#[must_use]
pub fn use_designer_state(project_id: Option<&str>, task_id: &str) -> Option<DesignerState> {
    let design_agent = use_design_agent();
    designer_state_of(&use_artifact_agent_session(
        project_id,
        task_id,
        design_agent.as_deref(),
    ))
}
