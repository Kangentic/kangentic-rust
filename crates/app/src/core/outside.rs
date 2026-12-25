//! Small stand-ins for what `app-config` and `db-repositories` ask of parts of the app that have not landed:
//! the reports, the file watcher and the files on hosts. `Cargo.toml` lists them as open.

use std::error::Error;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{self, ReportDetails};
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_app_config::config::{FileWatching, HostTeamFile, HostTeamFiles, HostTeamRead, HostTeamWrite};
use kangentic_app_config::disk::{Disk, LocalDisk};
use kangentic_app_config::outside::{ErrorReports, HandledReport, Later, ReportLevel, ReportTags};
use kangentic_app_core::quit::ShutdownFlag;
use kangentic_app_services::spawn_failure::{LaunchReports, PreflightFailure};
use kangentic_db_repositories::{FailureLog, ProjectRoots, SoftAccess};
use kangentic_diagnostics::artifacts::domain_report::MessageReports;
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde_json::{Map, Value};
use tokio::runtime::Handle;
use tokio::time::Instant;

/// How often a watched file is looked at.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// Failures go to the log. The port sends no reports.
pub struct Log;

impl FailureLog for Log {
    fn report(&self, error: &(dyn Error + 'static), stage: &'static str) {
        tracing::error!("[db] {stage}: {error}");
    }

    fn degraded(&self, error: &(dyn Error + 'static), access: SoftAccess) {
        tracing::error!("{} {}: {error}. {}", access.tag, access.operation, access.note);
    }
}

impl ErrorReports for Log {
    fn report(&self, source: &'static str, error: &CaughtError, _tags: ReportTags, _level: ReportLevel) {
        tracing::error!("[{source}] {}", error.message);
    }

    fn send(&self, report: HandledReport) {
        tracing::error!("[report] {} {:?}", report.message, report.tags);
    }
}

impl handled_report::ErrorReports for Log {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        tracing::error!("[report] {error} {:?}", details.tags);
        true
    }

    /// Whoever has work under way while the core ends takes [`LogUntilQuit`].
    fn is_shutting_down(&self) -> bool {
        false
    }
}

/// [`Log`] for the sessions and the messages. What fails because the core ends is no failure to them.
pub struct LogUntilQuit(pub Arc<ShutdownFlag>);

impl handled_report::ErrorReports for LogUntilQuit {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        Log.report_handled_error(error, details)
    }

    fn is_shutting_down(&self) -> bool {
        self.0.is_set()
    }
}

impl LaunchReports for Log {
    fn preflight(&self, failure: PreflightFailure<'_>) {
        tracing::error!("[launch] {}: {}", failure.cause, failure.error);
    }
}

/// The port sends no reports, so the site of a new link is told to nobody.
impl MessageReports for Log {
    fn is_active(&self) -> bool {
        false
    }

    fn report_message(&self, _message: &str, _tags: Tags, _fingerprint: Vec<String>) -> bool {
        false
    }
}

/// The port counts nothing and sends nothing.
pub struct SilentTelemetry;

impl Telemetry for SilentTelemetry {
    fn track_event(&self, _name: &str, _properties: Map<String, Value>) {}

    fn report_handled_error(&self, report: HandledError) {
        tracing::error!("[report] {} {:?}", report.message, report.tags);
    }

    fn redact_event_text(&self, text: &str) -> String {
        text.to_owned()
    }
}

/// There are no error reports to leave a project's folder out of.
pub struct NoReports;

impl ProjectRoots for NoReports {
    fn remember(&self, _paths: &[&str]) {}
}

/// Watches a file by looking at its size and time. `FileWatcher` of `src/main/pty/readers/file-watcher.ts`
/// asks the system too, and takes this one's place.
pub struct LookingWatcher {
    pub runtime: Handle,
}

struct Watching(tokio::task::AbortHandle);

impl Drop for Watching {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl FileWatching for LookingWatcher {
    fn watch(
        &self,
        file: &Path,
        debounce: Duration,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let file = file.to_path_buf();
        // Taken now and not in the task, or a change right after the call would go unseen.
        let mut seen = LocalDisk.stamp(&file).ok();
        let looking = self.runtime.spawn(async move {
            let mut changed_at: Option<Instant> = None;
            loop {
                let wait = changed_at.map_or(LOOK_EVERY, |_| debounce.min(LOOK_EVERY));
                tokio::time::sleep(wait).await;
                let looked = file.clone();
                let look = tokio::task::spawn_blocking(move || LocalDisk.stamp(&looked).ok());
                let now = look.await.ok().flatten();
                if now != seen {
                    seen = now;
                    changed_at = Some(Instant::now());
                } else if changed_at.is_some_and(|changed_at| changed_at.elapsed() >= debounce) {
                    changed_at = None;
                    on_change();
                }
            }
        });
        Box::new(Watching(looking.abort_handle()))
    }
}

/// Every project is on this computer.
pub struct NoHosts;

impl HostTeamFiles for NoHosts {
    fn place_of(&self, _project: &Path) -> Option<HostTeamFile> {
        None
    }

    fn read(&self, _place: &HostTeamFile) -> Later<HostTeamRead> {
        Box::pin(async { HostTeamRead::Unreachable(None) })
    }

    fn write(
        &self,
        _place: &HostTeamFile,
        _content: String,
        _expected: Option<String>,
    ) -> Later<HostTeamWrite> {
        Box::pin(async { HostTeamWrite::Failed(None) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[tokio::test]
    async fn a_watcher_calls_once_a_change_is_old_enough_and_stops_when_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("kangentic.json");
        let calls = Arc::new(AtomicUsize::new(0));
        let watcher = LookingWatcher {
            runtime: Handle::current(),
        };
        let heard = Arc::clone(&calls);
        let count = move || {
            heard.fetch_add(1, Ordering::SeqCst);
        };
        let watching = watcher.watch(&file, Duration::from_millis(50), Box::new(count));
        fs::write(&file, "{}").unwrap();
        let heard = async {
            while calls.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), heard)
            .await
            .unwrap();
        drop(watching);
        fs::write(&file, "{ }").unwrap();
        tokio::time::sleep(LOOK_EVERY + Duration::from_millis(300)).await;
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }
}
