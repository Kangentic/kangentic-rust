//! Links to issues and pull requests, on every tracker the app knows.
//!
//! Each link is read into one form, so two links to the same issue compare as equal.

use std::sync::LazyLock;

use kangentic_shared_types::{IssueTracker, OrUnknown, TaskIssueLink};
use regex::Regex;
use serde::{Deserialize, Serialize};
use url::Url;

use crate::js;

/// Reads the address of a web page. `parseArtifactUrl` of the original, which another crate has.
pub type ParseArtifactUrl = fn(&str) -> Option<Url>;

/// One issue or pull request a link names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedIssueLink {
    pub tracker: IssueTracker,
    /// The tracker's own id: `1089`, `ENG-12`.
    pub issue_id: String,
    /// What a card shows: `#1089`, `ENG-12`.
    pub display_id: String,
    /// Where the issue lives: `owner/repo`, `org/project`, a Jira site.
    pub repository: Option<String>,
    /// The one form of the link.
    pub url: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pull_request: bool,
}

/// What a lookup of one linked issue found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum IssueLookupResult {
    /// The issue, with its title.
    Found {
        /// The title.
        title: String,
    },
    /// The service says there is no such issue, or not for this user.
    NotFound,
    /// The service could not be asked.
    Unavailable,
}

/// The user's own servers, which a link's host alone does not tell. The default has none.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct IssueLinkServers {
    /// The addresses of GitLab servers, each once.
    pub gitlab: Vec<String>,
}

/// Why a text is no issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum IssueReferenceRefusal {
    Empty,
    NotAnIssue,
}

impl IssueReferenceRefusal {
    /// The original has it in English only.
    #[must_use]
    pub const fn message(self) -> &'static str {
        match self {
            Self::Empty => "Paste an issue link or #number.",
            Self::NotAnIssue => {
                "That is not an issue link. Paste a GitHub, GitLab, Bitbucket, Azure DevOps, Jira, Linear or Trello issue or pull request link, or #number."
            }
        }
    }
}

/// What a text the user pasted names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum IssueReference {
    Url(ParsedIssueLink),
    /// `#12`, which is an issue of the project's own repository.
    Short {
        number: String,
    },
    Refused {
        reason: IssueReferenceRefusal,
    },
}

/// The parts of the path, decoded. A part that cannot be decoded stays as it is.
fn segments(url: &Url) -> Vec<String> {
    url.path()
        .split('/')
        .filter(|part| !part.is_empty())
        .map(|part| js::decode_uri_component(part).unwrap_or_else(|| part.to_owned()))
        .collect()
}

fn encoded_path<Part: AsRef<str>>(parts: &[Part]) -> String {
    let encoded: Vec<String> = parts
        .iter()
        .map(|part| js::encode_uri_component(part.as_ref()))
        .collect();
    encoded.join("/")
}

fn number_link(
    tracker: IssueTracker,
    number: &str,
    repository: String,
    url: String,
    pull_request: bool,
) -> ParsedIssueLink {
    let has_own_mark = matches!(tracker, IssueTracker::Azuredevops | IssueTracker::Gitlab);
    let mark = if pull_request && has_own_mark {
        '!'
    } else {
        '#'
    };
    ParsedIssueLink {
        tracker,
        issue_id: number.to_owned(),
        display_id: format!("{mark}{number}"),
        repository: Some(repository),
        url,
        pull_request,
    }
}

fn github(host: &str, parts: &[&str]) -> Option<ParsedIssueLink> {
    let [owner, repository, kind @ ("issues" | "pull"), number, ..] = parts else {
        return None;
    };
    js::is_digits(number).then(|| {
        number_link(
            IssueTracker::Github,
            number,
            format!("{owner}/{repository}"),
            format!(
                "https://{host}/{}/{kind}/{number}",
                encoded_path(&[owner, repository])
            ),
            *kind == "pull",
        )
    })
}

const VISUAL_STUDIO_HOST: &str = ".visualstudio.com";

