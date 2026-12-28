//! Hands what a phone asks for to the part that does it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_automations::app::{ErrorFacts, Failure};
use kangentic_protocol::capabilities::verbs::CapabilityVerb;
use kangentic_protocol::wire::messages::{BridgeMessage, CapabilityErrorCode};
use serde::Serialize;
use serde_json::Value;
use tokio::task::yield_now;

use crate::report::caught_error;
use crate::session::bridge_session::BridgeSession;

/// What a phone asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityRequest {
    pub request_id: String,
    pub verb: CapabilityVerb,
    /// Not checked yet.
    pub payload: Value,
}

/// What it gets.
#[derive(Debug, Clone, PartialEq)]
pub enum Answer {
    /// With nothing more to say, or with what was asked for.
    Done(Option<Value>),
    Refused(Refusal),
}

/// Why it gets nothing.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    /// The text to show.
    pub error: String,
    /// What the phone acts on.
    pub code: Option<CapabilityErrorCode>,
    pub payload: Option<Value>,
}

impl Answer {
    /// # Errors
    /// When the payload cannot be written as JSON.
    pub fn done(payload: &impl Serialize) -> Result<Self, Failure> {
        Ok(Self::Done(Some(serde_json::to_value(payload)?)))
    }

    #[must_use]
    pub fn refused(error: impl Into<String>) -> Self {
        Self::Refused(Refusal {
            error: error.into(),
            code: None,
            payload: None,
        })
    }

    #[must_use]
    pub fn refused_with(code: CapabilityErrorCode, error: impl Into<String>) -> Self {
        Self::Refused(Refusal {
            error: error.into(),
            code: Some(code),
            payload: None,
        })
    }

    #[must_use]
    pub fn into_response(self, request_id: String) -> BridgeMessage {
        match self {
            Self::Done(payload) => BridgeMessage::CapabilityResponse {
                request_id,
                ok: true,
                payload,
                error: None,
                code: None,
            },
            Self::Refused(refusal) => BridgeMessage::CapabilityResponse {
                request_id,
                ok: false,
                payload: refusal.payload,
                error: Some(refusal.error),
                code: refusal.code.map(Into::into),
            },
        }
    }
}

/// `notGrantedResponse`: the code makes the phone forget the verb and show nothing.
#[must_use]
pub fn not_granted(verb: CapabilityVerb) -> Answer {
    Answer::refused_with(
        CapabilityErrorCode::NotGranted,
        format!("Device is not authorized for verb: {}", verb.as_str()),
    )
}

/// A handler that fails is reported, and the phone gets the message.
pub type Handling = LocalBoxFuture<'static, Result<Answer, Failure>>;
pub type CapabilityHandler = Rc<dyn Fn(CapabilityRequest, Rc<BridgeSession>) -> Handling>;

/// Refuses what the phone may not do before it looks for a handler. What a phone may do is its session's own.
pub struct CapabilityRouter {
    handlers: RefCell<HashMap<CapabilityVerb, CapabilityHandler>>,
    /// `mobileVerbReporter`
    reporter: ChokepointReporter,
    facts: Rc<dyn ErrorFacts>,
}

impl CapabilityRouter {
    #[must_use]
    pub fn new(reports: Arc<dyn ErrorReports>, facts: Rc<dyn ErrorFacts>) -> Self {
        Self {
            handlers: RefCell::default(),
            reporter: ChokepointReporter::new("mobile_verb", reports),
            facts,
        }
    }

    pub fn register(&self, verb: CapabilityVerb, handler: CapabilityHandler) {
        self.handlers.borrow_mut().insert(verb, handler);
    }

    pub fn unregister(&self, verb: CapabilityVerb) {
        self.handlers.borrow_mut().remove(&verb);
    }

    /// The answer, whatever goes wrong.
    pub async fn dispatch(
        &self,
        request: CapabilityRequest,
        session: &Rc<BridgeSession>,
    ) -> BridgeMessage {
        let (request_id, verb) = (request.request_id.clone(), request.verb);
        self.answer(request, verb, session)
            .await
            .into_response(request_id)
    }

    async fn answer(
        &self,
        request: CapabilityRequest,
        verb: CapabilityVerb,
        session: &Rc<BridgeSession>,
    ) -> Answer {
        if !session.capabilities().contains(verb) {
            return not_granted(verb);
        }
        let handler = self.handlers.borrow().get(&verb).map(Rc::clone);
        let Some(handler) = handler else {
            return Answer::refused(format!("No handler registered for verb: {}", verb.as_str()));
        };
        // Before the handler runs: a slow one can outlast the connection the request came on.
        let dial_id = session.relay_dial_id();
        let answered = handler(request, Rc::clone(session)).await;
        // What the handler set off comes before its answer, as a microtask does.
        yield_now().await;
        match answered {
            Ok(answer) => answer,
            Err(error) => {
                let error = caught_error(&*error, &*self.facts);
                let message = error.error().message.clone();
                let mut details = ChokepointDetails::default();
                details
                    .tags
                    .insert("verb".to_owned(), verb.as_str().to_owned());
                // An empty id counts as none, as in the original.
                if let Some(dial_id) = dial_id.filter(|dial_id| !dial_id.is_empty()) {
                    details
                        .correlation_tags
                        .insert("relay_dial_id".to_owned(), dial_id);
                }
                self.reporter.report(&error, details);
                Answer::refused(message)
            }
        }
    }
}
