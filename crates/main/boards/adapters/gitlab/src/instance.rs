//! Finds the GitLab a link is on: `instance.ts`.

use kangentic_boards_shared::error::BoardError;

use super::accounts::GitLabAccounts;
use super::source::is_gitlab_com;
use crate::site_accounts::Probe;

/// `GitLabProbeResult`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Instance {
    /// A GitLab, at this address.
    GitLab(String),
    Other,
    /// Nobody answered, with the reason.
    Unreachable(String),
}

/// `probeGitLabServer`: a GitLab can be in a folder of its server, so every start of the path is tried. The
/// last part of it is never one, because it names the project or group.
pub(super) async fn find(
    accounts: &GitLabAccounts,
    origin: &str,
    path: &str,
) -> Result<Instance, BoardError> {
    if is_gitlab_com(origin) {
        return Ok(Instance::GitLab(origin.to_owned()));
    }
    let folders = path.match_indices('/').map(|(end, _)| &path[..end]);
    let mut has_answered = false;
    for folder in std::iter::once("").chain(folders) {
        let base = if folder.is_empty() {
            origin.to_owned()
        } else {
            format!("{origin}/{folder}")
        };
        match accounts.probe(&base).await? {
            Probe::Served => return Ok(Instance::GitLab(base)),
            Probe::Other => has_answered = true,
            Probe::Unreachable(reason) if !has_answered => {
                return Ok(Instance::Unreachable(reason));
            }
            Probe::Unreachable(_) => break,
        }
    }
    Ok(Instance::Other)
}

/// `probeGitLabBase`: whether there is a GitLab at exactly this address.
pub(super) async fn check(accounts: &GitLabAccounts, base: &str) -> Result<Instance, BoardError> {
    if is_gitlab_com(base) {
        return Ok(Instance::GitLab(base.to_owned()));
    }
    Ok(match accounts.probe(base).await? {
        Probe::Served => Instance::GitLab(base.to_owned()),
        Probe::Other => Instance::Other,
        Probe::Unreachable(reason) => Instance::Unreachable(reason),
    })
}
