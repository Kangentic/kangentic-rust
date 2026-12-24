//! `src/main/remote/remote-board-config.ts`: the team's `kangentic.json` of a project on a host.

use kangentic_i18n::{Message, Text, msg, text};
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{HostFileWrite, HostWriteResult, ReadFileResult};
use std::time::Duration;

use crate::error::{HostError, Result};
use crate::remote_host_service::RemoteHostService;

pub const HOST_TEAM_FILE_MAX_BYTES: usize = 1_000_000;
pub const HOST_TEAM_POLL: Duration = Duration::from_secs(2);
pub const HOST_TEAM_TOO_LARGE_POLL: Duration = Duration::from_secs(30);
pub const HOST_TEAM_RESEND_MAX: Duration = Duration::from_secs(60);

pub const HOST_TEAM_UNREACHABLE_REASON: Message = msg!("The host is not connected.");
pub const HOST_TEAM_TOO_LARGE_REASON: Message =
    msg!("kangentic.json is 1 MB or larger, more than Kangentic reads from a host.");
pub const HOST_TEAM_PENDING_REASON: Message = msg!("kangentic.json has not been read from the host yet.");
pub const HOST_TEAM_WRITE_FAILED_REASON: Message =
    msg!("Writing kangentic.json to the host failed. The log has the details.");
pub const LOG_HAS_DETAILS_REASON: Message = msg!("The log has the details.");

#[must_use]
pub fn team_not_applied_warning(reason: &str) -> Text {
    text!(
        "kangentic.json could not be applied, so the board loaded from the local database. {reason}",
        reason = reason
    )
}

/// The files of a host, as far as the team file needs them.
pub trait RemoteTeamFileHost: Send + Sync {
    fn read_file(&self, host_id: &str, path: &str, max_bytes: usize) -> Later<Result<ReadFileResult>>;
    fn write_files(&self, host_id: &str, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>>;
}

impl RemoteTeamFileHost for RemoteHostService {
    fn read_file(&self, host_id: &str, path: &str, max_bytes: usize) -> Later<Result<ReadFileResult>> {
        self.read_file(host_id, path, Some(max_bytes as f64))
    }

    fn write_files(&self, host_id: &str, files: Vec<HostFileWrite>) -> Later<Result<HostWriteResult>> {
        self.write_files(host_id, files, None)
    }
}

/// The team file as the host has it. Only the host can say that it is missing.
#[derive(Debug, Clone, PartialEq)]
pub enum HostTeamSnapshot {
    Missing,
    Present(String),
    TooLarge,
    Unreachable(Option<HostError>),
}

/// A host reads up to a limit, so text that reaches the limit may lack its end.
#[must_use]
pub fn host_read_may_be_cut(content: Option<&str>) -> bool {
    content.is_none_or(|content| content.len() >= HOST_TEAM_FILE_MAX_BYTES)
}

#[must_use]
pub fn classify_host_team_read(read: ReadFileResult) -> HostTeamSnapshot {
    match read.content {
        _ if !read.exists => HostTeamSnapshot::Missing,
        Some(content) if !host_read_may_be_cut(Some(&content)) => HostTeamSnapshot::Present(content),
        _ => HostTeamSnapshot::TooLarge,
    }
}

/// `team_file` is the file's name, `TEAM_FILE`.
#[must_use]
pub fn host_team_file_path(remote_path: &str, team_file: &str) -> String {
    format!("{}/{team_file}", remote_path.trim_end_matches('/'))
}

/// `None` for the host is an app that has none set up.
pub async fn read_host_team_file(
    host: Option<&dyn RemoteTeamFileHost>,
    host_id: &str,
    host_path: &str,
) -> HostTeamSnapshot {
    let Some(host) = host else {
        return HostTeamSnapshot::Unreachable(None);
    };
    match host.read_file(host_id, host_path, HOST_TEAM_FILE_MAX_BYTES).await {
        Ok(read) => classify_host_team_read(read),
        Err(error) => HostTeamSnapshot::Unreachable(Some(error)),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum HostTeamWriteResult {
    Written,
    /// The host's file is not the one it was expected to be, and was left alone.
    Conflict,
    Error(Option<HostError>),
}

/// Writes the file when the host's still holds `expected_host_text`, where `None` is no file.
pub async fn write_host_team_file(
    host: Option<&dyn RemoteTeamFileHost>,
    host_id: &str,
    host_path: &str,
    content: &str,
    expected_host_text: Option<&str>,
) -> HostTeamWriteResult {
    let Some(host) = host else {
        return HostTeamWriteResult::Error(None);
    };
    let write = HostFileWrite {
        path: host_path.to_owned(),
        content: content.to_owned(),
        mode: None,
        expect: Some(expected_host_text.map(str::to_owned)),
        keep_existing_mode: expected_host_text.map(|_| true),
    };
    match host.write_files(host_id, vec![write]).await {
        Ok(result) if result.conflicts.iter().flatten().any(|path| path == host_path) => {
            HostTeamWriteResult::Conflict
        }
        Ok(_) => HostTeamWriteResult::Written,
        Err(error) => HostTeamWriteResult::Error(Some(error)),
    }
}

#[cfg(test)]
mod tests;
