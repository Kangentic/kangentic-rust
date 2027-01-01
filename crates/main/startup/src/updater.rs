//! How the app updates itself.

mod app_updater;
mod errors;
mod home_updates;
mod install_record;
mod linux_command;
mod mac_signing;
mod release_history;
mod restart_waiter;
mod setting;

pub use app_updater::{
    CHECK_DEDUPE_MS, CHECK_INTERVAL, CheckReason, RELEASE_HISTORY_HEADERS, SudoElevation,
    UpdateEngine, UpdateEvent, Updater, UpdaterDeps, UpdaterOutside, UpdaterParts, UpdaterSettings,
    pacman_files_list_directory, sudo_elevation_of,
};
pub use errors::engine_log_line;
pub use home_updates::{HomeUpdates, Unpacked};
pub use install_record::{
    INSTALL_RECORD_FILE, InstallRecord, InstallRecordFile, UpdateInstallRecord, UpdateTrigger,
    UpdateTriggerWord,
};
pub use linux_command::{has_system_command, linux_install_command, quote_shell_path};
pub use mac_signing::{
    RunningAppSigning, bundle_path_from_executable, classify_codesign_display,
    read_running_app_signing,
};
pub use release_history::{
    RELEASES_URL, RawReleaseNotes, ReleaseHistory, ReleaseNoteEntry, Releases,
    normalize_release_notes, parse_github_releases, version_from_tag,
};
pub use restart_waiter::{
    AgentActivitySource, RESTART_RECOUNT, RESTART_SETTLE, RestartWaiter, WaiterEvents,
    WorkingAgentReader, changes_agent_activity, count_working_local_agents,
};
pub use setting::AutoUpdateSetting;
