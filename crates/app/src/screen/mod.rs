//! The page: every screen that has landed, the stores they share, and what they need of each other.
//!
//! `app.rs` makes all of it once. Each crate names what it needs of the others in a trait, and a file here answers
//! each.

pub mod app;
mod around;
mod artifacts;
mod browser;
mod changes;
mod command;
mod developer;
mod dictation;
#[cfg(feature = "spec-page")]
mod element_panes;
mod file_paths;
mod frame;
mod guest_page;
mod heard;
mod keyboard;
mod late;
mod layout;
mod line;
mod others;
mod outside;
#[cfg(not(feature = "spec-page"))]
mod page_panes;
mod pieces;
mod pop_out;
mod reload;
mod settings;
mod system_menu;
mod task_detail;
mod terminals;
mod views;
mod workflows;

pub use app::use_app_provider;