fn azure(host: &str, parts: &[&str]) -> Option<ParsedIssueLink> {
    let (organization, rest) = match host.strip_suffix(VISUAL_STUDIO_HOST) {
        Some(organization) => (organization, parts),
        None => {
            let (organization, rest) = parts.split_first()?;
            (*organization, rest)
        }
    };
    if organization.is_empty() {
        return None;
    }
    match rest {
        [project, "_git", repository, "pullrequest", number, ..] => {
            js::is_digits(number).then(|| {
                number_link(
                    IssueTracker::Azuredevops,
                    number,
                    format!("{organization}/{project}"),
                    format!(
                        "https://dev.azure.com/{}/_git/{}/pullrequest/{number}",
                        encoded_path(&[organization, project]),
                        js::encode_uri_component(repository),
                    ),
                    true,
                )
            })
        }
        [project, "_workitems", "edit", number, ..] => {
            js::is_digits(number).then(|| azure_work_item(organization, project, number))
        }
        _ => None,
    }
}

fn azure_work_item(organization: &str, project: &str, number: &str) -> ParsedIssueLink {
    number_link(
        IssueTracker::Azuredevops,
        number,
        format!("{organization}/{project}"),
        format!(
            "https://dev.azure.com/{}/_workitems/edit/{number}",
            encoded_path(&[organization, project])
        ),
        false,
    )
}

/// An issue key in capitals: `ENG-12`. Jira's can have an underscore.
fn issue_key(typed: &str, underscore: bool) -> Option<String> {
    let (project, number) = typed.split_once('-')?;
    let is_key = project.starts_with(|first: char| first.is_ascii_alphabetic())
        && project
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || (underscore && byte == b'_'))
        && js::is_digits(number);
    is_key.then(|| typed.to_ascii_uppercase())
}

fn key_link(tracker: IssueTracker, key: String, repository: &str, url: String) -> ParsedIssueLink {
    ParsedIssueLink {
        tracker,
        issue_id: key.clone(),
        display_id: key,
        repository: Some(repository.to_owned()),
        url,
        pull_request: false,
    }
}

fn jira(url: &Url, host: &str, parts: &[&str]) -> Option<ParsedIssueLink> {
    let key = match parts {
        ["browse", key, ..] => issue_key(key, true),
        _ => {
            let (_, key) = url
                .query_pairs()
                .find(|(name, _)| name == "selectedIssue")?;
            issue_key(&key, true)
        }
    }?;
    let url = format!("https://{host}/browse/{key}");
    Some(key_link(IssueTracker::Jira, key, host, url))
}

fn linear(parts: &[&str]) -> Option<ParsedIssueLink> {
    let [workspace, "issue", key, ..] = parts else {
        return None;
    };
    let key = issue_key(key, false)?;
    let url = format!(
        "https://linear.app/{}/issue/{key}",
        js::encode_uri_component(workspace)
    );
    Some(key_link(IssueTracker::Linear, key, workspace, url))
}

/// `base` is the server's address, with no slash at its end.
fn gitlab(base: &str, parts: &[&str]) -> Option<ParsedIssueLink> {
    // The groups and the project end at a `-`, which older links do not have.
    let dash = parts
        .iter()
        .position(|part| *part == "-")
        .filter(|dash| *dash >= 2);
    let project_end = dash.or_else(|| parts.len().checked_sub(2))?;
    if project_end < 2 {
        return None;
    }
    let (project, rest) = parts.split_at(project_end);
    let rest = if dash.is_some() { &rest[1..] } else { rest };
    let [kind, number, ..] = rest else {
        return None;
    };
    let (page, pull_request) = match *kind {
        "merge_requests" => ("merge_requests", true),
        "issues" | "work_items" => ("issues", false),
        _ => return None,
    };
    js::is_digits(number).then(|| {
        number_link(
            IssueTracker::Gitlab,
            number,
            project.join("/"),
            format!("{base}/{}/-/{page}/{number}", encoded_path(project)),
            pull_request,
        )
    })
}

