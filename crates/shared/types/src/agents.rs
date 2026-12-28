//! Agent CLIs: what the detection found, and what each one can do.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{AgentPermissionEntry, Is, Number, OrUnknown, PermissionMode, Secret, SecretValue};

/// Adapter-declared affordance shown by ContextBar when the agent CLI exposes no live-telemetry
/// channel (no statusFile / sessionHistory / streamOutput pipeline can be wired).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentLiveTelemetryUnsupported {
    /// Pill text shown in place of the loading spinner.
    pub unavailable_label: String,
    /// Tooltip title shown on the pill (multi-line allowed).
    pub unavailable_title: String,
}

/// Adapter-discovered capabilities surfaced to the renderer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCapabilities {
    /// True when the CLI accepts a model override flag (e.g. Claude `--model <alias>`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_model_override: Option<bool>,
    /// Model identifiers the user can pick from, each an exact spawnable string.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub models: Option<Vec<String>>,
    /// Friendly display name per entry in `models` and per `modelAliases` id (e.g.
    /// `claude-opus-4-8` -> "Opus 4.8", `opus` -> "Opus"), computed by the adapter so no
    /// agent-naming knowledge lives in shared or renderer code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_display_names: Option<IndexMap<String, String>>,
    /// Effort/reasoning levels accepted by the CLI's `--effort` (or equivalent) flag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_levels: Option<Vec<String>>,
    /// Effort levels per model id, for a CLI whose levels depend on the model (Droid: `droid exec
    /// --help` lists each model's own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort_levels_by_model: Option<IndexMap<String, Vec<String>>>,
    /// True when an interactive session takes the chosen model's own levels
    /// (`effortLevelsByModel`), so the column, task and project pickers offer
    /// `effortLevelsForModel(capabilities, model)` rather than the agent-wide `effortLevels`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_effort_follows_model: Option<bool>,
    /// Floating selectors that follow the latest release of a model family (e.g. Claude's `opus`),
    /// in the CLI's own order.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_aliases: Option<Vec<ModelAliasOption>>,
    /// The permission entries this CLI offers, in place of the adapter's own list, for an agent
    /// whose modes depend on the installed version (Codex offers "Approve for me" only where its
    /// `--help` lists the flag).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub permissions: Option<Vec<AgentPermissionEntry>>,
}

/// One floating model selector, see `AgentCapabilities.modelAliases`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelAliasOption {
    /// Exact value passed to the CLI's model flag, e.g. `opus`.
    pub id: String,
    /// The versioned model id the CLI currently shows for this family, e.g. `claude-opus-5-5`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resolves_to: Option<String>,
}

/// What an agent's Knowledge Graph answer run can do beyond the base: a headless, read-only run
/// with the prompt in and the reply out, which every answering agent meets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerCapabilities {
    /// Text reaches `onEvent` as the agent writes it.
    pub streaming: bool,
    /// The run honours `retrieval`: the agent can call Kangentic's search itself.
    pub search: bool,
    /// The run takes a model id, so the Knowledge Graph Model setting is required.
    pub model: bool,
    /// The run passes the Knowledge Graph Effort setting as the CLI's own effort flag.
    pub effort: bool,
    /// The level an answer runs at when the user has not chosen one: Kangentic's recommendation for
    /// reading and reporting, which the user can override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_effort: Option<String>,
}

/// What one headless agent call cost, as the CLI itself reported it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCallUsage {
    /// The model that answered, as the CLI named it; null when it did not say.
    #[serde(deserialize_with = "required")]
    pub model: Option<String>,
    /// Fresh (non-cached) input tokens.
    pub input_tokens: Number,
    /// Tokens written to the prompt cache.
    pub cache_creation_input_tokens: Number,
    /// Tokens served from the prompt cache.
    pub cache_read_input_tokens: Number,
    pub output_tokens: Number,
    /// What the CLI priced the call at, or null when it reported tokens and no cost.
    #[serde(deserialize_with = "required")]
    pub cost_usd: Option<Number>,
}

