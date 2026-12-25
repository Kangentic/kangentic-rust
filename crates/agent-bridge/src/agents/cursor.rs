//! `CursorAdapter.runtime`.

use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agents_copilot_kimi_cursor::cursor::{
    CursorAdapter, CursorModels, CursorStreamParser, cursor_session_id_from_hook, parse_cursor_hook_event,
};
use kangentic_pty_host::core::agent::{StreamParser, StreamTelemetry, TerminalAgent};

use crate::parts::{Runtime, SessionId, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime() -> Runtime {
    Runtime {
        status_file: Some(StatusFile::of_events(parse_cursor_hook_event)),
        session_id: Some(SessionId {
            from_hook: Some(cursor_session_id_from_hook),
            from_output: Some(CursorAdapter::session_id_from_output),
            ..SessionId::default()
        }),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

/// The host asks no Cursor for its models, so the names it knows stay none, as in the original's host.
pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    let models = Arc::<CursorModels>::default();
    Rc::new(Reader {
        session_id: Some(CursorAdapter::session_id_from_output),
        stream: Some(Box::new(move || {
            let parser = CursorStreamParser::new(Arc::clone(&models), Arc::new(SystemClock));
            Box::new(CursorOutput(parser))
        })),
        ..Reader::of(CursorAdapter::detect_first_output)
    })
}

struct CursorOutput(CursorStreamParser);

impl StreamParser for CursorOutput {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry {
        let told = self.0.parse_telemetry(data).unwrap_or_default();
        StreamTelemetry {
            usage: told.usage,
            events: told.events,
        }
    }
}
