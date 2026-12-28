//! `pr-connector.ts`: what a platform can do with pull requests.

use futures_util::future::BoxFuture;
pub use kangentic_boards_shared::shared::unclassified_defect::PrLookupCaller;
use kangentic_shared_types::{
    Number, PRCheck, PRChecks, PRCreateBlock, PRHead, PRMergeReadiness, PRState,
    UNNAMED_FORK_REPOSITORY,
};

use super::errors::PrError;

/// `forkRepositoryOf`: the fork a pull request comes from, or `None` when it comes from no fork.
#[must_use]
pub fn fork_repository_of(
    is_cross_repository: Option<bool>,
    named: Option<&str>,
) -> Option<String> {
    is_cross_repository.unwrap_or(false).then(|| {
        named
            .filter(|named| !named.is_empty())
            .unwrap_or(UNNAMED_FORK_REPOSITORY)
            .to_owned()
    })
}

/// `DetectedPR`: a pull request found in text.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedPr {
    /// Its address.
    pub url: String,
    /// Its number.
    pub number: Number,
}

/// `ResolvedPR`: a pull request as its platform describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedPr {
    /// Its address.
    pub url: String,
    /// Its number.
    pub number: Number,
    /// Open, a draft, merged or closed.
    pub state: PRState,
    /// The branch it merges into.
    pub base_ref_name: Option<String>,
    /// When it last changed.
    pub updated_at: Option<String>,
    /// Whether it can merge.
    pub merge_readiness: Option<PRMergeReadiness>,
    /// Where its commits live.
    pub head: Option<PRHead>,
}

/// `PRResolveOptions`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PrResolveOptions {
    /// Who asks, for a report.
    pub lookup_caller: Option<PrLookupCaller>,
    /// Whether a pull request the user may merge past its rules counts as ready.
    pub bypass_counts_as_ready: Option<bool>,
}

/// `PRCreateInput`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrCreateInput {
    /// The branch with the work.
    pub head: String,
    /// The branch to merge into.
    pub base: String,
    /// The title.
    pub title: String,
    /// The description.
    pub body: String,
    /// Whether it opens as a draft.
    pub draft: bool,
}

/// `PRCreated`
#[derive(Debug, Clone, PartialEq)]
pub struct PrCreated {
    /// Its number.
    pub number: Number,
    /// Its address.
    pub url: String,
}

/// The answer of a method a connector may lack. `None` says that it has no such method, and nothing runs
/// until the future is awaited.
pub type Supported<'call, T> = Option<BoxFuture<'call, Result<T, PrError>>>;

/// `PRConnector`
pub trait PrConnector: Send + Sync {
    /// Its name in messages.
    fn name(&self) -> &'static str;

    /// Whether one of these remotes is on its platform.
    fn matches_remote(&self, remote_urls: &[String]) -> bool;

    /// Whether a command an agent ran may have opened a pull request here.
    fn matches_command(&self, command_detail: &str) -> bool;

    /// The last pull request named in what a terminal printed.
    fn extract(&self, scrollback: &str) -> Option<DetectedPr>;

    /// The pull request of a branch.
    fn resolve_for_branch<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _branch_name: &'call str,
        _base_branch: Option<&'call str>,
        _options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        None
    }

    /// The pull request with a number.
    fn resolve_by_number<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _pr_number: Number,
        _options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        None
    }

    /// The repository in a pull request's address. The outer `None` says that it has no such method.
    fn pull_request_repository(&self, _url: &str) -> Option<Option<String>> {
        None
    }

    /// The repository in a remote's address. The outer `None` says that it has no such method.
    fn remote_repository(&self, _remote_url: &str) -> Option<Option<String>> {
        None
    }

    /// The address of a fork, written the way `origin` is.
    fn head_repository_url(&self, _origin_url: &str, _repository: &str) -> Option<String> {
        None
    }

    /// The pull request at an address.
    fn resolve_by_url<'call>(
        &'call self,
        _url: &'call str,
        _repo_cwd: &'call str,
        _options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        None
    }

    /// The pull request that holds a commit.
    fn resolve_by_commit<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _commit_sha: &'call str,
        _branch_hint: Option<&'call str>,
        _options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        None
    }

    /// Whether [`Self::resolve_by_commit`] only answers with a pull request that owns the commit.
    fn verifies_commit_ownership(&self) -> bool {
        false
    }

    /// The page of a commit.
    fn commit_web_url(&self, _remote_urls: &[String], _sha: &str) -> Option<String> {
        None
    }

    /// The checks of a pull request.
    fn list_checks<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _pr_number: Number,
    ) -> Supported<'call, Option<PRChecks>> {
        None
    }

    /// The end of a failed check's log.
    fn fetch_check_log<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _pr_number: Number,
        _check: &'call PRCheck,
        _max_units: usize,
    ) -> Supported<'call, Option<String>> {
        None
    }

    /// Opens a pull request.
    fn create_pull_request<'call>(
        &'call self,
        _repo_cwd: &'call str,
        _input: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        None
    }

    /// Why it cannot open one here now.
    fn create_blocked_reason<'call>(
        &'call self,
        _repo_cwd: &'call str,
    ) -> Supported<'call, Option<PRCreateBlock>> {
        None
    }

    /// The server the user has to sign in to before this pull request can be read.
    fn sign_in_missing_for<'call>(
        &'call self,
        _pr_url: &'call str,
    ) -> Supported<'call, Option<String>> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_fork_like_the_original() {
        for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), "fork-repository-of")
        {
            let named: Option<String> = case.argument(1);
            case.assert_returns(&fork_repository_of(case.argument(0), named.as_deref()));
        }
    }
}
