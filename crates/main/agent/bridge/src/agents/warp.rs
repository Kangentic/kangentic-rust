//! `WarpAdapter.runtime`.

use std::rc::Rc;

use kangentic_activity_tracking::ActivitySource;
use kangentic_agent_claude::warp::warp_adapter::shows_warp;
use kangentic_pty_host::core::agent::TerminalAgent;

use crate::parts::Runtime;
use crate::terminal::Reader;

pub(crate) const fn runtime() -> Runtime {
    Runtime::of(ActivitySource::Pty)
}

pub(crate) fn terminal() -> Rc<dyn TerminalAgent> {
    Rc::new(Reader::of(shows_warp))
}
