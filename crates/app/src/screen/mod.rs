//! The page: every screen that has landed, the stores they share, and what they need of each other.
//!
//! `app.rs` makes all of it once. Each crate names what it needs of the others in a trait, and a file here answers
//! each. `to_come.rs` names what has not landed.

mod app;
mod around;
mod artifacts;
mod browser;
mod command;
mod dictation;
mod frame;
mod heard;
mod keyboard;
mod layout;
mod line;
mod only_window;
mod others;
mod outside;
mod pieces;
mod pop_out;
mod reload;
mod settings;
mod task_detail;
mod terminals;
mod to_come;
mod views;
mod workflows;

#[cfg(feature = "spec-page")]
pub use app::the_app;
pub use app::use_app_provider;
