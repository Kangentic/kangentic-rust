//! The bar under a terminal: files of `src/renderer/components/terminal/` and `shared/`, one module for each under
//! its original's name.
//!
//! [`terminals_page::TerminalsPage`] is what they need of the rest of the app: the `BoardPage` of `ui-board` and
//! the stores it has not. [`open::TerminalsOthers`] is the part that other crates own.

pub mod by_tool_table;
pub mod context_bar;
pub mod context_bar_fold;
pub mod context_bar_overflow;
pub mod context_bar_pill;
pub mod context_bar_popover;
pub mod elapsed_time;
pub mod file_drop_overlay;
pub mod model_effort_picker;
pub mod open;
pub mod pre_spawn_context_bar;
pub mod profile_picker;
pub mod queued_context_bar;
pub mod rate_limit_meter;
pub mod terminals_page;
mod ticking;
pub mod tool_breakdown_popover;
pub mod use_context_bar_fold;
