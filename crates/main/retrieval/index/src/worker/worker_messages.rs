//! What the app and the search worker tell each other (`worker/protocol.ts`).
//!
//! The worker owns every read and write of the index. The app plans the work and asks for the results.

use kangentic_agent_common::utility_process::restart_policy::ProcessAppNapState;
use kangentic_shared_types::KnowledgeGraphBuildProgress;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// From the app to the worker.
///
/// The original's `init` also says where the extension for vectors and the script of the checkpoint thread are.
/// Both are part of the worker's program here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ToWorkerMessage {
    /// Sent once, first.
    Init {
        /// Where the databases of the projects are.
        projects_dir: String,
        /// Whether the app keeps macOS from slowing it down now, so that the worker does the same.
        #[serde(default)]
        app_nap_held: bool,
    },
    Request {
        id: u64,
        method: String,
        params: Value,
    },
    AppNapHeld {
        held: bool,
    },
    Shutdown,
}

/// From the worker to the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum FromWorkerMessage {
    #[serde(rename = "ready")]
    Ready,
    #[serde(rename = "reply")]
    Reply(ReplyMessage),
    /// A project's index changed in a way nobody asked about.
    #[serde(rename = "event")]
    Event(EventMessage),
    #[serde(rename = "handledError")]
    HandledError(HandledErrorMessage),
    #[serde(rename = "appNapState")]
    AppNapState {
        #[serde(default, deserialize_with = "none_when_unreadable")]
        state: Option<ProcessAppNapState>,
    },
    /// Work that held the worker's thread for 16 ms or more.
    #[serde(rename = "slow-span")]
    SlowSpan { label: String, ms: f64 },
    /// A transaction that held the database for [`LONG_WRITE_HOLD_MS`] or more.
    #[serde(rename = "write-hold")]
    WriteHold {
        #[serde(rename = "heldMs")]
        held_ms: f64,
    },
    #[serde(rename = "log")]
    Log { level: LogLevel, text: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplyMessage {
    pub id: u64,
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub result: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The class of the error, such as `TypeError`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Comes when a project's database would not open: whether its file was there.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "none_when_unreadable"
    )]
    pub db_file_exists: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum RetrievalEventName {
    /// A map was built, or records went.
    GraphChanged,
    /// A first build got further.
    GraphProgress,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EventMessage {
    pub event: RetrievalEventName,
    pub project_id: String,
    /// Only with [`RetrievalEventName::GraphProgress`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<KnowledgeGraphBuildProgress>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Log,
    Info,
    Warn,
    Error,
}

/// A failure the worker dealt with and the app reports, because the worker cannot. Fixed words only.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandledErrorMessage {
    /// [`VEC_LOAD_FAILURE_CODE`], or one of [`APP_NAP_FAILURE_CODES`].
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Why the extension did not load: a [`VecLoadCause`](crate::store::vec::VecLoadCause).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub load_cause: Option<String>,
    /// Whether the file of the extension was there.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "none_when_unreadable"
    )]
    pub file_exists: Option<bool>,
    /// Whether its folder was.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "none_when_unreadable"
    )]
    pub dir_exists: Option<bool>,
    /// How many of the packages beside it were missing: one of [`UNPACKED_MISSING_BUCKETS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unpacked_missing: Option<String>,
    /// Whether the file came a moment later.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "none_when_unreadable"
    )]
    pub file_appeared: Option<bool>,
    /// How loading it late ended: `loaded`, or a [`VecLoadCause`](crate::store::vec::VecLoadCause).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub late_load: Option<String>,
}

pub const VEC_LOAD_FAILURE_CODE: &str = "sqlite_vec_load";

/// `RETRIEVAL_APP_NAP_FAILURE_CODES`
pub const APP_NAP_FAILURE_CODES: [&str; 4] = [
    "app_nap_load",
    "app_nap_begin",
    "app_nap_end",
    "app_nap_check",
];

pub const UNPACKED_MISSING_BUCKETS: [&str; 4] = ["0", "1", "2-4", ">=5"];

/// A shorter hold cannot explain a write of the app's that waited five seconds in vain.
pub const LONG_WRITE_HOLD_MS: f64 = 1_000.0;

/// The message for a transaction that took this long. None when it was too short to tell.
#[must_use]
pub fn write_hold_message_for(held_ms: f64) -> Option<FromWorkerMessage> {
    (held_ms >= LONG_WRITE_HOLD_MS).then(|| FromWorkerMessage::WriteHold {
        held_ms: held_ms.round(),
    })
}

/// A value of another kind counts as missing. The app only passes on what it knows.
fn none_when_unreadable<'de, D, Known>(deserializer: D) -> Result<Option<Known>, D::Error>
where
    D: Deserializer<'de>,
    Known: DeserializeOwned,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}
