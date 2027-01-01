//! Writes a file for each crash: of the main process, of a page, of its preload script, and of the GPU process.
//!
//! The files are in `<project>/.kangentic/logs/crashes/`, and in `<configDir>/logs/crashes/` while no project
//! is open. They are written at once and not through the queue, because the process may be about to end. Two
//! crashes in the same millisecond share a file, and the second one stays.
//!
//! The original listens to Electron itself. Here the window tells [`CrashCapture`] what happened.

use std::any::Any;
use std::backtrace::Backtrace;
use std::io;
use std::panic::PanicHookInfo;
use std::sync::Arc;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::Files;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{
    ChokepointDetails, ChokepointReporter, ErrorReports,
};
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    CrashRecord, CrashRecordKind, CrashRecordSource, CrashRecordVersions, Number,
};
use serde_json::{Value, json};

use crate::clock::{MeasuringClock, iso_string};
use crate::crashes::push_callback::PushCallbackReports;
use crate::crashes::stream_error::is_benign_stream_write_error;
use crate::gpu::gpu_health::{FeatureStatus, GpuHealth, is_gpu_fault};
use crate::gpu::linux_gpu_zygote::LinuxGpuZygoteProbe;
use crate::logs::log_mirror::resolve_log_directory;
use crate::memory::host_memory::HostMemory;

/// The name of each thread that works on a picture. A panic on one is no crash of the app.
pub const PICTURE_THREAD_NAME: &str = "artifact-picture";

/// What a failure of the main process was.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainFailure {
    /// A panic.
    UncaughtException,
    /// Work that ran on its own ended with an error nobody took.
    UnhandledRejection,
}

/// What a crash record needs of the app.
pub struct CrashCaptureOptions {
    pub files: Arc<dyn Files>,
    pub platform: Platform,
    pub clock: Arc<dyn MeasuringClock>,
    /// The folder of the open project. A panic asks for it on its own thread, so it must not wait for a lock
    /// that thread may hold.
    pub project_root: Box<dyn Fn() -> Option<String> + Send + Sync>,
    /// The app's own data folder.
    pub config_directory: String,
    pub versions: CrashRecordVersions,
    pub gpu_health: Arc<GpuHealth>,
    /// Only on Linux.
    pub zygote_probe: Option<LinuxGpuZygoteProbe>,
    pub host_memory: Arc<HostMemory>,
    /// It also says whether the app is quitting.
    pub reports: Arc<dyn ErrorReports>,
}

/// Writes the crash records. The app makes one, at its start.
pub struct CrashCapture {
    options: CrashCaptureOptions,
    preload_reports: ChokepointReporter,
    push_callbacks: PushCallbackReports,
}

pub(crate) fn panic_message(payload: &(dyn Any + Send)) -> &str {
    let text = payload.downcast_ref::<String>().map(String::as_str);
    text.or_else(|| payload.downcast_ref::<&str>().copied())
        .unwrap_or("Box<dyn Any>")
}

/// `println!` panics when its write fails, with the error only as text. Whether that error is one of a terminal
/// nobody reads, which is no defect of the app.
fn is_benign_print_failure(message: &str) -> bool {
    let failure = message.strip_prefix("failed printing to std");
    let code = failure.and_then(|failure| failure.rsplit_once("(os error "));
    let code = code.and_then(|(_, code)| code.strip_suffix(')')?.parse().ok());
    code.is_some_and(|code| is_benign_stream_write_error(&io::Error::from_raw_os_error(code)))
}

impl CrashCapture {
    #[must_use]
    pub fn new(options: CrashCaptureOptions) -> Self {
        Self {
            preload_reports: ChokepointReporter::new("preload", Arc::clone(&options.reports)),
            push_callbacks: PushCallbackReports::new(Arc::clone(&options.reports)),
            options,
        }
    }

