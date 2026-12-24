//! `pr-registry.ts`: the platforms, and which of them answers for a repository or an address.

use std::sync::{Arc, LazyLock};

use futures_util::future::join_all;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, PRCheck, PRChecks, PRCreateBlock, UNNAMED_FORK_REPOSITORY};

use crate::adapters::azure_devops::AzureDevOpsConnector;
use crate::adapters::bitbucket::BitbucketConnector;
use crate::adapters::github::GitHubConnector;
use crate::adapters::gitlab::GitLabConnector;
use crate::report::{PrReporter, caught};
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, ResolvedPr, Supported,
};
use crate::shared::dispatch::{ResolveKind, dispatch_resolve, select_owning_connectors};
use crate::shared::errors::PrError;
use crate::shared::remotes::Remotes;

/// A commit that no repository has, to see what the page of a commit looks like.
const SENTINEL_SHA: &str = "0000000000000000000000000000000000000000";

/// `CreatePullRequestAvailability`
#[derive(Debug, Clone, PartialEq)]
pub struct CreatePullRequestAvailability {
    /// Whether the platform can open one at all.
    pub can_create: bool,
    /// Why it cannot now.
    pub blocked: Option<PRCreateBlock>,
}

/// Where the commits of a pull request from a fork are fetched from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PullRequestHeadLocation {
    /// A remote of the repository, by its name.
    Remote(String),
    /// The fork's address, because no remote points there.
    Url(String),
}

/// `CommitWebLinks`: the pages of a repository's commits.
pub struct CommitWebLinks<'registry> {
    /// The platform's name.
    pub provider_name: &'static str,
    connector: &'registry dyn PrConnector,
    primary: [String; 1],
}

impl CommitWebLinks<'_> {
    /// The page of a commit.
    #[must_use]
    pub fn url(&self, sha: &str) -> Option<String> {
        self.connector.commit_web_url(&self.primary, sha)
    }
}

/// `registeredPRConnectors`, and what the app asks them.
pub struct PullRequestRegistry {
    connectors: Vec<Arc<dyn PrConnector>>,
    remotes: Arc<dyn Remotes>,
    reports: Arc<PrReporter>,
}

/// The connector of each platform.
pub struct Platforms {
    /// GitHub.
    pub github: GitHubConnector,
    /// Azure DevOps.
    pub azure_devops: AzureDevOpsConnector,
    /// GitLab.
    pub gitlab: GitLabConnector,
    /// Bitbucket.
    pub bitbucket: BitbucketConnector,
}

impl PullRequestRegistry {
    /// The registry of the app.
    #[must_use]
    pub fn new(platforms: Platforms, remotes: Arc<dyn Remotes>, reports: Arc<PrReporter>) -> Self {
        // The first that recognizes a text wins, so the order is the original's.
        let connectors: Vec<Arc<dyn PrConnector>> = vec![
            Arc::new(platforms.github),
            Arc::new(platforms.azure_devops),
            Arc::new(platforms.gitlab),
            Arc::new(platforms.bitbucket),
        ];
        Self::of(connectors, remotes, reports)
    }

    pub(crate) fn of(
        connectors: Vec<Arc<dyn PrConnector>>,
        remotes: Arc<dyn Remotes>,
        reports: Arc<PrReporter>,
    ) -> Self {
        Self {
            connectors,
            remotes,
            reports,
        }
    }

    fn each(&self) -> impl Iterator<Item = &dyn PrConnector> {
        self.connectors.iter().map(AsRef::as_ref)
    }

    /// `matchesPRCommand(commandDetail)`: whether a command an agent ran may have opened a pull request.
    #[must_use]
    pub fn matches_pr_command(&self, command_detail: &str) -> bool {
        self.each()
            .any(|connector| connector.matches_command(command_detail))
    }

    /// `detectPR(scrollback)`: the last pull request named in what a terminal printed.
    #[must_use]
    pub fn detect_pr(&self, scrollback: &str) -> Option<DetectedPr> {
        self.each().find_map(|connector| connector.extract(scrollback))
    }

