//! The files and programs of one host, for the code that sets an agent up there. And the one place where the
//! types `kangentic-agent-common` has for them meet those of the link.

use std::sync::Arc;

use futures_util::FutureExt;
use indexmap::IndexMap;
use kangentic_agent_common::agent::host_files as place;
use kangentic_agent_common::process::NodeError;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostFileWrite, HostWriteResult, JsonPatchOp, JsonPatchRefusal,
    JsonPatchRequest, JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
    is_host_command_not_started,
};
use kangentic_shared_types::Number;

use crate::error::{HostError, Result};
use crate::files::host_transfer::{HostCommandAccess, ServiceAccess};

/// `SshPlaceFiles`, with whole errors: who sees one asks whether it was a refusal.
pub trait HostFiles: HostCommandAccess {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult>>;
    fn json_patch(&self, request: &JsonPatchRequest) -> Later<Result<JsonPatchResult>>;
    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>>;
    /// `expect` is the text a file has to have to be removed, by path.
    fn remove_files_as(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>>;
    fn presence_of(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>>;
}

/// The files of the host with this id.
pub type HostFilesOf = Arc<dyn Fn(&str) -> Arc<dyn HostFiles> + Send + Sync>;

impl HostFiles for ServiceAccess {
    fn read_file(&self, host_path: &str) -> Later<Result<ReadFileResult>> {
        self.service.read_file(&self.host_id, host_path, None)
    }

    fn json_patch(&self, request: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        self.service.json_patch(&self.host_id, request)
    }

    fn write_files(&self, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        self.service.write_files(&self.host_id, files, None)
    }

    fn remove_files_as(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        self.service.remove_files(&self.host_id, paths, expect)
    }

    fn presence_of(&self, paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        self.service.path_presence(&self.host_id, paths)
    }
}

/// [`HostFiles`] as a CLI's place carries them. An error keeps its message and its code only.
pub struct FilesOfPlace(pub Arc<dyn HostFiles>);

impl FilesOfPlace {
    #[must_use]
    pub fn of(files: Arc<dyn HostFiles>) -> place::PlaceFiles {
        place::PlaceFiles(Arc::new(Self(files)))
    }
}

fn node_error(error: &HostError) -> NodeError {
    NodeError {
        message: error.message().to_owned(),
        code: error.code().map(str::to_owned),
    }
}

fn answer<T: 'static, U>(
    asked: Later<Result<T>>,
    into: impl FnOnce(T) -> U + Send + 'static,
) -> place::HostAnswer<'static, U> {
    async move { asked.await.map(into).map_err(|error| node_error(&error)) }.boxed()
}

fn changed(count: u64, conflicts: Option<Vec<String>>) -> place::HostFilesChanged {
    place::HostFilesChanged {
        count: usize::try_from(count).unwrap_or(usize::MAX),
        conflicts,
    }
}

fn link_operation(operation: place::JsonPatchOp) -> JsonPatchOp {
    match operation {
        place::JsonPatchOp::Set { at, value } => JsonPatchOp::Set { at, value },
        place::JsonPatchOp::SetDefault { at, value } => JsonPatchOp::SetDefault { at, value },
        place::JsonPatchOp::AddToArray { at, value } => JsonPatchOp::AddToArray { at, value },
        place::JsonPatchOp::CopyIfAbsent { from, at, fallback } => {
            JsonPatchOp::CopyIfAbsent { from, at, fallback }
        }
    }
}

const fn refusal_text(reason: JsonPatchRefusal) -> &'static str {
    match reason {
        JsonPatchRefusal::Locked => "locked",
        JsonPatchRefusal::NotAnObject => "not-an-object",
        JsonPatchRefusal::Unreadable => "unreadable",
        JsonPatchRefusal::BadPatch => "bad-patch",
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "JavaScript has these numbers as doubles too, and a time or an id is far below 2^53"
)]
fn link_command(request: place::HostCommandRequest) -> HostCommandRequest {
    HostCommandRequest {
        file: request.file,
        args: request.args,
        cwd: request.cwd,
        env: request.env,
        stdin: request.stdin,
        stdin_close_after_reply_id: request
            .stdin_close_after_reply_id
            .map(|id| Number::new(id as f64)),
        timeout_ms: Number::new(request.timeout_ms as f64),
    }
}

