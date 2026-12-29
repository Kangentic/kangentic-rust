//! What the app hands to the SDK that sends error reports, and what it changes in a report before it goes.
//!
//! The port sends nothing. [`ErrorSinkOff`] is the only sink outside the tests. It has nowhere to send to,
//! which the original also has a case for. It then never starts, and every call here does nothing.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_shared_content::error_reporting::benign_renderer_errors::BENIGN_RENDERER_ERRORS;
use kangentic_shared_content::error_reporting::breadcrumbs::{
    Breadcrumb, RELAY_DIAL_BREADCRUMB_CATEGORY,
};
use kangentic_shared_content::error_reporting::data_collection::{
    DataCollection, SENTRY_DATA_COLLECTION,
};
use kangentic_shared_content::error_reporting::handled_error_copy::{
    CaughtError, HandledErrorContexts,
};
use kangentic_shared_content::error_reporting::ipc_rejection::is_ipc_rejection_main_saw;
use kangentic_shared_types::HostMemorySample;
use serde::Serialize;
use serde_json::{Map, Value, json};
use tokio::runtime::Handle;

use super::caught::{Caught, Facts};
use super::crash_notice::CrashNoticeHolder;
use super::event::{ErrorEvent, edit_members};
use super::handled_report::{ErrorReports, ReportDetails, ReportLevel};
use super::minidump::read_minidump_identity;
use super::native_crash::{
    NativeCrashContext, NativeCrashOwner, correct_native_crash_event, is_guest_page_crash_event,
    restore_own_renderer_process_tag, to_guest_page_crash_warning,
};
use super::redact::{FolderPatterns, PathRedaction, UserFolders};
use super::run_state::{RunState, Tags};
use super::run_uptime::PreviousRun;
use crate::outside::{BoxError, Clock, Platform};
use crate::words::words;

/// The most frames the SDK keeps of a stack. One with exactly this many was cut.
pub const SENTRY_STACK_FRAME_LIMIT: usize = 50;
const MINIDUMP_ATTACHMENT_TYPE: &str = "event.minidump";
const GPU_LAUNCH_FAILED_MESSAGE: &str = "'GPU' process exited with 'launch-failed'";

/// Whether to report errors: `KANGENTIC_TELEMETRY` and `KANGENTIC_ERROR_REPORTING` first, and else only in
/// a packaged app.
#[must_use]
pub fn resolve_error_reporting_enabled(
    telemetry: Option<&str>,
    error_reporting: Option<&str>,
    is_packaged: bool,
) -> bool {
    let is_off = |value| matches!(value, Some("0" | "false"));
    let is_on = |value| matches!(value, Some("1" | "true"));
    if is_off(telemetry) || is_off(error_reporting) {
        return false;
    }
    is_on(error_reporting) || is_on(telemetry) || is_packaged
}

/// Whether the SDK drops an event with this message before it asks [`ErrorReporting::before_send`].
#[must_use]
pub fn is_ignored_error(message: &str) -> bool {
    // `/EPIPE: .*, write/`, on one line.
    let failed_write = |code: &str| {
        message
            .split(['\n', '\r', '\u{2028}', '\u{2029}'])
            .filter_map(|line| line.split_once(code))
            .any(|(_, rest)| rest.contains(", write"))
    };
    let says = |text: &str| message.contains(text);
    says("write EAGAIN")
        || says("write EPIPE")
        || failed_write("EPIPE: ")
        || failed_write("EAGAIN: ")
        || says("'Utility' process exited with")
        || says("'GPU' process exited with 'abnormal-exit'")
        || says("'browser-guest' process exited with")
        || says("'artifact-viewer' process exited with")
        || is_ipc_rejection_main_saw(message)
        || BENIGN_RENDERER_ERRORS.into_iter().any(says)
}

/// How the SDK is set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SdkOptions {
    pub data_collection: DataCollection,
    pub attach_stacktrace: bool,
    /// The parts of the SDK that are not used as they come. The breadcrumbs are used, without the events of
    /// the power monitor that `keep_power_monitor_breadcrumb` turns away.
    pub replaced_integrations: [&'static str; 2],
}

pub const SDK_OPTIONS: SdkOptions = SdkOptions {
    data_collection: SENTRY_DATA_COLLECTION,
    attach_stacktrace: false,
    replaced_integrations: ["MainProcessSession", "ElectronBreadcrumbs"],
};

