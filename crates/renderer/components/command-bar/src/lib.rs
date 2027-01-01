//! The Command Terminal: a panel with a rail and up to four terminals that belong to no task.
//!
//! Each module is a file of `src/renderer/components/command-bar/`. These have no original:
//!
//! - [`command_terminal_page`] holds what they need of the rest of the app.
//! - [`elsewhere`] is what other crates draw and do for them.
//! - `earlier_rows` places the rows of the Earlier list, and `placed_in` an element inside another one.
//! - [`window::window_terminal`] starts, follows and ends the terminal of one window.

pub mod command_terminal_browser;
pub mod command_terminal_context;
pub mod command_terminal_page;
pub mod command_terminal_shortcuts;
pub mod elsewhere;
pub mod history;
pub mod layer;
pub mod panel;
pub mod use_command_terminal_control;
pub mod window;
