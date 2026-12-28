//! `interactive-terminal`: keys from the phone, and the size of its screen.

use std::rc::Rc;

use kangentic_automations::app::Failure;
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::payloads::{
    CapabilityRequestPayload, InteractiveTerminalAction, InteractiveTerminalResponse,
    parse_capability_request_payload,
};
use kangentic_pty_lifecycle::session_row::Grid;
use kangentic_shared_domain::js::{first_units, length};
use kangentic_shared_domain::sessions::is_shell_pane_session;
use kangentic_shared_types::PtyResizeOrigin;
use serde_json::Value;

use super::session_refusals::{not_accepting_input, unknown_session};
use super::terminal_size_guard::{arm_terminal_size_guard, release_terminal_size_guard};
use crate::app::PhoneApp;
use crate::capability_router::Answer;
use crate::session::subscription_registry::SubscriptionRegistry;

/// # Errors
/// When the payload is bad.
pub fn interactive_terminal(
    app: &PhoneApp,
    subscriptions: &Rc<SubscriptionRegistry>,
    payload: &Value,
) -> Result<Answer, Failure> {
    let payload = parse_capability_request_payload(CapabilityVerb::InteractiveTerminal, payload)?;
    let CapabilityRequestPayload::InteractiveTerminal(request) = payload else {
        return Ok(Answer::Done(None));
    };
    let session_id = &request.session_id;
    let session = app.sessions.session(session_id);
    let Some(session) = session.filter(|session| !is_shell_pane_session(session)) else {
        return Ok(unknown_session(session_id));
    };
    if request.action == InteractiveTerminalAction::ReleaseSize {
        release_terminal_size_guard(session_id, subscriptions);
        return Answer::done(&InteractiveTerminalResponse::ReleaseSize { released: true });
    }
    if !app.sessions.is_writable(session_id) {
        return Ok(not_accepting_input(&session));
    }
    match request.action {
        InteractiveTerminalAction::Resize { dimensions } => {
            // The guard comes first, so whatever ends the phone's link from here on gives the size back.
            arm_terminal_size_guard(session_id, &app.sessions, subscriptions);
            let size = Grid {
                cols: dimensions.cols.into(),
                rows: dimensions.rows.into(),
            };
            let cols_changed = app
                .sessions
                .resize(session_id, size, PtyResizeOrigin::Mobile);
            Answer::done(&InteractiveTerminalResponse::Resize {
                resized: true,
                cols_changed,
            })
        }
        InteractiveTerminalAction::Write { data } => {
            if let Some(prompt) = app.sessions.open_prompt(session_id) {
                let tool = prompt.awaited_tool_id.as_deref();
                tracing::info!(
                    "[mobile-bridge] Phone typed {} byte(s) into session {} while a permission prompt read open (tool {}).",
                    length(&data),
                    first_units(session_id, 8),
                    tool.map_or("unknown", |tool| first_units(tool, 12)),
                );
            }
            app.sessions.write(session_id, &data);
            Answer::done(&InteractiveTerminalResponse::Write { written: true })
        }
        InteractiveTerminalAction::ReleaseSize => Ok(Answer::Done(None)),
    }
}
