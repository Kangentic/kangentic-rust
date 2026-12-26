//! Small stand-ins for what `app-config` and `db-repositories` ask of parts of the app that have not landed
//! or that the port leaves out: the reports and the files on hosts. The watch of the board's own files is here too.

use std::cell::RefCell;
use std::collections::HashMap;
use std::error::Error;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use kangentic_agent_common::telemetry::{HandledError, Telemetry};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{self, ReportDetails};
use kangentic_analytics_push::analytics::run_state::Tags;
use kangentic_app_config::config::{FileWatching, HostTeamFile, HostTeamFiles, HostTeamRead, HostTeamWrite};
use kangentic_app_config::outside::{ErrorReports, HandledReport, Later, ReportLevel, ReportTags};
use kangentic_app_core::quit::ShutdownFlag;
use kangentic_app_messages::main_thread::MainThread as DeskThread;
use kangentic_app_services::spawn_failure::{LaunchReports, PreflightFailure};
use kangentic_db_repositories::{FailureLog, ProjectRoots, SoftAccess};
use kangentic_diagnostics::artifacts::domain_report::MessageReports;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatcher, FileWatcherOptions};
use kangentic_shared_content::error_reporting::handled_error_copy::CaughtError;
use serde_json::{Map, Value};

use super::shared::OnTheDesk;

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

/// The watched files. The watchers live on the desk's thread, and who asks for one can be on any.
pub struct WatchedFiles {
    main: MainThread,
    open: RefCell<HashMap<u64, FileWatcher>>,
}

/// Watches the board's own files.
pub struct DeskWatcher {
    files: DeskThread<WatchedFiles>,
    so_far: AtomicU64,
}

/// Ends its watch when it is dropped.
struct Watching {
    number: u64,
    is_closed: Arc<AtomicBool>,
    files: DeskThread<WatchedFiles>,
}

impl Drop for Watching {
    fn drop(&mut self) {
        // From now on no change is told, though the watch itself can end a moment later.
        self.is_closed.store(true, Ordering::Release);
        let number = self.number;
        self.files.tell(move |files| {
            let ended = files.open.borrow_mut().remove(&number);
            drop(ended);
        });
    }
}

impl DeskWatcher {
    /// Has to be called on the desk's thread, inside its `LocalSet`. The files are watched as long as somebody holds
    /// the second answer.
    pub fn new(main: MainThread) -> (Self, Rc<WatchedFiles>) {
        let files = Rc::new(WatchedFiles {
            main,
            open: RefCell::default(),
        });
        let watcher = Self {
            files: DeskThread::of(&files, &OnTheDesk),
            so_far: AtomicU64::new(0),
        };
        (watcher, files)
    }
}

impl FileWatching for DeskWatcher {
    fn watch(
        &self,
        file: &Path,
        debounce: Duration,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Box<dyn Send + Sync> {
        let number = self.so_far.fetch_add(1, Ordering::Relaxed);
        let is_closed = Arc::new(AtomicBool::new(false));
        let closed = Arc::clone(&is_closed);
        let path = file.display().to_string();
        self.files.tell(move |files| {
            let options = FileWatcherOptions {
                debounce,
                ..FileWatcherOptions::new(path, move || {
                    if !closed.load(Ordering::Acquire) {
                        on_change();
                    }
                })
            };
            let watcher = FileWatcher::new(files.main.clone(), options);
            files.open.borrow_mut().insert(number, watcher);
        });
        Box::new(Watching {
            number,
            is_closed,
            files: self.files.clone(),
        })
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
    use super::super::thread::with_timers;
    use std::fs;
    use std::sync::atomic::AtomicUsize;

    use kangentic_activity_tracking::{SystemClock, Timers};
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_pty_lifecycle::main_thread::TokioTasks;
    use kangentic_pty_lifecycle::readers::system_watches::SystemWatches;
    use tokio::task::LocalSet;

    use super::*;

    #[tokio::test]
    async fn a_watcher_calls_once_a_change_is_old_enough_and_stops_when_dropped() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("kangentic.json");
        let calls = Arc::new(AtomicUsize::new(0));
        let heard = Arc::clone(&calls);
        let count = move || {
            heard.fetch_add(1, Ordering::SeqCst);
        };
        let clock = Rc::new(SystemClock::default());
        let timers = Rc::new(Timers::new(clock.clone()));
        let watched = async {
            let tasks = Rc::new(TokioTasks);
            let (watcher, _files) = DeskWatcher::new(MainThread {
                timers: Rc::clone(&timers),
                tasks: tasks.clone(),
                files: Arc::new(SystemFiles),
                watches: Rc::new(SystemWatches::new(tasks)),
            });
            // Asked for on another thread, as the open of a project does.
            let path = file.clone();
            let asking = std::thread::spawn(move || {
                let watching = watcher.watch(&path, Duration::from_millis(50), Box::new(count));
                (watcher, watching)
            });
            let (_watcher, watching) = asking.join().unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            fs::write(&file, "{}").unwrap();
            while calls.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            drop(watching);
            let told = calls.load(Ordering::SeqCst);
            fs::write(&file, "{ }").unwrap();
            tokio::time::sleep(Duration::from_millis(400)).await;
            assert_eq!(calls.load(Ordering::SeqCst), told);
        };
        let desk = LocalSet::new();
        let watched = with_timers(&desk, &timers, &*clock, watched);
        tokio::time::timeout(Duration::from_secs(15), watched)
            .await
            .unwrap();
    }
}
