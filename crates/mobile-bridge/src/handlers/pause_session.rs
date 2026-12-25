//! `pause-session`

use kangentic_automations::app::Failure;
use kangentic_mobile_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_mobile_protocol::wire::payloads::{
    CapabilityRequestPayload, PauseSessionResponse, parse_capability_request_payload,
};
use kangentic_shared_content::error_reporting::refusal::RefusalError;
use kangentic_shared_domain::js::first_units;
use serde_json::Value;
use tokio::sync::oneshot;

use super::after_answer::Named;
use super::known_project::resolve_known_project;
use crate::app::PhoneApp;
use crate::capability_router::Answer;
use crate::phone_tasks::PauseOutcome;

pub const PAUSE_SESSION_NOT_LIVE_MESSAGE: &str = "This task has no running session to pause.";

/// Answers once the pause is certain. The agent takes a few seconds to end.
///
/// # Errors
/// When the payload is bad, the task has no agent that runs, or the pause fails before it is certain.
pub async fn pause_session(app: &PhoneApp, payload: &Value) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::PauseSession, payload)?;
    let CapabilityRequestPayload::PauseSession(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let Some(project) = resolve_known_project(app.boards.projects(), &request.project_id)? else {
        return Ok(Answer::refused(format!(
            "No such project: {}",
            request.project_id
        )));
    };
    let named = Named {
        stage: "pause_after_accept",
        request: format!("pause-session {}", first_units(&request.task_id, 8)),
        after: "accept",
    };
    let (accept, accepted) = oneshot::channel();
    let on_accepted = Box::new(move || {
        // Nobody waits for it when the phone's request is gone.
        accept.send(()).ok();
    });
    let tasks = &app.actions.tasks;
    let pausing = tasks.pause(&project.project_id, &request.task_id, on_accepted);
    if named.until_certain(app, accepted, pausing).await? == Some(PauseOutcome::NotLive) {
        return Err(RefusalError::new(PAUSE_SESSION_NOT_LIVE_MESSAGE).into());
    }
    Answer::done(&PauseSessionResponse { ok: true })
}
