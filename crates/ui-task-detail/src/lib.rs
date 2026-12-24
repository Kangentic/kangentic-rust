//! The window of a task: `src/renderer/components/dialogs/task-detail/` in the original, with the git menu beside
//! it. A module stands for the original's file of the same name.
//!
//! - **The app hands over one [`app::TaskDetailApp`]** with [`app::use_task_detail_app_provider`]: the stores, the
//!   core, and an [`elsewhere::Elsewhere`] for what other crates draw.
//! - **A task's window stands inside a [`task_detail_host::TaskDetailHostProvider`].** The board has
//!   [`board_task_detail_host::BoardTaskDetailHost`]. A page that shows tasks of any project makes a host of its own.

pub mod adjacent_swimlane;
pub mod app;
pub mod artifacts_header_button;
pub mod board_task_detail_host;
pub mod command_palette_popover;
pub mod command_search_list;
pub mod completed;
pub mod description_content;
pub mod elsewhere;
pub mod git;
pub mod handoff_timeline;
pub mod image_preview_overlay;
mod life;
pub mod linear;
pub mod open_completed_task;
pub mod open_task_conversation;
pub mod open_task_pop_out;
pub mod queued_placeholder;
pub mod task_detail_body;
pub mod task_detail_edit_form;
pub mod task_detail_header;
pub mod task_detail_host;
pub mod use_attachments;
pub mod use_branch_config;
pub mod use_copy_display_id;
pub mod use_header_pill_overflow;
pub mod use_task_actions;
pub mod use_task_session_state;

pub use adjacent_swimlane::{ColumnStepDirection, adjacent_swimlane};
pub use board_task_detail_host::BoardTaskDetailHost;
pub use description_content::task_has_description_content;
pub use image_preview_overlay::ImagePreviewOverlay;
pub use task_detail_body::TaskDetailBody;
pub use task_detail_edit_form::TaskDetailEditForm;
pub use task_detail_header::TaskDetailHeader;
pub use task_detail_host::{TaskDetailHost, TaskDetailHostProvider, use_task_detail_host};
pub use use_attachments::{AttachmentWithPreview, AttachmentsState, use_attachments};
pub use use_branch_config::{BranchConfigState, use_branch_config};
pub use use_copy_display_id::use_copy_display_id;
pub use use_task_actions::{TaskAction, report_task_action_failure, use_task_actions};
pub use use_task_session_state::use_task_session_state;
