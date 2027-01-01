//! Makes the parts that keep the app's logs, crashes and messages, all over one queue of writes.

use std::sync::Arc;

use jiff::tz::TimeZone;
use kangentic_agent_common::Platform;
use kangentic_agent_common::node_path::WorkingDirectory;
use kangentic_analytics::analytics::handled_report::ErrorReports;
use kangentic_shared_types::CrashRecordVersions;
use tokio::runtime::Handle;

use crate::clock::MeasuringClock;
use crate::crashes::crash_capture::{CrashCapture, CrashCaptureOptions};
use crate::crashes::debug_dump::{DebugDumpFacts, resolve_debug_dump_directory};
use crate::gpu::gpu_health::GpuHealth;
use crate::gpu::linux_gpu_zygote::LinuxGpuZygoteProbe;
use crate::lag::event_loop_lag::LagMonitor;
use crate::logs::append_queue::{AppendFiles, AppendQueue};
use crate::logs::ipc_recorder::{IpcRecorder, IpcRecorderOptions};
use crate::logs::log_mirror::{LogMirror, LogMirrorOptions, PrintLine};
use crate::memory::host_memory::HostMemory;

type Flag = Box<dyn Fn() -> bool + Send + Sync>;

/// What the parts need of the app. The functions are asked each time something is about to be written, so
/// this can be made before any project or setting is there.
pub struct DiagnosticsOptions {
    pub files: Arc<dyn AppendFiles>,
    /// Writes of logs run on its threads.
    pub runtime: Handle,
    pub platform: Platform,
    pub clock: Arc<dyn MeasuringClock>,
    pub monitor: Arc<LagMonitor>,
    /// The folder of the open project.
    pub project_root: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    /// The app's own data folder.
    pub config_directory: String,
    /// The value of [`DATA_DIRECTORY_VARIABLE`](crate::crashes::debug_dump::DATA_DIRECTORY_VARIABLE).
    pub data_directory: Option<String>,
    /// The setting `developer.activityDebugOverlay`.
    pub activity_debug_overlay: Flag,
    /// The setting `developer.persistConsoleLogs`.
    pub persists_console_logs: Flag,
    /// The setting `developer.recordIpcTraffic`.
    pub records_ipc_traffic: Flag,
    pub time_zone: TimeZone,
    /// [`print_to_terminal`](crate::logs::log_mirror::print_to_terminal) in the app.
    pub echo: PrintLine,
    pub versions: CrashRecordVersions,
    pub gpu_health: Arc<GpuHealth>,
    /// Only on Linux.
    pub zygote_probe: Option<LinuxGpuZygoteProbe>,
    pub host_memory: Arc<HostMemory>,
    pub reports: Arc<dyn ErrorReports>,
}

/// The parts, made once at the start of the app.
pub struct Diagnostics {
    /// Drain it when the app ends.
    pub queue: AppendQueue,
    /// The code that runs a message's handler asks it.
    pub recorder: IpcRecorder,
    /// Add it to the subscriber. The layer that reports errors goes around it, as in the original.
    pub mirror: LogMirror,
    /// The window tells it what crashed. Call its `install_panic_hook` as well.
    pub crashes: Arc<CrashCapture>,
    platform: Platform,
    project_root: Arc<dyn Fn() -> Option<String> + Send + Sync>,
    activity_debug_overlay: Flag,
    data_directory: Option<String>,
}

impl Diagnostics {
    /// `installDiagnostics(context)`
    #[must_use]
    pub fn new(options: DiagnosticsOptions) -> Self {
        let DiagnosticsOptions {
            files,
            platform,
            clock,
            monitor,
            project_root,
            ..
        } = options;
        let queue = AppendQueue::new(files.clone(), options.runtime);
        let root = || {
            let project_root = Arc::clone(&project_root);
            Box::new(move || project_root())
        };
        let recorder = IpcRecorder::new(
            queue.clone(),
            platform,
            clock.clone(),
            monitor.clone(),
            IpcRecorderOptions {
                project_root: root(),
                is_enabled: options.records_ipc_traffic,
                max_log_file_bytes: None,
            },
        );
        let mirror = LogMirror::new(
            queue.clone(),
            platform,
            clock.clone(),
            monitor,
            LogMirrorOptions {
                project_root: root(),
                persists_info_and_debug: options.persists_console_logs,
                config_directory: options.config_directory.clone(),
                time_zone: options.time_zone,
                echo: options.echo,
            },
        );
        let crashes = Arc::new(CrashCapture::new(CrashCaptureOptions {
            files,
            platform,
            clock,
            project_root: root(),
            config_directory: options.config_directory,
            versions: options.versions,
            gpu_health: options.gpu_health,
            zygote_probe: options.zygote_probe,
            host_memory: options.host_memory,
            reports: options.reports,
        }));
        Self {
            queue,
            recorder,
            mirror,
            crashes,
            platform,
            project_root,
            activity_debug_overlay: options.activity_debug_overlay,
            data_directory: options.data_directory,
        }
    }

    /// `resolveDebugDumpDir()`: where the activity engine writes a snapshot now, or `None` for nowhere.
    #[must_use]
    pub fn debug_dump_directory<D: WorkingDirectory + ?Sized>(
        &self,
        working_directory: &D,
    ) -> Option<String> {
        let root = (self.project_root)();
        let facts = DebugDumpFacts {
            overlay_enabled: (self.activity_debug_overlay)(),
            project_root: root.as_deref(),
            data_directory: self.data_directory.as_deref(),
        };
        resolve_debug_dump_directory(facts, self.platform, working_directory)
    }
}