/// Where an agent CLI runs when it is not this machine, as a session record and the agent list
/// carry it: a WSL distro, for a CLI configured by its `\\wsl.localhost\<distro>\...` path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum StoredCliTarget {
    StoredWslCliTarget(StoredWslCliTarget),
    StoredSshCliTarget(StoredSshCliTarget),
}

string_enum! {
    pub enum StoredSshCliTargetKind {
        Ssh = "ssh",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredSshCliTargetRoot {
    pub local: String,
    pub host: String,
}

/// A session that ran on a remote host over SSH (#913), as its row keeps it: enough to tell which
/// host ran it (a conversation lives in that host's home, so only that host can resume it) and to
/// map paths back to this computer afterwards.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredSshCliTarget {
    pub kind: StoredSshCliTargetKind,
    pub host_id: String,
    /// The user's home on the host.
    pub home: String,
    pub shell_name: String,
    /// This computer's folder standing in for the host's home, for readers; empty until a mirror
    /// exists.
    pub local_home: String,
    /// Local folder to host folder pairs, the shell folder first.
    pub roots: Vec<StoredSshCliTargetRoot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linux_cli_path: Option<String>,
}

string_enum! {
    pub enum StoredWslCliTargetKind {
        Wsl = "wsl",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StoredWslCliTarget {
    pub kind: StoredWslCliTargetKind,
    pub distro: String,
    /// Where the CLI keeps its files, recorded when its session spawned, so a reader (in main or
    /// the retrieval worker) finds a transcript or rollout after the session with no call into the
    /// distro: the distro's home as it sees it and as Windows reaches it, and its root share.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_linux: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_unc: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unc_root: Option<String>,
    /// The agent home overrides the distro's shell set (`CODEX_HOME` and the like), named keys
    /// only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, String>>,
    /// The CLI's path as the distro sees it, recorded when its session spawned, for a reader that
    /// asks the CLI itself after the session (OpenCode keeps its sessions in a SQLite database a
    /// share cannot read safely).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub linux_cli_path: Option<String>,
}

string_enum! {
    pub enum AgentDetectionInfoHostStatus {
        Found = "found",
        Missing = "missing",
        Unknown = "unknown",
    }
}

string_enum! {
    pub enum AgentDetectionInfoKangenticMcp {
        PerSession = "per-session",
        SharedFolder = "shared-folder",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDetectionInfo {
    pub name: String,
    pub display_name: String,
    pub found: bool,
    #[serde(deserialize_with = "required")]
    pub path: Option<String>,
    #[serde(deserialize_with = "required")]
    pub version: Option<String>,
    /// Set when the configured path runs the CLI inside a WSL distro.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cli_target: Option<StoredCliTarget>,
    /// The error the version probe hit for a configured path, word for word, shown under the path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detection_error: Option<String>,
    /// True when the configured path is a WSL path and this agent does not run from WSL.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_target: Option<bool>,
    /// True when this agent can run a CLI installed inside a WSL distro.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_wsl_cli: Option<bool>,
    /// Set when the inventory was read for a remote project: the host the CLI was looked for on, in
    /// place of this computer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// What the host said of this CLI: found, not installed there, or unknown because the ask
    /// failed (`detectionError` holds the reason).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub host_status: Option<AgentDetectionInfoHostStatus>,
    /// True when this agent cannot run on a host yet (it declares no CLI name there).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsupported_on_host: Option<bool>,
    /// True = logged in, false = installed but not authenticated, null/undefined = N/A or not
    /// probed.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub authenticated: Option<Option<bool>>,
    pub permissions: Vec<AgentPermissionEntry>,
    pub default_permission: OrUnknown<PermissionMode>,
    /// Set by adapters that have no live-telemetry channel - drives the ContextBar fallback pill.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_telemetry_unsupported: Option<AgentLiveTelemetryUnsupported>,
    /// True if the adapter streams account-wide rate-limit windows; gates the ContextBar rate-limit
    /// pill so any session of this agent shows the shared global snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reports_rate_limits: Option<bool>,
    /// Image extensions (lowercase, no dot) the CLI attaches natively when the file's path arrives
    /// as a bracketed paste (Claude Code: png, jpg, jpeg, gif, webp become an `[Image #N]` chip).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasted_image_native_extensions: Option<Vec<String>>,
    /// Fallback text pasted for an image outside `pastedImageNativeExtensions` (or for every image
    /// when that set is undefined), e.g. "Read this image: {path} ", so the agent reads an explicit
    /// instruction instead of an inert path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasted_image_reference_template: Option<String>,
    /// True if the adapter exposes a one-shot summarize capability (used by auto-name task title).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_summarize: Option<bool>,
    /// True if the agent says when its turn ended (`AdapterRuntimeStrategy.reportsTurnEnd`), which
    /// is what a column's On agent turn end automations and a workflow task's step check need.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reports_turn_end: Option<bool>,
    /// True if Kangentic can read one turn's user messages back from the agent's own transcript,
    /// which a Text match on Your message needs (`text_match_source: 'user'`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reports_user_messages: Option<bool>,
    /// True if the adapter can answer a question over supplied context (used by the Knowledge
    /// Graph's Ask).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_answer_from_context: Option<bool>,
    /// What that answer run can do beyond the base, as the adapter declares it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer_capabilities: Option<AnswerCapabilities>,
    /// How Kangentic's MCP server reaches the agent's sessions (`AgentAdapter.kangenticMcp`):
    /// `'per-session'` or `'shared-folder'`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kangentic_mcp: Option<AgentDetectionInfoKangenticMcp>,
    /// The model a Design agent runs when Settings names none (`AgentAdapter.designModel`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_model: Option<String>,
    /// The effort a Design agent runs at when Settings names none (`AgentAdapter.designEffort`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub design_effort: Option<String>,
    /// True if Kangentic can run the agent as a workflow's agent: it reaches Kangentic's MCP server
    /// with a URL of its own, and its conversation can be resumed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_workflow_agent: Option<bool>,
    /// True if Kangentic can approve the agent's plans for it
    /// (`AgentAdapter.supportsPlanAutoApproval`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub supports_plan_auto_approval: Option<bool>,
    /// True if, as the Design agent, it can publish a local artifact
    /// (`AgentAdapter.artifactPublishing`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publishes_artifacts: Option<bool>,
    /// Discovered at detection time; absent for adapters that do not implement discovery.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capabilities: Option<AgentCapabilities>,
    /// Present when the adapter can attach to a user-run server instead of spawning locally.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_execution: Option<AgentRemoteExecutionInfo>,
    /// Optional boolean startup toggles this agent CLI exposes (e.g. Codex's "Disable ChatGPT
    /// Apps").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_options: Option<Vec<AgentLaunchOptionInfo>>,
}

/// The two adapter-declared facts the terminal needs to deliver a captured (pasted or dropped)
/// image: which extensions the CLI attaches natively from a pasted path, and the fallback text for
/// the rest.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PastedImageCapability {
    /// Image extensions (lowercase, no dot) the CLI attaches natively when the file's path arrives
    /// as a bracketed paste (Claude Code: png, jpg, jpeg, gif, webp become an `[Image #N]` chip).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasted_image_native_extensions: Option<Vec<String>>,
    /// Fallback text pasted for an image outside `pastedImageNativeExtensions` (or for every image
    /// when that set is undefined), e.g. "Read this image: {path} ", so the agent reads an explicit
    /// instruction instead of an inert path.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pasted_image_reference_template: Option<String>,
}

/// Renderer-facing description of a single adapter-declared launch-option toggle
/// (`AgentAdapter.launchOptions`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentLaunchOptionInfo {
    /// Stable id, used as the config key under `agent.launchOptions[agentName]`.
    pub id: String,
    pub label: String,
    pub description: String,
    /// Value used when the user has not set one.
    pub default: bool,
}

string_enum! {
    pub enum AgentRemoteExecutionInfoAuthKind {
        Basic = "basic",
        BearerEnv = "bearerEnv",
        None = "none",
    }
}

string_enum! {
    pub enum AgentRemoteExecutionInfoWorkingDirectoryScope {
        PerInvocation = "per-invocation",
        ServerBound = "server-bound",
    }
}

/// Renderer-facing description of an adapter's remote-execution capability
/// (`AgentAdapter.remoteExecution`, mirrored here by `agent-list.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentRemoteExecutionInfo {
    /// Placeholder text for the Server URL field (e.g. "http://10.0.0.5:4096").
    pub url_placeholder: String,
    pub auth_kind: AgentRemoteExecutionInfoAuthKind,
    /// Whether the server working directory is supplied per-invocation (OpenCode's `--dir`) or
    /// fixed when the server itself starts (Qwen's `--workspace`).
    pub working_directory_scope: AgentRemoteExecutionInfoWorkingDirectoryScope,
    /// Optional adapter-authored caveat shown under the remote fields (e.g. which Kangentic
    /// features are unavailable in remote mode).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub remote_mode_caveat: Option<String>,
}

/// Credentials for reaching an agent's remote execution server.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all_fields = "camelCase")]
pub enum AgentExecutionServerAuth {
    #[serde(rename = "none")]
    None,
    #[serde(rename = "basic")]
    Basic { username: String, password: Secret },
    #[serde(rename = "bearerEnv")]
    BearerEnv { env_var_name: String },
    /// One with another tag, or with fields that do not fit its tag, kept as it was read.
    #[serde(untagged)]
    Unknown(SecretValue),
}

/// Global, agent-keyed server identity - "where does this agent's remote server live and how do I
/// authenticate to it".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentExecutionServer {
    #[serde(deserialize_with = "required")]
    pub url: Option<String>,
    pub auth: AgentExecutionServerAuth,
}

string_enum! {
    pub enum AgentProjectExecutionMode {
        Local = "local",
        Remote = "remote",
    }
}

/// Per-project, agent-keyed usage of that server - "does THIS project run this agent locally or
/// remotely, and if remote, in which server-side directory".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentProjectExecution {
    pub mode: OrUnknown<AgentProjectExecutionMode>,
    /// Path on the server.
    #[serde(deserialize_with = "required")]
    pub working_directory: Option<String>,
}

