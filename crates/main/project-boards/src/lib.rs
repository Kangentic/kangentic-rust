//! The boards of a project. [`ProjectBoardService`] makes, copies, renames and orders them for the sidebar and for an
//! agent's tools alike, and [`ProjectBoardsTracker`] lists those of every project.
//!
//! Each call names the project it acts on. It never means the open one, because the sidebar and an agent both reach
//! boards of a project that nobody has open. The trackers of other services, such as Jira, are in `crates/main/boards`.

mod error;
mod service;
mod tracker;

pub use error::ProjectBoardError;
pub use service::{BoardAnnouncer, CopyTarget, ProjectBoardParts, ProjectBoardService};
pub use tracker::{ProjectBoardsTracker, read_boards};
