//! `kangentic.json`, the board's file in the project's repository, and `kangentic.local.json`, which only this
//! computer has (`src/main/config/board-config/`).
//!
//! People edit both by hand, and other versions of the app write them. So they are JSON here and not a type,
//! and each part of one is checked where it is read.

mod apply;
mod automations;
mod check;
mod columns;
mod file;
mod format;
mod host;
mod import_columns;
mod json;
mod manager;
mod merge;
mod priorities;
mod prune;
mod sections;
mod split;
mod warnings;

pub use automations::UniqueName;
pub use check::validate_board_config;
pub use file::{BoardFileError, atomic_write_json, board_fingerprint};
pub use format::{
    CURRENT_VERSION, LOCAL_FILE, TEAM_FILE, file_format_version_for, is_newer_file_format,
    newer_format_reason, read_serve_config,
};
pub use host::{
    HOST_TEAM_POLL, HOST_TEAM_RESEND_MAX, HOST_TEAM_TOO_LARGE_POLL, HostTeamFile, HostTeamFiles,
    HostTeamProblem, HostTeamRead, HostTeamWrite, log_has_details_reason, team_not_applied_warning,
};
pub use json::string_of;
pub use manager::{
    BoardApplied, BoardConfigManager, BoardConfigOutside, BoardContentApplied, BoardCopyError,
    BoardFile, BoardPromptLists, BoardWindow, CopiedColumn, FileWatching,
};
pub use merge::merge_board_configs;
pub use priorities::{PriorityLevel, PriorityLevelLookup, board_priority_levels};
pub use prune::PrunedReferences;
pub use split::TeamBoardColumns;
pub use warnings::{Translate, quoted};

pub(crate) use json::is_truthy;

#[cfg(test)]
mod tests;
