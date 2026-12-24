//! `history-view-report.ts`: an agent's own view of its history that the app no longer knows by its look.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::Arc;

use kangentic_agent_launch::launch::cli_version_tag;
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use kangentic_analytics_push::analytics::run_state::Tags;

use super::launch::facts::{PutTag, place_tag_of};
use crate::registry::ManagedSession;

/// Reports it once for each agent in a run. The app has one.
pub struct HistoryViewReports {
    errors: Arc<dyn ErrorReports>,
    reported: RefCell<HashSet<String>>,
}

impl HistoryViewReports {
    #[must_use]
    pub fn new(errors: Arc<dyn ErrorReports>) -> Self {
        Self {
            errors,
            reported: RefCell::default(),
        }
    }

    /// `reportUnrecognizedHistoryView(session)`
    pub fn report_unrecognized(&self, session: &ManagedSession) {
        let agent = session.agent_name.as_deref().unwrap_or("unknown");
        if !self.reported.borrow_mut().insert(agent.to_owned()) {
            return;
        }
        let mut tags = Tags::new();
        tags.put("source", "history_view");
        tags.put("agent", agent);
        tags.put(
            "agent_cli_version",
            cli_version_tag(session.agent_cli_version.as_deref()),
        );
        tags.put("place", place_tag_of(session).as_str());
        let details = ReportDetails {
            tags,
            fingerprint: Some(vec!["history-view".to_owned(), agent.to_owned()]),
            // The terminal shows the view all the same. Only the app's own buttons for it are missing.
            level: ReportLevel::Warning,
            ..ReportDetails::default()
        };
        let error = Caught::named("Error", "Agent history view was not recognized");
        self.errors.report_handled_error(&error, details);
    }
}
