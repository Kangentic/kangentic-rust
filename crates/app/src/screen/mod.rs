//! The page: every screen that has landed, the stores they share, and what they need of each other.
//!
//! `app.rs` makes all of it once. Each crate names what it needs of the others in a trait, and a file here answers
//! each. What has not landed is in `to_come.rs` alone.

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

pub use app::use_app_provider;
