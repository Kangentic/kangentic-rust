//! Importing issues from other boards.
//!
//! [`shared`] is what every board uses, also those in other crates: the [`BoardAdapter`], sign-ins in the
//! browser, encrypted files and downloads. [`outside`] is what the app hands in.
//!
//! [`BoardAdapter`]: shared::adapter::BoardAdapter

mod answer;
pub mod board_registry;
pub mod boards;
pub mod error;
pub mod github;
pub mod import_script;
pub mod js;
pub mod js_date;
pub mod keyring_secret_store;
pub mod linear;
pub mod obsidian;
pub mod outside;
pub mod shared;
pub mod sign_in_keep_alive;
#[cfg(test)]
mod testing;
pub mod trello;
#[cfg(windows)]
pub mod windows_secret_store;
