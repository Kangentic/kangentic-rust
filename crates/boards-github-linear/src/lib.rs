//! Importing issues from other boards.
//!
//! [`shared`] is what every board uses, also those in other crates: the [`BoardAdapter`], sign-ins in the
//! browser, encrypted files and downloads. [`outside`] is what the app hands in. [`monitor`] is the Agent
//! Monitor.
//!
//! [`BoardAdapter`]: shared::adapter::BoardAdapter

mod answer;
pub mod board_registry;
pub mod boards;
pub mod error;
pub mod github;
pub mod import_script;
mod js;
mod js_date;
pub mod keyring_secret_store;
pub mod linear;
pub mod monitor;
pub mod obsidian;
pub mod outside;
pub mod shared;
pub mod sign_in_keep_alive;
#[cfg(test)]
mod testing;
pub mod trello;
#[cfg(windows)]
pub mod windows_secret_store;
