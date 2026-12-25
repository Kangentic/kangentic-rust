//! `GooseAdapter.runtime`.

use std::rc::Rc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agents_opencode_goose::goose::GooseAdapter;
use kangentic_pty_host::core::agent::TerminalAgent;

use crate::parts::{Runtime, StatusFile};
use crate::terminal::{Reader, StatusRecords};

pub(crate) fn runtime() -> Runtime {
    Runtime {
        status_file: Some(StatusFile::of_events(GooseAdapter::parse_event)),
        stream_suppresses_output_guess: GooseAdapter::STREAM_SUPPRESSES_PTY_FALLBACK,
        ..Runtime::of(ActivitySource::HooksAndPty)
    }
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader {
        stream: Some(Box::new(|| {
            Box::new(StatusRecords(GooseAdapter::create_stream_parser()))
        })),
        ..Reader::of(GooseAdapter::detect_first_output)
    })
}
