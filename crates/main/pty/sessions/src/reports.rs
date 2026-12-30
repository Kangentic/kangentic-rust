//! What the session manager reports of a terminal that went wrong.

pub mod abandoned;
pub mod history_view;
pub mod launch;
pub mod network;
pub mod output_class;
pub mod task_reap;

use std::sync::Arc;

use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ChokepointReporter, ErrorReports};
use kangentic_pty_host::request_errors::HOST_STDERR_SETTLE;
use kangentic_pty_host::scheduling_gap::{GapMark, GapSource, SchedulingGap};
use kangentic_pty_lifecycle::main_thread::MainThread;

use crate::turns::{Answer, begin};

/// `sessionManagerReporter`. The app makes one, because it reports each kind of failure once per run.
#[must_use]
pub fn session_manager_reporter(reports: Arc<dyn ErrorReports>) -> ChokepointReporter {
    ChokepointReporter::new("session_manager", reports)
}

/// An error in a log line, as `console` starts it.
pub(crate) fn logged(error: &Caught) -> String {
    match &error.error().name {
        Some(name) => format!("{name}: {error}"),
        None => error.to_string(),
    }
}

/// `settledHostGapSince(mark)`: whether the system left the terminal host unscheduled since the mark. The host
/// says so once it runs again, so a no is asked twice.
///
/// `pty-host` has the same wait on tokio's clock. This one is on the main thread's timers.
pub(crate) fn settled_host_gap(
    main: &MainThread,
    host_gap: &Arc<dyn GapSource>,
    mark: Option<GapMark>,
) -> Answer<SchedulingGap> {
    let (waiting, host_gap) = (main.clone(), host_gap.clone());
    begin(main, async move {
        let Some(mark) = mark.filter(|mark| mark.host_run.is_some()) else {
            return SchedulingGap::Unknown;
        };
        if host_gap.since(&mark) == SchedulingGap::Yes {
            return SchedulingGap::Yes;
        }
        waiting.sleep(HOST_STDERR_SETTLE).await;
        host_gap.since(&mark)
    })
}

#[cfg(test)]
mod log_line_tests {
    use super::*;

    /// A line of the log says what kind of error it was, and only its message when it has no kind.
    #[test]
    fn a_line_of_the_log_has_the_kind_of_an_error_when_there_is_one() {
        let named = Caught::named("TypeError", "it broke");
        assert_eq!(logged(&named), "TypeError: it broke");
        let mut facts = named.facts().clone();
        facts.error.name = None;
        assert_eq!(logged(&Caught::new(facts, None)), "it broke");
    }
}
