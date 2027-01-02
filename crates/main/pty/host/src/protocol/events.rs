//! `PtyHostEvent`: what the host tells on its own.

use kangentic_agent_common::utility_process::restart_policy::ProcessAppNapState;
use kangentic_remote_link::protocol::messages::{HelperSessionRecord, PtyEvent};
use kangentic_shared_types::{Number, ProgramStatusFacts, SessionEvent, SessionUsagePatch};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{HandledErrorCode, HostError, object_of};
use crate::words::words;

words! {
    /// Which of a program's two outputs.
    pub enum CliStream {
        Stdout = "stdout",
        Stderr = "stderr",
    }
}

words! {
    /// How the connection to an SSH host is.
    pub enum RemoteLinkState {
        Connecting = "connecting",
        Connected = "connected",
        Reconnecting = "reconnecting",
        Stopped = "stopped",
    }
}

words! {
    /// Which of a session's folders on an SSH host a file came from.
    pub enum HookFolder {
        Inbox = "inbox",
        Requests = "requests",
        Status = "status",
    }
}

/// `PtyHostEvent`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HostEvent {
    Exit {
        pty_id: u64,
        session_id: String,
        exit_code: i64,
        signal: Option<i64>,
    },
    PromptDraft {
        session_id: String,
        draft: Option<String>,
        /// The draft went to the agent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sent: Option<bool>,
    },
    UserInput {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<i64>,
    },
    Tap {
        session_id: String,
        data: String,
        /// How much the session has printed in all, in UTF-16 units.
        end_offset: u64,
    },
    FirstOutput {
        session_id: String,
        in_alt_screen: bool,
    },
    AgentOutput {
        session_id: String,
    },
    AltScreen {
        session_id: String,
        in_alt_screen: bool,
    },
    PasteMode {
        session_id: String,
        bracketed: bool,
    },
    OutputSeen {
        session_id: String,
        chunks: u64,
    },
    PtyIdle {
        session_id: String,
    },
    PtyData {
        session_id: String,
    },
    AgentSessionId {
        session_id: String,
        captured_id: String,
    },
    StreamTelemetry {
        session_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<Box<SessionUsagePatch>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        events: Option<Vec<SessionEvent>>,
    },
    ProgramStatus {
        session_id: String,
        facts: ProgramStatusFacts,
    },
    Trace {
        session_id: String,
        event: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<Map<String, Value>>,
        ts: Number,
    },
    RawData {
        pty_id: u64,
        data: String,
    },
    RawExit {
        pty_id: u64,
        exit_code: i64,
        signal: Option<i64>,
    },
    CliSpawned {
        process_id: u64,
        pid: Option<u32>,
    },
    CliData {
        process_id: u64,
        stream: CliStream,
        data: Vec<u8>,
    },
    CliError {
        process_id: u64,
        error: HostError,
    },
    CliExit {
        process_id: u64,
        code: Option<i64>,
        signal: Option<String>,
    },
    CliClose {
        process_id: u64,
        code: Option<i64>,
        signal: Option<String>,
    },
    RemoteLink {
        host_id: String,
        state: RemoteLinkState,
        detail: Option<String>,
    },
    RemoteSessions {
        host_id: String,
        lost: Vec<String>,
        adoptable: Vec<HelperSessionRecord>,
    },
    HookFile {
        session_id: String,
        folder: HookFolder,
        name: String,
        content: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        claim: Option<bool>,
    },
    FileChunk {
        session_id: String,
        key: String,
        offset: u64,
        reset: bool,
        size: u64,
        data: String,
    },
    HandledError {
        code: HandledErrorCode,
        error: HostError,
    },
    AppNapState {
        /// Never the unreported one, which stands for a host that sent none of these.
        state: ProcessAppNapState,
    },
}

impl HostEvent {
    /// The session it is about. `None` for one about a program or a host.
    #[must_use]
    pub fn session_id(&self) -> Option<&str> {
        match self {
            Self::Exit { session_id, .. }
            | Self::PromptDraft { session_id, .. }
            | Self::UserInput { session_id, .. }
            | Self::Tap { session_id, .. }
            | Self::FirstOutput { session_id, .. }
            | Self::AgentOutput { session_id }
            | Self::AltScreen { session_id, .. }
            | Self::PasteMode { session_id, .. }
            | Self::OutputSeen { session_id, .. }
            | Self::PtyIdle { session_id }
            | Self::PtyData { session_id }
            | Self::AgentSessionId { session_id, .. }
            | Self::StreamTelemetry { session_id, .. }
            | Self::ProgramStatus { session_id, .. }
            | Self::Trace { session_id, .. }
            | Self::HookFile { session_id, .. }
            | Self::FileChunk { session_id, .. } => Some(session_id),
            Self::RawData { .. }
            | Self::RawExit { .. }
            | Self::CliSpawned { .. }
            | Self::CliData { .. }
            | Self::CliError { .. }
            | Self::CliExit { .. }
            | Self::CliClose { .. }
            | Self::RemoteLink { .. }
            | Self::RemoteSessions { .. }
            | Self::HandledError { .. }
            | Self::AppNapState { .. } => None,
        }
    }

    /// `None` for an event of a newer host.
    #[must_use]
    pub fn read(event: PtyEvent) -> Option<Self> {
        serde_json::from_value(Value::Object(event.0)).ok()
    }
}

impl From<&HostEvent> for PtyEvent {
    fn from(event: &HostEvent) -> Self {
        Self(object_of(event))
    }
}
