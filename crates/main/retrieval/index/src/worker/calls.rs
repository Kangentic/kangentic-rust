//! How the app asks the search worker: a request is a type that names its method and its answer
//! (`RetrievalMethods` of `worker/methods.ts`).
//!
//! The requests the app's side makes are here. The worker answers them, and adds those only others make by
//! implementing [`RetrievalRequest`] for types of its own.

use std::time::Duration;

use kangentic_config::outside::Later;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the worker answered when a method failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{message}")]
pub struct WorkerFailure {
    pub message: String,
    /// The name of the error's class, such as `TypeError`.
    pub name: Option<String>,
    /// A code, such as `SQLITE_BUSY`.
    pub code: Option<String>,
}

/// Why a call has no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CallError {
    /// The worker is not there, or did not answer in time (`RetrievalUnavailableError`). Trying again later may
    /// work.
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Failed(#[from] WorkerFailure),
}

impl CallError {
    #[must_use]
    pub const fn is_unavailable(&self) -> bool {
        matches!(self, Self::Unavailable(_))
    }
}

/// How long a call waits for its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CallTimeout {
    /// As long as a person would wait.
    #[default]
    Interactive,
    After(Duration),
    /// For work of the background, which ends when it ends.
    Never,
}

/// A request to the worker.
pub trait RetrievalRequest: Serialize {
    const METHOD: &'static str;
    type Answer: DeserializeOwned;
}

/// The worker, or a stand-in for it.
pub trait RetrievalCalls: Send + Sync {
    /// Sends the request and waits for the answer. The process is started when there is none.
    fn send(
        &self,
        method: &'static str,
        params: Value,
        timeout: CallTimeout,
    ) -> Later<Result<Value, CallError>>;

    /// Sends the request only when the worker runs, and does not wait.
    fn notify_running(&self, method: &'static str, params: Value);

    /// Why the worker cannot be asked now. None when it can.
    fn unavailable_reason(&self) -> Option<String>;
}

fn unreadable(error: &serde_json::Error) -> CallError {
    CallError::Failed(WorkerFailure {
        message: error.to_string(),
        name: None,
        code: None,
    })
}

/// Asks the worker. The request is on its way when this returns, so two calls arrive in their order.
///
/// # Errors
/// The answer is an error when the worker is not there, does not answer in time, or could not do it.
pub fn call<Request: RetrievalRequest>(
    calls: &dyn RetrievalCalls,
    request: &Request,
    timeout: CallTimeout,
) -> impl Future<Output = Result<Request::Answer, CallError>> + use<Request> {
    let sent =
        serde_json::to_value(request).map(|params| calls.send(Request::METHOD, params, timeout));
    async move {
        let answer = sent.map_err(|error| unreadable(&error))?.await?;
        serde_json::from_value(answer).map_err(|error| unreadable(&error))
    }
}

/// Tells the worker something, when it runs.
pub fn notify<Request: RetrievalRequest>(calls: &dyn RetrievalCalls, request: &Request) {
    if let Ok(params) = serde_json::to_value(request) {
        calls.notify_running(Request::METHOD, params);
    }
}

/// Makes a struct a request.
macro_rules! request {
    ($request:ty, $method:literal => $answer:ty) => {
        impl crate::worker::calls::RetrievalRequest for $request {
            const METHOD: &'static str = $method;
            type Answer = $answer;
        }
    };
}
pub(crate) use request;
