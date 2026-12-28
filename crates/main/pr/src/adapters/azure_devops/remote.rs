//! `azure-remote.ts`: the repository a remote or a pull request's address names.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::adapters::number_of;
use crate::shared::remote_url_path::without_git_suffix;

static REMOTES: LazyLock<[JsRegex; 4]> = LazyLock::new(|| {
    [
        r"^(?:ssh:\/\/)?(?:[^@\s/]+@)?(?:ssh\.)?dev\.azure\.com(?::\d+)?[:/]v3\/([^/\s]+)\/([^/\s]+)\/([^/\s]+?)\/?$",
        r"^(?:ssh:\/\/)?(?:[^@\s/]+@)?vs-ssh\.visualstudio\.com(?::\d+)?[:/]v3\/([^/\s]+)\/([^/\s]+)\/([^/\s]+?)\/?$",
        r"^https?:\/\/(?:[^@\s/]+@)?dev\.azure\.com\/([^/\s]+)\/([^/\s]+)\/_git\/([^/\s]+?)\/?$",
        r"^https?:\/\/(?:[^@\s/]+@)?([^./\s]+)\.visualstudio\.com\/(?:DefaultCollection\/)?([^/\s]+)\/_git\/([^/\s]+?)\/?$",
    ]
    .map(|source| JsRegex::new(source, "i"))
});
static PULL_REQUEST_URL: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^(\S+?)\/pullrequest\/(\d+)(?:[/?#]\S*)?$", "i"));

/// `AzureRemote`, with its names as people read them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AzureRemote {
    /// The organization.
    pub org: String,
    /// The project.
    pub project: String,
    /// The repository.
    pub repo: String,
}

/// `decodeSegment`
fn decoded(segment: &str) -> String {
    js::decode_uri_component(segment).unwrap_or_else(|| segment.to_owned())
}

impl AzureRemote {
    /// `parseAzureRemote(remoteUrl)`
    #[must_use]
    pub fn parse(remote_url: &str) -> Option<Self> {
        let trimmed = js::trim(remote_url);
        let found = REMOTES
            .iter()
            .find_map(|pattern| pattern.captures(trimmed))?;
        let repo = decoded(found.get(3)?.as_str());
        let remote = Self {
            org: decoded(found.get(1)?.as_str()),
            project: decoded(found.get(2)?.as_str()),
            repo: without_git_suffix(&repo).to_owned(),
        };
        let is_whole =
            !remote.org.is_empty() && !remote.project.is_empty() && !remote.repo.is_empty();
        is_whole.then_some(remote)
    }

    /// `firstAzureRemote(remoteUrls)`
    #[must_use]
    pub fn first_of(remote_urls: &[String]) -> Option<Self> {
        remote_urls.iter().find_map(|url| Self::parse(url))
    }

    /// `parseAzurePullRequestUrl(url)`: the repository and the number.
    #[must_use]
    pub fn of_pull_request(url: &str) -> Option<(Self, Number)> {
        let found = PULL_REQUEST_URL.captures(js::trim(url))?;
        let remote = Self::parse(found.get(1)?.as_str())?;
        Some((remote, number_of(found.get(2)?.as_str())?))
    }

    /// `azureRepositoryKey`: the same text for every way to write the repository.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.org, self.project, self.repo).to_lowercase()
    }

    fn project_web_url(&self) -> String {
        let org = js::encode_uri_component(&self.org);
        let project = js::encode_uri_component(&self.project);
        format!("https://dev.azure.com/{org}/{project}")
    }

    fn web_url(&self) -> String {
        let repo = js::encode_uri_component(&self.repo);
        format!("{}/_git/{repo}", self.project_web_url())
    }

    /// `buildAzurePrWebUrl`
    #[must_use]
    pub fn pull_request_web_url(&self, pr_number: Number) -> String {
        format!("{}/pullrequest/{pr_number}", self.web_url())
    }

    /// `buildAzureCommitWebUrl`
    #[must_use]
    pub fn commit_web_url(&self, sha: &str) -> String {
        format!("{}/commit/{sha}", self.web_url())
    }

    /// `buildAzureBuildResultsUrl`
    #[must_use]
    pub fn build_results_url(&self, build_id: Number) -> String {
        format!(
            "{}/_build/results?buildId={build_id}",
            self.project_web_url()
        )
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn described(remote: &AzureRemote) -> Value {
        json!({
            "remote": { "org": remote.org, "project": remote.project, "repo": remote.repo },
            "key": remote.key(),
            "pull": remote.pull_request_web_url(Number::from(42)),
            "commit": remote.commit_web_url("abc123"),
            "build": remote.build_results_url(Number::from(7)),
        })
    }

    #[test]
    fn reads_addresses_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "azure-remote") {
            let url: String = case.argument(0);
            let pull_request = AzureRemote::of_pull_request(&url)
                .map(|(remote, id)| json!({ "of": described(&remote), "id": id }));
            case.assert_returns(&json!({
                "remote": AzureRemote::parse(&url).as_ref().map(described),
                "pullRequest": pull_request,
            }));
        }
    }

    #[test]
    fn takes_the_first_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-azure-remote")
        {
            let first = AzureRemote::first_of(&case.argument::<Vec<String>>(0));
            case.assert_returns(&first.map(|remote| remote.key()));
        }
    }
}
