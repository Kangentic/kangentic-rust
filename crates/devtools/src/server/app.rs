//! What the inspection server asks of the app.

use std::sync::Arc;

use async_trait::async_trait;
use kangentic_browser_driver::{PageDriver, Surface};
use kangentic_shared_types::{Number, ProcessMetrics};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::app_data::AppData;
use crate::artifact_picture::ArtifactBoards;
use crate::reply::Unexpected;
use crate::scroll_latency::HostDiagnostics;
use crate::terminal::trace::TerminalTraceEvent;
use crate::workflow_launch::WorkflowAgentStart;

/// The main window.
#[derive(Clone)]
pub struct MainWindow {
    pub page: PageDriver,
    /// The window itself, which can be minimized or gone.
    pub surface: Arc<dyn Surface>,
}

/// What a native context menu is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum NativeMenuKind {
    Image,
    Edit,
}

/// The native context menu that is open: `NativeContextMenuRecord` of `native-context-menu.ts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeMenu {
    pub kind: NativeMenuKind,
    /// The labels of its items, without the separators.
    pub labels: Vec<String>,
    /// Milliseconds since 1970.
    pub opened_at: i64,
}

/// Every size the app knows for the terminal of a session: `SessionTerminalDimensions` of
/// `session-manager.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionDimensions {
    pub session_id: String,
    pub task_id: String,
    pub status: String,
    /// The live terminal's own size.
    pub pty_cols: Option<u32>,
    pub pty_rows: Option<u32>,
    /// The size the output that is kept was drawn at.
    pub last_cols: Option<u32>,
    pub last_rows: Option<u32>,
    /// The size a window asked for last.
    pub last_desktop_cols: Option<u32>,
    pub last_desktop_rows: Option<u32>,
    /// A size that waits for the terminal to start.
    pub pending_resize_cols: Option<u32>,
    pub pending_resize_rows: Option<u32>,
    pub pending_repaint_at: Option<Number>,
    pub pending_repaint_stacked: bool,
    pub in_alt_screen: bool,
    pub geometry_changed_at_ring_index: Option<Number>,
}

/// How much output of a session waits: `SessionPipelineStats` of `session-manager.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionPipelineStats {
    pub session_id: String,
    pub task_id: String,
    pub status: String,
    /// Whether a window shows it.
    pub focused: bool,
    pub pending_bytes: u64,
    pub scrollback_bytes: u64,
    pub paused: bool,
    pub in_flight_bytes: u64,
}

/// The part of the session manager the server reaches.
#[async_trait]
pub trait InspectedSessions: HostDiagnostics {
    /// The ids of `listSessions()`.
    fn session_ids(&self) -> Vec<String>;

    /// `getTerminalDimensions()`
    async fn terminal_dimensions(&self) -> Result<Vec<SessionDimensions>, Unexpected>;

    /// `getRawScrollback(sessionId)`
    async fn raw_scrollback(&self, session_id: &str) -> Result<String, Unexpected>;

    /// `getSerializedFrame(sessionId)`
    async fn serialized_frame(&self, session_id: &str) -> Result<String, Unexpected>;

    /// `getPipelineStats()`
    async fn pipeline_stats(&self) -> Result<Vec<SessionPipelineStats>, Unexpected>;

    /// `telemetry.activityEngine.getStatsSnapshot(sessionId)`, or `null` for a session it does not know.
    fn activity_stats(&self, session_id: &str) -> Value;

    /// `telemetry.ingestEvents(sessionId, [event])`. The event is as the caller wrote it.
    ///
    /// # Errors
    /// With whatever stopped it.
    fn ingest_event(&self, session_id: &str, event: Value) -> Result<(), Unexpected>;

    /// `write(sessionId, data)`
    fn write(&self, session_id: &str, data: &str);
}

/// How a command ended.
#[derive(Debug, Clone, PartialEq)]
pub enum CommandOutcome {
    /// `buildCommandContextForProject` knows no such project. It is asked before the command is looked up.
    UnknownProject,
    UnknownCommand,
    /// `None` for a command that answers nothing at all.
    Answered(Option<Value>),
    /// The command threw this.
    Failed(String),
}

/// The commands agents call on the app: `commandHandlers`, in the context of a project.
#[async_trait]
pub trait AppCommands: Send + Sync {
    async fn run(&self, project_id: &str, command: &str, params: Value) -> CommandOutcome;
}

/// The parts of `IpcContext` the routes use.
#[derive(Clone)]
pub struct AppContext {
    pub data: AppData,
    pub workflow_start: Arc<dyn WorkflowAgentStart>,
    pub commands: Arc<dyn AppCommands>,
    pub artifacts: Arc<dyn ArtifactBoards>,
}

/// The app, as `installDevtools` hands it to the server. It is asked anew for every request.
#[async_trait]
pub trait InspectedApp: Send + Sync {
    /// `None` until there is one.
    fn main_window(&self) -> Option<MainWindow>;

    /// Settings, Developer, Allow Unsafe Operations.
    fn allows_unsafe_operations(&self) -> bool;

    fn sessions(&self) -> Option<Arc<dyn InspectedSessions>>;

    /// The folder of the open project.
    fn project_root(&self) -> Option<String>;

    fn project_id(&self) -> Option<String>;

    /// `None` until the app has started.
    fn context(&self) -> Option<AppContext>;

    /// `app.getVersion()`
    fn version(&self) -> String;

    /// `app.quit()`
    fn quit(&self);

    /// Runs work on the thread the lag monitor watches.
    fn run_on_main(&self, work: Box<dyn FnOnce() + Send>);

    /// `getProcessMetrics()`
    fn process_metrics(&self) -> ProcessMetrics;

    /// `currentNativeContextMenu()`
    fn native_menu(&self) -> Option<NativeMenu>;

    /// `closeNativeContextMenu()`: `false` when none was open.
    fn close_native_menu(&self) -> bool;

    /// `detailOwnerRegistry.snapshot()`
    fn detail_owners(&self) -> Value;

    /// `getWorkflowEngine()?.stats()`
    fn workflow_engine_stats(&self) -> Option<Map<String, Value>>;

    /// `retrievalClient.call('dev.syncWork', {})`, or `None` while the worker does not run.
    async fn retrieval_sync_work(&self) -> Option<Result<Value, Unexpected>>;

    /// `readTerminalTrace(sessionId)`, of every session without one.
    fn terminal_trace(&self, session_id: Option<&str>) -> Vec<TerminalTraceEvent>;
}
