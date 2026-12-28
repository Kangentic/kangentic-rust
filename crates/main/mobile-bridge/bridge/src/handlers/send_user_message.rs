//! `send-user-message`: a message for an agent that runs, or for the next one of its task.

use std::rc::Rc;

use kangentic_automations::app::Failure;
use kangentic_mobile_bridge_relay::uploads::paste::{PasteError, paste_uploads_into_session};
use kangentic_mobile_bridge_relay::uploads::resolve::resolve_finished_uploads;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::messages::CapabilityErrorCode;
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, SendUserMessageRequest, SendUserMessageResponse,
    parse_capability_request_payload,
};
use kangentic_shared_domain::sessions::{is_live_session_status, is_shell_pane_session};
use kangentic_shared_types::Session;
use serde_json::Value;
use tokio::sync::oneshot;

use super::pull_request_checks::SharedChecks;
use super::session_refusals::{
    not_accepting_input, paste_refused, session_starting, unknown_session,
};
use crate::app::{Asked, PhoneApp};
use crate::capability_router::{Answer, Refusal};
use crate::phone_tasks::{Held, MessageToHold};

/// Whether the session's task can have a message held for it.
fn has_task(session: &Session) -> bool {
    session.transient != Some(true) && !session.task_id.is_empty() && !session.project_id.is_empty()
}

fn hold(app: &PhoneApp, session: &Session, text: String, is_sent_to_session: bool) -> Asked<Held> {
    app.actions.messages.hold(MessageToHold {
        project_id: session.project_id.clone(),
        task_id: session.task_id.clone(),
        text,
        sent_to_session: is_sent_to_session.then(|| session.id.clone()),
    })
}

fn delivered() -> Result<Answer, Failure> {
    Answer::done(&SendUserMessageResponse { delivered: true })
}

/// # Errors
/// When the payload is bad, a message cannot be held, or the terminal does not take it.
pub async fn send_user_message(
    app: &PhoneApp,
    checks: &Rc<SharedChecks>,
    device_id: &str,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::SendUserMessage, payload)?;
    let CapabilityRequestPayload::SendUserMessage(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let message = match request {
        SendUserMessageRequest::Message(message) => message,
        SendUserMessageRequest::PullRequestProblems(asked) => {
            return checks
                .answer_send(app, &asked.project_id, &asked.task_id)
                .await;
        }
    };
    let session_id = &message.session_id;
    let session = app.sessions.session(session_id);
    let Some(session) = session.filter(|session| !is_shell_pane_session(session)) else {
        return Ok(unknown_session(session_id));
    };
    let store = &app.actions.uploads.store;
    let uploads = match message.upload_ids.as_deref() {
        None | Some([]) => None,
        Some(ids) => match resolve_finished_uploads(store, ids, device_id, &session.project_id) {
            Ok(uploads) => Some(uploads),
            Err(refusal) => return Ok(Answer::refused_with(refusal.code(), refusal.to_string())),
        },
    };

    if !app.sessions.is_writable(session_id) {
        let is_live = is_live_session_status(session.status);
        if !has_task(&session) || (uploads.is_some() && is_live) {
            return Ok(not_accepting_input(&session));
        }
        if uploads.is_some() {
            return Ok(Answer::refused_with(
                CapabilityErrorCode::UploadNeedsLiveSession,
                "Files can be sent only to a running agent",
            ));
        }
        let held = hold(app, &session, message.text, is_live)?;
        return match (held, not_accepting_input(&session)) {
            // The phone acts on the code as before, and shows why.
            (Held::Refused { error }, Answer::Refused(refusal)) => {
                Ok(Answer::Refused(Refusal { error, ..refusal }))
            }
            _ => delivered(),
        };
    }
    if app.sessions.is_agent_starting(session_id) {
        if uploads.is_some() || !has_task(&session) {
            return Ok(session_starting());
        }
        return match hold(app, &session, message.text, true)? {
            Held::Refused { error } => Ok(Answer::refused(error)),
            Held::Kept => delivered(),
        };
    }

    let mut leading_packets = Vec::new();
    if let Some(uploads) = uploads {
        // The packets come out of the paste, because typing is this thread's work.
        let (packets, mut pasted) = oneshot::channel();
        let take_packets = Box::new(move |taken| {
            // The receiver is below.
            packets.send(taken).ok();
            Box::pin(async { Ok(()) }) as _
        });
        let sessions = &*app.actions.uploads.sessions;
        let paste =
            paste_uploads_into_session(sessions, store, session_id, &uploads, Some(take_packets));
        match paste.await {
            Ok(()) => leading_packets = pasted.try_recv().unwrap_or_default(),
            Err(PasteError::Refused(refusal)) => return Ok(paste_refused(&refusal)),
            Err(PasteError::Terminal(error)) => return Err(error),
        }
        if let Some(last) = leading_packets.last_mut()
            && !message.text.is_empty()
        {
            last.push(' ');
        }
    }
    let submitting = app
        .actions
        .messages
        .submit(session_id, &message.text, leading_packets);
    submitting.await?;
    delivered()
}
