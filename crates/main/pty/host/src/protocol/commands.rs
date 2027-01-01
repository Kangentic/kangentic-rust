//! `PtyHostCommand`: what the host is told without an answer.

use kangentic_agent_common::process::CliStopMode;
use kangentic_agent_common::shared::child_env::Environment;
use kangentic_remote_link::protocol::messages::PtyCommand;
use kangentic_shared_types::ActivityState;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::object_of;
use crate::words::words;

words! {
    /// Who typed: the user, or the app.
    pub enum WriteOrigin {
        User = "user",
        System = "system",
    }
}

words! {
    /// What a program's input and output are connected to.
    pub enum CliStdio {
        Pipe = "pipe",
        Ignore = "ignore",
    }
}

/// `PtyHostCliSpawnParams`: a program with no terminal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CliSpawnParams {
    pub process_id: u64,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: String,
    pub shell: bool,
    pub env: Environment,
    pub detached: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdio: Option<CliStdio>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_hide: Option<bool>,
    /// It keeps running when the app quits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outlives_app: Option<bool>,
    /// A file it reads as its input.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin_file: Option<String>,
    /// The user wrote the command, so its text goes in no log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_command: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows_verbatim_arguments: Option<bool>,
    /// In a development build, who asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caller: Option<String>,
}

/// `PtyHostCommand`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum HostCommand {
    Write {
        pty_id: u64,
        data: String,
        /// The ids in `data` that are not the agent's own. Its terminal prints them too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quoted_session_ids: Vec<String>,
    },
    /// Written in pieces, after what already waits.
    EnqueueWrite {
        pty_id: u64,
        data: String,
        origin: WriteOrigin,
        /// The ids in `data` that are not the agent's own. Its terminal prints them too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        quoted_session_ids: Vec<String>,
    },
    /// What somebody types from here on is dropped.
    SealUserInput {
        pty_id: u64,
    },
    ResizePty {
        pty_id: u64,
        cols: u32,
        rows: u32,
    },
    ResizeBuffer {
        session_id: String,
        cols: u32,
        rows: u32,
    },
    MarkResized {
        session_id: String,
    },
    ResetTerminalModes {
        session_id: String,
        keep_input_modes: bool,
    },
    CloseHistoryView {
        session_id: String,
    },
    Kill {
        pty_id: u64,
    },
    /// The sessions a window shows.
    SetRendererFocus {
        renderer_id: u64,
        session_ids: Vec<String>,
    },
    ForgetRenderer {
        renderer_id: u64,
    },
    /// The sessions whose output the app reads too.
    SetTapped {
        session_ids: Vec<String>,
    },
    ReleaseBackpressure {
        session_ids: Vec<String>,
    },
    SetActivity {
        session_id: String,
        activity: ActivityState,
    },
    SetAgentSessionIdKnown {
        session_id: String,
    },
    FinalizeTranscript {
        session_id: String,
    },
    RemoveSession {
        session_id: String,
    },
    CancelSpawn {
        session_id: String,
    },
    InitSession {
        session_id: String,
        scrollback: String,
        cols: u32,
    },
    CliSpawn {
        params: CliSpawnParams,
    },
    CliWrite {
        process_id: u64,
        data: String,
    },
    CliEndInput {
        process_id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        data: Option<String>,
    },
    CliStop {
        process_id: u64,
        /// The whole tree when it is missing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        mode: Option<CliStopMode>,
    },
    Shutdown {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_wait_ms: Option<u64>,
    },
}

impl HostCommand {
    /// `cliStopMessage(processId, mode)`: a host of an older app knows only the usual stop, which has no mode.
    #[must_use]
    pub fn cli_stop(process_id: u64, mode: CliStopMode) -> Self {
        Self::CliStop {
            process_id,
            mode: (mode != CliStopMode::Tree).then_some(mode),
        }
    }

    /// `None` for a command of a newer app, which the host leaves alone.
    #[must_use]
    pub fn read(command: PtyCommand) -> Option<Self> {
        serde_json::from_value(Value::Object(command.0)).ok()
    }
}

impl From<&HostCommand> for PtyCommand {
    fn from(command: &HostCommand) -> Self {
        Self(object_of(command))
    }
}
