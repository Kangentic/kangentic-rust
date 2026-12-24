//! `src/main/config/` of the original.

mod data_folder;
mod paths;
mod write_failures;

pub use data_folder::{
    DataFolderError, DataFolderFailure, DataFolderKind, DataFolderOrigin, DataFolderState,
    classify_data_folder, data_folder_failure_of,
};
pub use paths::{AppPaths, LaunchEnvironment, ResolvedFolder};
pub use write_failures::{
    NoticeWindow, SyncWriteFailureNotifier, WriteFailureNotices, is_rename_onto_held_file, window_notifier,
};
