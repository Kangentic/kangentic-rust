//! `start-session`: starts a task's agent, or lets it go on because the person opened the task.

use kangentic_automations::app::Failure;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::wire::payloads::{
    CapabilityRequestPayload, StartSessionResponse, parse_capability_request_payload,
};
use kangentic_shared_domain::js::first_units;
use serde_json::Value;

use super::after_answer::Named;
use super::known_project::resolve_known_project;
use crate::app::PhoneApp;
use crate::capability_router::Answer;

/// Answers once the start is accepted, not once the agent runs.
///
/// # Errors
/// When the payload is bad, a database cannot be read, or the task cannot start.
pub async fn start_session(app: &PhoneApp, payload: &Value) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::StartSession, payload)?;
    let CapabilityRequestPayload::StartSession(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let Some(project) = resolve_known_project(app.boards.projects(), &request.project_id)? else {
        return Ok(Answer::refused(format!(
            "No such project: {}",
            request.project_id
        )));
    };
    let (project_id, task_id) = (&project.project_id, &request.task_id);
    let tasks = &app.actions.tasks;
    let short_id = first_units(task_id, 8);
    // Open is the only trigger there is.
    let (starting, stage, name) = if request.trigger.is_some() {
        let name = format!("start-session open {short_id}");
        (tasks.open(project_id, task_id), "open_after_accept", name)
    } else {
        let name = format!("start-session {short_id}");
        (tasks.start(project_id, task_id), "start_after_accept", name)
    };
    let start = starting.await?;
    if let Some(settled) = start.settled {
        let named = Named {
            stage,
            request: name,
            after: "accept",
        };
        named.leave(app, settled);
    }
    Answer::done(&StartSessionResponse {
        ok: true,
        outcome: start.outcome,
    })
}
