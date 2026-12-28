use kangentic_boards_shared::shared::adapter::IssueLookupResult;
use kangentic_shared_content::artifacts::platforms::parse_artifact_url;
use kangentic_shared_domain::issue_links::{
    GithubRemote, IssueLinkServers, IssueReference, IssueReferenceRefusal, ParsedIssueLink,
    azure_work_item_from_remote, github_issue_from_remote, is_same_pull_request,
    parse_issue_or_pull_request_link, parse_issue_reference, to_task_issue_link,
};
use kangentic_shared_types::{
    ExternalSource, Is, IssueLinkRefusal, IssueTracker, ResolveIssueLinkResult, TaskIssueLink,
};
use serde_json::Value;

use super::{IssueLinkHost, IssueLinkStage, IssueRemote, ready_issue_link_servers};
use crate::js;

/// The board that reads each tracker's issues.
const fn board_of(tracker: IssueTracker) -> ExternalSource {
    match tracker {
        IssueTracker::Github => ExternalSource::GithubIssues,
        IssueTracker::Azuredevops => ExternalSource::AzureDevops,
        IssueTracker::Jira => ExternalSource::Jira,
        IssueTracker::Linear => ExternalSource::Linear,
        IssueTracker::Gitlab => ExternalSource::Gitlab,
        IssueTracker::Trello => ExternalSource::Trello,
        IssueTracker::Bitbucket => ExternalSource::Bitbucket,
    }
}

/// The line an agent reads for a refusal. The original has it in English only.
#[must_use]
pub const fn issue_link_refusal_message(refusal: IssueLinkRefusal) -> &'static str {
    match refusal {
        IssueLinkRefusal::Empty => IssueReferenceRefusal::Empty.message(),
        IssueLinkRefusal::NotAnIssue => IssueReferenceRefusal::NotAnIssue.message(),
        IssueLinkRefusal::OwnPullRequest => {
            "That is this task's own pull request. It is on the card already; kangentic_link_pr refreshes it."
        }
        IssueLinkRefusal::NoRemote => {
            "This project has no GitHub or Azure DevOps remote to resolve #number against. Paste the issue link instead."
        }
        IssueLinkRefusal::NotFound => "No such issue. Check the number or paste the issue link.",
    }
}

/// The longest title a link keeps.
pub const ISSUE_LINK_TITLE_MAX_LENGTH: usize = 500;

/// The links as a task stores them, each read again from its own address. What is no link is left out.
#[must_use]
pub fn canonical_issue_links(links: &[Value], servers: &IssueLinkServers) -> Vec<TaskIssueLink> {
    let canonical = |link: &Value| {
        let parsed = parse_issue_or_pull_request_link(
            link.get("url")?.as_str()?,
            servers,
            parse_artifact_url,
        )?;
        let title = link.get("title").and_then(Value::as_str);
        let title = title
            .filter(|title| !js::trim(title).is_empty())
            .map(|title| js::first_units(title, ISSUE_LINK_TITLE_MAX_LENGTH));
        Some(to_task_issue_link(parsed, title))
    };
    links.iter().filter_map(canonical).collect()
}

/// The addresses of the links to take off a task.
#[must_use]
pub fn issue_link_removals(urls: &Value) -> Vec<String> {
    let urls = urls.as_array().map_or(&[][..], Vec::as_slice);
    urls.iter()
        .filter_map(|url| url.as_str().map(str::to_owned))
        .collect()
}

fn refused(refusal: IssueLinkRefusal) -> ResolveIssueLinkResult {
    ResolveIssueLinkResult::Failed {
        ok: Is,
        refusal,
        message: issue_link_refusal_message(refusal).to_owned(),
    }
}

/// `#12` in the project's own repository.
async fn short_reference_link(
    host: &impl IssueLinkHost,
    project_path: Option<&str>,
    number: &str,
) -> Option<ParsedIssueLink> {
    let project_path = project_path.filter(|path| !path.is_empty())?;
    Some(match host.primary_remote(project_path).await? {
        IssueRemote::Github { host, owner, repo } => github_issue_from_remote(
            GithubRemote {
                host: &host,
                owner: &owner,
                repo: &repo,
            },
            number,
        ),
        IssueRemote::AzureDevops {
            organization,
            project,
        } => azure_work_item_from_remote(&organization, &project, number),
    })
}

/// Asks the tracker about an issue. A tracker that fails counts as one that cannot be asked.
pub async fn look_up_issue(host: &impl IssueLinkHost, link: &ParsedIssueLink) -> IssueLookupResult {
    match host.get_issue(board_of(link.tracker), link).await {
        None => IssueLookupResult::Unavailable,
        Some(Ok(lookup)) => lookup,
        Some(Err(failure)) => {
            host.report(IssueLinkStage::Lookup(link.tracker), failure);
            IssueLookupResult::Unavailable
        }
    }
}

/// Makes a link of what the user pasted. A tracker that cannot be asked still gives a link, with no title.
pub async fn resolve_issue_link(
    host: &impl IssueLinkHost,
    text: &str,
    project_path: Option<&str>,
    own_pull_request_url: Option<&str>,
) -> ResolveIssueLinkResult {
    let servers = ready_issue_link_servers(host).await;
    let parsed = match parse_issue_reference(text, &servers, parse_artifact_url) {
        IssueReference::Refused { reason } => {
            return refused(match reason {
                IssueReferenceRefusal::Empty => IssueLinkRefusal::Empty,
                IssueReferenceRefusal::NotAnIssue => IssueLinkRefusal::NotAnIssue,
            });
        }
        IssueReference::Url(parsed) => {
            let is_own = parsed.pull_request
                && is_same_pull_request(
                    &parsed.url,
                    own_pull_request_url,
                    &servers,
                    parse_artifact_url,
                );
            if is_own {
                return refused(IssueLinkRefusal::OwnPullRequest);
            }
            parsed
        }
        IssueReference::Short { number } => {
            match short_reference_link(host, project_path, &number).await {
                Some(parsed) => parsed,
                None => return refused(IssueLinkRefusal::NoRemote),
            }
        }
    };
    let title = match look_up_issue(host, &parsed).await {
        IssueLookupResult::NotFound => return refused(IssueLinkRefusal::NotFound),
        IssueLookupResult::Found { title } => Some(title),
        IssueLookupResult::Unavailable => None,
    };
    ResolveIssueLinkResult::Ok {
        ok: Is,
        link: to_task_issue_link(parsed, title),
    }
}
