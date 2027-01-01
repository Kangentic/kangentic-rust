//! The board: `src/renderer/components/board/` and the activity panel of `components/debug/`, one module for
//! each file under its original's name.
//!
//! [`board_page::BoardPage`] is what it needs of the rest of the app, and [`open::BoardOthers`] the part of that
//! which other crates own.

pub mod activity_cell_content;
pub mod activity_debug_overlay;
pub mod activity_line;
pub mod activity_reason_text;
pub mod activity_reason_tooltip;
pub mod activity_timeline;
pub mod agent_wait;
pub mod archived_task_context_menu;
pub mod automations_disabled_strip;
pub mod board_dialogs;
pub mod board_drag_page;
pub mod board_page;
pub mod board_task_filter;
pub mod browser_page;
pub mod card_links_preview;
pub mod card_message_trail;
pub mod card_strip;
pub mod collapsed_lane;
pub mod column_automations;
pub mod column_header_menu;
pub mod command_terminal_button;
pub mod command_terminal_split_button;
pub mod context_usage_footer;
pub mod delete_task_dialog;
pub mod done_swimlane;
pub mod first_cards;
pub mod host_degraded_strip;
pub mod kanban_board;
pub mod lane_widths;
mod motion;
pub mod open;
pub mod prompts_button;
pub mod prompts_menu;
pub mod resting_transform;
mod rich_text;
pub mod run_order_slide;
pub mod send_to_backlog_dialog;
pub mod swimlane;
pub mod task_card;
pub mod task_card_view;
pub mod task_context_menu;
pub mod toolbar_collapse;
pub mod use_activity_reason_tip;
pub mod use_board_drag_drop;
pub mod use_lane_width_motion;
pub mod use_run_order_motion;
pub mod view_toggle;
pub mod workflow_links_geometry;
pub mod workflow_links_overlay;
pub mod workflow_menu_items;
pub mod workflow_task_card_body;
