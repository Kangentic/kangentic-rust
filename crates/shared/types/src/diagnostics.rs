//! Crashes, logs, and what the devtools read.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Is, Number, OrUnknown, ValueLocation};

/// A single reading of host-level memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostMemorySample {
    pub ts: String,
    pub platform: String,
    /// Windows commit limit; null on every other platform.
    #[serde(deserialize_with = "required")]
    pub commit_limit_bytes: Option<Number>,
    /// Windows commit remaining; null on every other platform.
    #[serde(deserialize_with = "required")]
    pub commit_remaining_bytes: Option<Number>,
    pub physical_total_bytes: Number,
    /// The OS's free figure.
    pub physical_free_bytes: Number,
    /// Linux MemAvailable: the kernel's estimate of memory available without swapping, the honest
    /// pressure figure there.
    #[serde(deserialize_with = "required")]
    pub physical_available_bytes: Option<Number>,
    /// Linux swap total and free.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub swap_total_bytes: Option<Option<Number>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub swap_free_bytes: Option<Option<Number>>,
    /// macOS kernel memory pressure level (`kern.memorystatus_vm_pressure_level`): 1 normal, 2
    /// warn, 4 critical.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub memory_pressure_level: Option<Option<Number>>,
    /// macOS kernel free memory percentage (`kern.memorystatus_level`), read the same way.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub memory_free_percent: Option<Option<Number>>,
    /// Windows: Kangentic's own commit, the sum of every Electron process's `privateBytes`
    /// (`app.getAppMetrics()`), so a reading tells Kangentic's share from everyone else's (Sentry
    /// DESKTOP-5P).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub app_commit_bytes: Option<Option<Number>>,
    /// How many agent sessions were running.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub live_session_count: Option<Option<Number>>,
}

string_enum! {
    pub enum CrashNoticeKind {
        App = "app",
        Window = "window",
    }
}

/// The one notice after a crash whose report Sentry accepted
/// (`src/main/analytics/crash-notice.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrashNotice {
    pub kind: CrashNoticeKind,
    /// The dump's own crash time (UTC ISO 8601), or null when it carried none.
    #[serde(deserialize_with = "required")]
    pub crashed_at: Option<String>,
}

/// How this launch is rendering, and whether the user still needs telling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GpuGraphicsStatus {
    /// True when Chromium was started with --disable-gpu and --in-process-gpu.
    pub software_rendering: bool,
    /// False when Chromium reports WebGL off with no fallback (a Linux with no usable GPU, Sentry
    /// DESKTOP-32), and in software mode.
    pub webgl_available: bool,
    /// `app.getGPUFeatureStatus().webgl` behind that answer: a fixed Chromium word, or `pending`
    /// (the GPU process had not reported in time) or `software-rendering`.
    pub webgl_feature_status: String,
    /// True exactly once, on the launch that recovered from a GPU-fatal run.
    pub notice_pending: bool,
}

string_enum! {
    pub enum RendererErrorContextBoundary {
        Root = "root",
        Panel = "panel",
        UnhandledRejection = "unhandled_rejection",
    }
}

/// Where a renderer error came from, sent alongside the message on
/// `ElectronAPI['analytics']['trackRendererError']`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RendererErrorContext {
    /// Which reporter caught it.
    pub boundary: RendererErrorContextBoundary,
    /// `PanelErrorBoundary`'s static `label` prop ("Changes", "Monitor").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panel: Option<String>,
}

string_enum! {
    pub enum LogEntryLevel {
        Error = "error",
        Warn = "warn",
        Info = "info",
        Debug = "debug",
        Log = "log",
    }
}

string_enum! {
    pub enum LogEntrySource {
        Main = "main",
        Renderer = "renderer",
        Preload = "preload",
    }
}

/// One line of captured console output.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogEntry {
    /// ISO 8601 timestamp.
    pub ts: String,
    pub level: OrUnknown<LogEntryLevel>,
    pub source: OrUnknown<LogEntrySource>,
    /// Stringified arguments passed to the `console.*` call.
    pub args: Vec<String>,
}

string_enum! {
    pub enum CrashRecordKind {
        MainUncaughtException = "main-uncaught-exception",
        MainUnhandledRejection = "main-unhandled-rejection",
        RenderProcessGone = "render-process-gone",
        GpuProcessGone = "gpu-process-gone",
        PreloadError = "preload-error",
        RendererWindowError = "renderer-window-error",
        RendererUnhandledRejection = "renderer-unhandled-rejection",
    }
}

