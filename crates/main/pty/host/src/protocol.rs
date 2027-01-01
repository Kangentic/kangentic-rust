//! `protocol.ts`: what the app and the terminal host say to each other.
//!
//! A [`HostCommand`] has no answer, a [`HostRequest`] has one, and a [`HostEvent`] comes on its own. All three
//! have the JSON of the original, because the helper on an SSH host speaks it too. There `remote-link` carries
//! them as [`PtyCommand`](kangentic_remote_link::protocol::messages::PtyCommand) and
//! [`PtyEvent`](kangentic_remote_link::protocol::messages::PtyEvent), which these convert to and from.

mod commands;
mod events;
mod requests;

use std::fmt;

use kangentic_diagnostics::lag::event_loop_lag::LagRecord;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::link::remote_link::Answer;
use serde::de::{DeserializeOwned, Error as _};
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

pub use commands::{CliSpawnParams, CliStdio, HostCommand, WriteOrigin};
pub use events::{CliStream, HookFolder, HostEvent, RemoteLinkState};
pub use requests::{
    ArmedProbe, DimensionStats, ExecAnswer, ExecPrinted, ExecRequest, ExecRequestOptions,
    HostDiagnostics, HostExecFailure, HostMethod, HostProcessInfo, HostRequest, PipelineStats,
    ProcessIdentity, RawArguments, RawSpawnAnswer, RawSpawnParams, RawSpawnRefusal, SeedFrame,
    SpawnAnswer, SpawnParams, SpawnRefusal, Started,
};

use crate::words::words;

/// How many lines of history a serialized frame has when nobody asks for another number.
pub const SERIALIZED_SCROLLBACK_LINES: u32 = 500;

words! {
    /// `PtyHostHandledErrorCode`: what failed in the host, as a fixed word a report may carry.
    pub enum HandledErrorCode {
        TranscriptFlush = "transcript_flush",
        TranscriptOpen = "transcript_open",
        TranscriptWorkerFallback = "transcript_worker_fallback",
        RootPin = "root_pin",
        RootExitRead = "root_exit_read",
        CliPin = "cli_pin",
        OrphanApiLoad = "orphan_api_load",
        OrphanCleanup = "orphan_cleanup",
        PtyKill = "pty_kill",
        SpawnWorkerFallback = "spawn_worker_fallback",
        TaskTreeProbe = "task_tree_probe",
        HostMemoryCensus = "host_memory_census",
        ProcessTableFallback = "process_table_fallback",
        DrainListener = "drain_listener",
        RemoteRebind = "remote_rebind",
        RemoteReconcile = "remote_reconcile",
        RemoteHandler = "remote_handler",
        RemoteFrame = "remote_frame",
        PortForwardPoll = "port_forward_poll",
        AppNapLoad = "app_nap_load",
        AppNapBegin = "app_nap_begin",
        AppNapEnd = "app_nap_end",
        AppNapCheck = "app_nap_check",
        AppNapHolder = "app_nap_holder",
        ConsoleInputWrite = "console_input_write",
        Uncaught = "uncaught",
    }
}

/// The name of the error that a panic of the host is told as. The hook of the host has written that one down.
pub const PANIC: &str = "Panic";

impl HandledErrorCode {
    /// `APP_NAP_HOST_FAILURE_CODES`: the host could not hold off macOS's App Nap.
    #[must_use]
    pub const fn is_app_nap_failure(self) -> bool {
        matches!(
            self,
            Self::AppNapLoad | Self::AppNapBegin | Self::AppNapEnd | Self::AppNapCheck
        )
    }
}

/// `PtyHostError`: an error with the JSON it has between the processes.
#[derive(Debug, Clone, PartialEq)]
pub struct HostError(pub RemoteError);

impl From<RemoteError> for HostError {
    fn from(error: RemoteError) -> Self {
        Self(error)
    }
}

impl fmt::Display for HostError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(formatter)
    }
}

impl Serialize for HostError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.to_wire().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for HostError {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self(RemoteError::from_wire(&Map::deserialize(
            deserializer,
        )?)))
    }
}

/// An answer that says itself how it went: `{ ok: true, ... }` or `{ ok: false, ... }`.
#[derive(Debug, Clone, PartialEq)]
pub struct Outcome<T, E>(pub Result<T, E>);

impl<T: Serialize, E: Serialize> Serialize for Outcome<T, E> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let rest = match &self.0 {
            Ok(value) => serde_json::to_value(value),
            Err(error) => serde_json::to_value(error),
        };
        let mut members = Map::new();
        members.insert("ok".to_owned(), self.0.is_ok().into());
        if let Value::Object(rest) = rest.map_err(S::Error::custom)? {
            members.extend(rest);
        }
        members.serialize(serializer)
    }
}

impl<'de, T: DeserializeOwned, E: DeserializeOwned> Deserialize<'de> for Outcome<T, E> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let members = Value::Object(Map::deserialize(deserializer)?);
        if members["ok"] == Value::Bool(true) {
            serde_json::from_value(members).map(|value| Self(Ok(value)))
        } else {
            serde_json::from_value(members).map(|error| Self(Err(error)))
        }
        .map_err(D::Error::custom)
    }
}

/// `PtyHostInitMessage`: the first thing the host is told. The paths of its workers have no counterpart,
/// because they are threads of the host here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInit {
    /// The folder of the project databases, for the transcripts.
    pub projects_dir: String,
    /// The app's own program, which is never taken for something an agent left behind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_executable: Option<String>,
}

