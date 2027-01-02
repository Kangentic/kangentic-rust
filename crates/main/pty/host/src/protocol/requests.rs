//! `PtyHostRequestMap`: what the host is asked, and what it answers.
//!
//! `devCpuProfile` is left out. It asks V8 for a profile, and there is no V8 here.

use kangentic_agent_common::shared::child_env::Environment;
use kangentic_pty_output::process_tag::census::HostMemoryCensusRequest;
use kangentic_pty_output::process_tag::reap::{
    StopProcessRequest, TaggedReapRequest, TaskProbeRequest,
};
use kangentic_remote_link::protocol::messages::RemoteHostRequest;
use kangentic_shared_types::{ExitSequenceStep, Number};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{HostError, Outcome};

/// `PtyHostSpawnParams`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnParams {
    pub pty_id: u64,
    pub session_id: String,
    pub project_id: String,
    /// `None` for a session with no agent.
    pub agent_name: Option<String>,
    /// A terminal of the Command Terminal, which has no transcript.
    pub transient: bool,
    pub file: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub env: Environment,
    pub cols: u32,
    pub rows: u32,
    /// The session whose scrollback this one goes on with.
    pub carryover_from_session_id: Option<String>,
    pub agent_session_id_known: bool,
    /// What ends the agent when its shell dies first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_sequence: Option<Vec<ExitSequenceStep>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
    /// When the app asked, by the clock both processes read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_at_ms: Option<i64>,
    /// The SSH host it runs on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// The ids in the command that are not the agent's own. Its terminal prints them too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quoted_session_ids: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Started {
    /// The shell's process id.
    pub pid: u32,
}

/// Why a terminal did not start, with what the session before it had printed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SpawnRefusal {
    pub error: HostError,
    pub previous_scrollback: String,
}

/// `PtyHostSpawnResult`
pub type SpawnAnswer = Outcome<Started, SpawnRefusal>;

/// Arguments as a list, or as the one line Windows takes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum RawArguments {
    List(Vec<String>),
    Line(String),
}

/// `PtyHostRawSpawnParams`: a terminal that is no session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RawSpawnParams {
    pub pty_id: u64,
    pub file: String,
    pub args: RawArguments,
    pub cwd: String,
    pub env: Environment,
    pub cols: u32,
    pub rows: u32,
    /// `TERM`
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RawSpawnRefusal {
    pub error: HostError,
}

/// `PtyHostRawSpawnResult`
pub type RawSpawnAnswer = Outcome<Started, RawSpawnRefusal>;

/// `HostExecOptions`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExecRequestOptions {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<Environment>,
    /// In milliseconds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout: Option<u64>,
    /// In bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_buffer: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_hide: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kill_signal: Option<String>,
}

/// `HostExecRequest`: a program run to its end.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ExecRequest {
    /// A line of the shell.
    Exec {
        command: String,
        options: ExecRequestOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caller: Option<String>,
    },
    ExecFile {
        file: String,
        args: Vec<String>,
        options: ExecRequestOptions,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caller: Option<String>,
    },
}

/// What a program that ended well printed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecPrinted {
    pub stdout: String,
    pub stderr: String,
}

/// `HostExecResult`
pub type ExecAnswer = Outcome<ExecPrinted, Box<HostExecFailure>>;

/// `HostExecFailure`, with the `error` it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct HostExecFailure {
    pub error: HostError,
    pub exit_code: Option<i64>,
    pub killed: bool,
    pub signal: Option<String>,
    pub stdout: String,
    pub stderr: String,
    pub cmd: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecFailureFacts {
    exit_code: Option<i64>,
    killed: bool,
    signal: Option<String>,
    stdout: String,
    stderr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    cmd: Option<String>,
}

impl Serialize for HostExecFailure {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut error = self.error.0.to_wire();
        error.extend(super::object_of(&ExecFailureFacts {
            exit_code: self.exit_code,
            killed: self.killed,
            signal: self.signal.clone(),
            stdout: self.stdout.clone(),
            stderr: self.stderr.clone(),
            cmd: self.cmd.clone(),
        }));
        json!({ "error": error }).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for HostExecFailure {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            error: Map<String, Value>,
        }
        let Wire { error } = Wire::deserialize(deserializer)?;
        let host_error = HostError(kangentic_remote_link::error::RemoteError::from_wire(&error));
        let facts: ExecFailureFacts =
            serde_json::from_value(Value::Object(error)).map_err(serde::de::Error::custom)?;
        Ok(Self {
            error: host_error,
            exit_code: facts.exit_code,
            killed: facts.killed,
            signal: facts.signal,
            stdout: facts.stdout,
            stderr: facts.stderr,
            cmd: facts.cmd,
        })
    }
}

/// `HostProcessInfo`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProcessInfo {
    pub pid: u32,
    pub ppid: u32,
    pub comm: String,
    /// `Some(true)` for what the shell that was asked about started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_by_shell: Option<bool>,
}

/// `SeedFrameResult`: the screen of a session, and where in its output it was taken.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeedFrame {
    pub frame: String,
    /// How much the session had printed, in UTF-16 units.
    pub barrier_offset: u64,
    pub settle_ms: Number,
    pub serialize_ms: Number,
}

/// `PtyHostPipelineStats`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PipelineStats {
    pub session_id: String,
    pub pending_bytes: u64,
    pub scrollback_bytes: u64,
    pub paused: bool,
    pub in_flight_bytes: u64,
}

