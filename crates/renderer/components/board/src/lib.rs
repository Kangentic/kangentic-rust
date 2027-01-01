//! The board: `src/renderer/components/board/` and the activity panel of `components/debug/`, one module for
//! each file under its original's name.
//!
//! [`board_page::BoardPage`] is what it needs of the rest of the app, and [`open::BoardOthers`] the part of that
//! which other crates own.

pub mod activity;
pub mod board_drag_page;
pub mod board_page;
pub mod browser_page;
pub mod card;
pub mod first_cards;
pub mod kanban_board;
pub mod lanes;
pub mod motion;
pub mod open;
mod rich_text;
pub mod task_menus;
pub mod toolbar;
pub mod workflow;
