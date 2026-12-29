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
#[cfg(feature = "element-panes")]
mod element_panes;
mod file_paths;
mod focus_mark;
mod frame;
mod given_files;
mod guest_page;
mod heard;
mod held_button;
mod installed_fonts;
mod keyboard;
mod keyboard_menu;
mod layout;
mod line;
mod others;
mod outside;
mod page_clipboard;
mod page_motion;
#[cfg(not(feature = "element-panes"))]
mod page_panes;
mod pieces;
#[cfg_attr(
    feature = "spec-page",
    allow(
        dead_code,
        reason = "that page writes no log, and so it hears of no panic"
    )
)]
pub mod place_again;
mod pop_out;
mod reload;
mod reports;
mod settings;
mod side_buttons;
mod system_menu;
mod task_detail;
mod terminals;
mod title_bar_drag;
mod views;
mod workflows;

pub use app::use_app_provider;
