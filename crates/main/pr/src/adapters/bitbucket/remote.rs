//! `bitbucket-remote.ts`: the repository a remote or a pull request's address names.

use std::sync::LazyLock;

use indexmap::IndexMap;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_boards_bitbucket::{BitbucketSource, project_key_of};
use kangentic_shared_domain::js;
use kangentic_shared_types::Number;

use crate::adapters::gitlab::remote::AddressParts;
use crate::adapters::number_of;
use crate::shared::remote_url_path::without_git_suffix;

const CLOUD_HOST: &str = "bitbucket.org";

static PULL_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^(https?):\/\/([^/:@\s?#]+)(:\d+)?\/([^\s?#]+?)\/pull-requests\/(\d+)(?:[/?#]\S*)?$",
        "i",
    )
});

/// Which of the two products a server runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BitbucketFlavor {
    /// bitbucket.org
    Cloud,
    /// A company's own server.
    DataCenter,
}

/// `BitbucketRemote`
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BitbucketRemote {
    /// Which product.
    pub flavor: BitbucketFlavor,
    /// The name of the server.
    pub host_name: String,
    /// Where its pages start.
    pub web_base: String,
    /// The workspace or the project.
    pub owner: String,
    /// The repository.
    pub repo: String,
}

fn is_segment(value: &str) -> bool {
    !matches!(value, "" | "." | "..")
}

/// `[owner, repo]` of a path that has just the two.
fn two_segments<'path>(segments: &[&'path str]) -> Option<(&'path str, &'path str)> {
    match segments {
        [owner, repo] if is_segment(owner) && is_segment(repo) => Some((owner, repo)),
        _ => None,
    }
}

fn cloud(owner: String, repo: String) -> BitbucketRemote {
    BitbucketRemote {
        flavor: BitbucketFlavor::Cloud,
        host_name: CLOUD_HOST.to_owned(),
        web_base: format!("https://{CLOUD_HOST}"),
        owner,
        repo,
    }
}

/// Where the pages of a server start: its port unless it is the usual one, and the path it lives under.
fn web_base_of(scheme: &str, host_name: &str, port: &str, context: &[&str]) -> String {
    let port = match (scheme, port) {
        ("https", ":443") | ("http", ":80") => "",
        _ => port,
    };
    let context: String = context
        .iter()
        .filter(|segment| !segment.is_empty())
        .map(|segment| format!("/{segment}"))
        .collect();
    format!("{scheme}://{host_name}{port}{context}")
}

impl BitbucketRemote {
    /// `parseBitbucketRemote`. `connected_sites` has the address of each server the user signed in to, by its
    /// name.
    #[must_use]
    pub fn parse(remote_url: &str, connected_sites: &IndexMap<String, String>) -> Option<Self> {
        let parts = AddressParts::of(js::trim(remote_url))?;
        let mut host_name = parts.host.to_lowercase();
        if host_name == "altssh.bitbucket.org" {
            CLOUD_HOST.clone_into(&mut host_name);
        }
        let segments: Vec<&str> = without_git_suffix(parts.path).split('/').collect();
        if host_name == CLOUD_HOST {
            let (owner, repo) = two_segments(&segments)?;
            return Some(cloud(owner.to_owned(), repo.to_owned()));
        }
        let connected_site = connected_sites.get(&host_name);
        if !host_name.contains("bitbucket") && connected_site.is_none() {
            return None;
        }
        let (web_base, (project, repo)) = if let Some(scheme) = parts.scheme {
            let (rest, repository) = segments.split_at(segments.len().checked_sub(2)?);
            let (scm, context) = rest.split_last()?;
            if !scm.eq_ignore_ascii_case("scm") {
                return None;
            }
            let web_base = web_base_of(&scheme, &host_name, parts.port, context);
            (web_base, two_segments(repository)?)
        } else {
            let web_base = connected_site
                .cloned()
                .unwrap_or_else(|| format!("https://{host_name}"));
            (web_base, two_segments(&segments)?)
        };
        Some(Self {
            flavor: BitbucketFlavor::DataCenter,
            host_name,
            web_base,
            owner: project_key_of(project),
            repo: repo.to_owned(),
        })
    }