words! {
    CaptureLevel {
        Error = "error",
        Warning = "warning",
        Info = "info",
    }
}

words! {
    DialResult {
        Opened = "opened",
        Failed = "failed",
        TimedOut = "timed_out",
    }
}

/// How one dial ended. One this computer ended itself has none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelayDialOutcome {
    pub dial_id: String,
    pub stack: &'static str,
    pub outcome: DialResult,
}

#[derive(Debug, Clone)]
pub enum Captured {
    /// With the errors it wraps, which the SDK sends too.
    Error(Caught),
    Message(String),
}

/// One report, as the SDK is given it.
#[derive(Debug, Clone)]
pub struct Capture {
    pub what: Captured,
    pub level: CaptureLevel,
    pub tags: Tags,
    pub contexts: HandledErrorContexts,
    pub fingerprint: Option<Vec<String>>,
}

/// The SDK that sends reports.
///
/// One that sends has to do what the original's setup asks for:
/// - drop an event [`is_ignored_error`] holds for,
/// - pass each other event through [`ErrorReporting::before_send`],
/// - pass each breadcrumb through `filter_breadcrumb`,
/// - name a page's process with `RendererClassification::renderer_name`,
/// - and call [`ErrorReporting::on_sent`] after each send.
pub trait ErrorSink: Send + Sync {
    /// Whether there is an address to send to. Without one, nothing starts.
    fn has_destination(&self) -> bool;
    /// # Errors
    /// When the SDK cannot start. Nothing is reported then.
    fn start(&self, options: &SdkOptions) -> Result<(), BoxError>;
    fn set_user(&self, client_id: &str);
    /// Something every later report has with it.
    fn set_context(&self, name: &str, context: Map<String, Value>);
    fn add_breadcrumb(&self, crumb: Breadcrumb);
    /// # Errors
    /// When the report could not be taken.
    fn capture(&self, capture: Capture) -> Result<(), BoxError>;
}

/// Sends nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct ErrorSinkOff;

impl ErrorSink for ErrorSinkOff {
    fn has_destination(&self) -> bool {
        false
    }

    fn start(&self, _options: &SdkOptions) -> Result<(), BoxError> {
        Ok(())
    }

    fn set_user(&self, _client_id: &str) {}

    fn set_context(&self, _name: &str, _context: Map<String, Value>) {}

    fn add_breadcrumb(&self, _crumb: Breadcrumb) {}

    fn capture(&self, _capture: Capture) -> Result<(), BoxError> {
        Ok(())
    }
}

/// What the rest of the app knows, that a report needs.
pub trait ReportSurroundings: Send + Sync {
    /// `isShuttingDown()`
    fn is_shutting_down(&self) -> bool;
    /// `getDescriptorTableContext()`
    fn descriptor_table(&self) -> Tags;
    /// `getDescriptorKindsContext()`, which Windows has none of.
    fn descriptor_kinds(&self) -> Option<Tags>;
    /// `knownProjectRoots()`
    fn project_roots(&self) -> Vec<String>;
}

/// The app, and what other parts of it decide.
pub struct ReportedApp {
    pub platform: Platform,
    pub executable_path: String,
    pub version: String,
    pub is_packaged: bool,
    pub home_directory: String,
    /// `HARD_SHUTDOWN_DEADLINE_MS`
    pub hard_shutdown_deadline_ms: i64,
    /// `SQLITE_BUSY_REPORT_DELAY_MS`: how long a report of a locked database waits, so that it can name who
    /// held the lock.
    pub sqlite_busy_report_delay: Duration,
    /// `pathPattern`
    pub folder_patterns: Box<FolderPatterns>,
}

/// Says who may hold a database that is locked.
pub type SqliteBusySource = Arc<dyn Fn() -> Result<Tags, BoxError> + Send + Sync>;

/// A file that goes with a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attachment {
    pub attachment_type: Option<String>,
    pub filename: String,
    pub data: AttachmentData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AttachmentData {
    Bytes(Vec<u8>),
    Text(String),
}

impl Attachment {
    /// Whether it is the dump of a crash.
    #[must_use]
    pub fn is_minidump(&self) -> bool {
        self.attachment_type.as_deref() == Some(MINIDUMP_ATTACHMENT_TYPE)
    }
}

