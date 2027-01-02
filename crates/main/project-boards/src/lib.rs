//! The boards of a project. [`ProjectBoardService`] makes, copies, renames, orders and deletes them for the sidebar and for an
//! agent's tools alike, and [`ProjectBoardsTracker`] lists those of every project.
//!
//! Each call names the project it acts on. It never means the open one, because the sidebar and an agent both reach
//! boards of a project that nobody has open. The trackers of other services, such as Jira, are in `crates/main/boards`.

mod boards_by_name;
mod delete;
mod error;
mod service;
mod tracker;

pub use boards_by_name::{
    BoardElsewhere, NamedBoard, boards_elsewhere_hint, find_boards_named, is_name_shared,
    named_boards,
};
pub use delete::{BoardTasks, BoardToGo, OnlyIf, UnfinishedWorkflow};
pub use error::ProjectBoardError;
pub use service::{BoardAnnouncer, CopyTarget, ProjectBoardParts, ProjectBoardService};
pub use tracker::{ProjectBoardsTracker, read_boards};
