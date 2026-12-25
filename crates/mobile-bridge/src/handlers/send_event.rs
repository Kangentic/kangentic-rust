//! Tells a phone of something it subscribed to.

use kangentic_mobile_protocol::events::event::BridgeEvent;
use kangentic_mobile_protocol::wire::framing::EncodeError;
use kangentic_mobile_protocol::wire::messages::BridgeMessage;

use crate::report::PhoneReports;
use crate::session::bridge_session::{BridgeSession, SendError};

const fn kind_of(event: &BridgeEvent) -> &'static str {
    match event {
        BridgeEvent::Transcript { .. } => "transcript",
        BridgeEvent::Activity { .. } => "activity",
        BridgeEvent::Terminal { .. } => "terminal",
        BridgeEvent::TerminalResize { .. } => "terminal-resize",
        BridgeEvent::Board { .. } => "board",
        BridgeEvent::Diff { .. } => "diff",
    }
}

/// Drops the event when the phone is not there. It reads everything again when it comes back.
///
/// An event that is too long is reported, because nobody else hears that it was dropped.
pub fn send_event(session: &BridgeSession, reports: &dyn PhoneReports, event: BridgeEvent) {
    if !session.is_established() {
        return;
    }
    let kind = kind_of(&event);
    let sent = session.send_message(&BridgeMessage::Event { event });
    if let Err(SendError::Encode(error @ (EncodeError::TooLong | EncodeError::TooLongBeforeCompression))) =
        sent
    {
        reports.failed(&error, &[("stage", "event_oversize"), ("event_kind", kind)]);
        tracing::warn!(%error, "[mobile-bridge/send-event] dropped oversize {kind} event");
    }
}
