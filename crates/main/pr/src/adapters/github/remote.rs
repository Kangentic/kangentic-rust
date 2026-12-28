//! `github-remote.ts`: the repository a remote or a pull request's address names.

use std::sync::LazyLock;

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::adapters::number_of;
use crate::shared::remote_url_path::without_git_suffix;

static REMOTES: LazyLock<[JsRegex; 3]> = LazyLock::new(|| {
    [
        r"^https?:\/\/(?:[^@\s/]+@)?([^/:@\s]+(?::\d+)?)\/([^/\s]+)\/([^/\s]+?)\/?$",
        r"^ssh:\/\/(?:[^@\s/]+@)?([^/:@\s]+)(?::\d+)?\/([^/\s]+)\/([^/\s]+?)\/?$",
        r"^(?:[^@\s/]+@)?([^/:@\s]+):(?!\/)([^/\s]+)\/([^/\s]+?)\/?$",
    ]
    .map(|source| JsRegex::new(source, "i"))
});
static PULL_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^(https?:\/\/[^/\s]+\/[^/\s]+\/[^/\s]+)\/pull\/(\d+)(?:[/?#]\S*)?$",
        "i",
    )
});

/// `GitHubRemote`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubRemote {
    /// The web server, with its port when an address of it has one.
    pub host: String,
    /// The user or the organization.
    pub owner: String,
    /// The repository.
    pub repo: String,
}

impl GitHubRemote {
    /// `parseGitHubRemote(remoteUrl)`
    #[must_use]
    pub fn parse(remote_url: &str) -> Option<Self> {
        let trimmed = js::trim(remote_url);
        let found = REMOTES
            .iter()
            .find_map(|pattern| pattern.captures(trimmed))?;
        let host = found.get(1)?.as_str();
        if !host.to_ascii_lowercase().contains("github") {
            return None;
        }
        let owner = found.get(2)?.as_str();
        let repo = without_git_suffix(found.get(3)?.as_str());
        if repo.is_empty() {
            return None;
        }
        // Its ssh server for networks that block port 22 serves no pages.
        let host = if host.eq_ignore_ascii_case("ssh.github.com") {
            "github.com"
        } else {
            host
        };
        Some(Self {
            host: host.to_owned(),
            owner: owner.to_owned(),
            repo: repo.to_owned(),
        })
    }

    /// `firstGitHubRemote(remoteUrls)`
    #[must_use]
    pub fn first_of(remote_urls: &[String]) -> Option<Self> {
        remote_urls.iter().find_map(|url| Self::parse(url))
    }

    /// `parseGitHubPullRequestUrl(url)`: the repository and the number.
    #[must_use]
    pub fn of_pull_request(url: &str) -> Option<(Self, Number)> {
        let found = PULL_REQUEST_URL.captures(js::trim(url))?;
        let remote = Self::parse(found.get(1)?.as_str())?;
        Some((remote, number_of(found.get(2)?.as_str())?))
    }

    /// `githubRepositoryKey`: the same text for every way to write the repository.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}", self.owner, self.repo).to_lowercase()
    }

    /// `githubRepositorySpec`: what `gh --repo` takes.
    #[must_use]
    pub fn spec(&self) -> String {
        format!("{}/{}/{}", self.host, self.owner, self.repo)
    }

    /// `buildGitHubCommitWebUrl`
    #[must_use]
    pub fn commit_web_url(&self, sha: &str) -> String {
        let owner = js::encode_uri_component(&self.owner);
        let repo = js::encode_uri_component(&self.repo);
        format!("https://{}/{owner}/{repo}/commit/{sha}", self.host)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn described(remote: &GitHubRemote) -> Value {
        json!({
            "remote": { "host": remote.host, "owner": remote.owner, "repo": remote.repo },
            "key": remote.key(),
            "spec": remote.spec(),
            "commit": remote.commit_web_url("abc123"),
        })
    }

    #[test]
    fn reads_addresses_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "github-remote") {
            let url: String = case.argument(0);
            let pull_request = GitHubRemote::of_pull_request(&url)
                .map(|(remote, number)| json!({ "of": described(&remote), "number": number }));
            case.assert_returns(&json!({
                "remote": GitHubRemote::parse(&url).as_ref().map(described),
                "pullRequest": pull_request,
            }));
        }
    }

    #[test]
    fn takes_the_first_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-github-remote")
        {
            let first = GitHubRemote::first_of(&case.argument::<Vec<String>>(0));
            case.assert_returns(&first.map(|remote| remote.spec()));
        }
    }
}