    /// `firstBitbucketRemote(remoteUrls, connectedSites)`
    #[must_use]
    pub fn first_of(
        remote_urls: &[String],
        connected_sites: &IndexMap<String, String>,
    ) -> Option<Self> {
        remote_urls
            .iter()
            .find_map(|url| Self::parse(url, connected_sites))
    }

    /// `parseBitbucketPullRequestUrl`: the repository and the number.
    #[must_use]
    pub fn of_pull_request(
        url: &str,
        connected_sites: &IndexMap<String, String>,
    ) -> Option<(Self, Number)> {
        let found = PULL_REQUEST_URL.captures(js::trim(url))?;
        let text = |group: usize| found.get(group).map_or("", |found| found.as_str());
        let mut host_name = text(2).to_lowercase();
        if host_name == "www.bitbucket.org" {
            CLOUD_HOST.clone_into(&mut host_name);
        }
        let number = number_of(text(5))?;
        let segments: Vec<&str> = text(4).split('/').collect();
        if host_name == CLOUD_HOST {
            let (owner, repo) = two_segments(&segments)?;
            return Some((cloud(owner.to_lowercase(), repo.to_lowercase()), number));
        }
        if !host_name.contains("bitbucket") && !connected_sites.contains_key(&host_name) {
            return None;
        }
        let (context, repository) = segments.split_at(segments.len().checked_sub(4)?);
        let [kind, project, repos, repo] = *repository else {
            return None;
        };
        let is_personal = kind.eq_ignore_ascii_case("users");
        if !(is_personal || kind.eq_ignore_ascii_case("projects"))
            || !repos.eq_ignore_ascii_case("repos")
        {
            return None;
        }
        let (project, repo) = two_segments(&[project, repo])?;
        let remote = Self {
            flavor: BitbucketFlavor::DataCenter,
            web_base: web_base_of(&text(1).to_lowercase(), &host_name, text(3), context),
            host_name,
            owner: if is_personal {
                format!("~{}", project.to_lowercase())
            } else {
                project_key_of(project)
            },
            repo: repo.to_owned(),
        };
        Some((remote, number))
    }

    /// `bitbucketRepositoryKey`: the same text for every way to write the repository.
    #[must_use]
    pub fn key(&self) -> String {
        format!("{}/{}/{}", self.host_name, self.owner, self.repo).to_lowercase()
    }

    fn source(&self) -> BitbucketSource {
        BitbucketSource {
            base: self.web_base.clone(),
            owner: self.owner.clone(),
            repo: self.repo.clone(),
        }
    }

    /// `bitbucketRepositoryWebUrl`
    #[must_use]
    pub fn web_url(&self) -> String {
        self.source().web_url()
    }

    /// `buildBitbucketCommitWebUrl`
    #[must_use]
    pub fn commit_web_url(&self, sha: &str) -> String {
        format!("{}/commits/{sha}", self.web_url())
    }

    /// `bitbucketRepositoryRoute`: its place in the API.
    #[must_use]
    pub fn route(&self) -> String {
        self.source().route()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn described(remote: &BitbucketRemote) -> Value {
        let flavor = match remote.flavor {
            BitbucketFlavor::Cloud => "cloud",
            BitbucketFlavor::DataCenter => "data-center",
        };
        json!({
            "remote": {
                "flavor": flavor,
                "hostName": remote.host_name,
                "webBase": remote.web_base,
                "owner": remote.owner,
                "repo": remote.repo,
            },
            "key": remote.key(),
            "web": remote.web_url(),
            "commit": remote.commit_web_url("abc123"),
            "route": remote.route(),
        })
    }

    #[test]
    fn reads_addresses_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "bitbucket-remote") {
            let url: String = case.argument(0);
            let sites: IndexMap<String, String> = case.argument(1);
            let pull_request = BitbucketRemote::of_pull_request(&url, &sites)
                .map(|(remote, number)| json!({ "of": described(&remote), "number": number }));
            case.assert_returns(&json!({
                "remote": BitbucketRemote::parse(&url, &sites).as_ref().map(described),
                "pullRequest": pull_request,
            }));
        }
    }

    #[test]
    fn takes_the_first_like_the_original() {
        for case in
            kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "first-bitbucket-remote")
        {
            let first =
                BitbucketRemote::first_of(&case.argument::<Vec<String>>(0), &IndexMap::new());
            case.assert_returns(&first.map(|remote| remote.web_url()));
        }
    }
}
