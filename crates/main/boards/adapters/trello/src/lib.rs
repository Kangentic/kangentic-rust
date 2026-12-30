//! Trello, through its REST API: the cards of a board.

mod adapter;
mod api;
mod client;
mod connection;
mod credential;
mod mapper;
mod oauth;
#[cfg(test)]
#[path = "../../../shared/src/seal.rs"]
mod seal;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
#[path = "../../../shared/src/testing.rs"]
mod testing;
#[cfg(test)]
#[path = "../../../shared/src/testing_log.rs"]
mod testing_log;
#[cfg(test)]
mod tests;

// The modules name these as `crate::error`.
#[cfg(test)]
use kangentic_boards_shared::js_date;
use kangentic_boards_shared::{answer, error, js, outside, shared};

pub use adapter::{TrelloAdapter, URL_PARSER};
pub use client::TrelloClient;
pub use connection::TrelloConnection;
pub use credential::TrelloCredential;