/// The flattened value threaded through a spawn once a project resolves to remote mode for an agent -
/// global server identity + this project's directory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedExecutionTarget {
    pub url: String,
    pub auth: AgentExecutionServerAuth,
    #[serde(deserialize_with = "required")]
    pub working_directory: Option<String>,
}

/// Result of probing a remote execution server for reachability.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged, rename_all_fields = "camelCase")]
pub enum RemoteServerStatus {
    Reachable {
        reachable: Is<true>,
        #[serde(deserialize_with = "required")]
        version: Option<String>,
        /// Whole milliseconds from request start to response headers.
        #[serde(skip_serializing_if = "Option::is_none")]
        latency_ms: Option<Number>,
    },
    NotReachable {
        reachable: Is<false>,
        reason: String,
    },
}

/// Whether agents can reach Kangentic's MCP server (the MCP connection row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum McpConnectionCheck {
    Connected { connected: Is<true> },
    NotConnected { connected: Is<false>, error: String },
}

/// The push a failed check at an agent session's start sends, once per run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpConnectionFailure {
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSummarizeInput {
    /// Free-form text to summarize into a short task title.
    pub prompt: String,
    /// The project the title is for, read when the request was made: the suggestion fires 30 s
    /// after a spawn, by which time another project may be open.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub project_id: Option<Option<String>>,
    /// The task the title is for, when there is one yet.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub task_id: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum AgentSummarizeResult {
    Ok { ok: Is<true>, title: String },
    Failed { ok: Is<false>, reason: String },
}

string_enum! {
    pub enum AgentCommandSource {
        Command = "command",
        Skill = "skill",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentCommand {
    pub name: String,
    pub display_name: String,
    pub description: String,
    pub argument_hint: String,
    pub source: AgentCommandSource,
}
