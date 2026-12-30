//! What the link and the helper say to each other, as the JSON body of a sequenced frame.
//!
//! It is the pty host's own vocabulary with what a remote host adds. A PTY id on the wire is the link's id for
//! it, never the helper's: the helper maps it, so a link that restarts and counts from 1 again cannot route an
//! old exit to a new handle. `snapshot` and `rebind` let a link that lost frames, or came back after a restart,
//! rebuild what it missed from what the helper holds now.
//!
//! The pty host owns its commands, events and requests, and either end can be older or newer than the other. So
//! they are JSON objects here ([`PtyCommand`], [`PtyEvent`], [`PortMessage`]) that keep every key they came
//! with, and the link reads the few it needs.
//!
//! Terminal text never travels as JSON. A port message's `data` moves into the frame's raw part.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_shared_types::{ExitSequenceStep, Number};
use regex::Regex;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value, json};

use super::message_parts::PartHeader;
use crate::error::RemoteError;

pub type JsonObject = Map<String, Value>;

/// Reads a key that is there, `null` included, so a missing key stays apart from a `null` one.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// One PTY the helper holds, as the link needs it to rebuild its own state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperSessionRecord {
    pub session_id: String,
    pub task_id: Option<String>,
    pub project_id: String,
    pub pid: i64,
    pub alive: bool,
    /// `None` while the PTY runs.
    pub exit_code: Option<i64>,
    /// The link's id for it while one is bound.
    pub wire_pty_id: Option<u64>,
    pub in_alt_screen: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperSnapshot {
    /// Counts up each time a connection is accepted as the owner.
    pub owner_epoch: u64,
    pub daemon_pid: i64,
    pub daemon_started_at: String,
    pub sessions: Vec<HelperSessionRecord>,
    /// The ids of the requests this program is running as it answers. A link whose stream lost frames reads it
    /// to tell an answer that was lost from one still to come. An older program does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<Vec<u64>>,
}

/// How one session ends at quit, which only the app knows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuspendPlan {
    pub session_id: String,
    /// The adapter's keys and pauses, for an agent that is typed into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_sequence: Option<Vec<ExitSequenceStep>>,
    /// The agent's hangup is its own graceful exit, so nothing is typed into it.
    pub console_close_is_graceful: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SuspendAllParams {
    /// The owner epoch the link last saw. A frame from an earlier quit that arrives late carries an old one.
    pub owner_epoch: u64,
    pub sessions: Vec<SuspendPlan>,
}

/// A spawn's `file` that means "the host's own login shell". The app never guesses a host's shell.
pub const HOST_LOGIN_SHELL: &str = "$LOGIN_SHELL";

/// A path into a JSON object: each part is an object key.
pub type JsonPointer = Vec<String>;

