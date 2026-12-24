//! What the screens ask of the app about tasks, projects and files: a third of `src/main/ipc/handlers/`.
//!
//! **A message is a method.** Each file of the original has a struct here, and each message it registers is a method
//! whose comment gives the message's name in `IPC`. The crate of the messages connects the names to them.
//!
//! **One thread.** As in `kangentic-app-services`, nothing here is `Send`: the original relies on nothing coming
//! between two lines unless there is an `await` between them.
//!
//! **What another part of the app does** is a trait, in [`app`] or beside what asks it.

pub mod app;
pub mod directory_move;
pub mod git_actions;
pub mod git_diff;

// The tests share stand-ins with this crate, which look for its module here.
#[cfg(test)]
use kangentic_app_services::project_repos;
#[cfg(test)]
mod tests;
