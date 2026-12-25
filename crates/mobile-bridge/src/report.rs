//! Where the phone link's own failures are reported.

use std::sync::Arc;

use kangentic_analytics_push::analytics::caught::{Caught, Facts};
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics_push::mobile_bridge::report::{BridgeReport, BridgeReports, Failure};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_content::error_reporting::refusal::RefusalError;

/// `mobileBridgeReporter`: each kind of failure once in a run, and never an expected one.
pub struct MobileBridgeReporter(ChokepointReporter);

impl MobileBridgeReporter {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("mobile_bridge", reports))
    }
}

/// A failure as the error reports read it.
#[must_use]
pub fn caught(failure: &Failure) -> Caught {
    let error = CaughtError {
        name: Some(failure.name.clone()),
        message: failure.message.clone(),
        code: failure.code.map(|code| ErrorCode::Text(code.to_owned())),
        ..CaughtError::default()
    };
    let facts = Facts {
        error,
        // A refusal is an answer to the user. A failure here has a name and no class to tell it by.
        is_user_configuration: failure.name == RefusalError::NAME,
        ..Facts::default()
    };
    Caught::new(facts, failure.cause.as_deref().map(caught))
}

impl BridgeReports for MobileBridgeReporter {
    fn report(&self, report: BridgeReport) {
        let details = ChokepointDetails {
            tags: report
                .tags
                .into_iter()
                .map(|(name, value)| (name.to_owned(), value))
                .collect(),
            fingerprint: report.fingerprint,
            ..ChokepointDetails::default()
        };
        self.0.report(&caught(&report.failure), details);
    }
}
