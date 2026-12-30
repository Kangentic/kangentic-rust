//! Linear, through its GraphQL API: the issues of a team.

mod adapter;
mod client;
mod connection;
mod credential;
mod mapper;
mod oauth;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../shared/src/testing.rs"]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;
mod tokens;

// The modules name these as `crate::error`.
use kangentic_boards_shared::{answer, error, js, js_date, outside, shared};

pub use adapter::{LinearAdapter, URL_PARSER};
pub use client::LinearClient;
pub use connection::LinearConnection;
pub use credential::{LinearCredential, LinearSignIn, LinearTokens};

use crate::error::{BoardError, ServiceError};

/// `LinearError`
fn linear_error(
    message: impl Into<String>,
    status: u16,
    code: Option<&str>,
    retry_after_ms: Option<f64>,
) -> BoardError {
    BoardError::Service(ServiceError {
        name: "LinearError",
        message: message.into(),
        status,
        code: code.map(str::to_owned),
        retry_after_ms,
    })
}
