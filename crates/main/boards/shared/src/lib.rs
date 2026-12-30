//! What the boards have in common that issues are imported from. Each board is a crate of its own.
//!
//! [`shared`] is what every board uses: the [`BoardAdapter`], sign-ins in the
//! browser, encrypted files and downloads. [`outside`] is what the app hands in.
//!
//! [`BoardAdapter`]: shared::adapter::BoardAdapter

pub mod answer;
pub mod error;
pub mod js;
pub mod js_date;
pub mod keyring_secret_store;
pub mod outside;
pub mod programs;
#[cfg(test)]
mod seal;
pub mod services;
pub mod shared;
#[cfg(test)]
#[expect(dead_code, reason = "other crates use more of it")]
mod testing;
#[cfg(test)]
#[path = "testing_log.rs"]
mod testing_log;
#[cfg(windows)]
pub mod windows_secret_store;
