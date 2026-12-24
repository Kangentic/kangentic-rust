//! `src/main/config/` of the original.

// Only the board's manager uses the rest of it, which the next commit adds.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the board's manager uses it, in the next commit")
)]
mod board;
mod data_folder;
mod manager;
mod paths;
mod runtime;
mod shipped_design_guides;
mod values;
mod write_failures;

pub use board::{
    BoardFileError, CURRENT_VERSION, LOCAL_FILE, PriorityLevel, PriorityLevelLookup, PrunedReferences,
    TEAM_FILE, Translate, UniqueName, board_fingerprint, board_priority_levels, file_format_version_for,
    is_newer_file_format, merge_board_configs, newer_format_reason, read_serve_config, validate_board_config,
};
pub use data_folder::{
    DataFolderError, DataFolderFailure, DataFolderKind, DataFolderOrigin, DataFolderState,
    classify_data_folder, data_folder_failure_of,
};
pub use manager::{ConfigManager, SettingsOutside};
pub use paths::{AppPaths, LaunchEnvironment, ResolvedFolder};
pub use runtime::{DiscoveredContextWindow, RuntimeSettings, apply_runtime_config};
pub use shipped_design_guides::shipped_design_guides;
pub use values::{Values, app_config, pick_overridable_subset, platform_name};
pub use write_failures::{
    NoticeWindow, SyncWriteFailureNotifier, WriteFailureNotices, is_rename_onto_held_file, window_notifier,
};