impl place::SshPlaceFiles for FilesOfPlace {
    fn read_file<'a>(
        &'a self,
        host_path: &'a str,
    ) -> place::HostAnswer<'a, place::HostFileContent> {
        answer(self.0.read_file(host_path), |read| place::HostFileContent {
            exists: read.exists,
            content: read.content,
        })
    }

    fn json_patch(
        &self,
        request: place::JsonPatchRequest,
    ) -> place::HostAnswer<'_, place::JsonPatchResult> {
        let request = JsonPatchRequest {
            path: request.path,
            ops: request.ops.into_iter().map(link_operation).collect(),
            lock_directory: request.lock_directory,
        };
        answer(self.0.json_patch(&request), |result| {
            place::JsonPatchResult {
                applied: result.applied,
                changed: result.changed,
                reason: result.reason.map(|reason| refusal_text(reason).to_owned()),
            }
        })
    }

    fn write_files(
        &self,
        files: Vec<place::HostFileWrite>,
    ) -> place::HostAnswer<'_, place::HostFilesChanged> {
        let link_write = |file: place::HostFileWrite| HostFileWrite {
            path: file.path,
            content: file.content,
            mode: file.mode,
            expect: file.expect,
            keep_existing_mode: file.keep_existing_mode,
        };
        let files = files.into_iter().map(link_write).collect();
        answer(self.0.write_files(files), |result| {
            changed(result.written, result.conflicts)
        })
    }

    fn remove_files(
        &self,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> place::HostAnswer<'_, place::HostFilesChanged> {
        answer(self.0.remove_files_as(paths, expect), |result| {
            changed(result.removed, result.conflicts)
        })
    }

    fn path_presence(&self, paths: Vec<String>) -> place::HostAnswer<'_, Vec<place::PathPresence>> {
        let of_place = |presence| match presence {
            PathPresence::Present => place::PathPresence::Present,
            PathPresence::Absent => place::PathPresence::Absent,
        };
        answer(self.0.presence_of(paths), move |found| {
            found.into_iter().map(of_place).collect()
        })
    }

    fn run_command(
        &self,
        request: place::HostCommandRequest,
    ) -> place::HostAnswer<'_, place::HostCommandResult> {
        answer(self.0.run_command(link_command(request)), |result| {
            place::HostCommandResult {
                code: result.code,
                stdout: result.stdout,
                stderr: result.stderr,
                timed_out: result.timed_out,
                error: result.error,
            }
        })
    }

    fn is_command_not_started(&self, error: &str) -> bool {
        is_host_command_not_started(error)
    }
}

#[cfg(test)]
mod tests {
    use kangentic_agent_common::agent::host_files::SshPlaceFiles;

    use super::*;

    /// A host that refuses every edit for one reason, or cannot be reached.
    struct Refuses(Option<JsonPatchRefusal>);

    fn lost<T: Send + 'static>() -> Later<Result<T>> {
        let mut error = HostError::new("Lab is not connected.");
        error.error.code = Some("HOST_UNREACHABLE".to_owned());
        Box::pin(std::future::ready(Err(error)))
    }

    impl HostCommandAccess for Refuses {
        fn run_command(
            &self,
            _: HostCommandRequest,
        ) -> Later<Result<kangentic_remote_link::protocol::messages::HostCommandResult>> {
            lost()
        }
    }

    impl HostFiles for Refuses {
        fn read_file(&self, _: &str) -> Later<Result<ReadFileResult>> {
            lost()
        }

        fn json_patch(&self, _: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
            let result = JsonPatchResult {
                applied: false,
                changed: false,
                reason: self.0,
            };
            Box::pin(std::future::ready(Ok(result)))
        }

        fn write_files(&self, _: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
            lost()
        }

        fn remove_files_as(
            &self,
            _: Vec<String>,
            _: Option<IndexMap<String, String>>,
        ) -> Later<Result<RemoveFilesResult>> {
            lost()
        }

        fn presence_of(&self, _: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
            lost()
        }
    }

    /// A CLI is told why the host left its settings alone, in the words of the link's messages.
    #[tokio::test]
    async fn a_refused_edit_says_why() {
        for (reason, words) in [
            (JsonPatchRefusal::Locked, "locked"),
            (JsonPatchRefusal::NotAnObject, "not-an-object"),
            (JsonPatchRefusal::Unreadable, "unreadable"),
            (JsonPatchRefusal::BadPatch, "bad-patch"),
        ] {
            let place = FilesOfPlace(Arc::new(Refuses(Some(reason))));
            let request = place::JsonPatchRequest {
                path: "/home/dev/.claude.json".to_owned(),
                ops: Vec::new(),
                lock_directory: None,
            };
            let answer = place.json_patch(request).await.unwrap();
            assert!(!answer.applied);
            assert_eq!(answer.reason.as_deref(), Some(words));
        }
    }

    /// A host that cannot be asked is an error with its code, never an answer that a file is not there.
    #[tokio::test]
    async fn a_host_that_cannot_be_asked_is_no_missing_file() {
        let place = FilesOfPlace(Arc::new(Refuses(None)));
        let error = place
            .path_presence(vec!["/home/dev/a".to_owned()])
            .await
            .unwrap_err();
        assert_eq!(error.message, "Lab is not connected.");
        assert_eq!(error.code.as_deref(), Some("HOST_UNREACHABLE"));
        let read = place.read_file("/home/dev/a").await;
        assert!(read.is_err());
    }
}
