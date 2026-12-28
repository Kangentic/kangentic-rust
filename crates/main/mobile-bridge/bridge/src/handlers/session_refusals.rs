//! Why a phone cannot write to a session. The phone acts on the code, so each reason is said in one place.

use kangentic_automations::held_messages::AGENT_STARTING_REFUSAL;
use kangentic_mobile_bridge_relay::uploads::paste::PasteRefusal;
use kangentic_protocol::wire::messages::CapabilityErrorCode;
use kangentic_shared_domain::sessions::is_live_session_status;
use kangentic_shared_types::Session;

use crate::capability_router::{Answer, Refusal};

/// The phone closes the session it shows.
#[must_use]
pub fn unknown_session(session_id: &str) -> Answer {
    Answer::refused_with(
        CapabilityErrorCode::UnknownSession,
        format!("No such session: {session_id}"),
    )
}

/// Only a session that is over is unknown. One that waits for its turn will take input.
#[must_use]
pub fn not_accepting_input(session: &Session) -> Answer {
    let is_over = !is_live_session_status(session.status);
    Answer::Refused(Refusal {
        error: format!(
            "Session is not accepting input (not running): {}",
            session.id
        ),
        code: is_over.then_some(CapabilityErrorCode::UnknownSession),
        payload: None,
    })
}

/// The phone tries again by itself.
#[must_use]
pub fn session_starting() -> Answer {
    Answer::refused_with(CapabilityErrorCode::SessionStarting, AGENT_STARTING_REFUSAL)
}

#[must_use]
pub fn paste_refused(refusal: &PasteRefusal) -> Answer {
    match refusal {
        PasteRefusal::PasteModeOff | PasteRefusal::PermissionPrompt => {
            Answer::refused("The agent has a prompt or dialog open; send the files once it closes")
        }
        PasteRefusal::NotOnHost { reason } => Answer::refused_with(
            CapabilityErrorCode::UploadNotOnHost,
            format!("The upload could not be copied to the session's host: {reason}"),
        ),
    }
}
