//! Before the window opens on Windows, an update that waits on the disk is installed in its place.
//!
//! The window asks for it and not the core, because no part of the app may run then.

use std::sync::Arc;
use std::time::Duration;

use kangentic_config::config::WriteFailureNotices;
use kangentic_config::disk::LocalDisk;
use kangentic_config::outside::{ErrorReports, HandledReport, ReportLevel, ReportTags};
use kangentic_core_link::{LinkError, Role, Window};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_program::identity::{APPLE_TEAM, TITLE};
use kangentic_program::shipped;
use kangentic_run_guard::RunGuard;
use kangentic_startup::files::{JsonFiles, LocalJsonDisk};
use kangentic_startup::updater::InstallRecordFile;
use kangentic_updates::{Launch, ThisProgram, install_at_launch};
use serde_json::Value;

use crate::place::original_program;

/// How long a part of the app may take to answer. One that is busy is there.
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

/// The window has no way to send a report. The core writes to the same folder, and reports it when that fails.
struct OnlyTheCoreReports;

impl ErrorReports for OnlyTheCoreReports {
    fn report(&self, _: &'static str, _: &CaughtError, _: ReportTags, _: ReportLevel) {}

    fn send(&self, _: HandledReport) {}
}

/// Whether this program has to end, because an installer is about to replace it and opens the new version. `settings` are
/// the text of the app's settings.
pub async fn is_replaced(guard: &RunGuard, settings: Option<&str>) -> bool {
    let Ok(executable) = original_program() else {
        return false;
    };
    let program = ThisProgram {
        resources: shipped::folder(&executable, std::env::consts::OS),
        executable,
        title: TITLE,
        apple_team: APPLE_TEAM,
    };
    let notices = Arc::new(WriteFailureNotices::new(Arc::new(OnlyTheCoreReports)));
    let writer = JsonFiles::new(Arc::new(LocalJsonDisk), notices);
    let record = InstallRecordFile::new(guard.data_dir(), Arc::new(LocalDisk), Arc::new(writer));
    let is_used = is_used(guard);
    install_at_launch(&program, &record, is_automatic(settings), is_used).await == Launch::Ends
}

/// The setting is on until somebody turns it off.
fn is_automatic(settings: Option<&str>) -> bool {
    let settings: Option<Value> = settings.and_then(|text| serde_json::from_str(text).ok());
    let automatic = settings.and_then(|settings| settings.get("autoUpdate")?.as_bool());
    automatic.unwrap_or(true)
}

/// The core goes on with the agents when the window is closed, and the terminals go on when the core has crashed.
async fn is_used(guard: &RunGuard) -> bool {
    for role in [Role::Core, Role::Terminals] {
        let found = tokio::time::timeout(ANSWERS_WITHIN, Window::connect(guard, role)).await;
        if !matches!(found, Ok(Err(LinkError::NotRunning { .. }))) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use kangentic_core_link::{Services, claim};

    use super::*;

    #[test]
    fn updates_are_automatic_until_somebody_turns_them_off() {
        assert!(is_automatic(None));
        assert!(is_automatic(Some("{")));
        assert!(is_automatic(Some(r#"{"theme":"night"}"#)));
        assert!(is_automatic(Some(r#"{"autoUpdate":true}"#)));
        assert!(!is_automatic(Some(r#"{"autoUpdate":false}"#)));
    }

    #[tokio::test]
    async fn the_app_is_used_while_its_core_or_its_terminals_run() {
        for role in [Role::Core, Role::Terminals] {
            let folder = tempfile::tempdir().unwrap();
            let guard = RunGuard::new(folder.path()).unwrap();
            assert!(!is_used(&guard).await);
            let part = claim(&guard, role).unwrap();
            tokio::spawn(part.serve(Services::new(), std::future::pending()));
            assert!(is_used(&guard).await);
        }
    }

    /// A build of this repo has no place for its updates, so a record alone installs nothing.
    // runs-here: a program that cargo built has no package and no feed, so no installer is there to start.
    #[tokio::test]
    async fn a_start_with_nothing_on_the_disk_opens_the_window() {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        assert!(!is_replaced(&guard, None).await);
        let record = r#"{"downloadedVersion":"999.0.0"}"#;
        std::fs::write(guard.data_dir().join("update-install.json"), record).unwrap();
        assert!(!is_replaced(&guard, None).await);
    }
}
