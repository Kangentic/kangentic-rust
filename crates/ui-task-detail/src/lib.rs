//! The window of a task: `src/renderer/components/dialogs/task-detail/` in the original, with the git menu beside
//! it. A module stands for the original's file of the same name.
//!
//! - **The app hands over one [`app::TaskDetailApp`]** with [`app::use_task_detail_app_provider`]: the stores, the
//!   core, and an [`app::Elsewhere`] for what other crates draw.
//! - **A task's window stands inside a [`task_detail_host::TaskDetailHostProvider`].** The board has
//!   [`board_task_detail_host::BoardTaskDetailHost`]. A page that shows tasks of any project makes a host of its own.

pub mod adjacent_swimlane;
pub mod app;
pub mod board_task_detail_host;
pub mod completed;
pub mod description_content;
pub mod open_completed_task;
pub mod open_task_conversation;
pub mod open_task_pop_out;
pub mod task_detail_host;

pub use adjacent_swimlane::{ColumnStepDirection, adjacent_swimlane};
pub use board_task_detail_host::BoardTaskDetailHost;
pub use description_content::task_has_description_content;
pub use task_detail_host::{TaskDetailHost, TaskDetailHostProvider, use_task_detail_host};
