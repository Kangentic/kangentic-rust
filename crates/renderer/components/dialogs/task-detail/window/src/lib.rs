//! The window of a task: `src/renderer/components/dialogs/task-detail/` in the original, with the git menu beside
//! it. A module stands for the original's file of the same name.
//!
//! - **The app hands over one [`app::TaskDetailApp`]** with [`app::use_task_detail_app_provider`]: the stores, the
//!   core, and an [`elsewhere::Elsewhere`] for what other crates draw.
//! - **A task's window stands inside a [`task_detail_host::TaskDetailHostProvider`].** The board has
//!   [`board_task_detail_host::BoardTaskDetailHost`]. A page that shows tasks of any project makes a host of its own.

pub mod adjacent_swimlane;
pub mod app;
pub mod board_task_detail_host;
pub mod completed;
pub mod elsewhere;
pub mod git;
pub mod linear;
pub mod opening;
pub mod task_detail_body;
pub mod task_detail_header;
pub mod task_detail_host;
pub mod use_task_actions;
pub mod use_task_session_state;

pub use adjacent_swimlane::{ColumnStepDirection, adjacent_swimlane};
pub use board_task_detail_host::BoardTaskDetailHost;
pub use task_detail_body::TaskDetailBody;
pub use task_detail_body::description_content::task_has_description_content;
pub use task_detail_body::image_preview_overlay::ImagePreviewOverlay;
pub use task_detail_body::task_detail_edit_form::TaskDetailEditForm;
pub use task_detail_body::use_attachments::{
    AttachmentWithPreview, AttachmentsState, use_attachments,
};
pub use task_detail_body::use_branch_config::{BranchConfigState, use_branch_config};
pub use task_detail_header::TaskDetailHeader;
pub use task_detail_header::use_copy_display_id::use_copy_display_id;
pub use task_detail_host::{TaskDetailHost, TaskDetailHostProvider, use_task_detail_host};
pub use use_task_actions::{TaskAction, report_task_action_failure, use_task_actions};
pub use use_task_session_state::use_task_session_state;
