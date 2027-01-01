//! The parts around a diff: `src/renderer/components/dialogs/task-detail/changes/` and `graph/` in the original, and
//! `components/dictation/`. The panel that puts them together and the diff itself are `ui-changes`.
//!
//! A module stands for the original's file of the same name, and a component has the original's name and properties.
//! What the window has comes through [`outside::Outside`], which whoever starts a window hands over with
//! [`outside::use_outside_provider`].

pub mod base_kind_icon;
pub mod branch_context_parts;
pub mod changes_history_section;
pub mod changes_next_step;
pub mod changes_panel_skeleton;
pub mod changes_pull_request_section;
pub mod changes_rail_section;
pub mod changes_scope;
pub mod commit_graph_layout;
pub mod commit_graph_panel;
pub mod commit_graph_svg;
pub mod commit_selection_bar;
pub mod dictation;
pub mod file_status;
pub mod file_tree_panel;
pub mod outside;
mod styles;

pub use base_kind_icon::BaseKindIcon;
pub use branch_context_parts::{AheadBehindCounts, ProjectFolderChip};
pub use changes_history_section::{ChangesHistorySection, CountScope};
pub use changes_next_step::{ChangesNextStep, ChangesNextStepStaging, ChangesStageTarget};
pub use changes_panel_skeleton::ChangesPanelSkeleton;
pub use changes_pull_request_section::{ChangesPullRequestSection, ChecksProgressBadge};
pub use changes_rail_section::{BodyHeight, ChangesRailSection, RAIL_SECTION_HEADER_PX};
pub use commit_graph_panel::CommitGraphPanel;
pub use commit_graph_svg::CommitGraphSvg;
pub use commit_selection_bar::CommitSelectionBar;
pub use dictation::{
    BrowserMouseNavigation, DictationHost, DictationSurface, LiveDictationChip, WindowDictation,
};
pub use file_tree_panel::{
    FileTreePanel, FileTreeStaging, PickedFiles, SelectedHistoryCommit, SelectedPath,
};
