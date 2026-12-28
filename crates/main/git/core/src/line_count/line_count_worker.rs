//! `line-count-worker.ts`: counts lines where a big batch holds nothing else up.
//!
//! What it is told and what it answers are messages, so it does not care whether they cross a thread or a
//! process.

use std::error::Error;
use std::ops::ControlFlow;
use std::sync::Arc;

use kangentic_agent_common::files::Files;
use kangentic_shared_content::error_reporting::handled_error_copy::{
    error_code_of, error_name_of, syscall_of, unnamed_errno_of,
};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::git_worktree_report::facts_of;
use crate::line_count::count_lines::{FirstOfEachFailure, count_lines_in_files};

/// `IncomingMessage`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LineCountRequest {
    /// Count these files.
    Count {
        /// What the answer is to carry.
        id: u64,
        /// The files, as whole paths.
        paths: Vec<String>,
    },
    /// Stop.
    Shutdown,
}

/// `LineCountEntry`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineCountEntry {
    /// The lines of a file.
    pub insertions: u64,
    /// It holds no text.
    pub binary: bool,
}

/// What the worker says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LineCountReply {
    /// The counts of a request, in the order of its paths.
    Result {
        /// The request.
        id: u64,
        /// The counts.
        entries: Vec<LineCountEntry>,
    },
    /// A request that failed as a whole. The worker here has no such failure, and the client understands it.
    Error {
        /// The request.
        id: u64,
        /// Why.
        message: String,
    },
    /// A file it could not count.
    HandledError(LineCountHandledError),
}

/// `LineCountHandledError`: what a report may say of the failure. A field that is not of its type is left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LineCountHandledError {
    /// The class of the error.
    #[serde(
        deserialize_with = "when_it_fits",
        skip_serializing_if = "Option::is_none"
    )]
    pub error_name: Option<String>,
    /// Its code, such as `EMFILE`.
    #[serde(
        deserialize_with = "when_it_fits",
        skip_serializing_if = "Option::is_none"
    )]
    pub error_code: Option<String>,
    /// Its number, when no code names it.
    #[serde(
        deserialize_with = "when_it_fits",
        skip_serializing_if = "Option::is_none"
    )]
    pub errno: Option<i64>,
    /// The call that failed.
    #[serde(
        deserialize_with = "when_it_fits",
        skip_serializing_if = "Option::is_none"
    )]
    pub syscall: Option<String>,
}

fn when_it_fits<'de, T: DeserializeOwned, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

impl LineCountHandledError {
    fn of(error: &(dyn Error + 'static)) -> Self {
        let error = facts_of(error).error;
        Self {
            error_name: Some(error_name_of(&error).to_owned()),
            error_code: error_code_of(&error).map(str::to_owned),
            errno: unnamed_errno_of(&error),
            syscall: syscall_of(&error).map(str::to_owned),
        }
    }
}

/// `parentPort.postMessage`
pub type PostReply = Arc<dyn Fn(LineCountReply) + Send + Sync>;

/// The worker's own side. A clone is the same worker.
#[derive(Clone)]
pub struct LineCountWorker {
    files: Arc<dyn Files>,
    post: PostReply,
    /// It lives as long as the worker, so a full table of open files is one message.
    told: Arc<FirstOfEachFailure>,
}

impl LineCountWorker {
    /// A worker that answers through `post`.
    #[must_use]
    pub fn new(files: Arc<dyn Files>, post: PostReply) -> Self {
        Self {
            files,
            post,
            told: Arc::default(),
        }
    }

    /// `parentPort.on('message')`. Requests are counted at the same time, each on a task of its own. Breaks
    /// when the worker is to stop, which its owner does.
    pub fn receive(&self, request: LineCountRequest) -> ControlFlow<()> {
        match request {
            LineCountRequest::Shutdown => ControlFlow::Break(()),
            LineCountRequest::Count { id, paths } => {
                let worker = self.clone();
                tokio::spawn(async move { worker.count(id, &paths).await });
                ControlFlow::Continue(())
            }
        }
    }

