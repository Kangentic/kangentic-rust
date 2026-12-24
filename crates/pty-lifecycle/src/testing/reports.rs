//! Error reports that go into the log of a story, as `report <stage> <error name>`.

use std::sync::Arc;

use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ChokepointReporter, ErrorReports, ReportDetails};

use super::log::StoryLog;

struct LoggedReports(StoryLog);

impl ErrorReports for LoggedReports {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let name = error.error().name.clone().unwrap_or_default();
        let stage = details.tags.get("stage").cloned().unwrap_or_default();
        self.0.push(format!("report {stage} {name}"));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// The session manager's reporter. As the real one it reports each failure once.
pub fn session_manager_reporter(log: &StoryLog) -> Arc<ChokepointReporter> {
    let reports = Arc::new(LoggedReports(log.clone()));
    Arc::new(ChokepointReporter::new("session_manager", reports))
}
