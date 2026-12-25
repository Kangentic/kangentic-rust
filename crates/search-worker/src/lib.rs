//! The search worker, as `src/main/retrieval/` has it: the process that reads and writes the search index.
//!
//! - [`archive`] keeps the conversations after the agents delete their own files.
//! - [`conversation`] cuts the conversations into pieces, and keeps what each turn used.
//! - [`graph`] places the conversations on a map by what they are about, and names its regions.

pub mod agents;
pub mod archive;
pub mod conversation;
pub mod error;
pub mod graph;
mod js_math;
mod json;
