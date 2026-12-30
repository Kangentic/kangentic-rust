//! What the core writes down: its own log and the page's, each crash, and the messages between them. It has no terminal, so
//! a line that is in no file is lost.
//!
//! The files are the original's, under `<project>/.kangentic/logs/` of the open project, or `<configDir>/logs` while none
//! is open. The terminal host sends its lines to the core, which writes them here too.

use std::panic::{set_hook, take_hook};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, OnceLock};

use jiff::tz::TimeZone;
use kangentic_activity_engine::{DiskSnapshotFiles, SnapshotDumps};
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::node_path::ProcessDirectory;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_config::config::{ConfigManager, atomic_write_json};
use kangentic_config::disk::LocalDisk;
use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_diagnostics::gpu_health::GpuHealth;
use kangentic_diagnostics::host_memory::{HostMemory, SystemHostMemory};
use kangentic_diagnostics::install::{Diagnostics, DiagnosticsOptions};
use kangentic_diagnostics::log_mirror::print_to_terminal;
use kangentic_ipc_helpers::app::OpenProject as _;
use kangentic_run_guard::{RunGuard, TestBox};
use kangentic_shared_types::CrashRecordVersions;
use kangentic_startup::quit::ShutdownFlag;
use kangentic_startup::start::DeveloperFlagKey;
use tokio::runtime::Handle;
use tracing::{Event, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};

use super::agent::may_start::MayStart;
use super::desk::Desk;
use super::git::NoUsage;
use super::outside::Log;
use super::paths::plain;
use super::reports::Reports;
use super::shared::{OnTheDesk, OpenNow};
use super::startup::app_program::{GPU_HEALTH_FILE, facts};
use crate::place::is_named;

/// What the desk has made by the time that something asks.
struct Made {
    open: OpenNow,
    configs: ConfigManager,
    quitting: Arc<ShutdownFlag>,
}

type Later = Arc<OnceLock<Made>>;

/// All of it, over one queue of writes. A copy is the same one.
#[derive(Clone)]
pub struct Records {
    pub diagnostics: Arc<Diagnostics>,
    pub host_memory: Arc<HostMemory>,
    pub reports: Arc<Reports>,
    made: Later,
}

/// A crash while the core ends is no defect.
struct LogUntilTheEnd(Later);

impl ErrorReports for LogUntilTheEnd {
    fn report_handled_error(&self, error: &Caught, details: ReportDetails) -> bool {
        Log.report_handled_error(error, details)
    }

    fn is_shutting_down(&self) -> bool {
        self.0.get().is_some_and(|made| made.quitting.is_set())
    }
}

/// [`Diagnostics::mirror`], which the page's lines need too.
struct Mirror(Arc<Diagnostics>);

impl<S: Subscriber> Layer<S> for Mirror {
    fn enabled(&self, metadata: &Metadata<'_>, context: Context<'_, S>) -> bool {
        self.0.mirror.enabled(metadata, context)
    }

    fn on_event(&self, event: &Event<'_>, context: Context<'_, S>) {
        self.0.mirror.on_event(event, context);
    }
}

impl Records {
    /// Makes the parts. They write nothing yet.
    pub fn new(guard: &RunGuard, runtime: Handle) -> Self {
        let made = Later::default();
        let facts = facts();
        let flag = |key: DeveloperFlagKey| {
            let (made, facts) = (Arc::clone(&made), facts.clone());
            move || {
                made.get()
                    .is_some_and(|made| facts.developer_flag(&made.configs.load(), key))
            }
        };
        // The test container keeps every line, because its folder is gone after the run.
        let keeps_all = TestBox::here().is_ok() && MayStart::of_core(guard).is_some();
        let persists = flag(DeveloperFlagKey::PersistConsoleLogs);
        let shown = Arc::clone(&made);
        let clock = Arc::new(SystemMeasuringClock::default());
        let host_memory = Arc::new(HostMemory::new(
            Arc::new(SystemHostMemory),
            clock.clone(),
            facts.is_dev,
        ));
        let folder = plain(guard.data_dir());
        // The window has no version of these.
        let unknown = || "unknown".to_owned();
        let reports = Reports::new(guard, runtime.clone());
        let diagnostics = Diagnostics::new(DiagnosticsOptions {
            files: Arc::new(SystemFiles),
            runtime,
            platform: facts.platform,
            clock: clock.clone(),
            monitor: Arc::clone(LagMonitor::global()),
            project_root: Arc::new(move || shown.get()?.open.path()),
            config_directory: folder.display().to_string(),
            // The original has one only in a copy that was given a folder.
            data_directory: is_named(&folder).then(|| folder.display().to_string()),
            activity_debug_overlay: Box::new(flag(DeveloperFlagKey::ActivityDebugOverlay)),
            persists_console_logs: Box::new(move || keeps_all || persists()),
            records_ipc_traffic: Box::new(flag(DeveloperFlagKey::RecordIpcTraffic)),
            time_zone: TimeZone::system(),
            echo: Box::new(print_to_terminal),
            versions: CrashRecordVersions {
                kangentic: facts.version,
                electron: unknown(),
                node: unknown(),
                chrome: unknown(),
            },
            gpu_health: Arc::new(GpuHealth::new(
                Arc::new(SystemFiles),
                Box::new(|path, value| {
                    atomic_write_json(&LocalDisk, path, value).map_err(|error| error.source)
                }),
                clock,
                Arc::new(NoUsage),
                &folder.join(GPU_HEALTH_FILE).to_string_lossy(),
                env!("CARGO_PKG_VERSION"),
            )),
            // Not connected. `docs/platforms/gpu-failures.md` says what it would look for.
            zygote_probe: None,
            host_memory: Arc::clone(&host_memory),
            reports: Arc::new(LogUntilTheEnd(Arc::clone(&made))),
        });
        Self {
            diagnostics: Arc::new(diagnostics),
            host_memory,
            reports,
            made,
        }
    }

