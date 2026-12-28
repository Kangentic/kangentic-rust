//! What the host asks of an agent about the output of its terminal. Each agent's adapter answers it.

use std::rc::Rc;

use kangentic_shared_types::{ProgramStatusFacts, SessionEvent, SessionUsagePatch};

/// The part of `AgentParser` that reads terminal output. What an adapter does not say, its agent does not have.
pub trait TerminalAgent {
    /// `detectFirstOutput`: whether this output shows that the agent is on the screen.
    fn detects_first_output(&self, data: &str) -> bool;

    /// `runtime.historyView`
    fn history_view(&self) -> Option<Rc<dyn HistoryView>> {
        None
    }

    /// `runtime.sessionId.fromOutput`: whether [`Self::session_id_from_output`] can ever find one.
    fn prints_session_id(&self) -> bool {
        false
    }

    /// The agent's own id for its session, when the text has it.
    fn session_id_from_output(&self, _text: &str) -> Option<String> {
        None
    }

    /// `runtime.streamOutput.createParser`: a reader for one session.
    fn stream_parser(&self) -> Option<Box<dyn StreamParser>> {
        None
    }

    /// `runtime.activity`, or `None` for an agent whose hooks tell it.
    fn output_activity(&self) -> Option<Rc<dyn OutputActivity>> {
        None
    }
}

/// `AgentHistoryView`: an agent's own view of its whole conversation, which it can write out below the prompt.
pub trait HistoryView {
    /// Opens the view from the prompt, and goes back to the prompt from it.
    fn toggle_keys(&self) -> &str;
    /// In the view, writes the conversation out as plain lines.
    fn write_out_keys(&self) -> &str;
    fn is_showing(&self, screen_rows: &[String]) -> bool;
}

/// `StreamOutputParser`
pub trait StreamParser {
    fn parse_telemetry(&mut self, data: &str) -> StreamTelemetry;

    /// `statusFacts`: what the agent's status records said so far.
    fn status_facts(&self) -> Option<&ProgramStatusFacts> {
        None
    }
}

/// What one chunk of output told.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamTelemetry {
    pub usage: Option<SessionUsagePatch>,
    pub events: Vec<SessionEvent>,
}

/// The activity strategy of an agent whose work is read off its output.
pub trait OutputActivity {
    /// `detectIdle`: whether this output says that the agent waits for the user.
    fn detects_idle(&self, data: &str) -> bool;
}

/// `resolveAgent(sessionId, agentName)`. It is asked again until it answers.
pub type ResolveAgent = Box<dyn Fn(&str, Option<&str>) -> Option<Rc<dyn TerminalAgent>>>;
