//! The bottom panel's terminals, the bar under a terminal, the shell pane and the monitor: files of `terminal/`,
//! `shell-pane/`, `monitor/` and `shared/` in `src/renderer/components/`, one module for each under its original's name.
//!
//! [`terminals_page::TerminalsPage`] is what they need of the rest of the app: the `BoardPage` of `ui-board` and
//! the stores it has not. [`open::TerminalsOthers`] is the part that other crates own.

pub mod activity_log;
pub mod context_bar;
pub mod file_drop_overlay;
pub mod monitor;
pub mod open;
mod scroller;
pub mod shell_display_name;
pub mod shell_pane;
pub mod slugify;
pub mod terminal_find_bar;
pub mod terminal_look;
pub mod terminal_panel;
pub mod terminal_tab;
pub mod terminals_page;
mod ticking;