/// Reports errors through an [`ErrorSink`]. A clone is the same one.
#[derive(Clone)]
pub struct ErrorReporting(Arc<Inner>);

struct Inner {
    app: ReportedApp,
    sink: Arc<dyn ErrorSink>,
    surroundings: Arc<dyn ReportSurroundings>,
    run_state: Arc<RunState>,
    crash_notices: Arc<CrashNoticeHolder>,
    clock: Arc<dyn Clock>,
    runtime: Handle,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    active: bool,
    previous_run: Option<PreviousRun>,
    sqlite_busy: Option<SqliteBusySource>,
}

fn as_context(tags: Tags) -> IndexMap<String, Value> {
    let tags = tags.into_iter();
    tags.map(|(name, value)| (name, Value::String(value)))
        .collect()
}

/// Marks an event whose stack the SDK cut.
fn tag_truncated_stack(event: &mut ErrorEvent) {
    let exceptions = event
        .get("exception")
        .and_then(|exception| exception.get("values"));
    let was_cut = exceptions
        .and_then(Value::as_array)
        .is_some_and(|exceptions| {
            exceptions.iter().any(|exception| {
                let frames = exception
                    .pointer("/stacktrace/frames")
                    .and_then(Value::as_array);
                frames.is_some_and(|frames| frames.len() == SENTRY_STACK_FRAME_LIMIT)
            })
        });
    if was_cut {
        edit_members(event, "tags", |tags| {
            tags.insert("stack_truncated".to_owned(), json!("true"));
        });
    }
}

/// The folder a path is in, and its name there. The top folder is in itself, and keeps its separator.
fn split_path(path: &str, platform: Platform) -> (&str, &str) {
    let is_separator =
        |character| character == '/' || (platform == Platform::Windows && character == '\\');
    match path.rfind(is_separator) {
        None => (".", path),
        Some(at) => (&path[..at.max(1)], &path[at + 1..]),
    }
}

