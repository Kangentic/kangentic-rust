//! `CopilotAdapter.runtime`.

use std::rc::Rc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agents_copilot_kimi_cursor::copilot::{CopilotAdapter, CopilotStreamParser};
use kangentic_pty_host::core::agent::{StreamParser, StreamTelemetry, TerminalAgent};

use crate::parts::{Runtime, StatusFile};
use crate::terminal::Reader;

pub(crate) fn runtime() -> Runtime {
    Runtime {
        status_file: Some(StatusFile::of_events(CopilotAdapter::parse_event)),
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        stream: Some(Box::new(|| Box::<CopilotOutput>::default())),
        ..Reader::of(CopilotAdapter::detect_first_output)
    })
}

#[derive(Default)]
struct CopilotOutput(CopilotStreamParser);

impl StreamParser for CopilotOutput {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry {
        StreamTelemetry {
            usage: self.0.parse_telemetry(data),
            events: Vec::new(),
        }
    }
}
