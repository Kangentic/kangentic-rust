//! Trello, through its REST API: the cards of a board.

mod adapter;
mod api;
mod client;
mod connection;
mod credential;
mod mapper;
mod oauth;
#[cfg(test)]
mod tests;

pub use adapter::{TrelloAdapter, URL_PARSER};
pub use client::TrelloClient;
pub use connection::TrelloConnection;
pub use credential::TrelloCredential;
