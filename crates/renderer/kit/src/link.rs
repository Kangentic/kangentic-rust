//! How a screen talks to the core: requests that are answered once, and states it follows.
//!
//! ```ignore
//! let core = use_core();
//! let tasks = core.request(&ListTasks { project }).await?;
//! let following = core.follow::<Sessions>(|update| SESSIONS.write().take(update));
//! ```
//!
//! The answer of a request can come before the change it made to a followed state. So a screen shows
//! what the followed state says, and never reads it right after an answer.

mod fake;
mod terminal;
#[cfg(target_family = "wasm")]
mod window;

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_core_link::{Failure, JoinFrom, Request, TerminalId, Topic, Update};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use fake::FakeCore;
pub use terminal::{Joined, TerminalEnds, TerminalUpdate};
#[cfg(target_family = "wasm")]
pub use window::{WindowLink, ask_window, ask_window_for_bytes, tell_window};

/// An answer, or why there is none.
pub type Answer = Pin<Box<dyn Future<Output = Result<Value, Failure>>>>;

/// An answer as it came. [`Core::request`] reads it once, straight into its type.
pub enum Given {
    Json(Vec<u8>),
    Value(Value),
}

impl Given {
    /// # Errors
    /// `LinkError` when it is of another type, or no JSON.
    pub fn read<T: DeserializeOwned>(self) -> Result<T, Failure> {
        let read = match self {
            Self::Json(text) => serde_json::from_slice(&text),
            Self::Value(value) => serde_json::from_value(value),
        };
        read.map_err(|error| unreadable(&error))
    }
}

/// As [`Answer`], not read yet.
pub type RawAnswer = Pin<Box<dyn Future<Output = Result<Given, Failure>>>>;

/// What a followed state sends, before it has a type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RawUpdate {
    Whole { revision: u64, state: Value },
    Change { revision: u64, change: Value },
}

/// One way to reach the core. The app has [`WindowLink`]. A plain browser and tests have [`FakeCore`].
pub trait CoreLink {
    fn request(&self, name: &'static str, params: Value) -> Answer;
    /// The same question, for whoever reads the answer itself. A link that passes questions on passes this one on too.
    fn request_raw(&self, name: &'static str, params: Value) -> RawAnswer {
        let answer = self.request(name, params);
        Box::pin(async move { answer.await.map(Given::Value) })
    }
    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following;
    /// It never calls `hear` before it returns, because what hears it needs the [`Joined`].
    ///
    /// A link that says nothing about it, such as a test's own, has no terminals: nothing is ever heard.
    fn join(
        &self,
        _terminal: TerminalId,
        _from: JoinFrom,
        _hear: Box<dyn FnMut(TerminalUpdate)>,
    ) -> Joined {
        Joined::new(())
    }
}

/// Follows a state until it is dropped.
#[must_use = "it stops following when it is dropped"]
pub struct Following(Cell<Option<Box<dyn FnOnce()>>>);

impl Following {
    pub fn new(stop: impl FnOnce() + 'static) -> Self {
        Self(Cell::new(Some(Box::new(stop))))
    }
}

impl Drop for Following {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

/// The core, as a screen sees it.
#[derive(Clone)]
pub struct Core(Rc<dyn CoreLink>);

impl Core {
    #[must_use]
    pub fn new(link: impl CoreLink + 'static) -> Self {
        Self(Rc::new(link))
    }

    /// Asks, and waits for the answer.
    ///
    /// # Errors
    /// In the words of the core. It is `LinkError` when the message itself could not be read or written.
    pub async fn request<R: Request>(&self, request: &R) -> Result<R::Answer, Failure> {
        let params = serde_json::to_value(request).map_err(|error| unreadable(&error))?;
        self.0.request_raw(R::NAME, params).await?.read()
    }

    /// Hears the whole state first, and then every change.
    pub fn follow<T: Topic>(&self, mut hear: impl FnMut(Update<T>) + 'static) -> Following {
        let hear = move |update: RawUpdate| {
            let update = match update {
                RawUpdate::Whole { revision, state } => {
                    serde_json::from_value(state).map(|state| Update::Whole { revision, state })
                }
                RawUpdate::Change { revision, change } => {
                    serde_json::from_value(change).map(|change| Update::Change { revision, change })
                }
            };
            match update {
                Ok(update) => hear(update),
                Err(error) => {
                    tracing::error!(topic = T::NAME, %error, "an update could not be read")
                }
            }
        };
        self.0.follow(T::NAME, Box::new(hear))
    }

    /// Hears a terminal from this place on.
    pub fn join(
        &self,
        terminal: TerminalId,
        from: JoinFrom,
        hear: impl FnMut(TerminalUpdate) + 'static,
    ) -> Joined {
        self.0.join(terminal, from, Box::new(hear))
    }
}

fn unreadable(error: &serde_json::Error) -> Failure {
    Failure::new("LinkError", error.to_string())
}

/// Gives the core to every component below. Only the app and a test do this.
pub fn use_core_provider(core: impl FnOnce() -> Core) -> Core {
    use_context_provider(core)
}

/// The core, for a component.
#[must_use]
pub fn use_core() -> Core {
    use_context::<Core>()
}
