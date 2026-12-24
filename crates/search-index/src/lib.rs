//! The search index over conversations, tasks and code, as `src/main/retrieval/` has it.
//!
//! - [`store`] keeps the index in the project's own database, and [`vec`] adds the search by meaning to it.
//! - [`write_budget`], [`timed_slices`] and [`index_builds`] keep the writes of the background out of the
//!   app's way.
//! - [`query_text`], [`query_vectors`] and [`fusion`] turn a question into a search, and its answers into one
//!   list.
//!
//! The search worker reads and writes the index. The app only asks it.

pub mod board_task_facts;
pub mod connection;
pub mod corpora;
pub mod fusion;
pub mod index_builds;
pub mod index_counts;
pub mod query_text;
pub mod query_vectors;
pub mod remote_targets;
pub mod store;
pub mod task_knowledge;
pub mod timed_slices;
pub mod types;
pub mod vec;
pub mod write_budget;
