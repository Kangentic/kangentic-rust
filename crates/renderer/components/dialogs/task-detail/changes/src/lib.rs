//! What a task changed, and the diff of each file: `src/renderer/components/dialogs/task-detail/changes/` in the
//! original. A module stands for the original's file of the same name. The list of files, the history and the commit
//! graph are in `kangentic-ui-changes-list`.

pub mod app;
pub mod changes_panel;
pub mod changes_pick_diff;
pub mod diff_clipboard;
pub mod diff_content;
pub mod diff_error_boundary;
pub mod diff_render_options;
pub mod diff_view_options_menu;
pub mod diff_viewer;
pub mod diff_viewer_snapshot;
pub mod image_diff_view;
pub mod line_comment_field;
pub mod line_pick;
#[cfg(feature = "spec-page")]
pub mod live_viewers;
pub mod markdown_preview_highlight;
pub mod open_file_window;
pub mod pixel_diff_canvas;
pub mod pixel_diff_client;
pub mod pixel_diff_worker;
pub mod use_line_comments;
