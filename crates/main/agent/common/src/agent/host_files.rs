//! The files and programs of a remote host, as `src/main/remote/protocol/messages.ts` names them. The crate
//! that talks to the host does the work.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use futures_util::future::BoxFuture;
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::process::NodeError;

/// `JsonPatchOp`. A place in a JSON file is the list of keys that leads to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "camelCase")]
pub enum JsonPatchOp {
    Set {
        at: Vec<String>,
        value: Value,
    },
    SetDefault {
        at: Vec<String>,
        value: Value,
    },
    AddToArray {
        at: Vec<String>,
        value: Value,
    },
    CopyIfAbsent {
        from: Vec<String>,
        at: Vec<String>,
        fallback: Value,
    },
}

/// `JsonPatchRequest`
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonPatchRequest {
    pub path: String,
    pub ops: Vec<JsonPatchOp>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lock_directory: Option<String>,
}

/// `JsonPatchResult`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsonPatchResult {
    pub applied: bool,
    pub changed: bool,
    /// Why it was not applied: `locked`, `not-an-object`, `unreadable` or `bad-patch`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `HostFileWrite`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostFileWrite {
    pub path: String,
    pub content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    /// What has to be there for the write to happen. `Some(None)` is no file at all.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub expect: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keep_existing_mode: Option<bool>,
}

fn present<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(deserializer).map(Some)
}

/// How many files a change reached, and which it left alone because they were not as expected.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HostFilesChanged {
    /// `written` or `removed`
    pub count: usize,
    pub conflicts: Option<Vec<String>>,
}

/// What [`SshPlaceFiles::read_file`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostFileContent {
    pub exists: bool,
    /// Missing for a file that is there and could not be read.
    pub content: Option<String>,
}

/// Whether a path is there. Only the host can say that one is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PathPresence {
    Present,
    Absent,
}

/// `HostCommandRequest`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCommandRequest {
    pub file: String,
    pub args: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub env: Option<IndexMap<String, String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stdin_close_after_reply_id: Option<i64>,
    pub timeout_ms: u64,
}

/// `HostCommandResult`
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostCommandResult {
    pub code: Option<i64>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Why the program did not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// An answer from the host.
pub type HostAnswer<'a, T> = BoxFuture<'a, Result<T, NodeError>>;

/// `SshPlaceFiles`
pub trait SshPlaceFiles: Send + Sync {
    fn read_file<'a>(&'a self, host_path: &'a str) -> HostAnswer<'a, HostFileContent>;
    fn json_patch(&self, request: JsonPatchRequest) -> HostAnswer<'_, JsonPatchResult>;
    fn write_files(&self, files: Vec<HostFileWrite>) -> HostAnswer<'_, HostFilesChanged>;
    /// `expect` is the text a file has to have to be removed, by path.
    fn remove_files(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> HostAnswer<'_, HostFilesChanged>;
    fn path_presence(&self, paths: Vec<String>) -> HostAnswer<'_, Vec<PathPresence>>;
    fn run_command(&self, request: HostCommandRequest) -> HostAnswer<'_, HostCommandResult>;
    /// `isHostCommandNotStarted(error)`: whether the program was not there to start.
    fn is_command_not_started(&self, error: &str) -> bool;
}

/// The way to a host's files that a place carries. Two are the same when they are one connection.
#[derive(Clone)]
pub struct PlaceFiles(pub Arc<dyn SshPlaceFiles>);

impl Deref for PlaceFiles {
    type Target = dyn SshPlaceFiles;

    fn deref(&self) -> &Self::Target {
        &*self.0
    }
}

impl PartialEq for PlaceFiles {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl fmt::Debug for PlaceFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("PlaceFiles")
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// Without `expect` a host file is written whatever is there. With `null` only where there is none.
    #[test]
    fn tells_no_condition_from_the_condition_that_there_is_no_file() {
        for (expect, read) in [
            (None, None),
            (Some(json!(null)), Some(None)),
            (Some(json!("old")), Some(Some("old".to_owned()))),
        ] {
            let mut write = json!({ "path": "/a", "content": "new" });
            if let Some(expect) = expect {
                write["expect"] = expect;
            }
            let parsed: HostFileWrite = serde_json::from_value(write.clone()).unwrap();
            assert_eq!(parsed.expect, read);
            assert_eq!(serde_json::to_value(parsed).unwrap(), write);
        }
    }
}
