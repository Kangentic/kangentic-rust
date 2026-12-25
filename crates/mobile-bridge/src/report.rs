//! Where the phone link's own failures are reported.

use std::error::Error;
use std::rc::Rc;
use std::sync::Arc;

use kangentic_agent_common::agent::agent_cli_not_found::AgentCliNotFoundError;
use kangentic_analytics_push::analytics::caught::{Caught, Facts};
use kangentic_analytics_push::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_analytics_push::mobile_bridge::report::{BridgeReport, BridgeReports, Failure};
use kangentic_analytics_push::mobile_bridge::transport::relay_client::{RelayClientError, RelayDialError};
use kangentic_app_messages::command_terminals::CommandTerminalStartError;
use kangentic_automations::app::{ErrorFacts, FixedTags};
use kangentic_mobile_protocol::wire::PayloadError;
use kangentic_mobile_protocol::wire::framing::EncodeError;
use kangentic_search_index::calls::CallError;
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_content::error_reporting::refusal::RefusalError;

use crate::identity::IdentityError;

/// `mobileBridgeReporter`: each kind of failure once in a run, and never an expected one.
pub struct MobileBridgeReporter(ChokepointReporter);

impl MobileBridgeReporter {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>) -> Self {
        Self(ChokepointReporter::new("mobile_bridge", reports))
    }
}

/// An error whose class says that the user has to change something. No report is sent of it.
fn user_configuration(name: &str, error: &(dyn Error + 'static)) -> Caught {
    let facts = Facts {
        error: CaughtError {
            name: Some(name.to_owned()),
            message: error.to_string(),
            ..CaughtError::default()
        },
        is_user_configuration: true,
        ..Facts::default()
    };
    Caught::new(facts, None)
}

/// A failure of the rest of the app as the error reports read it. `facts` knows every other class.
#[must_use]
pub fn caught_error(error: &(dyn Error + 'static), facts: &dyn ErrorFacts) -> Caught {
    if let Some(caught) = error.downcast_ref::<Caught>() {
        return caught.clone();
    }
    // The protocol throws no class of its own.
    if error.is::<PayloadError>() || error.is::<EncodeError>() {
        return Caught::named("Error", &error.to_string());
    }
    if let Some(IdentityError::Storage(error)) = error.downcast_ref() {
        return facts.caught(error);
    }
    if error.is::<IdentityError>() {
        return caught(&Failure::of(error));
    }
    if error.is::<RelayDialError>() {
        return Caught::named(RelayDialError::NAME, &error.to_string());
    }
    if let Some(RelayClientError::InvalidUrl(_)) = error.downcast_ref() {
        return Caught::named("TypeError", &error.to_string());
    }
    if error.is::<AgentCliNotFoundError>() {
        return user_configuration(AgentCliNotFoundError::NAME, error);
    }
    match error.downcast_ref::<CallError>() {
        Some(CallError::Unavailable(message)) => return Caught::named("RetrievalUnavailableError", message),
        Some(CallError::Failed(failure)) => {
            let error = CaughtError {
                name: Some(failure.name.clone().unwrap_or_else(|| "Error".to_owned())),
                message: failure.message.clone(),
                code: failure.code.clone().map(ErrorCode::Text),
                ..CaughtError::default()
            };
            let facts = Facts {
                error,
                ..Facts::default()
            };
            return Caught::new(facts, None);
        }
        None => {}
    }
    if let Some(refused) = error.downcast_ref::<CommandTerminalStartError>() {
        return Caught::named(refused.name(), &refused.to_string());
    }
    if error.is::<RefusalError>() {
        return caught(&Failure::named(RefusalError::NAME, &error.to_string()));
    }
    facts.caught(error)
}

/// Where a part of an answer that could not be read is reported.
pub trait PhoneReports {
    fn failed(&self, error: &(dyn Error + 'static), tags: FixedTags<'_>);
}

/// The same reporter as the rest of the phone link, so a kind of failure still goes out once.
pub struct HandlerReports {
    pub reporter: Arc<MobileBridgeReporter>,
    pub facts: Rc<dyn ErrorFacts>,
}

impl PhoneReports for HandlerReports {
    fn failed(&self, error: &(dyn Error + 'static), tags: FixedTags<'_>) {
        let details = ChokepointDetails {
            tags: tags
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
            ..ChokepointDetails::default()
        };
        self.reporter
            .0
            .report(&caught_error(error, &*self.facts), details);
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
