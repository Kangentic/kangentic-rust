//! The way to a host while there is none: every question fails.

use indexmap::IndexMap;
use kangentic_remote_hosts::error::Result;
use kangentic_remote_hosts::host_files::HostFiles;
use kangentic_remote_hosts::host_transfer::HostCommandAccess;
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