fn bitbucket(parts: &[&str]) -> Option<ParsedIssueLink> {
    let [workspace, repository, "pull-requests", number, ..] = parts else {
        return None;
    };
    js::is_digits(number).then(|| {
        let repository = [workspace.to_lowercase(), repository.to_lowercase()];
        number_link(
            IssueTracker::Bitbucket,
            number,
            repository.join("/"),
            format!(
                "https://bitbucket.org/{}/pull-requests/{number}",
                encoded_path(&repository)
            ),
            true,
        )
    })
}

fn trello(parts: &[&str]) -> Option<ParsedIssueLink> {
    let ["c", card, name @ ..] = parts else {
        return None;
    };
    if card.len() != 8 || !card.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
        return None;
    }
    // The page's name starts with the card's number.
    let number = name
        .first()
        .and_then(|name| name.split_once('-'))
        .map(|(number, _)| number)
        .filter(|number| js::is_digits(number));
    Some(ParsedIssueLink {
        tracker: IssueTracker::Trello,
        issue_id: (*card).to_owned(),
        display_id: number.map_or_else(|| (*card).to_owned(), |number| format!("#{number}")),
        repository: None,
        url: format!("https://trello.com/c/{card}"),
        pull_request: false,
    })
}

/// The host in small letters, with its port unless that is the usual one. JavaScript's `url.host`.
fn host_and_port(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default().to_lowercase();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host,
    }
}

/// The connected server a link is on: its address, and how many parts of the path are the server's own. The
/// longest one wins.
fn connected_server<'a>(
    url: &Url,
    parts: &[&str],
    sites: &'a [String],
) -> Option<(&'a str, usize)> {
    let host = host_and_port(url);
    let mut best: Option<(&str, usize)> = None;
    for site in sites {
        let base = js::trim(site).trim_end_matches('/');
        let Ok(site_url) = Url::parse(base) else {
            continue;
        };
        if host_and_port(&site_url) != host {
            continue;
        }
        let prefix = segments(&site_url);
        let is_on_site = prefix.len() <= parts.len()
            && prefix
                .iter()
                .zip(parts)
                .all(|(own, part)| own.to_lowercase() == part.to_lowercase());
        if is_on_site && best.is_none_or(|(_, length)| prefix.len() > length) {
            best = Some((base, prefix.len()));
        }
    }
    best
}

fn issue_at(url: &Url, servers: &IssueLinkServers) -> Option<ParsedIssueLink> {
    let host = url.host_str().unwrap_or_default().to_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host);
    let parts = segments(url);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    match host {
        "github.com" => github(host, &parts),
        "dev.azure.com" => azure(host, &parts),
        "linear.app" => linear(&parts),
        "gitlab.com" => gitlab("https://gitlab.com", &parts),
        "trello.com" => trello(&parts),
        "bitbucket.org" => bitbucket(&parts),
        _ if host.ends_with(VISUAL_STUDIO_HOST) => azure(host, &parts),
        _ if host.ends_with(".atlassian.net") => jira(url, host, &parts),
        _ => match connected_server(url, &parts, &servers.gitlab) {
            Some((base, prefix)) => gitlab(base, &parts[prefix..]),
            // A company's own GitHub.
            None if host.contains("github") => github(host, &parts),
            None => None,
        },
    }
}

/// Reads what the user pasted: a link, a link in angle brackets, or `#12`.
#[must_use]
pub fn parse_issue_reference(
    text: &str,
    servers: &IssueLinkServers,
    parse_artifact_url: ParseArtifactUrl,
) -> IssueReference {
    let trimmed = js::trim(text);
    let trimmed = trimmed
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .filter(|inner| !inner.contains(['\n', '\r', '\u{2028}', '\u{2029}']))
        .unwrap_or(trimmed);
    if trimmed.is_empty() {
        return IssueReference::Refused {
            reason: IssueReferenceRefusal::Empty,
        };
    }
    let short = trimmed
        .strip_prefix('#')
        .filter(|number| js::is_digits(number) && number.len() <= 9)
        .and_then(|number| number.parse::<u32>().ok());
    if let Some(number) = short {
        return IssueReference::Short {
            number: number.to_string(),
        };
    }
    parse_artifact_url(trimmed)
        .and_then(|url| issue_at(&url, servers))
        .map_or(
            IssueReference::Refused {
                reason: IssueReferenceRefusal::NotAnIssue,
            },
            IssueReference::Url,
        )
}

