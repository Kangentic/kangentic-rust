//! The app's settings and their defaults.

use std::fmt;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{
    AgentAccountsConfig, AgentExecutionServer, AgentProjectExecution,
    COMMAND_RAIL_DEFAULT_WIDTH_PX, CommandTerminalPanelGeometry, CommandTerminalPanelPlaces,
    CommandTerminalRailState, DEFAULT_PRIORITY_CONFIG, DictationEngineMode, DictationMode,
    DictationRemoteEndpoint, GitDiffScope, KnowledgeGraphAcceleration, LegacyBoardPromptLibrary,
    MonitorGroupBy, MonitorLayout, MonitorSort, MonitorView, Number, OrUnknown, PermissionMode,
    TerminalColorOverrides, ThemeMode, UsageStatsScopeKind, UsageTimePeriod,
};

string_enum! {
    /// One notification event: a key shared by `desktop`, `toasts` and `sounds`.
    pub enum NotificationEventKey {
        OnAgentIdle = "onAgentIdle",
        OnAgentCrash = "onAgentCrash",
        OnPlanComplete = "onPlanComplete",
        OnWorkflowComplete = "onWorkflowComplete",
        OnWorkflowStalled = "onWorkflowStalled",
        OnSpawnStalled = "onSpawnStalled",
    }
}

string_enum! {
    /// What an event sounds like: `off`, a sound we ship, the OS's own, or the user's file.
    pub enum NotificationSound {
        Off = "off",
        Chime = "chime",
        Rise = "rise",
        Fall = "fall",
        Tick = "tick",
        System = "system",
        Custom = "custom",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationConfigDesktop {
    pub on_agent_idle: bool,
    pub on_agent_crash: bool,
    pub on_plan_complete: bool,
    /// Every task in a workflow reached Done.
    pub on_workflow_complete: bool,
    /// A running workflow stalled on a task: its recovery ran out, or a pause stopped it.
    pub on_workflow_stalled: bool,
    /// A task spawn has been preparing (worktree/git) longer than the stall threshold.
    pub on_spawn_stalled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationConfigToasts {
    pub on_agent_idle: bool,
    pub on_agent_crash: bool,
    pub on_plan_complete: bool,
    /// Every task in a workflow reached Done.
    pub on_workflow_complete: bool,
    /// A running workflow stalled on a task: its recovery ran out, or a pause stopped it.
    pub on_workflow_stalled: bool,
    /// A task spawn has been preparing (worktree/git) longer than the stall threshold.
    pub on_spawn_stalled: bool,
    pub duration_seconds: Number,
    pub max_count: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotificationConfig {
    /// Silences every notification on this machine until turned off.
    pub muted: bool,
    /// Show how many agents are waiting on the app icon.
    pub app_badge: bool,
    /// Each event's sound, heard when its toast or desktop notification fires.
    pub sounds: IndexMap<OrUnknown<NotificationEventKey>, OrUnknown<NotificationSound>>,
    /// The original name of each event's custom file.
    pub custom_sounds: IndexMap<OrUnknown<NotificationEventKey>, String>,
    pub desktop: NotificationConfigDesktop,
    pub toasts: NotificationConfigToasts,
    pub cooldown_seconds: Number,
}

string_enum! {
    /// Click-outside (light-dismiss) policy for modeless task-detail windows.
    pub enum WindowLightDismiss {
        Off = "off",
        Single = "single",
        Focused = "focused",
        All = "all",
    }
}

string_enum! {
    /// The board's Column width setting.
    pub enum ColumnWidth {
        Narrow = "narrow",
        Default = "default",
        Wide = "wide",
        Fill = "fill",
    }
}

string_enum! {
    /// The "Click opens links in" setting: the system's default browser, or the Kangentic browser
    /// beside a task's terminal.
    pub enum LinkClickTarget {
        Default = "default",
        Kangentic = "kangentic",
    }
}

string_enum! {
    /// What a move to Done does with the task's local artifacts (#1370).
    pub enum ArtifactsOnDone {
        Keep = "keep",
        Delete = "delete",
    }
}

/// Settings > Artifacts.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArtifactsConfig {
    /// Keep the task's local artifacts on a move to Done, or delete them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on_done: Option<OrUnknown<ArtifactsOnDone>>,
    /// The Design agent: with an agent chosen, the Artifacts view's notes and messages go to a
    /// session of it in the task's worktree, run in the background, its terminal in the view's
    /// drawer, and the task's own agent keeps coding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_agent: Option<DesignAgentConfig>,
    /// The Artifacts view's agent drawer height in px, set by dragging its top edge.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub drawer_height: Option<Option<Number>>,
    /// The owner's changes to the design guide: how an agent lays out and draws what it saves to
    /// the Artifacts view. An entry that a hand edit broke is left out, as `storedGuideChanges` does.
    #[serde(
        default,
        deserialize_with = "guide_changes",
        skip_serializing_if = "Option::is_none"
    )]
    pub design_guide_changes: Option<Vec<DesignGuideChange>>,
}

/// The changes that are whole. Anything but a list is as good as none.
fn guide_changes<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<DesignGuideChange>>, D::Error> {
    let Value::Array(entries) = Value::deserialize(deserializer)? else {
        return Ok(None);
    };
    // Serde reads a list as a struct too.
    let changes = entries.into_iter().filter(Value::is_object);
    Ok(Some(
        changes
            .filter_map(|entry| serde_json::from_value(entry).ok())
            .collect(),
    ))
}

/// One rule of the design guide the owner changed, by hand or through an agent acting on their note
/// (#1510).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignGuideChange {
    /// The key of the default rule it changes, or an id of its own for a rule the owner added.
    pub id: String,
    /// When it was made (UTC ISO 8601), or null for one read out of a guide saved before times were
    /// kept.
    #[serde(deserialize_with = "required")]
    pub at: Option<String>,
    /// The rule as the owner has it, or null for a default rule they dropped.
    #[serde(deserialize_with = "required")]
    pub text: Option<String>,
    /// The id of the rule ahead of it, which places an added rule.
    #[serde(deserialize_with = "required")]
    pub after: Option<String>,
}

