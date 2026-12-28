//! What the terminal host reads of an adapter, put together from the functions of the agent's crate.

use std::rc::Rc;

use kangentic_agent_common::clock::{Clock as _, SystemClock};
use kangentic_agent_launch::terminal::ProgramStatusParser;
use kangentic_pty_host::core::agent::{
    OutputActivity, StreamParser, StreamTelemetry, TerminalAgent,
};
use kangentic_shared_types::ProgramStatusFacts;

/// An agent whose output is read. What it lacks stays as [`Reader::of`] has it.
pub(crate) struct Reader {
    pub first_output: fn(&str) -> bool,
    /// `sessionId.fromOutput`
    pub session_id: Option<fn(&str) -> Option<String>>,
    /// `streamOutput.createParser`
    pub stream: Option<Box<dyn Fn() -> Box<dyn StreamParser>>>,
    /// `activity.detectIdle`. An agent without it answers that nothing shows an idle prompt.
    pub idle: fn(&str) -> bool,
}

impl Reader {
    pub(crate) fn of(first_output: fn(&str) -> bool) -> Self {
        Self {
            first_output,
            session_id: None,
            stream: None,
            idle: |_| false,
        }
    }
}

impl TerminalAgent for Reader {
    fn detects_first_output(&self, data: &str) -> bool {
        (self.first_output)(data)
    }

    fn prints_session_id(&self) -> bool {
        self.session_id.is_some()
    }

    fn session_id_from_output(&self, text: &str) -> Option<String> {
        self.session_id.and_then(|find| find(text))
    }

    fn stream_parser(&self) -> Option<Box<dyn StreamParser>> {
        self.stream.as_ref().map(|create| create())
    }

    /// Every agent but the one whose hooks alone tell it is guessed from its output too.
    fn output_activity(&self) -> Option<Rc<dyn OutputActivity>> {
        Some(Rc::new(IdlePrompt(self.idle)))
    }
}

struct IdlePrompt(fn(&str) -> bool);

impl OutputActivity for IdlePrompt {
    fn detects_idle(&self, data: &str) -> bool {
        (self.0)(data)
    }
}

/// The reader of an agent that writes status records into its output.
pub(crate) struct StatusRecords(pub ProgramStatusParser);

impl StreamParser for StatusRecords {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry {
        StreamTelemetry {
            usage: None,
            events: self.0.parse_telemetry(data, SystemClock.now_ms().into()),
        }
    }

    fn status_facts(&self) -> Option<&ProgramStatusFacts> {
        Some(self.0.status_facts())
    }
}
