//! Which agent takes what a person sends from the Artifacts view.

use kangentic_shared_content::artifacts::design_agent_choice::design_agent_choice;
use kangentic_shared_types::{SessionStatus, Task};
use kangentic_ui_hooks::reactive::use_store;
use kangentic_ui_stores_board::sessions::find_session_for_task;

use crate::app::use_artifacts_app;

/// Who takes a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactAgent {
    pub available: bool,
    pub design_agent: Option<String>,
    pub task_agent: Option<String>,
}

/// What [`resolve_artifact_agent`] decides from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactAgentInput {
    pub design_agent: Option<String>,
    pub task_agent: Option<String>,
    pub session_status: Option<SessionStatus>,
    /// The task's agent is starting.
    pub spawning: bool,
    /// The list of sessions is in.
    pub hydrated: bool,
}

/// The Design agent takes every message. Without one, the task's own agent does while it has a session.
#[must_use]
pub fn resolve_artifact_agent(input: ArtifactAgentInput) -> ArtifactAgent {
    let has_session = matches!(
        input.session_status,
        Some(SessionStatus::Running | SessionStatus::Queued | SessionStatus::Suspended)
    );
    ArtifactAgent {
        available: input.design_agent.is_some() || !input.hydrated || input.spawning || has_session,
        design_agent: input.design_agent,
        task_agent: input.task_agent,
    }
}

/// The agent chosen for designs in the settings, if any.
#[must_use]
pub fn use_design_agent() -> Option<String> {
    let app = use_artifacts_app();
    use_store(app.configs.store(), |state| {
        design_agent_choice(state.config.artifacts.as_ref()).agent
    })
}

/// Who takes a message about a task's artifacts now.
#[must_use]
pub fn use_artifact_agent(project_id: &str, task: &Task) -> ArtifactAgent {
    let app = use_artifacts_app();
    let design_agent = use_design_agent();
    let project_id = project_id.to_owned();
    let default_agent = use_store(app.projects.store(), move |state| {
        state
            .project(&project_id)
            .map(|project| project.default_agent.clone())
    });
    let task_id = task.id.clone();
    let (session_status, spawning, hydrated) = use_store(app.sessions.store(), move |state| {
        (
            find_session_for_task(&state.sessions, &task_id).map(|session| session.status),
            state.spawn_progress.contains_key(&task_id),
            state.sessions_hydrated,
        )
    });
    resolve_artifact_agent(ArtifactAgentInput {
        design_agent,
        task_agent: task.agent.clone().or(default_agent),
        session_status,
        spawning,
        hydrated,
    })
}
