//! What the session manager reports of a terminal that went wrong.

use std::sync::Arc;

use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ChokepointReporter, ErrorReports};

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
