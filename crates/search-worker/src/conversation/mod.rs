//! What the index holds of the conversations.
//!
//! - [`indexer`] reads the agents' conversations into the index.
//! - [`chunker`] cuts a transcript into the pieces that are searched.
//! - [`usage`] is the ledger of what each turn used.
//! - [`terminal_search`] finds a conversation of a Command Terminal by its words.

pub mod chunker;
pub mod indexer;
pub mod terminal_search;
pub mod usage;