string_enum! {
    pub enum CrashRecordSource {
        Main = "main",
        Renderer = "renderer",
        Preload = "preload",
        Gpu = "gpu",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashRecordVersions {
    pub kangentic: String,
    pub electron: String,
    pub node: String,
    pub chrome: String,
}

/// One captured fatal error.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrashRecord {
    /// ISO 8601 timestamp.
    pub ts: String,
    pub kind: OrUnknown<CrashRecordKind>,
    /// Process source.
    pub source: OrUnknown<CrashRecordSource>,
    pub message: String,
    /// Source-mapped stack when available.
    #[serde(deserialize_with = "required")]
    pub stack: Option<String>,
    /// Renderer-window URL or main-process module path at the time of error.
    #[serde(deserialize_with = "required")]
    pub origin: Option<String>,
    /// Additional context (e.g. render-process-gone reason+exitCode, plus the last
    /// `HostMemorySample` for a render-process-gone record).
    #[serde(deserialize_with = "required")]
    pub context: Option<IndexMap<String, Value>>,
    /// Versions captured for bug-report reproducibility.
    pub versions: CrashRecordVersions,
}

string_enum! {
    /// The reading when the open itself ran out of slots.
    pub enum DescriptorReadingValueFull {
        Full = "full",
    }
}

/// A known [`DescriptorReading`]: the lowest free descriptor number, or `'full'` when the open itself ran
/// out of slots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DescriptorReadingValue {
    Number(Number),
    Full(DescriptorReadingValueFull),
}

/// One reading of main's file descriptor table (`src/main/diagnostics/descriptor-table.ts`): the
/// lowest free descriptor number, `'full'` when the open itself ran out of slots, or null when
/// unknown.
pub type DescriptorReading = Option<DescriptorReadingValue>;

