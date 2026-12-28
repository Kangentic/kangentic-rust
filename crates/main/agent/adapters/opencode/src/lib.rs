//! The OpenCode and Goose adapters, and which window shows a task's detail.
//!
//! - [`goose`] is the Goose adapter, and [`opencode`] is the one of OpenCode.
//! - [`task_detail`] is `src/main/task-detail/` of the original.
//! - [`spawn`] is what the app hands an adapter.
//! - [`store`] opens the database a CLI keeps for itself. [`handoff`] is what the handoff's crate gives.
//!
//! Everything that reads a file or a database blocks. Async code runs it on tokio's threads for that.

mod js;
mod paging;

pub mod goose;
pub mod handoff;
pub mod opencode;
pub mod spawn;
pub mod store;
pub mod task_detail;

pub use paging::TranscriptTail;
