//! `src/main/config/` of the original.

mod board;
mod data_folder;
mod manager;
mod paths;
mod runtime;
mod shipped_design_guides;
mod values;
mod write_failures;

pub use board::{
    BoardApplied, BoardConfigManager, BoardConfigOutside, BoardContentApplied, BoardCopyError,
    BoardFile, BoardFileError, BoardPromptLists, BoardWindow, CURRENT_VERSION, CopiedColumn,
    FileWatching, HOST_TEAM_POLL, HOST_TEAM_RESEND_MAX, HOST_TEAM_TOO_LARGE_POLL, HostTeamFile,
    HostTeamFiles, HostTeamProblem, HostTeamRead, HostTeamWrite, LOCAL_FILE, PriorityLevel,
    PriorityLevelLookup, PrunedReferences, TEAM_FILE, TeamBoardColumns, Translate, UniqueName,
    atomic_write_json, board_fingerprint, board_priority_levels, file_format_version_for,
    is_newer_file_format, log_has_details_reason, merge_board_configs, newer_format_reason, quoted,
    read_serve_config, string_of, team_not_applied_warning, validate_board_config,
};
pub use data_folder::{
    DataFolderError, DataFolderFailure, DataFolderKind, DataFolderOrigin, DataFolderState,
    classify_data_folder, data_folder_failure_of,
};
pub use manager::{ConfigManager, SettingsOutside};
pub use paths::{AppPaths, LaunchEnvironment};
pub use runtime::{DiscoveredContextWindow, RuntimeSettings, apply_runtime_config};
pub use shipped_design_guides::shipped_design_guides;
pub use values::{Values, app_config, pick_overridable_subset, platform_name};
pub use write_failures::{
    NoticeWindow, SyncWriteFailureNotifier, WriteFailureNotices, is_rename_onto_held_file,
    window_notifier,
};
