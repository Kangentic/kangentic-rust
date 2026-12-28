//! The list of every finished task of a board: `CompletedTasksDialog.tsx` and `dialogs/completed-tasks/`.
//!
//! It opens from the board, so it takes the app from the board's own [`BoardPage`].
//!
//! [`BoardPage`]: kangentic_ui_board::board_page::BoardPage

pub mod bulk_toolbar;
pub mod completed_tasks_dialog;
pub mod restore_popover;
pub mod row_actions;
pub mod stale_task_warning;
pub mod tooltip;
pub mod use_completed_columns;