    async fn resolve_via<'call>(
        &'call self,
        repo_cwd: &str,
        kind: ResolveKind,
        invoke: impl Fn(&'call dyn PrConnector) -> Supported<'call, Option<ResolvedPr>> + Send,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let remote_urls = self.remotes.read_remote_urls(repo_cwd).await;
        dispatch_resolve(&self.connectors, remote_urls.as_deref(), repo_cwd, kind, invoke).await
    }

    /// `resolvePRForBranch`
    ///
    /// # Errors
    /// When no platform that owns the repository could answer.
    pub async fn resolve_pr_for_branch(
        &self,
        repo_cwd: &str,
        branch_name: &str,
        base_branch: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        self.resolve_via(repo_cwd, ResolveKind::ForBranch, |connector| {
            connector.resolve_for_branch(repo_cwd, branch_name, base_branch, options)
        })
        .await
    }

    /// `resolvePRByNumber`
    ///
    /// # Errors
    /// When no platform that owns the repository could answer.
    pub async fn resolve_pr_by_number(
        &self,
        repo_cwd: &str,
        pr_number: Number,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        self.resolve_via(repo_cwd, ResolveKind::ByNumber, |connector| {
            connector.resolve_by_number(repo_cwd, pr_number, options)
        })
        .await
    }

    /// `resolvePRByCommit`
    ///
    /// # Errors
    /// When no platform that owns the repository could answer.
    pub async fn resolve_pr_by_commit(
        &self,
        repo_cwd: &str,
        commit_sha: &str,
        branch_hint: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        self.resolve_via(repo_cwd, ResolveKind::ByCommit, |connector| {
            connector.resolve_by_commit(repo_cwd, commit_sha, branch_hint, options)
        })
        .await
    }

    /// `pullRequestOwner`: the platform an address is on, and its repository there.
    fn pull_request_owner(&self, url: &str) -> Option<(&dyn PrConnector, String)> {
        self.each().find_map(|connector| {
            let repository = connector.pull_request_repository(url).flatten();
            Some((connector, repository.filter(|repository| !repository.is_empty())?))
        })
    }

    /// `isForeignPullRequest(url, remoteUrls)`: whether it is in a repository that is none of the remotes.
    #[must_use]
    pub fn is_foreign_pull_request(&self, url: &str, remote_urls: Option<&[String]>) -> bool {
        let Some((connector, repository)) = self.pull_request_owner(url) else {
            return false;
        };
        let Some(remotes @ [first, ..]) = remote_urls else {
            return false;
        };
        // A platform that cannot name a remote's repository says nothing.
        connector.remote_repository(first).is_some()
            && !remotes
                .iter()
                .any(|remote| connector.remote_repository(remote).flatten().as_deref() == Some(&repository))
    }

    /// `pullRequestIsForeignTo(url, repoCwd)`
    pub async fn pull_request_is_foreign_to(&self, url: &str, repo_cwd: &str) -> bool {
        let remote_urls = self.remotes.read_remote_urls(repo_cwd).await;
        self.is_foreign_pull_request(url, remote_urls.as_deref())
    }

    /// `resolvePRByUrl`
    ///
    /// # Errors
    /// When no platform knows the address, or the one that does could not answer.
    pub async fn resolve_pr_by_url(
        &self,
        url: &str,
        repo_cwd: &str,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let owner = self.pull_request_owner(url);
        let lookup = owner.and_then(|(connector, _)| connector.resolve_by_url(url, repo_cwd, options));
        match lookup {
            Some(lookup) => lookup.await,
            None => Err(PrError::Unavailable(
                "No connector reads this pull request by its URL.".to_owned(),
            )),
        }
    }

    /// `isConnectorPullRequestUrl(url)`
    #[must_use]
    pub fn is_connector_pull_request_url(&self, url: &str) -> bool {
        self.pull_request_owner(url).is_some()
    }

    /// `commitAnchorSelfVerifies(repoCwd)`: whether every platform that can look up a commit here only
    /// answers with a pull request that owns it.
    pub async fn commit_anchor_self_verifies(&self, repo_cwd: &str) -> bool {
        let Some(remote_urls) = self.remotes.read_remote_urls(repo_cwd).await else {
            return false;
        };
        let owners = select_owning_connectors(&self.connectors, &remote_urls, true);
        // Asking which ones can looks nothing up, because nobody waits for it.
        let mut capable = owners
            .into_iter()
            .filter(|connector| {
                connector
                    .resolve_by_commit(repo_cwd, SENTINEL_SHA, None, PrResolveOptions::default())
                    .is_some()
            })
            .peekable();
        capable.peek().is_some() && capable.all(PrConnector::verifies_commit_ownership)
    }