    /// Writes a record for each panic from now on, and then does what the hook before it did.
    pub fn install_panic_hook(self: &Arc<Self>) {
        let capture = Arc::clone(self);
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            capture.panicked(info);
            previous(info);
        }));
    }

    fn panicked(&self, info: &PanicHookInfo<'_>) {
        let message = panic_message(info.payload());
        let is_picture_thread = std::thread::current().name() == Some(PICTURE_THREAD_NAME);
        if is_picture_thread || is_benign_print_failure(message) {
            return;
        }
        let place = info.location().map(|place| format!("\n    at {place}"));
        let stack = format!(
            "Error: {message}{}\n{}",
            place.unwrap_or_default(),
            Backtrace::force_capture()
        );
        self.main_process_failed(MainFailure::UncaughtException, message, Some(stack));
    }

    /// `process.on('uncaughtException')` and `process.on('unhandledRejection')`. Leave out a write that
    /// [`is_benign_stream_write_error`](crate::crashes::stream_error::is_benign_stream_write_error) knows.
    pub fn main_process_failed(&self, failure: MainFailure, message: &str, stack: Option<String>) {
        let kind = match failure {
            MainFailure::UncaughtException => CrashRecordKind::MainUncaughtException,
            MainFailure::UnhandledRejection => CrashRecordKind::MainUnhandledRejection,
        };
        // The original makes an error of a rejection that is none, and such an error has a stack.
        let made =
            (failure == MainFailure::UnhandledRejection).then(|| format!("Error: {message}"));
        let record = self.record(kind, CrashRecordSource::Main, message.to_owned());
        self.write(&CrashRecord {
            stack: stack.or(made),
            ..record
        });
    }

    /// `render-process-gone`: the process of a page ended. `url` is what the page showed.
    pub fn render_process_gone(&self, reason: &str, exit_code: Number, url: Option<String>) {
        let message = format!("Render process gone: {reason}");
        let context = [
            ("reason", json!(reason)),
            ("exitCode", json!(exit_code)),
            ("hostMemory", json!(self.options.host_memory.last_sample())),
        ];
        let record = self.record(
            CrashRecordKind::RenderProcessGone,
            CrashRecordSource::Renderer,
            message,
        );
        self.write(&CrashRecord {
            origin: url.filter(|url| !url.is_empty()),
            context: Some(context_of(context)),
            ..record
        });
    }

    /// `preload-error`. `is_own_window` is false for a page of the user, whose errors are not the app's.
    pub fn preload_failed(&self, preload_path: &str, error: &Caught, is_own_window: bool) {
        let (kind, source) = (CrashRecordKind::PreloadError, CrashRecordSource::Preload);
        self.write(&CrashRecord {
            stack: error.error().stack.clone(),
            origin: Some(preload_path.to_owned()),
            ..self.record(kind, source, error.error().message.clone())
        });
        if is_own_window {
            let details = ChokepointDetails {
                tags: [("kind".to_owned(), "preload_error".to_owned())].into(),
                ..ChokepointDetails::default()
            };
            self.preload_reports.report(error, details);
        }
    }

    /// `child-process-gone`, for the GPU process. `feature_status` is `None` when it could not be read.
    pub fn gpu_process_gone(
        &self,
        reason: &str,
        exit_code: Option<Number>,
        feature_status: Option<FeatureStatus>,
    ) {
        if reason == "clean-exit" {
            return;
        }
        let code = exit_code.map_or_else(|| "null".to_owned(), |code| code.to_string());
        tracing::warn!("[gpu] GPU process gone: {reason} (exit code {code})");
        let quit_begun = self.options.reports.is_shutting_down();
        let is_fault = is_gpu_fault(reason, exit_code, quit_begun);
        let note = if is_fault { "" } else { " (not a GPU fault)" };
        let message = format!("GPU process gone: {reason}{note}");
        let context = [
            ("reason", json!(reason)),
            ("exitCode", json!(exit_code)),
            ("gpuFault", json!(is_fault)),
            ("quitBegun", json!(quit_begun)),
        ];
        self.write(&CrashRecord {
            context: Some(context_of(context)),
            ..self.record(
                CrashRecordKind::GpuProcessGone,
                CrashRecordSource::Gpu,
                message,
            )
        });
        self.options
            .gpu_health
            .record_process_gone(reason, exit_code, feature_status, quit_begun);
    }

    /// `gpu-info-update`: the engine changed how it draws.
    pub fn gpu_info_updated(&self, feature_status: Option<FeatureStatus>) {
        let probe = self.options.zygote_probe.as_ref();
        if let Some(probe) = probe {
            probe.discover();
        }
        let snapshot = || probe.map(LinuxGpuZygoteProbe::snapshot);
        self.options
            .gpu_health
            .record_mode(feature_status, snapshot);
    }

    /// The message `crash:report`: a page caught an error itself.
    pub fn page_reported(&self, record: &CrashRecord, is_own_window: bool) {
        self.write(record);
        if is_own_window {
            self.push_callbacks.report(record);
        }
    }

    fn record(
        &self,
        kind: CrashRecordKind,
        source: CrashRecordSource,
        message: String,
    ) -> CrashRecord {
        CrashRecord {
            ts: iso_string(self.options.clock.now_ms()),
            kind: kind.into(),
            source: source.into(),
            message,
            stack: None,
            origin: None,
            context: None,
            versions: self.options.versions.clone(),
        }
    }

    /// A record that cannot be written is lost. There is nobody left to tell.
    fn write(&self, record: &CrashRecord) {
        let CrashCaptureOptions {
            files, platform, ..
        } = &self.options;
        let root = (self.options.project_root)();
        let logs =
            resolve_log_directory(root.as_deref(), &self.options.config_directory, *platform);
        let directory = platform.join(&[&logs, "crashes"]);
        if files.create_directories(&directory).is_err() {
            return;
        }
        let name = format!("{}.json", record.ts.replace([':', '.'], "-"));
        let text = js::stringify_pretty(&json!(record));
        // The app is ending with a crash, so there is nobody left to tell.
        let _ = files.write(&platform.join(&[&directory, &name]), text.as_bytes());
    }
}

fn context_of<const N: usize>(members: [(&str, Value); N]) -> IndexMap<String, Value> {
    let members = members.into_iter();
    members
        .map(|(name, value)| (name.to_owned(), value))
        .collect()
}