string_enum! {
    /// What one of main's descriptors is, on macOS and Linux, where the table holds sockets, pipes
    /// and kernel objects as well as files (Sentry DESKTOP-5W, `readDescriptorKinds` in
    /// `src/main/diagnostics/descriptor-table.ts`).
    pub enum DescriptorKind {
        Socket = "socket",
        Pipe = "pipe",
        Eventfd = "eventfd",
        Epoll = "epoll",
        Inotify = "inotify",
        AnonOther = "anon_other",
        MemfdShm = "memfd_shm",
        File = "file",
        CharDevice = "char_device",
        Other = "other",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessMetricsVersions {
    pub kangentic: String,
    pub electron: String,
    pub node: String,
    pub chrome: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessMetricsMainDescriptorTable {
    #[serde(deserialize_with = "required")]
    pub now: DescriptorReading,
    #[serde(deserialize_with = "required")]
    pub latest: DescriptorReading,
    #[serde(deserialize_with = "required")]
    pub peak: DescriptorReading,
    #[serde(deserialize_with = "required")]
    pub kinds: Option<IndexMap<DescriptorKind, Number>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetricsMain {
    pub rss_bytes: Number,
    pub heap_total_bytes: Number,
    pub heap_used_bytes: Number,
    pub external_bytes: Number,
    pub array_buffers_bytes: Number,
    /// The lowest free slot in main's file descriptor table, a floor on how many it holds
    /// (`src/main/diagnostics/descriptor-table.ts`, Sentry DESKTOP-59): `now`, read for this
    /// snapshot, and the probe's latest reading and the run's peak, which are null before its first
    /// reading.
    pub descriptor_table: ProcessMetricsMainDescriptorTable,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ProcessMetricsProcessCpu {
    #[serde(rename = "percentCPUUsage")]
    pub percent_cpu_usage: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetricsProcessMemory {
    pub working_set_size: Number,
    pub peak_working_set_size: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private_bytes: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetricsProcess {
    pub pid: Number,
    pub r#type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub cpu: ProcessMetricsProcessCpu,
    pub memory: ProcessMetricsProcessMemory,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub creation_time: Option<Number>,
}

/// Per-process resource usage snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMetrics {
    pub ts: String,
    pub uptime_sec: Number,
    pub platform: String,
    pub arch: String,
    pub versions: ProcessMetricsVersions,
    /// The main process's own `process.memoryUsage()`, in bytes: how much of its footprint is V8
    /// heap (`heapUsedBytes` of `heapTotalBytes`), Node external allocations (`externalBytes`, of
    /// which `arrayBuffersBytes` are Buffers and ArrayBuffers), against its resident set
    /// (`rssBytes`).
    pub main: ProcessMetricsMain,
    pub processes: Vec<ProcessMetricsProcess>,
}

/// Placeholder substituted for an args/result payload whose serialized form exceeds the recorder's
/// size cap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcPayloadTruncated {
    pub truncated: Is<true>,
    /// UTF-16 length of the full serialized payload (-1 when unserializable), or a lower bound when
    /// `atLeast` is set.
    pub serialized_chars: Number,
    /// Set when the payload was far over the cap: the recorder counted it without serializing it
    /// and stopped at the cap, so `serializedChars` is how far the count got, not the payload's
    /// full size.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at_least: Option<bool>,
    /// First ~2KB of the serialized JSON, enough to identify the payload shape.
    pub preview: String,
}

string_enum! {
    pub enum IpcLogEntryDirection {
        In = "in",
        Out = "out",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcLogEntryArgsObject {
    pub redacted: Is<true>,
    pub channel: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum IpcLogEntryArgs {
    List(Vec<Value>),
    IpcLogEntryArgsObject(IpcLogEntryArgsObject),
    IpcPayloadTruncated(IpcPayloadTruncated),
}

/// What the core's own reports know of a question of the page that failed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SeenByCore {
    /// The page is the only one that knows of it.
    #[default]
    No,
    /// The core looked at it, and sent no report.
    Seen,
    /// The core sent a report of it, which a toast says.
    Reported,
}

impl SeenByCore {
    /// An error of the page that nobody catches carries the mark under this name.
    pub const MEMBER: &str = "seenByCore";

    #[must_use]
    pub fn is_no(&self) -> bool {
        *self == Self::No
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IpcLogEntryError {
    pub name: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IpcLogEntry {
    pub ts: String,
    pub channel: String,
    /// Traffic direction.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub direction: Option<IpcLogEntryDirection>,
    /// Captured args array, a redaction placeholder, or an over-cap truncation marker.
    pub args: IpcLogEntryArgs,
    /// Captured result, a redaction placeholder, or an over-cap truncation marker.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub result: Option<Value>,
    /// Handler round-trip time in ms.
    pub duration_ms: Number,
    /// When set, the handler threw, or (for an outbound push) the push was dropped because the
    /// renderer window was destroyed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<IpcLogEntryError>,
}

/// Per-project worktree summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeRecord {
    /// Absolute path to the worktree root, as `location` names it: on a remote project, the host's
    /// path.
    pub path: String,
    /// Which machine `path` is on.
    pub location: ValueLocation,
    /// This computer's empty stand-in for the worktree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    /// Currently checked-out branch name, or null for detached HEAD.
    #[serde(deserialize_with = "required")]
    pub branch: Option<String>,
    /// The base branch this worktree's work is based on, and the ref the two counts below are
    /// measured against: the task's own base when one was named, else the base it was actually cut
    /// from, else the project default.
    #[serde(deserialize_with = "required")]
    pub base_ref: Option<String>,
    /// True when the working tree has uncommitted modifications.
    pub dirty: bool,
    /// Commits reachable from HEAD but not from `baseRef` (`origin/<baseRef>`, else the local ref),
    /// or from the branch's upstream when `baseRef` is null. null when neither exists.
    #[serde(deserialize_with = "required")]
    pub commits_ahead: Option<Number>,
    /// Commits reachable from `baseRef` but not from HEAD: how far behind the base this tree is.
    #[serde(deserialize_with = "required")]
    pub commits_behind: Option<Number>,
    /// ISO 8601 timestamp of the last commit on the current branch.
    #[serde(deserialize_with = "required")]
    pub last_commit_ts: Option<String>,
    /// True when this is the project's main checkout (not a worktree under .kangentic/).
    pub is_main_checkout: bool,
}

/// One project's worktree set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectWorktrees {
    pub project_id: String,
    pub project_name: String,
    /// The project's folder as `location` names it: on a remote project, the host's path.
    pub project_path: String,
    pub location: ValueLocation,
    /// This computer's folder for a remote project.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shell_folder: Option<String>,
    pub worktrees: Vec<WorktreeRecord>,
    /// Why a remote project's host could not list them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}
