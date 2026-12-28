//! The Command Terminal: a panel with a rail and up to four terminals that belong to no task.
//!
//! Each module is a file of `src/renderer/components/command-bar/`. These have no original:
//!
//! - [`command_terminal_page`] holds what they need of the rest of the app.
//! - [`elsewhere`] is what other crates draw and do for them.
//! - `earlier_rows` places the rows of the Earlier list, and `placed_in` an element inside another one.
//! - [`window_terminal`] starts, follows and ends the terminal of one window.

pub mod command_terminal_browser;
pub mod command_terminal_browser_host;
pub mod command_terminal_context;
pub mod command_terminal_context_menu;
pub mod command_terminal_grid_fit;
pub mod command_terminal_icon;
pub mod command_terminal_layer;
pub mod command_terminal_menu_items;
pub mod command_terminal_name_field;
pub mod command_terminal_page;
pub mod command_terminal_pane;
pub mod command_terminal_panel;
pub mod command_terminal_rail;
pub mod command_terminal_row_menu;
pub mod command_terminal_shortcuts;
pub mod command_terminal_window;
pub mod command_window_reconcile;
pub mod earlier_search;
pub mod elsewhere;
pub mod new_terminal_button;
pub mod panel_edge_push;
pub mod reopen_panel;
pub mod start_conversation_target;
pub mod stop_button_icon;
pub mod stop_command_terminal;
pub mod swap_drag;
pub mod use_command_terminal_control;
pub mod use_command_terminal_history;
pub mod use_command_terminal_rail;
pub mod use_command_terminal_rename;
pub mod use_earlier_search;
pub mod use_rail_terminal_menu_actions;
pub mod window_terminal;

mod earlier_rows;
mod placed_in;