/// One edit of a JSON file the helper makes under a lock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum JsonPatchOp {
    /// Set the value, replacing any other.
    Set { at: JsonPointer, value: Value },
    /// Set the value only where nothing is.
    SetDefault { at: JsonPointer, value: Value },
    /// Add the value to the array there, making it, unless it is already in it.
    AddToArray { at: JsonPointer, value: Value },
    /// Where nothing is, copy the array at `from`, or `fallback` when `from` holds none.
    CopyIfAbsent {
        from: JsonPointer,
        at: JsonPointer,
        fallback: Value,
    },
    /// An operation of a newer app, or one that lacks a part. It never applies.
    #[serde(untagged)]
    Unknown(Value),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonPatchRequest {
    /// Absolute, beneath the user's home.
    pub path: String,
    pub ops: Vec<JsonPatchOp>,
    /// A folder taken with `mkdir` for the edit's length, as the CLI takes its own lock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_directory: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum JsonPatchRefusal {
    Locked,
    NotAnObject,
    Unreadable,
    BadPatch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonPatchResult {
    pub applied: bool,
    pub changed: bool,
    /// Why nothing was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<JsonPatchRefusal>,
}

impl JsonPatchResult {
    #[must_use]
    pub const fn applied(changed: bool) -> Self {
        Self {
            applied: true,
            changed,
            reason: None,
        }
    }

    #[must_use]
    pub const fn refused(reason: JsonPatchRefusal) -> Self {
        Self {
            applied: false,
            changed: false,
            reason: Some(reason),
        }
    }
}

/// A file a session's CLI writes under a name only the host can say.
///
/// The helper walks `directory`, newest name first and at most `depth` levels down, for a file whose name
/// `file_name` (a JavaScript regular expression's source) matches. It sends the file as `key` and never says
/// what it found, so the app decides where the bytes go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFileSearch {
    pub key: String,
    /// Absolute, on the host.
    pub directory: String,
    pub depth: u32,
    pub file_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFileWrite {
    /// An absolute path on the host, under the user's home.
    pub path: String,
    pub content: String,
    /// Unix permission bits. Owner read and write when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// The text the file must hold when it is replaced (`Some(None)`: it must not exist). The helper leaves a
    /// file that differs alone and names it in the answer's `conflicts`. Absent: whatever the file holds.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expect: Option<Option<String>>,
    /// An existing file keeps the permission bits it has.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_existing_mode: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostWriteResult {
    pub written: u64,
    /// Paths whose `expect` did not match. Absent when there were none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCommandRequest {
    /// A name the user's shell finds on its PATH, or an absolute path.
    pub file: String,
    pub args: Vec<String>,
    /// An absolute folder beneath the user's home, which it is when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Added to the host's own environment for this run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, String>>,
    /// Written to the program's standard input, which then closes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    /// Keep standard input open until the output has a complete JSON-RPC reply for this id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stdin_close_after_reply_id: Option<Number>,
    /// The run is stopped, its whole process group, after this long.
    pub timeout_ms: Number,
}

/// The JSON-RPC reply with this id, when the line is one. Other output and requests are not.
#[must_use]
pub fn host_command_reply_of(line: &str, id: Number) -> Option<JsonObject> {
    let Value::Object(message) = crate::json::parse(line.as_bytes()).ok()? else {
        return None;
    };
    let is_reply = message.get("id")?.as_f64()? == id.get()
        && !message.contains_key("method")
        && (message.contains_key("result") || message.contains_key("error"));
    is_reply.then_some(message)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCommandResult {
    /// `None` when the run was stopped or never started.
    pub code: Option<i64>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Why the program was not run to its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Whether a command's `error` means the program could not be started. Its other errors ran no program, so
/// they say nothing about whether it is installed.
#[must_use]
pub fn is_host_command_not_started(error: &str) -> bool {
    static NOT_FOUND: LazyLock<Option<Regex>> =
        LazyLock::new(|| Regex::new(r"(?-u:\b)ENOENT(?-u:\b)").ok());
    NOT_FOUND
        .as_ref()
        .is_some_and(|pattern| pattern.is_match(error))
}

/// Whether a `pathPresence` ask failed because a folder in one of its paths is a file on the host.
#[must_use]
pub fn is_host_not_a_directory_error(error: &RemoteError) -> bool {
    error.has_code("ENOTDIR")
}

/// What main cannot know of a host and must not guess.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostInfo {
    pub home: String,
    /// The login shell's path, such as `/usr/bin/zsh`.
    pub shell_path: String,
    /// Its program name, such as `zsh`, `fish` or `nu`.
    pub shell_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RebindParams {
    pub session_id: String,
    pub pty_id: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RebindResult {
    pub ok: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuspendAllResult {
    pub suspended: u64,
    /// The epoch was not the helper's current one.
    pub ignored: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFilesParams {
    pub files: Vec<HostFileWrite>,
    /// Folders to make that hold no file of their own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directories: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WriteFileRawParams {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchHooksParams {
    pub session_id: String,
    /// The folder holding `inbox/` and `requests/`.
    pub directory: String,
    /// The status line's JSON.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status_file: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchingResult {
    pub watching: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchedFile {
    pub key: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchFilesParams {
    pub session_id: String,
    pub files: Vec<WatchedFile>,
    /// A program older than this field ignores it and keeps the plain files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searches: Option<Vec<HostFileSearch>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WatchFilesResult {
    pub watching: bool,
    /// Each file's size as the host answers, by key. A file that is not there has no entry.
    pub sizes: IndexMap<String, u64>,
    /// This program looks for `searches`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searching: Option<bool>,
    /// This program sends a file again from its start once a drop has lost part of the stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub restarts: Option<bool>,
}

/// The session of an `unwatchFiles` or `unwatchHooks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionParams {
    pub session_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveFilesParams {
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expect: Option<IndexMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveFilesResult {
    pub removed: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflicts: Option<Vec<String>>,
}

/// The paths of a `removeEmptyDirectories` or `pathPresence`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathsParams {
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveEmptyDirectoriesResult {
    pub removed: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadFileParams {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_bytes: Option<Number>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadFileResult {
    pub exists: bool,
    pub content: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathPresence {
    Present,
    Absent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListeningPortsResult {
    pub ports: Vec<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PruneVersionsParams {
    pub keep: Vec<String>,
    pub older_than_days: Number,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PruneVersionsResult {
    pub removed: Vec<String>,
}

/// `daemon_pid` names the program the ask is for. A link sends again what a peer had not acknowledged, to
/// whichever program answers next, so an ask the old program took as it exited reaches the new one too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetireIfIdleParams {
    pub daemon_pid: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetireIfIdleResult {
    pub retired: bool,
    pub live_sessions: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProgramInfo {
    /// `None` when the program cannot tell, as in a development run.
    pub version: Option<String>,
    /// UTC ISO time the daemon started.
    pub started_at: String,
    /// Terminals the program holds that are still running.
    pub live_sessions: u64,
    /// Every complete version on the host, oldest first.
    pub installed_versions: Vec<String>,
}

/// The code of a spawn the helper refused because the task already has a PTY alive, or starting, on the host.
pub const SPAWN_REFUSED_LIVE_CODE: &str = "SPAWN_REFUSED_LIVE";
/// The code of a spawn the helper refused because it is exiting so the app can start its own version.
pub const SPAWN_REFUSED_RETIRING_CODE: &str = "SPAWN_REFUSED_RETIRING";

/// The oldest program the app still talks to: the first release with SSH hosts.
pub const OLDEST_HOST_PROGRAM_VERSION: &str = "0.58.0";

macro_rules! helper_methods {
    ($($method:ident = $name:literal since $since:expr),+ $(,)?) => {
        /// A request only the helper answers, beside the pty host's own.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum HelperMethod {
            $($method,)+
        }

        impl HelperMethod {
            /// Every method, in the order the original lists them.
            pub const ALL: &[Self] = &[$(Self::$method,)+];

            #[must_use]
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(Self::$method => $name,)+
                }
            }

            #[must_use]
            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(Self::$method),)+
                    _ => None,
                }
            }

            /// `HELPER_METHOD_SINCE`: the release the method first shipped in. A link joins whatever program is
            /// already running on the host, so a method newer than that program is never sent.
            #[must_use]
            pub const fn since(self) -> &'static str {
                match self {
                    $(Self::$method => $since,)+
                }
            }
        }
    };
}

helper_methods! {
    HostInfo = "hostInfo" since OLDEST_HOST_PROGRAM_VERSION,
    Rebind = "rebind" since OLDEST_HOST_PROGRAM_VERSION,
    Snapshot = "snapshot" since OLDEST_HOST_PROGRAM_VERSION,
    SuspendAll = "suspendAll" since OLDEST_HOST_PROGRAM_VERSION,
    WriteFiles = "writeFiles" since OLDEST_HOST_PROGRAM_VERSION,
    WriteFileRaw = "writeFileRaw" since OLDEST_HOST_PROGRAM_VERSION,
    JsonPatch = "jsonPatch" since OLDEST_HOST_PROGRAM_VERSION,
    WatchHooks = "watchHooks" since OLDEST_HOST_PROGRAM_VERSION,
    WatchFiles = "watchFiles" since OLDEST_HOST_PROGRAM_VERSION,
    UnwatchFiles = "unwatchFiles" since OLDEST_HOST_PROGRAM_VERSION,
    UnwatchHooks = "unwatchHooks" since OLDEST_HOST_PROGRAM_VERSION,
    RemoveFiles = "removeFiles" since OLDEST_HOST_PROGRAM_VERSION,
    RemoveEmptyDirectories = "removeEmptyDirectories" since OLDEST_HOST_PROGRAM_VERSION,
    RunCommand = "runCommand" since OLDEST_HOST_PROGRAM_VERSION,
    ReadFile = "readFile" since OLDEST_HOST_PROGRAM_VERSION,
    PathPresence = "pathPresence" since OLDEST_HOST_PROGRAM_VERSION,
    ListeningPorts = "listeningPorts" since OLDEST_HOST_PROGRAM_VERSION,
    ProgramInfo = "programInfo" since OLDEST_HOST_PROGRAM_VERSION,
    PruneVersions = "pruneVersions" since OLDEST_HOST_PROGRAM_VERSION,
    RetireIfIdle = "retireIfIdle" since "0.65.0",
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PortForwardState {
    /// Nothing listens on the host yet.
    Waiting,
    /// Reachable at 127.0.0.1 here.
    Forwarding,
    /// `ssh` could not forward it.
    Blocked,
}

/// Where one forwarded dev-server port stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortForwardStatus {
    pub port: u16,
    pub state: PortForwardState,
    /// For `blocked`, ssh's own words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What the process that holds the links needs to dial one SSH host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteHostConnection {
    /// The `ssh` program, by full path where the platform has more than one.
    pub ssh_path: String,
    /// Everything before the remote command: options, then the destination.
    pub args: Vec<String>,
    /// What runs on the host and speaks frames on its standard input and output.
    pub remote_command: String,
    /// This install, so the helper tells a reconnect from a stranger.
    pub install_id: String,
    /// How this computer names itself to the host's log.
    pub label: String,
}

/// A remote PTY main holds a handle for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteSessionRoute {
    pub session_id: String,
    pub pty_id: u64,
}

/// The operations on the links, as the single `remote` request of the pty host carries them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum RemoteHostRequest {
    /// Dial a host. One already dialing or connected keeps its link and redials now. `sessions` are the PTYs main
    /// already holds there, sent when the process holding the links restarted.
    AddHost {
        host_id: String,
        connection: RemoteHostConnection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sessions: Option<Vec<RemoteSessionRoute>>,
    },
    RemoveHost {
        host_id: String,
    },
    /// Take on sessions the host kept running while this app was closed.
    Adopt {
        host_id: String,
        sessions: Vec<RemoteSessionRoute>,
    },
    /// The dev-server ports that should reach this computer. The full set each time.
    SetForwards {
        host_id: String,
        ports: Vec<u16>,
    },
    ListForwards {
        host_id: String,
    },
    Helper {
        host_id: String,
        /// A [`HelperMethod`]'s name.
        method: String,
        params: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        raw: Option<Vec<u8>>,
        /// Replaces the link's default wait, for a request that runs longer than a file job.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        timeout_ms: Option<u64>,
    },
}

macro_rules! json_objects {
    ($($(#[$meta:meta])* $name:ident),+ $(,)?) => {
        $(
            $(#[$meta])*
            #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
            #[serde(transparent)]
            pub struct $name(pub JsonObject);

            impl $name {
                /// Its `type`, or an empty text.
                #[must_use]
                pub fn kind(&self) -> &str {
                    self.text("type").unwrap_or_default()
                }

                #[must_use]
                pub fn get(&self, key: &str) -> Option<&Value> {
                    self.0.get(key)
                }

                #[must_use]
                pub fn text(&self, key: &str) -> Option<&str> {
                    self.0.get(key)?.as_str()
                }

                /// A whole number of 0 or more, as every id on the wire is.
                #[must_use]
                pub fn count(&self, key: &str) -> Option<u64> {
                    count(self.0.get(key)?)
                }

                /// The texts of a list, without what is no text.
                #[must_use]
                pub fn texts(&self, key: &str) -> Vec<String> {
                    let items = self.0.get(key).and_then(Value::as_array);
                    items
                        .into_iter()
                        .flatten()
                        .filter_map(|item| item.as_str().map(str::to_owned))
                        .collect()
                }

                /// The same object with one member changed. A member it has keeps its place.
                #[must_use]
                pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
                    self.0.insert(key.to_owned(), value.into());
                    self
                }
            }

            impl From<$name> for Value {
                fn from(object: $name) -> Self {
                    Value::Object(object.0)
                }
            }
        )+
    };
}

json_objects! {
    /// `PtyHostCommand`: a call with no answer, by its `type`.
    PtyCommand,
    /// `PtyHostEvent`: what a pty host reports, by its `type`.
    PtyEvent,
    /// `ToPtyHostPortMessage` or `FromPtyHostPortMessage`: terminal traffic of one window, by its `type`. On the
    /// wire its `data` is not in it.
    PortMessage,
}

/// A whole number of 0 or more that JavaScript holds exactly, as a part's id and index are.
#[must_use]
pub fn count(value: &Value) -> Option<u64> {
    u64::try_from(Number::new(value.as_f64()?).as_i64()?).ok()
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkToHelperMessage {
    Command(PtyCommand),
    /// `method` is one of the pty host's or a [`HelperMethod`]'s name. A newer link may send another.
    Request {
        id: u64,
        method: String,
        params: Value,
    },
    Port(PortMessage),
}

impl LinkToHelperMessage {
    #[must_use]
    pub fn into_json(self) -> Value {
        match self {
            Self::Command(command) => json!({ "t": "command", "command": command.0 }),
            Self::Request { id, method, params } => request_json(id, &method, &params),
            Self::Port(message) => json!({ "t": "port", "message": message.0 }),
        }
    }

    /// `parseLinkMessage`: a message from the link, or `None` when it is not one.
    ///
    /// Every link counts its requests from 1. One with another kind of id is not taken.
    #[must_use]
    pub fn parse(json: Value) -> Option<Self> {
        let mut json = object(json)?;
        match json.get("t")?.as_str()? {
            "command" => {
                let command = object(json.swap_remove("command")?)?;
                command.get("type")?.as_str()?;
                Some(Self::Command(PtyCommand(command)))
            }
            "request" => Some(Self::Request {
                id: count(json.get("id")?)?,
                method: json.get("method")?.as_str()?.to_owned(),
                params: json.swap_remove("params").unwrap_or_default(),
            }),
            "port" => Some(Self::Port(PortMessage(object(
                json.swap_remove("message")?,
            )?))),
            _ => None,
        }
    }
}

/// A request's body, without taking its params.
#[must_use]
pub fn request_json(id: u64, method: &str, params: &Value) -> Value {
    json!({ "t": "request", "id": id, "method": method, "params": params })
}

/// How a request ended.
#[derive(Debug, Clone, PartialEq)]
pub enum ReplyOutcome {
    /// `None` when the method gives nothing.
    Result(Option<Value>),
    /// A text result, as UTF-8 in the raw body. Only to a link that joins parts.
    RawResult,
    Failed(RemoteError),
}

#[derive(Debug, Clone, PartialEq)]
pub enum HelperToLinkMessage {
    Event(PtyEvent),
    Reply {
        id: u64,
        outcome: ReplyOutcome,
    },
    Port(PortMessage),
    /// One piece of a message too large for a frame. Only to a link that joins parts.
    Part(PartHeader),
}

impl HelperToLinkMessage {
    #[must_use]
    pub fn into_json(self) -> Value {
        match self {
            Self::Event(event) => json!({ "t": "event", "event": event.0 }),
            Self::Reply { id, outcome } => match outcome {
                ReplyOutcome::Result(Some(result)) => {
                    json!({ "t": "reply", "id": id, "ok": true, "result": result })
                }
                ReplyOutcome::Result(None) => json!({ "t": "reply", "id": id, "ok": true }),
                ReplyOutcome::RawResult => {
                    json!({ "t": "reply", "id": id, "ok": true, "rawResult": true })
                }
                ReplyOutcome::Failed(error) => {
                    json!({ "t": "reply", "id": id, "ok": false, "error": error.to_wire() })
                }
            },
            Self::Port(message) => json!({ "t": "port", "message": message.0 }),
            Self::Part(header) => header.to_json(),
        }
    }

    /// `parseHelperMessage`: a message from the helper, or `None` when it is not one. A failure has to carry an
    /// error with a message.
    #[must_use]
    pub fn parse(json: Value) -> Option<Self> {
        let mut json = object(json)?;
        match json.get("t")?.as_str()? {
            "event" => {
                let event = object(json.swap_remove("event")?)?;
                event.get("type")?.as_str()?;
                Some(Self::Event(PtyEvent(event)))
            }
            "reply" => {
                let id = count(json.get("id")?)?;
                let outcome = if !json.get("ok")?.as_bool()? {
                    let error = json.get("error")?.as_object()?;
                    error.get("message")?.as_str()?;
                    ReplyOutcome::Failed(RemoteError::from_wire(error))
                } else if json.get("rawResult") == Some(&Value::Bool(true)) {
                    ReplyOutcome::RawResult
                } else {
                    ReplyOutcome::Result(json.swap_remove("result"))
                };
                Some(Self::Reply { id, outcome })
            }
            "port" => {
                let message = object(json.swap_remove("message")?)?;
                message.get("type")?.as_str()?;
                Some(Self::Port(PortMessage(message)))
            }
            "part" => Some(Self::Part(PartHeader {
                split_id: count(json.get("splitId")?)?,
                index: count(json.get("index")?)?,
                last: json.get("last")?.as_bool()?,
            })),
            _ => None,
        }
    }
}

fn object(value: Value) -> Option<JsonObject> {
    match value {
        Value::Object(members) => Some(members),
        _ => None,
    }
}

/// `splitPortMessage`: move a port message's text into the raw part.
#[must_use]
pub fn split_port_message(mut message: PortMessage) -> (PortMessage, Option<Vec<u8>>) {
    let raw = message.0.shift_remove("data").map(|data| match data {
        Value::String(text) => text.into_bytes(),
        _ => Vec::new(),
    });
    (message, raw)
}

/// `joinPortMessage`: the reverse of [`split_port_message`].
#[must_use]
pub fn join_port_message(body: PortMessage, raw: &[u8]) -> PortMessage {
    if matches!(body.kind(), "write" | "data" | "scrollback") {
        body.with("data", String::from_utf8_lossy(raw).into_owned())
    } else {
        body
    }
}

#[cfg(test)]
mod port_data {
    use super::*;

    /// Only text travels as the bytes beside a message, and nothing else is left inside it.
    #[test]
    fn data_that_is_no_text_is_taken_out_and_sends_no_bytes() {
        let message: PortMessage =
            serde_json::from_value(serde_json::json!({ "type": "data", "data": 7 })).unwrap();
        let (left, raw) = split_port_message(message);
        assert!(left.get("data").is_none());
        assert_eq!(raw, Some(Vec::new()));
    }
}