/// `ToPtyHostMessage`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "body",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToHost {
    Init(HostInit),
    Command(HostCommand),
    Request { id: u64, request: HostRequest },
}

words! {
    /// Where a line of the host's log belongs.
    pub enum LogLevel {
        Log = "log",
        Info = "info",
        Warn = "warn",
        Error = "error",
    }
}

words! {
    /// `QueuedPtyHostMethod`: the requests that wait for another of their kind. Their time runs from when their
    /// work starts, which [`FromHost::BatchStarted`] tells.
    pub enum QueuedMethod {
        ReapTaggedProcesses = "reapTaggedProcesses",
        StopReportedProcess = "stopReportedProcess",
    }
}

/// `FromPtyHostMessage`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "body",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum FromHost {
    Event(HostEvent),
    Reply {
        id: u64,
        #[serde(with = "answer_json")]
        answer: Answer,
    },
    Ready,
    Log {
        level: LogLevel,
        text: String,
    },
    /// Work on the host's own thread that took long.
    SlowSpan {
        label: String,
        ms: f64,
    },
    LagRecord(LagRecord),
    BatchStarted(QueuedMethod),
}

/// An answer between the processes. No value and `null` are two answers, as they are in the original.
mod answer_json {
    use std::borrow::Cow;

    use super::{Answer, Deserialize, Deserializer, HostError, Serialize, Serializer, Value};

    #[derive(Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    enum Told<'answer> {
        Nothing,
        Value(Cow<'answer, Value>),
        Error(HostError),
    }

    pub fn serialize<S: Serializer>(answer: &Answer, serializer: S) -> Result<S::Ok, S::Error> {
        match answer {
            Ok(None) => Told::Nothing,
            Ok(Some(value)) => Told::Value(Cow::Borrowed(value)),
            Err(error) => Told::Error(error.clone().into()),
        }
        .serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Answer, D::Error> {
        Ok(match Told::deserialize(deserializer)? {
            Told::Nothing => Ok(None),
            Told::Value(value) => Ok(Some(value.into_owned())),
            Told::Error(HostError(error)) => Err(error),
        })
    }
}

/// The JSON object of a message. Every message of this module is a struct or a tagged enum with text keys, and
/// JSON has a form for all of those.
pub(crate) fn object_of(message: &impl Serialize) -> Map<String, Value> {
    match serde_json::to_value(message) {
        Ok(Value::Object(members)) => members,
        _ => Map::new(),
    }
}

#[cfg(test)]
mod tests {
    use kangentic_remote_link::protocol::messages::{PtyCommand, PtyEvent};
    use serde_json::json;

    use super::*;

    fn cases(name: &str) -> Vec<kangentic_port_fixtures::Case> {
        kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
    }

    /// Read into its type and written again, a message of the original is what it was.
    fn keeps_shape<T: Serialize + DeserializeOwned>(name: &str) {
        for case in cases(name) {
            case.assert_returns(&case.argument::<T>(0));
        }
    }

    /// An error that is no object says nothing, so what holds it is not taken for an empty error.
    #[test]
    fn an_error_that_is_not_an_object_is_refused() {
        assert!(serde_json::from_value::<HostError>(json!("it broke")).is_err());
    }

    #[test]
    fn commands_have_the_json_of_the_original() {
        for case in cases("commands") {
            let command = HostCommand::read(PtyCommand(case.argument(0))).unwrap();
            case.assert_returns(&PtyCommand::from(&command));
        }
        assert_eq!(
            HostCommand::read(PtyCommand(object_of(&json!({ "type": "fromLater" })))),
            None
        );
    }

    #[test]
    fn events_have_the_json_of_the_original() {
        for case in cases("events") {
            let event = HostEvent::read(PtyEvent(case.argument(0))).unwrap();
            case.assert_returns(&PtyEvent::from(&event));
        }
    }

    #[test]
    fn requests_have_the_json_of_the_original() {
        for case in cases("requests") {
            let method: String = case.argument(0);
            let request = HostRequest::read(&method, case.argument(1)).unwrap();
            assert_eq!(request.method().as_str(), method);
            case.assert_returns(&json!([method, request.params()]));
        }
        assert!(HostRequest::read("fromLater", json!({})).is_none());
    }

    #[test]
    fn answers_have_the_json_of_the_original() {
        keeps_shape::<SpawnAnswer>("spawn-answers");
        keeps_shape::<RawSpawnAnswer>("raw-spawn-answers");
        keeps_shape::<SeedFrame>("seed-frames");
        keeps_shape::<HostDiagnostics>("host-diagnostics");
        keeps_shape::<Vec<HostProcessInfo>>("process-lists");
        keeps_shape::<ExecAnswer>("exec-answers");
    }

    #[test]
    fn an_answer_is_the_same_on_the_other_side() {
        let error = RemoteError::named("TypeError", "x").with_code("EBUSY");
        for answer in [
            Ok(None),
            Ok(Some(Value::Null)),
            Ok(Some(json!({ "a": 1 }))),
            Err(error),
        ] {
            let reply = FromHost::Reply { id: 7, answer };
            let text = serde_json::to_string(&reply).unwrap();
            assert_eq!(serde_json::from_str::<FromHost>(&text).unwrap(), reply);
        }
    }

    #[test]
    fn a_stop_leaves_out_the_usual_mode() {
        for case in cases("cli-stop-message") {
            let command = HostCommand::cli_stop(case.argument(0), case.argument(1));
            case.assert_returns(&PtyCommand::from(&command));
        }
    }
}