    /// The remotes, unless there are none.
    async fn remote_urls(&self, repo_cwd: &str) -> Option<Vec<String>> {
        let remote_urls = self.remotes.read_remote_urls(repo_cwd).await;
        remote_urls.filter(|remote_urls| !remote_urls.is_empty())
    }

    /// The platforms of the first remote.
    fn primary_owners(&self, remote_urls: &[String]) -> Vec<&dyn PrConnector> {
        select_owning_connectors(&self.connectors, &remote_urls[..remote_urls.len().min(1)], false)
    }

    /// `commitWebLinks(repoCwd)`
    pub async fn commit_web_links(&self, repo_cwd: &str) -> Option<CommitWebLinks<'_>> {
        let primary = self.remote_urls(repo_cwd).await?.swap_remove(0);
        let connector = *self.primary_owners(std::slice::from_ref(&primary)).first()?;
        Some(CommitWebLinks {
            provider_name: connector.name(),
            connector,
            primary: [primary],
        })
    }

    /// `pullRequestHeadLocation(repoCwd, repository)`
    pub async fn pull_request_head_location(
        &self,
        repo_cwd: &str,
        repository: &str,
    ) -> Option<PullRequestHeadLocation> {
        if repository == UNNAMED_FORK_REPOSITORY {
            return None;
        }
        let remotes = self.remotes.read_remotes(repo_cwd).await?;
        let first = &remotes.first()?.url;
        let owner = *self.primary_owners(std::slice::from_ref(first)).first()?;
        let url = owner
            .head_repository_url(first, repository)
            .filter(|url| !url.is_empty())?;
        let wanted = owner.remote_repository(&url).flatten();
        let matching = wanted.and_then(|wanted| {
            remotes
                .iter()
                .find(|remote| owner.remote_repository(&remote.url).flatten().as_ref() == Some(&wanted))
        });
        Some(match matching {
            Some(remote) => PullRequestHeadLocation::Remote(remote.name.clone()),
            None => PullRequestHeadLocation::Url(url),
        })
    }

    /// `pullRequestBelongsToRepo(repoCwd, prUrl)`: whether an address is under the repository's own page.
    pub async fn pull_request_belongs_to_repo(&self, repo_cwd: &str, pr_url: &str) -> bool {
        static COMMIT_PAGE: LazyLock<JsRegex> =
            LazyLock::new(|| JsRegex::new(r"\/(?:-\/)?commits?\/0{40}$", ""));
        let links = self.commit_web_links(repo_cwd).await;
        let Some(commit_url) = links.and_then(|links| links.url(SENTINEL_SHA)) else {
            return false;
        };
        let repository_url = COMMIT_PAGE.replace(&commit_url, "");
        repository_url != commit_url
            && comparable_web_url(pr_url).starts_with(&format!("{}/", comparable_web_url(&repository_url)))
    }

    /// The platforms that could know the checks of a pull request.
    async fn checks_owners(&self, repo_cwd: &str, pr_url: Option<&str>) -> Vec<&dyn PrConnector> {
        let Some(remote_urls) = self.remote_urls(repo_cwd).await else {
            return Vec::new();
        };
        let pr_url = pr_url.filter(|url| !url.is_empty());
        if pr_url.is_some_and(|url| self.is_foreign_pull_request(url, Some(&remote_urls))) {
            return Vec::new();
        }
        self.primary_owners(&remote_urls)
    }

    /// `listPRChecks`
    ///
    /// # Errors
    /// When the platform could not answer.
    pub async fn list_pr_checks(
        &self,
        repo_cwd: &str,
        pr_number: Number,
        pr_url: Option<&str>,
    ) -> Result<Option<PRChecks>, PrError> {
        let owners = self.checks_owners(repo_cwd, pr_url).await;
        let mut lookups = owners
            .iter()
            .filter_map(|connector| connector.list_checks(repo_cwd, pr_number));
        match lookups.next() {
            Some(lookup) => lookup.await,
            None => Ok(None),
        }
    }

    /// `fetchPRCheckLog`: the last `max_units` UTF-16 units of a check's log.
    ///
    /// # Errors
    /// When the platform could not answer.
    pub async fn fetch_pr_check_log(
        &self,
        repo_cwd: &str,
        pr_number: Number,
        check: &PRCheck,
        max_units: usize,
        pr_url: Option<&str>,
    ) -> Result<Option<String>, PrError> {
        if !check.has_log {
            return Ok(None);
        }
        let owners = self.checks_owners(repo_cwd, pr_url).await;
        let connector = owners
            .iter()
            .find(|connector| connector.list_checks(repo_cwd, pr_number).is_some());
        let lookup =
            connector.and_then(|connector| connector.fetch_check_log(repo_cwd, pr_number, check, max_units));
        match lookup {
            Some(lookup) => lookup.await,
            None => Ok(None),
        }
    }

    /// `createConnector`: the platform that opens pull requests here.
    async fn create_connector(&self, repo_cwd: &str) -> Option<&dyn PrConnector> {
        let nothing = PrCreateInput::default();
        let remote_urls = self.remote_urls(repo_cwd).await?;
        let owners = self.primary_owners(&remote_urls);
        owners
            .into_iter()
            .find(|connector| connector.create_pull_request(repo_cwd, &nothing).is_some())
    }

    /// `createPullRequestAvailability(repoCwd)`. A platform that cannot say what is in the way counts as
    /// having nothing in the way.
    pub async fn create_pull_request_availability(&self, repo_cwd: &str) -> CreatePullRequestAvailability {
        let connector = self.create_connector(repo_cwd).await;
        let reading = connector.and_then(|connector| connector.create_blocked_reason(repo_cwd));
        let blocked = match reading {
            None => None,
            Some(reading) => reading.await.unwrap_or_else(|error| {
                self.reports.report_at("create_blocked_reason", &caught(&error));
                None
            }),
        };
        CreatePullRequestAvailability {
            can_create: connector.is_some(),
            blocked,
        }
    }

    /// `pullRequestSignInsMissing(prUrls)`: for each address that needs one, the server to sign in to.
    pub async fn pull_request_sign_ins_missing(&self, pr_urls: &[String]) -> IndexMap<String, String> {
        let distinct: IndexSet<&String> = pr_urls.iter().collect();
        let reads = distinct.into_iter().map(|pr_url| async move {
            let connector = self
                .each()
                .find(|connector| connector.extract(pr_url).is_some())?;
            let provider = connector
                .sign_in_missing_for(pr_url)?
                .await
                .unwrap_or_else(|error| {
                    self.reports.report_at("sign_in_missing", &caught(&error));
                    None
                });
            Some((pr_url.clone(), provider.filter(|provider| !provider.is_empty())?))
        });
        join_all(reads).await.into_iter().flatten().collect()
    }

    /// `createPullRequest`
    ///
    /// # Errors
    /// When no platform opens pull requests for this repository, or it said no.
    pub async fn create_pull_request(
        &self,
        repo_cwd: &str,
        input: &PrCreateInput,
    ) -> Result<PrCreated, PrError> {
        let connector = self.create_connector(repo_cwd).await;
        match connector.and_then(|connector| connector.create_pull_request(repo_cwd, input)) {
            Some(creating) => creating.await,
            None => Err(PrError::Unavailable(
                "No connector creates pull requests for this repository.".to_owned(),
            )),
        }
    }
}

/// `comparableWebUrl(url)`: an address without what two people write differently.
fn comparable_web_url(url: &str) -> String {
    static SCHEME: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^[a-z]+:\/\/", "i"));
    static WWW: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^www\.", "i"));
    let trimmed = js::trim(url);
    let decoded = js::decode_uri_component(trimmed).unwrap_or_else(|| trimmed.to_owned());
    let bare = SCHEME.replace(&decoded, "");
    let bare = WWW.replace(&bare, "");
    bare.trim_end_matches('/').to_lowercase()
}

#[cfg(test)]
mod tests;
