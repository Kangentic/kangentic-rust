//! The Command Terminal: a panel with a rail and up to four terminals that belong to no task.
//!
//! Each module is a file of `src/renderer/components/command-bar/`. [`command_terminal_page`] holds what they need
//! of the rest of the app.

pub mod command_terminal_browser;
pub mod command_terminal_grid_fit;
pub mod command_terminal_page;
pub mod command_terminal_shortcuts;
pub mod command_window_reconcile;
pub mod earlier_search;
pub mod panel_edge_push;
pub mod reopen_panel;
pub mod stop_command_terminal;