/// `PtyHostDimensionStats`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DimensionStats {
    pub session_id: String,
    pub last_cols: u32,
    pub last_rows: u32,
    pub pending_repaint_at: Option<u64>,
    pub pending_repaint_stacked: bool,
    pub in_alt_screen: bool,
    pub geometry_changed_at_ring_index: Option<u64>,
}

/// `PtyHostDiagnostics`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostDiagnostics {
    pub pipeline: Vec<PipelineStats>,
    pub dimensions: Vec<DimensionStats>,
}

/// A process, told from another that got its number later.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessIdentity {
    pub pid: u32,
    pub start_key: String,
}

/// Between which moments the round-trip probe listens.
pub type ArmedProbe = kangentic_diagnostics::lag::round_trip_probe::ArmedWindow;

/// Declares the requests, with the name each has on the wire.
macro_rules! host_requests {
    ($($(#[$meta:meta])* $name:ident = $text:literal $body:tt,)+) => {
        crate::words::words! {
            /// `PtyHostMethod`: the name of a request.
            pub enum HostMethod {
                $($name = $text,)+
            }
        }

        /// A request with its parameters.
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(tag = "method", content = "params", rename_all_fields = "camelCase")]
        pub enum HostRequest {
            $($(#[$meta])* #[serde(rename = $text)] $name $body,)+
        }

        impl HostRequest {
            #[must_use]
            pub const fn method(&self) -> HostMethod {
                match self {
                    $(Self::$name { .. } => HostMethod::$name,)+
                }
            }
        }
    };
}

host_requests! {
    Spawn = "spawn" (Box<SpawnParams>),
    /// Answers a text.
    GetScrollback = "getScrollback" { session_id: String, settle: bool },
    /// Answers a [`ScrollbackInvokeResult`](kangentic_shared_domain::pty::ScrollbackInvokeResult).
    GetScrollbackForRenderer = "getScrollbackForRenderer" {
        session_id: String,
        settle: bool,
        renderer_id: u64,
        request_id: u64,
        /// All that is kept, and not only its end. A host of an older version does not know it and gives what it has.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        whole: bool,
    },
    /// Answers `true` when all that waited is written.
    DrainWrites = "drainWrites" { pty_id: u64 },
    /// Answers a text or `null`.
    GetPromptDraft = "getPromptDraft" { session_id: String },
    /// Answers a text.
    GetSerializedFrame = "getSerializedFrame" { session_id: String, settle: bool },
    /// Answers a [`SeedFrame`].
    GetSeedFrame = "getSeedFrame" {
        session_id: String,
        settle: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scrollback_lines: Option<u32>,
    },
    /// Answers a text.
    GetRawScrollback = "getRawScrollback" {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own_output_only: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        /// Anything but a whole number from zero on asks for the whole ring.
        tail_chars: Option<Number>,
    },
    /// Answers a list of lines.
    GetOutputPeek = "getOutputPeek" { session_id: String },
    /// Answers a [`HistoryViewOpenResult`](kangentic_shared_types::HistoryViewOpenResult).
    OpenHistoryView = "openHistoryView" { session_id: String },
    /// Answers a [`HostDiagnostics`].
    GetDiagnostics = "getDiagnostics" {},
    /// Answers `"pong"`.
    Ping = "ping" {},
    /// Answers what the operation gives.
    Remote = "remote" (Box<RemoteHostRequest>),
    /// Answers `true`.
    CloseProject = "closeProject" { project_id: String },
    /// Answers the output, or a [`HostExecFailure`].
    Exec = "exec" (Box<ExecRequest>),
    /// Answers a list of [`HostProcessInfo`].
    ListProcesses = "listProcesses" {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shell_pid: Option<u32>,
    },
    ReapTaggedProcesses = "reapTaggedProcesses" (TaggedReapRequest),
    StopReportedProcess = "stopReportedProcess" (StopProcessRequest),
    /// Answers for each whether it runs, or `null` when that could not be read.
    CheckReportedProcesses = "checkReportedProcesses" { identities: Vec<ProcessIdentity> },
    ProbeTaskProcesses = "probeTaskProcesses" (TaskProbeRequest),
    CensusHostMemory = "censusHostMemory" (HostMemoryCensusRequest),
    AwaitAgentExit = "awaitAgentExit" { task_ids: Vec<String> },
    /// Answers a [`RawSpawnAnswer`].
    SpawnRaw = "spawnRaw" (Box<RawSpawnParams>),
    /// Answers an [`AppNapCheckResult`](kangentic_config::platform::AppNapCheckResult).
    AppNapSelfCheck = "appNapSelfCheck" {},
    /// Answers an [`ArmedProbe`].
    DevArmRoundTripProbe = "devArmRoundTripProbe" { duration_ms: Number },
    DevReadRoundTripProbe = "devReadRoundTripProbe" {},
    DevLagReport = "devLagReport" {},
}

impl HostRequest {
    /// `None` for a method this host does not have.
    #[must_use]
    pub fn read(method: &str, params: Value) -> Option<Self> {
        serde_json::from_value(json!({ "method": method, "params": params })).ok()
    }

    /// Its parameters as JSON.
    #[must_use]
    pub fn params(&self) -> Value {
        super::object_of(self)
            .swap_remove("params")
            .unwrap_or_default()
    }
}
