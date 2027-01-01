//! The way to a host while there is none: every question fails.

use indexmap::IndexMap;
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::files::host_files::HostFiles;
use kangentic_remote_hosts::files::host_transfer::HostCommandAccess;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileWrite, HostWriteResult, JsonPatchRequest,
    JsonPatchResult, PathPresence, ReadFileResult, RemoveFilesResult,
};

use super::no_hosting;

pub struct NoHost;

fn not_connected<T: Send + 'static>() -> Later<Result<T>> {
    Box::pin(std::future::ready(Err(no_hosting())))
}

impl HostCommandAccess for NoHost {
    fn run_command(&self, _: HostCommandRequest) -> Later<Result<HostCommandResult>> {
        not_connected()
    }
}

impl HostFiles for NoHost {
    fn read_file(&self, _host_path: &str) -> Later<Result<ReadFileResult>> {
        not_connected()
    }

    fn json_patch(&self, _: &JsonPatchRequest) -> Later<Result<JsonPatchResult>> {
        not_connected()
    }

    fn write_files(&self, _: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        not_connected()
    }

    fn remove_files_as(
        &self,
        _paths: Vec<String>,
        _expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        not_connected()
    }

    fn presence_of(&self, _paths: Vec<String>) -> Later<Result<Vec<PathPresence>>> {
        not_connected()
    }
}

#[cfg(test)]
mod tests {
    use kangentic_shared_types::Number;

    use super::*;

    /// An empty answer would say that a file is not there, and then it would be written anew.
    #[tokio::test]
    async fn a_host_that_nobody_reaches_never_says_that_a_file_is_missing() {
        let path = || "/home/dev/.agent.json".to_owned();
        let command = HostCommandRequest {
            file: "git".to_owned(),
            args: Vec::new(),
            cwd: None,
            env: None,
            stdin: None,
            stdin_close_after_reply_id: None,
            timeout_ms: Number::from(1000_u32),
        };
        let patch = JsonPatchRequest {
            path: path(),
            ops: Vec::new(),
            lock_directory: None,
        };
        let failures = [
            NoHost.read_file(&path()).await.err(),
            NoHost.presence_of(vec![path()]).await.err(),
            NoHost.json_patch(&patch).await.err(),
            NoHost.write_files(Vec::new()).await.err(),
            NoHost.remove_files_as(vec![path()], None).await.err(),
            NoHost.run_command(command).await.err(),
        ];
        for failure in failures {
            assert_eq!(failure, Some(no_hosting()));
        }
    }
}