/// Reads a full link to an issue. A link to a pull request is none.
#[must_use]
pub fn parse_issue_link(
    link: &str,
    servers: &IssueLinkServers,
    parse_artifact_url: ParseArtifactUrl,
) -> Option<ParsedIssueLink> {
    parse_issue_or_pull_request_link(link, servers, parse_artifact_url)
        .filter(|parsed| !parsed.pull_request)
}

/// Reads a full link to an issue or a pull request: `parseIssueLink` of the original with `pullRequests` on.
#[must_use]
pub fn parse_issue_or_pull_request_link(
    link: &str,
    servers: &IssueLinkServers,
    parse_artifact_url: ParseArtifactUrl,
) -> Option<ParsedIssueLink> {
    match parse_issue_reference(link, servers, parse_artifact_url) {
        IssueReference::Url(parsed) => Some(parsed),
        IssueReference::Short { .. } | IssueReference::Refused { .. } => None,
    }
}

#[must_use]
pub fn is_pull_request_link(
    link: &str,
    servers: &IssueLinkServers,
    parse_artifact_url: ParseArtifactUrl,
) -> bool {
    parse_issue_or_pull_request_link(link, servers, parse_artifact_url)
        .is_some_and(|parsed| parsed.pull_request)
}

/// Whether the link is to the task's own pull request.
#[must_use]
pub fn is_same_pull_request(
    link: &str,
    pull_request_url: Option<&str>,
    servers: &IssueLinkServers,
    parse_artifact_url: ParseArtifactUrl,
) -> bool {
    let pull_request = |link: &str| {
        parse_issue_or_pull_request_link(link, servers, parse_artifact_url)
            .filter(|parsed| parsed.pull_request)
            .map(|parsed| parsed.url.to_lowercase())
    };
    pull_request(link).is_some_and(|pasted| pull_request_url.and_then(pull_request) == Some(pasted))
}

/// What a link is the same as another by. An Azure DevOps work item is one under every project of its
/// organization.
#[must_use]
pub fn issue_link_key(url: &str) -> String {
    static AZURE_WORK_ITEM: LazyLock<Regex> = LazyLock::new(|| {
        js::pattern(
            r"^(?i-u:https://dev\.azure\.com)/([^/]+)/[^/]+/(?i-u:_workitems/edit)/([0-9]+)$",
        )
    });
    match AZURE_WORK_ITEM.captures(url).map(|parts| parts.extract()) {
        Some((_, [organization, number])) => format!(
            "https://dev.azure.com/{}/_workitems/edit/{number}",
            organization.to_lowercase()
        ),
        None => url.to_owned(),
    }
}

#[must_use]
pub fn to_task_issue_link(parsed: ParsedIssueLink, title: Option<String>) -> TaskIssueLink {
    TaskIssueLink {
        url: parsed.url,
        tracker: OrUnknown::Known(parsed.tracker),
        issue_id: parsed.issue_id,
        display_id: parsed.display_id,
        repository: parsed.repository,
        title,
    }
}

/// A repository on GitHub, as its remote names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GithubRemote<'a> {
    pub host: &'a str,
    pub owner: &'a str,
    pub repo: &'a str,
}

/// `#12` in a repository on GitHub.
#[must_use]
pub fn github_issue_from_remote(remote: GithubRemote<'_>, number: &str) -> ParsedIssueLink {
    let GithubRemote { host, owner, repo } = remote;
    number_link(
        IssueTracker::Github,
        number,
        format!("{owner}/{repo}"),
        // The original does not encode the names here either.
        format!("https://{host}/{owner}/{repo}/issues/{number}"),
        false,
    )
}

/// `#12` in a project of Azure DevOps.
#[must_use]
pub fn azure_work_item_from_remote(
    organization: &str,
    project: &str,
    number: &str,
) -> ParsedIssueLink {
    azure_work_item(organization, project, number)
}
