//! The bottom panel's terminals, the bar under a terminal, the shell pane and the monitor: files of `terminal/`,
//! `shell-pane/`, `monitor/` and `shared/` in `src/renderer/components/`, one module for each under its original's name.
//!
//! [`terminals_page::TerminalsPage`] is what they need of the rest of the app: the `BoardPage` of `ui-board` and
//! the stores it has not. [`open::TerminalsOthers`] is the part that other crates own.

pub mod activity_log;
pub mod by_tool_table;
pub mod context_bar;
pub mod context_bar_fold;
pub mod context_bar_overflow;
pub mod context_bar_pill;
pub mod context_bar_popover;
pub mod elapsed_time;
mod event_rows;
pub mod file_drop_overlay;
pub mod lazy_monitor;
pub mod model_effort_picker;
pub mod monitor_body;
pub mod monitor_card;
pub mod monitor_detail_layer;
pub mod monitor_page;
pub mod monitor_row_context_menu;
pub mod monitor_summary_cards;
pub mod monitor_table;
pub mod monitor_task_detail_host;
pub mod monitor_toolbar;
pub mod monitor_view_model;
pub mod monitor_workspace_restore;
pub mod open;
pub mod pill_provenance;
pub mod pre_spawn_context_bar;
pub mod profile_picker;
pub mod queued_context_bar;
pub mod rate_limit_meter;
pub mod resync_board_after_monitor_write;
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
pub mod tool_breakdown_popover;
mod unit_rows;
pub mod use_context_bar_fold;
pub mod use_monitor_activity_line;
pub mod use_monitor_detail_ownership;
pub mod use_monitor_peek_subscription;
