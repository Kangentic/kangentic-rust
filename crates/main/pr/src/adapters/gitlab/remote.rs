//! `gitlab-remote.ts`: the project a remote or a merge request's address names.
//!
//! A company's own server may have any name, so the ones the user signed in to are taken for GitLab too.

use std::sync::LazyLock;

use indexmap::IndexSet;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::adapters::number_of;
use crate::shared::remote_url_path::without_git_suffix;

static HTTPS_REMOTE: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^(https?):\/\/(?:[^@\s/]+@)?([^/:@\s]+)(:\d+)?\/([^\s]+?)\/?$",
        "i",
    )
});
static SSH_REMOTES: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
    [
        r"^ssh:\/\/(?:[^@\s/]+@)?([^/:@\s]+)(?::\d+)?\/([^\s]+?)\/?$",
        r"^(?:[^@\s/]+@)?([^/:@\s]+):(?!\/)([^\s]+?)\/?$",
    ]
    .map(|source| JsRegex::new(source, "i"))
});
static MERGE_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^(https?:\/\/[^/\s]+\/\S+?)\/(?:-\/)?merge_requests\/(\d+)(?:[/?#]\S*)?$",
        "i",
    )
});

/// `GitLabRemote`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitLabRemote {
    /// The web server, with `https://` and its port.
    pub origin: String,
    /// Its name.
    pub host_name: String,
    /// The groups and the project.
    pub path: String,
}

/// The parts of a remote's address, whichever way it is written.
pub(crate) struct AddressParts<'url> {
    /// `http` or `https`, for one of those.
    pub scheme: Option<String>,
    pub host: &'url str,
    /// With its colon. Empty for an ssh address, whose port serves no pages.
    pub port: &'url str,
    pub path: &'url str,
}

impl<'url> AddressParts<'url> {
    pub fn of(url: &'url str) -> Option<Self> {
        if let Some(found) = HTTPS_REMOTE.captures(url) {
            return Some(Self {
                scheme: Some(found.get(1)?.as_str().to_lowercase()),
                host: found.get(2)?.as_str(),
                port: found.get(3).map_or("", |port| port.as_str()),
                path: found.get(4)?.as_str(),
            });
        }
        let found = SSH_REMOTES
            .iter()
            .find_map(|pattern| pattern.captures(url))?;
        Some(Self {
            scheme: None,
            host: found.get(1)?.as_str(),
            port: "",
            path: found.get(2)?.as_str(),
        })
    }
}

impl GitLabRemote {
    /// `parseGitLabRemote(remoteUrl, connectedHosts)`
    #[must_use]
    pub fn parse(remote_url: &str, connected_hosts: &IndexSet<String>) -> Option<Self> {
        let parts = AddressParts::of(js::trim(remote_url))?;
        let mut host_name = parts.host.to_lowercase();
        if host_name == "altssh.gitlab.com" {
            "gitlab.com".clone_into(&mut host_name);
        }
        if !host_name.contains("gitlab") && !connected_hosts.contains(&host_name) {
            return None;
        }
        let path = without_git_suffix(parts.path);
        let is_project = path.contains('/')
            && path
                .split('/')
                .all(|segment| !segment.is_empty() && segment != "-");
        if !is_project {
            return None;
        }
        let scheme = parts
            .scheme
            .filter(|_| host_name != "gitlab.com")
            .unwrap_or_else(|| "https".to_owned());
        Some(Self {
            origin: format!("{scheme}://{host_name}{}", parts.port),
            path: path.to_owned(),
            host_name,
        })
    }

    /// `firstGitLabRemote(remoteUrls, connectedHosts)`
    #[must_use]
    pub fn first_of(remote_urls: &[String], connected_hosts: &IndexSet<String>) -> Option<Self> {
        remote_urls
            .iter()
            .find_map(|url| Self::parse(url, connected_hosts))
    }

    /// `parseGitLabMergeRequestUrl`: the project and the number.
    #[must_use]
    pub fn of_merge_request(
        url: &str,
        connected_hosts: &IndexSet<String>,
    ) -> Option<(Self, Number)> {
        let found = MERGE_REQUEST_URL.captures(js::trim(url))?;
        let remote = Self::parse(found.get(1)?.as_str(), connected_hosts)?;
        Some((remote, number_of(found.get(2)?.as_str())?))
    }

    /// `gitLabProjectWebUrl`
    #[must_use]
    pub fn web_url(&self) -> String {
        format!("{}/{}", self.origin, self.path)
    }

    /// `gitLabRepositoryKey`: the same text for every way to write the project. A server the user signed in to
    /// may live under a path, which only its web address has.
    #[must_use]
    pub fn key<Site: AsRef<str>>(&self, connected_sites: impl IntoIterator<Item = Site>) -> String {
        let project_url = self.web_url().to_lowercase();
        let path = connected_sites
            .into_iter()
            .filter_map(|site| {
                let site = site.as_ref().to_lowercase();
                project_url
                    .strip_prefix(site.trim_end_matches('/'))?
                    .strip_prefix('/')
            })
            .min_by_key(|path| path.len())
            .unwrap_or(&self.path);
        format!("{}/{path}", self.host_name).to_lowercase()
    }

    /// `buildGitLabCommitWebUrl`
    #[must_use]
    pub fn commit_web_url(&self, sha: &str) -> String {
        format!("{}/-/commit/{sha}", self.web_url())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn described(remote: &GitLabRemote, sites: &[String]) -> Value {
        json!({
            "remote": { "origin": remote.origin, "hostName": remote.host_name, "path": remote.path },
            "key": remote.key(sites),
            "commit": remote.commit_web_url("abc123"),
        })
    }

    #[test]
    fn reads_addresses_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "gitlab-remote") {
            let url: String = case.argument(0);
            let hosts: IndexSet<String> = case.argument(1);
            let sites: Vec<String> = case.argument(2);
            let merge_request = GitLabRemote::of_merge_request(&url, &hosts)
                .map(|(remote, iid)| json!({ "of": described(&remote, &sites), "iid": iid }));
            case.assert_returns(&json!({
                "remote": GitLabRemote::parse(&url, &hosts).map(|remote| described(&remote, &sites)),
                "mergeRequest": merge_request,
            }));
        }
    }

    #[test]
    fn takes_the_first_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-gitlab-remote")
        {
            let first = GitLabRemote::first_of(&case.argument::<Vec<String>>(0), &IndexSet::new());
            case.assert_returns(&first.map(|remote| remote.web_url()));
        }
    }
}