    async fn count(&self, id: u64, paths: &[String]) {
        let counts = count_lines_in_files(&self.files, paths, |error| {
            if self.told.is_first(error) {
                (self.post)(LineCountReply::HandledError(LineCountHandledError::of(
                    error,
                )));
            }
        })
        .await;
        let entries = counts
            .iter()
            .map(|count| LineCountEntry {
                insertions: count.insertions,
                binary: count.binary,
            })
            .collect();
        (self.post)(LineCountReply::Result { id, entries });
    }
}

/// The cases of `tests/unit/line-count-worker.test.ts`. How many files are open at once is in
/// `count_lines.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::ScriptedFiles;
    use serde_json::{Value, json};
    use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

    fn worker(files: ScriptedFiles) -> (LineCountWorker, UnboundedReceiver<Value>) {
        let (sender, replies) = unbounded_channel();
        let post = move |reply| sender.send(serde_json::to_value(reply).unwrap()).unwrap();
        (
            LineCountWorker::new(Arc::new(files), Arc::new(post)),
            replies,
        )
    }

    fn count(id: u64, paths: &[&str]) -> LineCountRequest {
        serde_json::from_value(json!({ "type": "count", "id": id, "paths": paths })).unwrap()
    }

    fn empty(id: u64) -> Value {
        json!({ "type": "result", "id": id, "entries": [{ "insertions": 0, "binary": false }] })
    }

    #[tokio::test]
    async fn answers_in_the_order_of_the_request() {
        let folder = tempfile::tempdir().unwrap();
        let paths: Vec<String> = (1..=6)
            .map(|lines| {
                let path = folder.path().join(format!("{lines}.txt"));
                std::fs::write(&path, "x\n".repeat(lines)).unwrap();
                path.to_str().unwrap().to_owned()
            })
            .collect();
        let (sender, mut replies) = unbounded_channel();
        let post: PostReply = Arc::new(move |reply| sender.send(reply).unwrap());
        let worker =
            LineCountWorker::new(Arc::new(kangentic_agent_common::files::SystemFiles), post);
        assert!(
            worker
                .receive(LineCountRequest::Count { id: 6, paths })
                .is_continue()
        );
        let entries = (1..=6).map(|insertions| LineCountEntry {
            insertions,
            binary: false,
        });
        let expected = LineCountReply::Result {
            id: 6,
            entries: entries.collect(),
        };
        assert_eq!(replies.recv().await.unwrap(), expected);
        assert!(worker.receive(LineCountRequest::Shutdown).is_break());
    }

    #[tokio::test]
    async fn tells_of_each_failure_once() {
        let files = ScriptedFiles::holding(12, b"")
            .failing("held.txt", ScriptedFiles::busy())
            .failing("locked.txt", ScriptedFiles::denied());
        let (worker, mut replies) = worker(files);
        let _ = worker.receive(count(2, &["held.txt"]));
        let relayed = json!({ "type": "handledError", "errorName": "Error", "errorCode": "EBUSY", "syscall": "open" });
        assert_eq!(replies.recv().await.unwrap(), relayed);
        assert_eq!(replies.recv().await.unwrap(), empty(2));
        // The next request finds the same, which was told.
        let _ = worker.receive(count(3, &["held.txt"]));
        assert_eq!(replies.recv().await.unwrap(), empty(3));
        let _ = worker.receive(count(4, &["locked.txt"]));
        assert_eq!(replies.recv().await.unwrap()["errorCode"], "EPERM");
        assert_eq!(replies.recv().await.unwrap(), empty(4));
    }

    #[tokio::test]
    async fn says_nothing_of_a_lost_file() {
        let (worker, mut replies) =
            worker(ScriptedFiles::holding(12, b"").failing("gone.txt", ScriptedFiles::gone()));
        let _ = worker.receive(count(5, &["gone.txt"]));
        assert_eq!(replies.recv().await.unwrap(), empty(5));
    }

    /// A failure with no code and no call is its class alone, with no empty keys.
    #[test]
    fn leaves_out_what_an_error_does_not_have() {
        let reply = LineCountReply::HandledError(LineCountHandledError::of(
            &crate::error::PlainError::new("x"),
        ));
        let expected = json!({ "type": "handledError", "errorName": "Error" });
        assert_eq!(serde_json::to_value(reply).unwrap(), expected);
    }
}