/// A save of the design guide from Settings: the changes it was opened with, and what the owner
/// left them as.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DesignGuideEdit {
    pub opened: Vec<DesignGuideChange>,
    pub changes: Vec<DesignGuideChange>,
}

/// An agent changed the design guide (`artifacts:designGuideChanged`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignGuideChangedEvent {
    /// What it says, in the agent's few words.
    pub summary: String,
    /// The task whose agent changed it, and none for a Command Terminal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

/// Settings > Artifacts > Design agent.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DesignAgentConfig {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
    /// Null or absent runs it at `DESIGN_AGENT_DEFAULT_PERMISSION` where the agent offers that
    /// mode.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub permission_mode: Option<Option<OrUnknown<PermissionMode>>>,
}

string_enum! {
    /// The five onboarding checklist steps, in the order they are presented.
    pub enum OnboardingStepKey {
        DefaultsChosen = "defaultsChosen",
        BoardShaped = "boardShaped",
        TaskCreated = "taskCreated",
        DraggedToAutoSpawnLane = "draggedToAutoSpawnLane",
        TaskDetailOpened = "taskDetailOpened",
    }
}

/// Snapshot of the settings the onboarding checklist watches, taken on first checklist OPEN
/// (WelcomeChecklistDialog's mount effect is the only writer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingBaseline {
    /// Project row `default_agent`.
    pub default_agent: String,
    /// Project row `default_model`.
    #[serde(deserialize_with = "required")]
    pub default_model: Option<String>,
    /// Project row `default_effort`.
    #[serde(deserialize_with = "required")]
    pub default_effort: Option<String>,
    /// Effective `agent.permissionMode` at capture time.
    pub permission_mode: OrUnknown<PermissionMode>,
    /// Stable string encoding of the board's shape - see buildSwimlaneSignature.
    pub swimlane_signature: String,
}

string_enum! {
    pub enum AppConfigBoardLayout {
        Horizontal = "horizontal",
        Vertical = "vertical",
    }
}

string_enum! {
    pub enum AppConfigCardDensity {
        Compact = "compact",
        Default = "default",
        Comfortable = "comfortable",
    }
}

string_enum! {
    pub enum AppConfigCardPreview {
        AgentMessages = "agent-messages",
        AgentLatestMessage = "agent-latest-message",
        Description = "description",
    }
}

string_enum! {
    pub enum AppConfigGraphicsAccelerationOffBy {
        App = "app",
        User = "user",
    }
}

string_enum! {
    pub enum AppConfigDiffViewMode {
        Split = "split",
        Inline = "inline",
    }
}

string_enum! {
    pub enum AppConfigDiffFileSort {
        Name = "name",
        Status = "status",
        Size = "size",
        Ext = "ext",
    }
}

