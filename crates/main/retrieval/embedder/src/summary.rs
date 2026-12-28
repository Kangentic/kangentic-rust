//! A sentence or two about each finished task, written by an agent for the search.
//!
//! - [`prompt`] is what the agent is asked, and how its reply is read.
//! - [`sources`] is what a summary is written from, and [`store`] where it is kept.
//! - [`pass`] writes the summaries of one project that are missing or old, over a [`pass_store`].
//! - [`scheduler`] decides when.

pub mod pass;
pub mod pass_store;
pub mod prompt;
pub mod scheduler;
pub mod sources;
pub mod store;
