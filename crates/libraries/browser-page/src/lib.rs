//! A page in Chromium for tests. It finds, clicks, fills, types and waits as Playwright does, and has no other program between
//! itself and the browser.
//!
//! The functions have the names of Playwright's for Python. A selector is the text that Playwright's own clients send, so
//! `internal:role=button[name="Save"i]` and `css >> nth=0` mean what they mean there. What Playwright answers to some 6,000
//! questions is recorded in `fixtures/answers.json`, and `tests/` puts the same questions to this crate.
mod browser;
mod check;
mod clock;
mod elements;
mod keyboard;
mod keys;
mod page;
mod requests;
mod text;

pub use browser::{Browser, Context, ContextOptions, Launch, sends_telemetry};
pub use check::{Check, Unmet};
pub use clock::Clock;
pub use elements::{Area, Click};
pub use page::{Button, EVENTS_LOST, Media, Page};
pub use requests::{Request, Route, RouteId};
pub use text::Text;

/// Why something could not be done.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The time was over. The text says what it still waited for.
    #[error("Timeout {limit} ms exceeded: {reason}")]
    Timeout { limit: u128, reason: String },
    /// It can never be done, however long one waits.
    #[error("{0}")]
    Refused(String),
    /// The browser or the page has gone, or a script in the page failed.
    #[error("{0}")]
    Engine(#[source] Box<_rustwright::RwError>),
}

impl From<_rustwright::RwError> for Error {
    fn from(error: _rustwright::RwError) -> Self {
        Self::Engine(Box::new(error))
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;