impl ErrorReporting {
    #[must_use]
    pub fn new(
        app: ReportedApp,
        sink: Arc<dyn ErrorSink>,
        surroundings: Arc<dyn ReportSurroundings>,
        run_state: Arc<RunState>,
        crash_notices: Arc<CrashNoticeHolder>,
        clock: Arc<dyn Clock>,
        runtime: Handle,
    ) -> Self {
        Self(Arc::new(Inner {
            app,
            sink,
            surroundings,
            run_state,
            crash_notices,
            clock,
            runtime,
            state: Mutex::default(),
        }))
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts reporting, unless a switch or a build turns it off. The two values are what
    /// `KANGENTIC_TELEMETRY` and `KANGENTIC_ERROR_REPORTING` are set to.
    pub fn init(
        &self,
        previous_run: Option<PreviousRun>,
        telemetry: Option<&str>,
        error_reporting: Option<&str>,
    ) {
        let Inner { app, sink, .. } = &*self.0;
        self.state().previous_run = previous_run;
        let is_on = resolve_error_reporting_enabled(telemetry, error_reporting, app.is_packaged);
        if !sink.has_destination() || !is_on {
            return;
        }
        let started = sink.start(&SDK_OPTIONS);
        if let Err(error) = &started {
            tracing::error!("[ANALYTICS] Failed to initialize error reporting: {error}");
        }
        self.state().active = started.is_ok();
    }

    #[must_use]
    pub fn is_active(&self) -> bool {
        self.state().active
    }

    pub fn set_user(&self, client_id: &str) {
        if self.is_active() {
            self.0.sink.set_user(client_id);
        }
    }

    pub fn set_sqlite_busy_source(&self, source: Option<SqliteBusySource>) {
        self.state().sqlite_busy = source;
    }

    fn capture_error(&self, error: &Caught, details: ReportDetails) -> bool {
        let errno = details.tags.get("errno").map(String::as_str);
        let mut contexts = details.contexts;
        if errno == Some("EMFILE") {
            let kinds = self.0.surroundings.descriptor_kinds();
            let table = self.0.surroundings.descriptor_table();
            contexts.insert("descriptor_table".to_owned(), as_context(table));
            if let Some(kinds) = kinds {
                contexts.insert("descriptor_kinds".to_owned(), as_context(kinds));
            }
        } else if errno == Some("SQLITE_BUSY") {
            // Not under the lock, because the source is another part of the app.
            let source = self.state().sqlite_busy.clone();
            if let Some(holders) = source.and_then(|holders| holders().ok()) {
                contexts.insert("sqlite_busy".to_owned(), as_context(holders));
            }
        }
        let capture = Capture {
            what: Captured::Error(error.clone()),
            level: match details.level {
                ReportLevel::Error => CaptureLevel::Error,
                ReportLevel::Warning => CaptureLevel::Warning,
            },
            tags: details.tags,
            contexts,
            fingerprint: details.fingerprint,
        };
        self.0.sink.capture(capture).is_ok()
    }

    /// Whether the message was sent.
    pub fn report_message(
        &self,
        message: &str,
        tags: Tags,
        fingerprint: Option<Vec<String>>,
        contexts: HandledErrorContexts,
    ) -> bool {
        let capture = Capture {
            what: Captured::Message(message.to_owned()),
            level: CaptureLevel::Info,
            tags,
            contexts,
            fingerprint,
        };
        self.is_active() && self.0.sink.capture(capture).is_ok()
    }

    /// Says that the main process holds many files open.
    pub fn report_descriptor_table_high(&self, tags: Tags) {
        if !self.is_active() {
            return;
        }
        let kinds = self.0.surroundings.descriptor_kinds();
        let contexts = kinds.map(|kinds| ("descriptor_kinds".to_owned(), as_context(kinds)));
        self.report_message(
            "Main process descriptor table high",
            tags,
            Some(vec!["descriptor-table-high".to_owned()]),
            contexts.into_iter().collect(),
        );
    }

    /// Says which programs hold the memory when little is left. Whether it was sent.
    pub fn report_host_memory_census(&self, tags: Tags) -> bool {
        self.report_message(
            "Host memory census at low commit",
            tags,
            Some(vec!["host-memory-census".to_owned()]),
            HandledErrorContexts::new(),
        )
    }

    /// Keeps the census for every later report.
    pub fn set_host_memory_census(&self, tags: Tags) {
        if self.is_active() {
            let census = as_context(tags).into_iter().collect();
            self.0.sink.set_context("host_memory_census", census);
        }
    }

    /// Keeps how much memory the computer has left for every later report.
    pub fn set_host_memory(&self, sample: &HostMemorySample) {
        if !self.is_active() {
            return;
        }
        if let Ok(Value::Object(sample)) = serde_json::to_value(sample) {
            self.0.sink.set_context("host_memory", sample);
        }
    }

    /// Keeps how a dial of the relay ended for the next report.
    pub fn add_relay_dial_breadcrumb(&self, dial: &RelayDialOutcome) {
        if !self.is_active() {
            return;
        }
        let level = if dial.outcome == DialResult::Opened {
            "info"
        } else {
            "warning"
        };
        let data = [
            ("relay_dial_id", json!(dial.dial_id)),
            ("stack", json!(dial.stack)),
            ("outcome", json!(dial.outcome)),
        ];
        self.0.sink.add_breadcrumb(Breadcrumb {
            category: Some(RELAY_DIAL_BREADCRUMB_CATEGORY.to_owned()),
            level: Some(level.to_owned()),
            data: Some(
                data.map(|(name, value)| (name.to_owned(), value))
                    .into_iter()
                    .collect(),
            ),
            ..Breadcrumb::default()
        });
    }

    /// The SDK sent an event, and this is what the server answered.
    pub fn on_sent(&self, event: &ErrorEvent, status_code: Option<u16>) {
        if self.is_active() {
            self.0.crash_notices.on_sent_event(event, status_code);
        }
    }

    fn redaction(&self) -> PathRedaction {
        let app = &self.0.app;
        let user = UserFolders {
            home_directory: app.home_directory.clone(),
            case_insensitive: app.platform == Platform::Windows,
            project_roots: self.0.surroundings.project_roots(),
        };
        PathRedaction::new(&user, &*app.folder_patterns)
    }

    /// The text without the user's folders.
    #[must_use]
    pub fn redact_text(&self, text: &str) -> String {
        self.redaction().text(text)
    }

    fn native_crash_context(&self) -> NativeCrashContext {
        let app = &self.0.app;
        let (folder, name) = split_path(&app.executable_path, app.platform);
        let install_root = if app.platform == Platform::MacOs {
            split_path(folder, app.platform).0
        } else {
            folder
        };
        NativeCrashContext {
            install_root: install_root.to_owned(),
            app_executable_name: if app.is_packaged { name } else { "" }.to_owned(),
            app_version: app.version.clone(),
            case_insensitive_paths: app.platform == Platform::Windows,
            previous_run: self.state().previous_run.clone(),
            shutting_down: self.0.surroundings.is_shutting_down(),
            hard_shutdown_deadline_ms: app.hard_shutdown_deadline_ms,
        }
    }

    /// Makes a report of a crash say whose crash it was. The dump of a program that is not the app's own
    /// stays here.
    fn correct_crash(&self, event: &mut ErrorEvent, attachments: &mut Vec<Attachment>) {
        if is_guest_page_crash_event(event) {
            attachments.retain(|attachment| !attachment.is_minidump());
            to_guest_page_crash_warning(event);
            return;
        }
        restore_own_renderer_process_tag(event);
        let minidump = attachments
            .iter()
            .find(|attachment| attachment.is_minidump());
        let Some(AttachmentData::Bytes(dump)) = minidump.map(|minidump| &minidump.data) else {
            return;
        };
        let identity = read_minidump_identity(dump);
        let context = self.native_crash_context();
        let owner = correct_native_crash_event(event, identity.as_ref(), &context);
        if owner == NativeCrashOwner::Foreign {
            attachments.retain(|attachment| !attachment.is_minidump());
        }
    }

    /// The report as it may be sent, or `None` to send none. It takes away the attachments that must stay.
    #[must_use]
    pub fn before_send(
        &self,
        mut event: ErrorEvent,
        attachments: &mut Vec<Attachment>,
    ) -> Option<ErrorEvent> {
        let message = event.get("message").and_then(Value::as_str);
        if message == Some(GPU_LAUNCH_FAILED_MESSAGE) && self.0.surroundings.is_shutting_down() {
            return None;
        }
        tag_truncated_stack(&mut event);
        // A crash may be the last run's, and this run's state says nothing about it.
        if !attachments.iter().any(Attachment::is_minidump) && !is_guest_page_crash_event(&event) {
            let run_state = self.0.run_state.tags(self.0.clock.now());
            edit_members(&mut event, "tags", |tags| {
                let own = std::mem::take(tags);
                tags.extend(as_context(run_state));
                tags.extend(own);
            });
        }
        self.correct_crash(&mut event, attachments);
        self.redaction().event(&mut event);
        Some(event)
    }
}

impl ErrorReports for ErrorReporting {
    fn report_handled_error(&self, error: &Caught, mut details: ReportDetails) -> bool {
        if !self.is_active() || error.facts().is_user_configuration {
            return false;
        }
        let tag = |name: &str| details.tags.get(name).map(String::as_str);
        if tag("errno") != Some("SQLITE_BUSY") || tag("database") == Some("global") {
            return self.capture_error(&as_error(error), details);
        }
        let mut tags = self.0.run_state.tags(self.0.clock.now());
        tags.extend(details.tags);
        details.tags = tags;
        let send_at = tokio::time::Instant::now() + self.0.app.sqlite_busy_report_delay;
        let (reporting, error) = (self.clone(), as_error(error));
        self.0.runtime.spawn(async move {
            tokio::time::sleep_until(send_at).await;
            reporting.capture_error(&error, details);
        });
        true
    }

    fn is_shutting_down(&self) -> bool {
        self.0.surroundings.is_shutting_down()
    }
}

/// `error instanceof Error ? error : new Error(String(error))`
fn as_error(error: &Caught) -> Caught {
    if error.is_error() {
        return error.clone();
    }
    let error = CaughtError {
        name: Some("Error".to_owned()),
        message: error.error().message.clone(),
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            ..Facts::default()
        },
        None,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As `path.dirname` and `path.basename` answer.
    #[test]
    fn the_top_folder_keeps_its_separator() {
        for (path, platform, expected) in [
            (
                "/opt/Kangentic/kangentic",
                Platform::Linux,
                ("/opt/Kangentic", "kangentic"),
            ),
            ("/kangentic", Platform::Linux, ("/", "kangentic")),
            ("/", Platform::MacOs, ("/", "")),
            ("kangentic", Platform::Linux, (".", "kangentic")),
            (
                "C:\\Programs\\Kangentic.exe",
                Platform::Windows,
                ("C:\\Programs", "Kangentic.exe"),
            ),
        ] {
            assert_eq!(split_path(path, platform), expected);
        }
    }
}
