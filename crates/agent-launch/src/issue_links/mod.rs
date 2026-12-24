//! Linking a task to an issue: from what the user pasted to a link with its title.

mod refresh;
mod resolve;

use std::fmt::Display;
use std::future::Future;

use kangentic_shared_domain::issue_links::{IssueLinkServers, ParsedIssueLink};
use kangentic_shared_types::{ExternalSource, IssueTracker};

pub use refresh::{ISSUE_TITLE_REFRESH_LIMIT, IssueLinkTitles, IssueTitleRefresher};
pub use resolve::{
    ISSUE_LINK_TITLE_MAX_LENGTH, canonical_issue_links, issue_link_refusal_message, issue_link_removals,
    look_up_issue, resolve_issue_link,
};

/// What a tracker says about an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueLookup {
    Found {
        title: String,
    },
    NotFound,
    /// The tracker cannot be asked.
    Unavailable,
}

/// Where a repository is, as its remote names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueRemote {
    Github {
        host: String,
        owner: String,
        repo: String,
    },
    AzureDevops {
        organization: String,
        project: String,
    },
}

/// What failed, for the error report. The report never holds the link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueLinkStage {
    /// `servers_warm`
    ServersWarm,
    /// `lookup`
    Lookup(IssueTracker),
}

/// The boards, the sign-ins and the git remotes an issue link needs.
pub trait IssueLinkHost: Sync {
    type Failure: Display + Send;

    /// `connectedGitLabSites()`
    fn connected_gitlab_sites(&self) -> Vec<String>;

    /// `warmGitLabCredentialCache()`
    fn warm_gitlab_sign_ins(&self) -> impl Future<Output = Result<(), Self::Failure>> + Send;

    /// The project's first remote: `readRemoteUrls`, `parseGitHubRemote`, then `parseAzureRemote`.
    fn primary_remote(&self, project_path: &str) -> impl Future<Output = Option<IssueRemote>> + Send;

    /// Asks the board of this source about an issue. `None` when it cannot look one up.
    fn get_issue(
        &self,
        source: ExternalSource,
        link: &ParsedIssueLink,
    ) -> impl Future<Output = Option<Result<IssueLookup, Self::Failure>>> + Send;

    /// Reports a failure as `issue_link`.
    fn report(&self, stage: IssueLinkStage, failure: Self::Failure);
}

/// The user's own servers, as far as the sign-ins are read.
pub fn issue_link_servers(host: &impl IssueLinkHost) -> IssueLinkServers {
    IssueLinkServers {
        gitlab: host.connected_gitlab_sites(),
    }
}

/// The user's own servers, once the sign-ins are read.
pub async fn ready_issue_link_servers(host: &impl IssueLinkHost) -> IssueLinkServers {
    if let Err(failure) = host.warm_gitlab_sign_ins().await {
        host.report(IssueLinkStage::ServersWarm, failure);
    }
    issue_link_servers(host)
}