    /// Hears every line and every panic from now on. Call it once, in the process that has the claim on the folder.
    pub fn hear(&self) {
        self.reports.publish();
        let mirror = Mirror(Arc::clone(&self.diagnostics));
        // Fails when this process logs somewhere already, and then that goes on.
        let _ =
            tracing::subscriber::set_global_default(tracing_subscriber::registry().with(mirror));
        self.diagnostics.crashes.install_panic_hook();
        let previous = take_hook();
        set_hook(Box::new(move |panic| {
            tracing::error!("[core] {panic}");
            previous(panic);
        }));
    }

    /// From now on the files are those of the project that is open, and the settings are asked.
    pub fn follow(&self, desk: &Desk) {
        self.reports.follow(desk);
        // Only the first desk of a process is followed, and there is one.
        let _ = self.made.set(Made {
            open: desk.open_now.clone(),
            configs: desk.configs.clone(),
            quitting: Arc::clone(&desk.quitting),
        });
    }

    /// What the activity engine knows of each session goes to a file, where the settings or the data folder ask for it.
    pub fn debug_snapshots(&self) -> Rc<SnapshotDumps> {
        let diagnostics = Arc::clone(&self.diagnostics);
        let folder = move || {
            diagnostics
                .debug_dump_directory(&ProcessDirectory)
                .map(PathBuf::from)
        };
        Rc::new(SnapshotDumps::new(
            Box::new(folder),
            Arc::new(DiskSnapshotFiles),
            Rc::new(OnTheDesk),
        ))
    }

    /// Writes what still waits, and sends the last reports. For a process that ends now.
    pub fn end(&self) {
        self.reports.end();
        self.diagnostics.queue.drain();
    }
}

#[cfg(test)]
pub mod tests {
    use std::fmt::{Debug, Write as _};
    use std::sync::Mutex;

    use tracing::field::Field;

    use super::*;

    struct Heard(Arc<Mutex<String>>);

    impl<S: Subscriber> Layer<S> for Heard {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
            let mut lines = self.0.lock().unwrap();
            event.record(&mut |_: &Field, value: &dyn Debug| writeln!(lines, "{value:?}").unwrap());
        }
    }

    /// Writes down what is logged where it is the subscriber.
    pub fn hears() -> (impl Subscriber + Send + Sync, Arc<Mutex<String>>) {
        let lines = Arc::<Mutex<String>>::default();
        let heard = tracing_subscriber::registry().with(Heard(Arc::clone(&lines)));
        (heard, lines)
    }

    /// What this thread logs while `work` runs.
    pub fn logged(work: impl FnOnce()) -> String {
        let (heard, lines) = hears();
        tracing::subscriber::with_default(heard, work);
        std::mem::take(&mut *lines.lock().unwrap())
    }

    /// Whoever hears that it was sent does not report it again.
    #[test]
    fn a_failure_is_logged_and_does_not_count_as_sent_where_nobody_sends() {
        let lines = logged(|| {
            let reports = LogUntilTheEnd(Later::default());
            let error = Caught::named("Error", "it broke");
            assert!(!reports.report_handled_error(&error, ReportDetails::default()));
            assert!(!reports.is_shutting_down());
        });
        assert!(lines.starts_with("[report] it broke"), "{lines}");
    }
}