string_enum! {
    pub enum TerminalCursorStyle {
        Block = "block",
        Underline = "underline",
        Bar = "bar",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigTerminal {
    #[serde(deserialize_with = "required")]
    pub shell: Option<String>,
    pub font_family: String,
    pub font_size: Number,
    pub show_preview: bool,
    pub panel_height: Number,
    pub panel_collapsed: bool,
    pub cursor_style: OrUnknown<TerminalCursorStyle>,
    pub colors: TerminalColorOverrides,
    /// xterm's line height, a multiple of the font's own (1 when absent, xterm's default).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_height: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigAgent {
    pub permission_mode: OrUnknown<PermissionMode>,
    pub cli_paths: IndexMap<String, Option<String>>,
    /// Whether the session queue caps how many agents run at once.
    pub max_concurrent_sessions_enabled: bool,
    /// How many agents run at once before the rest wait in the queue.
    pub max_concurrent_sessions: Number,
    /// Pause an agent that has waited on the user `idleTimeoutMinutes`; opening its task brings it
    /// back.
    pub idle_timeout_enabled: bool,
    /// How long an agent waits on the user before the idle timer pauses it.
    pub idle_timeout_minutes: Number,
    pub auto_resume_sessions_on_restart: bool,
    /// Global, agent-keyed remote-server identity (url + auth).
    pub execution_servers: IndexMap<String, AgentExecutionServer>,
    /// Per-project, agent-keyed local/remote choice + server working directory.
    pub execution: IndexMap<String, AgentProjectExecution>,
    /// Global, agent-keyed boolean launch-option toggles (agent name -> option id -> enabled).
    pub launch_options: IndexMap<String, IndexMap<String, bool>>,
    /// Multiple accounts per agent: the run order and the automatic switch at the usage limit.
    pub accounts: AgentAccountsConfig,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AppConfigSidebar {
    pub width: Number,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigGit {
    pub worktrees_enabled: bool,
    pub auto_cleanup: bool,
    pub default_base_branch: String,
    pub copy_files: Vec<String>,
    #[serde(deserialize_with = "required")]
    pub init_script: Option<String>,
    /// The project's Stop script, for the settings row only.
    #[serde(deserialize_with = "required")]
    pub stop_script: Option<String>,
    /// Symlink the root node_modules into each worktree so agents skip a fresh install.
    pub link_node_modules: bool,
    /// Folders each worktree shares with the project through a link, for a heavy folder that should
    /// not be copied.
    pub link_folders: Vec<String>,
    /// What a task's agent does while its new worktree runs `initScript`.
    pub hold_prompt_for_init_script: bool,
    /// Keep the open project's PRs current in the background.
    pub pr_auto_refresh: bool,
    /// Keep the open project's remote-tracking refs current, so ahead/behind counts and base-drift
    /// checks read the remote without anyone opening a panel.
    pub auto_fetch: bool,
    /// Count the viewer's own merge bypass as `ready`.
    pub pr_bypass_counts_as_ready: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigMcpServer {
    pub enabled: bool,
    /// Interface the in-process MCP HTTP server listens on.
    pub bind_address: String,
    /// Extra host allowlisted alongside `bindAddress` for the MCP server's DNS-rebinding
    /// protection, so an external client naming it in its `Host` header is not rejected.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub callback_host: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigContextBar {
    pub show_shell: bool,
    pub show_version: bool,
    /// Ticking wall-clock elapsed time since the session started.
    pub show_elapsed: bool,
    pub show_cost: bool,
    /// Cumulative count of completed tool calls (live).
    pub show_tool_calls: bool,
    /// Agent active time reported by the CLI (usage.cost.totalDurationMs).
    pub show_agent_active: bool,
    pub show_tokens: bool,
    pub show_context_fraction: bool,
    pub show_progress_bar: bool,
    pub show_rate_limits: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppConfigBacklogPriority {
    pub label: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigBacklog {
    pub priorities: Vec<AppConfigBacklogPriority>,
    pub label_colors: IndexMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigBrowser {
    /// Show the Browser pill in the task detail header.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Project default URL when a task has no per-task override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigDeveloper {
    /// Show the activity-engine debug overlay (floating panel showing live counters, current
    /// reason, recent transitions).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activity_debug_overlay: Option<bool>,
    /// Persist info/debug-level renderer + main console logs to
    /// `<projectRoot>/.kangentic/logs/<date>.log`. errors/warnings are always captured regardless
    /// of this toggle.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub persist_console_logs: Option<bool>,
    /// Record every IPC handler invocation to `<projectRoot>/.kangentic/logs/ipc-<date>.jsonl`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub record_ipc_traffic: Option<bool>,
    /// Bind a localhost-only HTTP inspection bridge for the dev-only `kangentic_devtools_*` MCP
    /// tools to connect to.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_inspection_server: Option<bool>,
    /// Stricter gate for the inspection bridge: enables `eval`, `inject_session_event`, and the
    /// `pty-input.bytes` form.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preview_eval_enabled: Option<bool>,
    /// Run a rolling CPU profile of the main process and keep the profile of each stall of 75 ms or
    /// more (`src/devtools/main/stall-profiler.ts`), so a stall no label covers still names its
    /// functions in the event-loop lag report.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stall_profiler: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigBrowserAutomation {
    /// Master switch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Allow click / type / keypress / drag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_interaction: Option<bool>,
    /// Allow navigating the pane to other URLs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_navigation: Option<bool>,
    /// Allow arbitrary-JS eval in the loaded page's origin.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub allow_eval: Option<bool>,
    /// Restrict navigation to localhost / private hosts only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub restrict_navigation_to_localhost: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigDevServer {
    /// First port considered when leasing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_range_start: Option<Number>,
    /// Last port considered when leasing (inclusive).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_range_end: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigKnowledgeGraph {
    /// Index agent conversation transcripts locally for search/recall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexing_enabled: Option<bool>,
    /// The Knowledge Graph switch: the semantic (embedding) layer on top of lexical search, which
    /// the map, Ask, task summaries and source code all need.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Selected embedding model id (see src/shared/retrieval/embedding-models.ts).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_model: Option<String>,
    /// Which hardware the embedding model runs on. 'auto' (default) prefers a GPU execution
    /// provider (DirectML on Windows, WebGPU elsewhere) and falls back to CPU if it fails to
    /// initialize; 'gpu' forces the same GPU-first chain; 'cpu' forces the universal CPU path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub acceleration: Option<OrUnknown<KnowledgeGraphAcceleration>>,
    /// The Knowledge Graph's agent: which agent answers a question from the index (Ask) and writes
    /// task summaries.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<Option<String>>,
    /// Which MODEL the Knowledge Graph's agent runs at, for answers and summaries alike.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    /// Which effort level the Knowledge Graph's agent ANSWERS at, from the levels its CLI reports.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
    /// Whether the Knowledge Graph's agent writes a short summary (a task summary in the UI) of
    /// each finished task (what it set out to do, what it ended up doing), searched with the task's
    /// own record and shown to the agent beside it when it answers.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task_summaries: Option<bool>,
    /// Whether the project's source code (its default branch, as committed: source files and docs,
    /// not tests, fixtures or data files) is indexed and embedded, so Ask can answer questions
    /// about how the code works.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_code: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct AppConfigAutomation {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigWorkflows {
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub effort: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_prompt: Option<Option<String>>,
    /// The Workflows view's agent pane width in px, set by dragging its edge.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub agent_pane_width: Option<Option<Number>>,
}

string_enum! {
    pub enum AppConfigDictationExperience {
        Popup = "popup",
        Docked = "docked",
        Live = "live",
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigDictation {
    /// Master toggle: enable push-to-talk dictation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Engine selection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub engine_mode: Option<OrUnknown<DictationEngineMode>>,
    /// The FINAL (accurate) model in Custom: a model id, null/absent = the machine's default
    /// preset's, or `'none'` = no post-processing pass (keep the live text).
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_id: Option<Option<String>>,
    /// BCP-47 language the user speaks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Press Enter automatically once the transcription is inserted, submitting it to the agent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_submit: Option<bool>,
    /// Trailing-capture buffer: keep the mic open this many ms after the user releases
    /// push-to-talk, so the tail of the last word (still being spoken as they release) is captured
    /// instead of clipped.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub release_buffer_ms: Option<Number>,
    /// Which live UI surface to show while dictating (experiment switcher).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub experience: Option<OrUnknown<AppConfigDictationExperience>>,
    /// The LIVE (preview) model in Custom: null/absent = the Light preset's (the Zipformer an older
    /// config ran), an offline model id = chunked live, `'none'` = no live preview.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub live_model_id: Option<Option<String>>,
    /// Quality preset, shown as Best (`accurate`), Balanced (`balanced`) and Light (`fast`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<OrUnknown<DictationMode>>,
    /// Remote backend (used when engineMode = `remote`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote: Option<DictationRemoteEndpoint>,
}

string_enum! {
    pub enum AppConfigMobileBridgeRelayMode {
        Hosted = "hosted",
        Local = "local",
        Custom = "custom",
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigMobileBridge {
    /// Master switch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The relay address to dial.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    /// 'hosted' dials the Kangentic-hosted relay; 'local' dials a relay running on 127.0.0.1 (dev
    /// builds only - see src/shared/mobile-bridge/relay.ts's LOCAL_DEV_RELAY_URL); 'custom' uses
    /// relayUrl.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relay_mode: Option<OrUnknown<AppConfigMobileBridgeRelayMode>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AppConfigWindowBounds {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AppConfigPopOutBoundBounds {
    pub x: Number,
    pub y: Number,
    pub width: Number,
    pub height: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfigPopOutBound {
    pub bounds: AppConfigPopOutBoundBounds,
    pub display_id: Number,
    pub maximized: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppConfig {
    /// The theme picked by hand.
    pub theme: OrUnknown<ThemeMode>,
    /// Follow the OS appearance: paint `themeDark` while the system is dark and `themeLight` while
    /// it is light, ignoring `theme`.
    pub theme_follows_system: bool,
    /// The theme for a light system appearance when following.
    pub theme_light: OrUnknown<ThemeMode>,
    /// The theme for a dark system appearance when following.
    pub theme_dark: OrUnknown<ThemeMode>,
    pub sidebar_visible: bool,
    pub board_layout: OrUnknown<AppConfigBoardLayout>,
    pub card_density: OrUnknown<AppConfigCardDensity>,
    /// What a board card prints under its title: the agent's latest message alone wrapped to the
    /// slot (the default), the agent's recent messages one line each, or always the task
    /// description.
    pub card_preview: OrUnknown<AppConfigCardPreview>,
    /// How wide a board column with tasks is.
    pub column_width: OrUnknown<ColumnWidth>,
    /// A column with no tasks narrows to the width of its header and opens again when a task
    /// arrives.
    pub shrink_empty_columns: bool,
    pub show_task_numbers: bool,
    /// Draw the priority meter in a card's title row (board, Done list, Monitor cards).
    pub show_task_priority: bool,
    /// Draw a card's label row (board, Done list, Monitor cards).
    pub show_task_labels: bool,
    /// Draw a card's artifact pill (board, Done list, Workflows canvas).
    pub show_task_artifacts: bool,
    /// Draw a card's issue pill.
    pub show_task_issues: bool,
    /// Draw a card's pull request pill.
    pub show_task_pull_requests: bool,
    pub terminal_panel_visible: bool,
    pub animations_enabled: bool,
    pub status_bar_visible: bool,
    /// Chromium hardware rendering for the app window and terminals.
    pub graphics_acceleration_enabled: bool,
    /// Who last turned `graphicsAccelerationEnabled` off, or null while it is on.
    #[serde(deserialize_with = "required")]
    pub graphics_acceleration_off_by: Option<OrUnknown<AppConfigGraphicsAccelerationOffBy>>,
    pub diff_view_mode: OrUnknown<AppConfigDiffViewMode>,
    pub diff_default_scope: OrUnknown<GitDiffScope>,
    pub diff_ignore_whitespace: bool,
    pub diff_collapse_unchanged: bool,
    pub diff_wrap_lines: bool,
    pub diff_use_inline_when_narrow: bool,
    pub diff_file_sort: OrUnknown<AppConfigDiffFileSort>,
    pub diff_flat_list: bool,
    /// Changes rail sections the user opened.
    pub changes_checks_open: bool,
    pub changes_history_open: bool,
    /// The Workflows page list's sections the user folded: Running, Paused, Draft and Finished.
    pub workflows_running_folded: bool,
    pub workflows_paused_folded: bool,
    pub workflows_draft_folded: bool,
    pub workflows_finished_folded: bool,
    /// The Commit dialog's "Push after committing", as last left.
    pub git_push_after_commit: bool,
    /// The Create pull request dialog's "Draft PR", as last left.
    pub git_create_pr_as_draft: bool,
    /// Persisted Agent Monitor view.
    pub monitor: MonitorView,
    pub terminal: AppConfigTerminal,
    pub agent: AppConfigAgent,
    pub sidebar: AppConfigSidebar,
    pub git: AppConfigGit,
    pub mcp_server: AppConfigMcpServer,
    pub context_bar: AppConfigContextBar,
    pub notifications: NotificationConfig,
    pub backlog: AppConfigBacklog,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser: Option<AppConfigBrowser>,
    pub has_completed_first_run: bool,
    /// The newest PENDING version whose "A new update to Kangentic is available" toast has been
    /// shown, or that was pending while the Updates page was open and already showed it, so it is
    /// told once per version and not on every relaunch.
    pub last_seen_release_notes_version: String,
    /// The running version the user last saw the Updates page for.
    pub last_whats_new_shown_version: String,
    /// Whether the Artifacts view's first-run card was dismissed.
    pub artifacts_intro_seen: bool,
    pub skip_delete_confirm: bool,
    pub skip_board_config_confirm: bool,
    pub auto_focus_idle_session: bool,
    /// Stop what a task's agent left running in the task's own folder when the task reaches Done or
    /// To Do, or is deleted, and what a Command Terminal's agent left running in its folder when
    /// the terminal ends.
    pub stop_leftover_processes: bool,
    /// Keep the computer from idle-sleeping while any agent session is running (task, Command
    /// Terminal or workflow agent, local or SSH).
    pub stay_awake: bool,
    /// Close a Browser page nobody can see (behind a terminal, in a closed task window, or
    /// offscreen) once 30 minutes pass with no use.
    pub close_idle_browsers: bool,
    /// Automatic updates.
    pub auto_update: bool,
    /// Click-outside dismiss policy for modeless task-detail windows.
    pub window_light_dismiss: OrUnknown<WindowLightDismiss>,
    /// Which browser a plain click on a link opens: a terminal link, the PR pill, a task's
    /// artifacts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link_click_target: Option<OrUnknown<LinkClickTarget>>,
    /// Local artifacts (#1370).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artifacts: Option<ArtifactsConfig>,
    /// One-shot marker for the `single` -> `focused` default flip on `windowLightDismiss`.
    pub has_migrated_window_light_dismiss_default: bool,
    /// One-shot marker for the move to each platform's native terminal font, size and cursor
    /// (`terminal-native-defaults.ts`).
    pub has_migrated_native_terminal_defaults: bool,
    /// One-shot marker for turning the idle pause on by default.
    pub has_migrated_idle_timeout_default: bool,
    /// One-shot marker for turning kangentic.json Auto-apply changes on by default.
    pub has_migrated_skip_board_config_confirm_default: bool,
    /// One-shot marker for the purge of seeded entries out of `discoveredModelsByAgent`.
    pub has_purged_seeded_discovered_models: bool,
    /// One-shot marker for the first-launch language suggestion: true once the user closed the
    /// toast that offers the OS language, answered its restart prompt, or changed the display
    /// language in Settings.
    pub has_answered_language_suggestion: bool,
    /// Task IDs the automatic rename has already run for.
    pub auto_name_asked_task_ids: Vec<String>,
    /// Maximum auto-name CLI calls per rolling 60-minute window.
    pub auto_name_rate_limit_per_hour: Number,
    pub restore_window_position: bool,
    #[serde(deserialize_with = "required")]
    pub window_bounds: Option<AppConfigWindowBounds>,
    pub window_maximized: bool,
    /// Persisted bounds for each detached pop-out surface, keyed by PopOutKind (not per-task): what
    /// a window returns to when un-maximized.
    pub pop_out_bounds: IndexMap<String, AppConfigPopOutBound>,
    pub status_bar_period: OrUnknown<UsageTimePeriod>,
    /// Persisted time range for the usage stats dashboard.
    pub usage_stats_period: OrUnknown<UsageTimePeriod>,
    /// Persisted scope for the usage stats dashboard: the current project or the app-wide
    /// all-projects rollup.
    pub usage_stats_scope: OrUnknown<UsageStatsScopeKind>,
    /// Per-project memory of the last user-selected task tab in the terminal panel.
    pub last_active_task_by_project: IndexMap<String, String>,
    /// Per-project in-app window-manager layout: the open task-detail windows + their tiling, so
    /// the full arrangement survives a project switch and an app restart.
    pub workspace_by_project: IndexMap<String, SerializedWorkspace>,
    /// The board columns this user collapsed to a strip, by project id (the columns' ids).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub collapsed_columns_by_project: Option<IndexMap<String, Vec<String>>>,
    /// The board each project was last left on, by project id. A project with no entry, or one naming a
    /// deleted board, opens on its home board.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub open_board_by_project: Option<IndexMap<String, String>>,
    /// The projects whose boards are folded away in the left panel, by project id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folded_projects: Option<Vec<String>>,
    /// GLOBAL in-app layout for the Command Terminal window layer: the open command terminal
    /// window(s) + their tiling, shared across ALL projects (one blob, not keyed by project) so the
    /// arrangement is consistent everywhere.
    #[serde(deserialize_with = "required")]
    pub command_terminal_workspace: Option<SerializedWorkspace>,
    /// The Command Terminal panel's single place from before it kept one per grid shape.
    #[serde(deserialize_with = "required")]
    pub command_terminal_panel: Option<CommandTerminalPanelGeometry>,
    /// GLOBAL position and size of the Command Terminal panel over the board, one per grid shape
    /// (one terminal, two, three or four), as fractions of the area between the title bar and the
    /// status bar, and whether it is maximized.
    pub command_terminal_panel_by_shape: CommandTerminalPanelPlaces,
    /// GLOBAL width of the Command Terminal panel's rail, as the user dragged its edge (200 to 400,
    /// 300 by default), and whether it is folded to its 37px strip.
    pub command_terminal_rail: CommandTerminalRailState,
    /// The project the Command Terminal panel is showing for, or null while it is hidden.
    #[serde(deserialize_with = "required")]
    pub command_terminal_open_project_id: Option<String>,
    /// GLOBAL in-app layout for the Agent Monitor's task-detail window layer: which details are
    /// open over the monitor and how they are arranged.
    #[serde(deserialize_with = "required")]
    pub monitor_workspace: Option<SerializedWorkspace>,
    /// Model ids a live session has reported, per agent (`usage.model.id`, via
    /// `rememberDiscoveredModel`), kept across restarts so a model the user ran stays in the
    /// dropdowns.
    pub discovered_models_by_agent: IndexMap<String, Vec<String>>,
    /// Empirically-observed context-window size (in tokens) per model, learned from a live
    /// session's `status.json` (`context_window.context_window_size`, the account-accurate window
    /// Claude reports).
    pub discovered_context_windows_by_agent: IndexMap<String, IndexMap<String, Number>>,
    /// User keybinding overrides: registry action id -> canonical combo string (e.g.
    /// 'Mod+Shift+K').
    pub hotkey_overrides: IndexMap<String, String>,
    /// The Knowledge Graph: local index over agent conversation transcripts for search and recall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub knowledge_graph: Option<AppConfigKnowledgeGraph>,
    /// Voice-to-text dictation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dictation: Option<AppConfigDictation>,
    /// Mobile companion app bridge.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mobile_bridge: Option<AppConfigMobileBridge>,
    /// Saved prompts from before prompts moved into the board files (#1403).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_prompts: Option<LegacyBoardPromptLibrary>,
    /// The display language (Settings > Language), unset until the user picks one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_language: Option<OrUnknown<AppLocale>>,
    /// Developer / debug toggles.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub developer: Option<AppConfigDeveloper>,
    /// Agent browser automation.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub browser_automation: Option<AppConfigBrowserAutomation>,
    /// Dev-server port leases.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dev_server: Option<AppConfigDevServer>,
    /// The Automation agent: which agent, model and effort answer an automation's Condition (and,
    /// with workflows, judge whether a column's work is done).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub automation: Option<AppConfigAutomation>,
    /// Workflows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflows: Option<AppConfigWorkflows>,
    /// Project ids whose onboarding checklist the user has dismissed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onboarded_project_ids: Option<Vec<String>>,
    /// Per-project snapshot of the settings the onboarding checklist watches, captured on first
    /// checklist OPEN.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub onboarding_baseline: Option<IndexMap<String, OnboardingBaseline>>,
}

/// The resolved dictation config block (never undefined at the field level).
pub type DictationConfig = AppConfigDictation;

string_enum! {
    pub enum SerializedWorkspaceWindowKind {
        TaskDetail = "task-detail",
        CommandTerminal = "command-terminal",
        Conversation = "conversation",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SerializedWorkspaceWindowGeometry {
    pub x: Number,
    pub y: Number,
    pub w: Number,
    pub h: Number,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SerializedWorkspaceWindowRestoreGeometry {
    pub x: Number,
    pub y: Number,
    pub w: Number,
    pub h: Number,
}

string_enum! {
    pub enum SerializedWorkspaceWindowState {
        Floating = "floating",
        Tiled = "tiled",
        Snapped = "snapped",
        Maximized = "maximized",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerializedWorkspaceWindow {
    pub task_id: String,
    /// The window's content kind.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<OrUnknown<SerializedWorkspaceWindowKind>>,
    pub title: String,
    pub geometry: SerializedWorkspaceWindowGeometry,
    #[serde(deserialize_with = "required")]
    pub restore_geometry: Option<SerializedWorkspaceWindowRestoreGeometry>,
    pub state: OrUnknown<SerializedWorkspaceWindowState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SerializedWorkspaceTileTreeRect {
    pub x: Number,
    pub y: Number,
    pub w: Number,
    pub h: Number,
}

/// A persisted in-app window-manager layout (one entry per project in
/// `AppConfig.workspaceByProject`). taskId-anchored and fractional, so it survives session respawns
/// and viewport resizes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerializedWorkspace {
    /// Schema version of this persisted layout.
    pub version: Number,
    pub windows: Vec<SerializedWorkspaceWindow>,
    /// N-ary tile tree with leaves anchored by taskId.
    #[serde(deserialize_with = "required")]
    pub tile_tree: Option<SerializedTileNode>,
    pub tile_tree_rect: SerializedWorkspaceTileTreeRect,
    #[serde(deserialize_with = "required")]
    pub focused_task_id: Option<String>,
}

string_enum! {
    pub enum SerializedTileNodeSplitDirection {
        Horizontal = "horizontal",
        Vertical = "vertical",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SerializedTileNode {
    Leaf {
        task_id: String,
    },
    Split {
        direction: OrUnknown<SerializedTileNodeSplitDirection>,
        children: Vec<SerializedTileNode>,
        sizes: Vec<Number>,
    },
    /// One with another tag, or with fields that do not fit its tag, kept as it was read.
    #[serde(untagged)]
    Unknown(Value),
}

/// What a config write reports back.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ConfigSetResult {
    pub persisted: bool,
}

/// What `language.getInfo` reports: the facts main decided at startup and from config.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LanguageInfo {
    /// The language this session runs in.
    pub locale: OrUnknown<AppLocale>,
    /// The languages the picker offers (`SHIPPED_LOCALES`).
    pub shipped_locales: Vec<OrUnknown<AppLocale>>,
    /// The OS language to offer once in the first-launch toast, or null for none
    /// (`computeLanguageSuggestion`).
    #[serde(deserialize_with = "required")]
    pub suggestion: Option<OrUnknown<AppLocale>>,
}

string_enum! {
    pub enum AppLocale {
        En = "en",
        ZhCn = "zh-CN",
        ZhTw = "zh-TW",
        Fr = "fr",
        De = "de",
        It = "it",
        Es = "es",
        Ja = "ja",
        Ko = "ko",
        Ru = "ru",
        PtBr = "pt-BR",
        Tr = "tr",
        Pl = "pl",
        Cs = "cs",
        Hu = "hu",
    }
}

/// Some of the settings, at any depth: what a window sends to change them, and what a project overrides.
///
/// The original's type is a `DeepPartial<AppConfig>`. It is kept as the JSON it arrived as, because a key
/// that is missing, one that is `null` and one this version does not know all mean something.
///
/// Whatever saves `config.json` has to hold the file as this too, and read an [`AppConfig`] from it. The
/// original merges the file over the defaults and writes the merged object back, so a key it does not know
/// stays in the file. An [`AppConfig`] has no place for one.
///
/// `Debug` shows only the top-level keys, because a setting can hold a password or an API key.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ConfigPatch(pub Map<String, Value>);

impl fmt::Debug for ConfigPatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<&String> = self.0.keys().collect();
        formatter.debug_tuple("ConfigPatch").field(&keys).finish()
    }
}

/// The version of [`SerializedWorkspace`]. A layout saved at another version is not restored.
pub const WORKSPACE_SCHEMA_VERSION: Number = Number::new(1.0);

/// A terminal's font, size and cursor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalAppearanceDefaults {
    pub font_family: &'static str,
    pub font_size: Number,
    pub cursor_style: TerminalCursorStyle,
}

/// What every platform had before the native terminal defaults, and still what [`AppConfig`] starts from.
pub const PREVIOUS_TERMINAL_DEFAULTS: TerminalAppearanceDefaults = TerminalAppearanceDefaults {
    font_family: "Menlo, Consolas, \"Courier New\", monospace",
    font_size: Number::new(14.0),
    cursor_style: TerminalCursorStyle::Block,
};

/// The settings of a fresh install, `DEFAULT_CONFIG` in the original.
///
/// The relay mode is missing on purpose. A value here would fill in over a config from before the setting,
/// and move someone who runs their own relay onto the hosted one.
impl Default for AppConfig {
    fn default() -> Self {
        AppConfig {
            theme: ThemeMode::Dark.into(),
            theme_follows_system: false,
            theme_light: ThemeMode::Light.into(),
            theme_dark: ThemeMode::Dark.into(),
            sidebar_visible: true,
            board_layout: AppConfigBoardLayout::Horizontal.into(),
            card_density: AppConfigCardDensity::Default.into(),
            card_preview: AppConfigCardPreview::AgentLatestMessage.into(),
            column_width: ColumnWidth::Default.into(),
            shrink_empty_columns: false,
            show_task_numbers: true,
            show_task_priority: true,
            show_task_labels: true,
            show_task_artifacts: true,
            show_task_issues: true,
            show_task_pull_requests: true,
            terminal_panel_visible: true,
            animations_enabled: true,
            status_bar_visible: true,
            graphics_acceleration_enabled: true,
            graphics_acceleration_off_by: None,
            diff_view_mode: AppConfigDiffViewMode::Split.into(),
            diff_default_scope: GitDiffScope::Working.into(),
            diff_ignore_whitespace: false,
            diff_collapse_unchanged: false,
            diff_wrap_lines: false,
            diff_use_inline_when_narrow: true,
            diff_file_sort: AppConfigDiffFileSort::Name.into(),
            diff_flat_list: false,
            changes_checks_open: false,
            changes_history_open: false,
            workflows_running_folded: false,
            workflows_paused_folded: false,
            workflows_draft_folded: false,
            workflows_finished_folded: false,
            git_push_after_commit: false,
            git_create_pr_as_draft: false,
            monitor: MonitorView {
                layout: MonitorLayout::Cards.into(),
                group_by: MonitorGroupBy::Project.into(),
                sort: MonitorSort::LongestRunning.into(),
                live_only: false,
                project_filter: Vec::new(),
                state_filter: Vec::new(),
                text_filter: "".to_owned(),
            },
            terminal: AppConfigTerminal {
                shell: None,
                font_family: PREVIOUS_TERMINAL_DEFAULTS.font_family.to_owned(),
                font_size: PREVIOUS_TERMINAL_DEFAULTS.font_size,
                show_preview: false,
                panel_height: Number::from(250),
                panel_collapsed: false,
                cursor_style: PREVIOUS_TERMINAL_DEFAULTS.cursor_style.into(),
                colors: TerminalColorOverrides {
                    background: None,
                    foreground: None,
                    cursor: None,
                },
                line_height: None,
            },
            agent: AppConfigAgent {
                permission_mode: PermissionMode::AcceptEdits.into(),
                cli_paths: IndexMap::new(),
                max_concurrent_sessions_enabled: true,
                max_concurrent_sessions: Number::from(16),
                idle_timeout_enabled: true,
                idle_timeout_minutes: Number::from(30),
                auto_resume_sessions_on_restart: true,
                execution_servers: IndexMap::new(),
                execution: IndexMap::new(),
                launch_options: IndexMap::new(),
                accounts: AgentAccountsConfig::default(),
            },
            sidebar: AppConfigSidebar {
                width: Number::from(400),
            },
            git: AppConfigGit {
                worktrees_enabled: true,
                auto_cleanup: true,
                default_base_branch: "main".to_owned(),
                copy_files: Vec::new(),
                init_script: None,
                stop_script: None,
                link_node_modules: true,
                link_folders: Vec::new(),
                hold_prompt_for_init_script: true,
                pr_auto_refresh: true,
                auto_fetch: true,
                pr_bypass_counts_as_ready: true,
            },
            mcp_server: AppConfigMcpServer {
                enabled: true,
                bind_address: "127.0.0.1".to_owned(),
                callback_host: None,
            },
            context_bar: AppConfigContextBar {
                show_shell: true,
                show_version: true,
                show_elapsed: true,
                show_cost: true,
                show_tool_calls: true,
                show_agent_active: false,
                show_tokens: true,
                show_context_fraction: true,
                show_progress_bar: true,
                show_rate_limits: true,
            },
            notifications: NotificationConfig {
                muted: false,
                app_badge: true,
                sounds: IndexMap::from([
                    (
                        NotificationEventKey::OnAgentIdle.into(),
                        NotificationSound::Off.into(),
                    ),
                    (
                        NotificationEventKey::OnAgentCrash.into(),
                        NotificationSound::Off.into(),
                    ),
                    (
                        NotificationEventKey::OnPlanComplete.into(),
                        NotificationSound::Off.into(),
                    ),
                    (
                        NotificationEventKey::OnWorkflowComplete.into(),
                        NotificationSound::Off.into(),
                    ),
                    (
                        NotificationEventKey::OnWorkflowStalled.into(),
                        NotificationSound::Off.into(),
                    ),
                    (
                        NotificationEventKey::OnSpawnStalled.into(),
                        NotificationSound::Off.into(),
                    ),
                ]),
                custom_sounds: IndexMap::new(),
                desktop: NotificationConfigDesktop {
                    on_agent_idle: true,
                    on_agent_crash: true,
                    on_plan_complete: true,
                    on_workflow_complete: true,
                    on_workflow_stalled: true,
                    on_spawn_stalled: true,
                },
                toasts: NotificationConfigToasts {
                    on_agent_idle: true,
                    on_agent_crash: true,
                    on_plan_complete: true,
                    on_workflow_complete: true,
                    on_workflow_stalled: true,
                    on_spawn_stalled: true,
                    duration_seconds: Number::from(5),
                    max_count: Number::from(5),
                },
                cooldown_seconds: Number::from(10),
            },
            backlog: AppConfigBacklog {
                priorities: DEFAULT_PRIORITY_CONFIG
                    .iter()
                    .map(|level| AppConfigBacklogPriority {
                        label: level.label.to_owned(),
                        color: level.color.to_owned(),
                    })
                    .collect(),
                label_colors: IndexMap::new(),
            },
            browser: Some(AppConfigBrowser {
                enabled: Some(true),
                default_url: None,
            }),
            has_completed_first_run: false,
            last_seen_release_notes_version: "".to_owned(),
            last_whats_new_shown_version: "".to_owned(),
            artifacts_intro_seen: false,
            skip_delete_confirm: false,
            skip_board_config_confirm: true,
            auto_focus_idle_session: false,
            stop_leftover_processes: true,
            stay_awake: true,
            close_idle_browsers: true,
            auto_update: true,
            window_light_dismiss: WindowLightDismiss::Focused.into(),
            link_click_target: Some(LinkClickTarget::Default.into()),
            artifacts: Some(ArtifactsConfig {
                on_done: Some(ArtifactsOnDone::Keep.into()),
                design_agent: None,
                drawer_height: None,
                design_guide_changes: None,
            }),
            has_migrated_window_light_dismiss_default: false,
            has_migrated_native_terminal_defaults: false,
            has_migrated_idle_timeout_default: false,
            has_migrated_skip_board_config_confirm_default: false,
            has_purged_seeded_discovered_models: false,
            has_answered_language_suggestion: false,
            auto_name_asked_task_ids: Vec::new(),
            auto_name_rate_limit_per_hour: Number::from(60),
            restore_window_position: true,
            window_bounds: None,
            window_maximized: false,
            pop_out_bounds: IndexMap::new(),
            status_bar_period: UsageTimePeriod::Live.into(),
            usage_stats_period: UsageTimePeriod::Live.into(),
            usage_stats_scope: UsageStatsScopeKind::Project.into(),
            last_active_task_by_project: IndexMap::new(),
            workspace_by_project: IndexMap::new(),
            collapsed_columns_by_project: Some(IndexMap::new()),
            open_board_by_project: Some(IndexMap::new()),
            folded_projects: Some(Vec::new()),
            command_terminal_workspace: None,
            command_terminal_panel: None,
            command_terminal_panel_by_shape: IndexMap::new(),
            command_terminal_rail: CommandTerminalRailState {
                width: COMMAND_RAIL_DEFAULT_WIDTH_PX,
                collapsed: false,
            },
            command_terminal_open_project_id: None,
            monitor_workspace: None,
            discovered_models_by_agent: IndexMap::new(),
            discovered_context_windows_by_agent: IndexMap::new(),
            hotkey_overrides: IndexMap::new(),
            knowledge_graph: Some(AppConfigKnowledgeGraph {
                indexing_enabled: Some(true),
                enabled: Some(false),
                local_model: Some("granite-r2".to_owned()),
                acceleration: Some(KnowledgeGraphAcceleration::Auto.into()),
                agent: None,
                model: None,
                effort: None,
                task_summaries: None,
                source_code: None,
            }),
            dictation: Some(AppConfigDictation {
                enabled: Some(false),
                engine_mode: Some(DictationEngineMode::Auto.into()),
                model_id: Some(None),
                language: Some("en".to_owned()),
                auto_submit: Some(true),
                release_buffer_ms: Some(Number::from(250)),
                experience: Some(AppConfigDictationExperience::Popup.into()),
                live_model_id: None,
                mode: None,
                remote: None,
            }),
            mobile_bridge: Some(AppConfigMobileBridge {
                enabled: Some(false),
                relay_url: Some("".to_owned()),
                relay_mode: None,
            }),
            board_prompts: None,
            display_language: None,
            developer: None,
            browser_automation: None,
            dev_server: None,
            automation: None,
            workflows: None,
            onboarded_project_ids: None,
            onboarding_baseline: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    #[test]
    fn has_the_same_defaults_as_the_original() {
        // 0.74.0 has no boards, and the text it wrote names neither setting.
        let of_0_74_0 = AppConfig {
            open_board_by_project: None,
            folded_projects: None,
            ..AppConfig::default()
        };
        for case in load(env!("CARGO_MANIFEST_DIR"), "default-config") {
            case.assert_returns(&serde_json::to_string(&of_0_74_0).unwrap());
        }
        for case in load(env!("CARGO_MANIFEST_DIR"), "previous-terminal-defaults") {
            case.assert_returns(&PREVIOUS_TERMINAL_DEFAULTS);
        }
    }

    #[test]
    fn reads_its_own_defaults_back() {
        let written = serde_json::to_string(&AppConfig::default()).unwrap();
        assert_eq!(
            serde_json::from_str::<AppConfig>(&written).unwrap(),
            AppConfig::default()
        );
    }

    #[test]
    fn keeps_a_setting_this_version_does_not_know() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "edited-config") {
            let config: AppConfig = serde_json::from_str(&case.argument::<String>(0)).unwrap();
            assert_eq!(config.theme.known(), None);
            case.assert_returns(&serde_json::to_string(&config).unwrap());
        }
    }

    #[test]
    fn a_broken_change_of_the_design_guide_hides_no_other() {
        let recorded = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../content/fixtures/stored-guide-changes.json"
        );
        let recorded: Value =
            serde_json::from_str(&std::fs::read_to_string(recorded).unwrap()).unwrap();
        let cases = recorded["cases"].as_array().unwrap();
        // The first case has no settings at all.
        for case in &cases[1..] {
            let artifacts = ArtifactsConfig::deserialize(&case["input"][0]).unwrap();
            let changes = artifacts.design_guide_changes.unwrap_or_default();
            assert_eq!(
                serde_json::to_value(changes).unwrap(),
                case["output"][0],
                "{case}"
            );
        }
    }
}
