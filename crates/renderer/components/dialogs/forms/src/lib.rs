//! The dialogs for tasks and projects, and the pickers of models, branches, fonts and icons that other screens
//! use too: files of `src/renderer/components/dialogs/` in the original.
//!
//! A component has its original's name and stands in a module named after the original's file.
//!
//! - **A picker needs nothing but its properties**, what `ui-common` and `ui-hooks` already ask of the app's
//!   root, and [`app::DialogPieces`]. Any screen can draw one.
//! - **A dialog that reads a store** needs a [`app::DialogsApp`] above it. `app` has what else it takes.

pub mod add_project_dialogs;
pub mod advanced_overrides_section;
pub mod app;
pub mod branch_picker;
pub mod combobox;
pub mod description_limit_note;
mod field_menu;
pub mod font_combobox;
pub mod icon_picker_dialog;
pub mod leftover_processes_dialog;
pub mod model_combobox;
pub mod new_task_dialog;
pub mod project_path_missing_dialog;
pub mod remote_directory;
pub mod rich_text;
pub mod task_branch_row;
pub mod task_changes_dialog;
pub mod workflow_task_form;
pub mod worktree_placement_control;
