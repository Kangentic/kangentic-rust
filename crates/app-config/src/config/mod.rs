//! `src/main/config/` of the original.

mod data_folder;
mod manager;
mod paths;
mod runtime;
mod shipped_design_guides;
mod values;
mod write_failures;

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
