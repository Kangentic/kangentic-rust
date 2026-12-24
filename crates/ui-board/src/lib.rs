//! The board: `src/renderer/components/board/` and the activity panel of `components/debug/`, one module for
//! each file under its original's name.
//!
//! [`board_page::BoardPage`] is what it needs of the rest of the app, and [`open::BoardOthers`] the part of that
//! which other crates own.

pub mod activity_cell_content;
pub mod activity_line;
pub mod activity_reason_text;
pub mod activity_reason_tooltip;
pub mod agent_wait;
pub mod automations_disabled_strip;
pub mod board_page;
pub mod card_message_trail;
pub mod card_strip;
pub mod column_automations;
pub mod context_menu_placement;
pub mod context_usage_footer;
pub mod delete_task_dialog;
pub mod host_degraded_strip;
pub mod lane_widths;
pub mod open;
pub mod resting_transform;
pub mod send_to_backlog_dialog;
pub mod toolbar_collapse;
pub mod use_activity_reason_tip;
pub mod workflow_links_geometry;
pub mod workflow_menu_items;
