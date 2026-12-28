//! `github-connector.ts`: pull requests on GitHub, through `gh`.

use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use indexmap::IndexMap;
use kangentic_agent_common::clock::Clock;
use kangentic_agent_common::files::Files;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::temp_text_file::with_temp_text_file;
use kangentic_boards_github_issues::{
    GhNamedRepository, GhPlace, GhPrListItem, GhRulesetBypassMode, GitHubClient, NewPullRequest,
};
use kangentic_git_core::Git;
use kangentic_shared_domain::js;
use kangentic_shared_types::{Number, PRCheck, PRChecks, PRHead, PRState};
use tokio::sync::Semaphore;

use super::checks::{actions_job_id, normalize_rollup_checks, strip_actions_log_prefix};
use super::readiness::{ViewerBypass, merge_readiness, needs_bypass_probe, needs_required_checks};
use super::remote::GitHubRemote;
use crate::adapters::{number_of, whole};
use crate::shared::base_history::drop_candidates_sharing_base_history;
use crate::shared::ci_log_tail::tail_raw_log;
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, ResolvedPr, Supported,
    fork_repository_of,
};
use crate::shared::disambiguate::{Candidate, disambiguate_pr_candidates};
use crate::shared::errors::PrError;
use crate::shared::remote_url_path::remote_url_with_repository;
use crate::shared::remotes::Remotes;

const GH_CONCURRENCY: usize = 3;
const BASE_RULE_CACHE_TTL_MS: i64 = 10 * 60_000;
const RULESET_FAILED_READ_TTL_MS: i64 = 2 * 60_000;
const MAX_BASE_RULE_CACHE_ENTRIES: usize = 32;
/// How much of a terminal's text is searched, in UTF-16 units.
const SCAN_WINDOW: usize = 4096;
const NO_REMOTE: &str = "This repository has no GitHub remote.";

static REMOTE: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"(^|\/\/|@)[^/:@]*github[^/:@]*[:/]", "i"));
static COMMAND: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^gh\s+pr\s+(create|view|merge)", ""));
static ANSI_ESCAPE: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"\x1b\[[0-9;]*[a-zA-Z]|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b[^[\]]",
        "",
    )
});
static PULL_REQUEST_URL: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"https:\/\/github\.com\/[^/\s]+\/[^/\s]+\/pull\/(\d+)", ""));
static CREATED_URL: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"https?:\/\/\S+\/pull\/(\d+)", ""));
static PULL_REQUEST_PATH: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"\/pull\/\d+$", ""));

impl Candidate for GhPrListItem {
    fn is_cross_repository(&self) -> bool {
        self.is_cross_repository.unwrap_or_default()
    }

    fn head_ref_name(&self) -> Option<&str> {
        Some(&self.head_ref_name)
    }

    fn base_ref_name(&self) -> Option<&str> {
        Some(&self.base_ref_name)
    }

    fn updated_at(&self) -> Option<&str> {
        Some(&self.updated_at)
    }
}

/// What was read about a base branch, and until when it counts. The oldest goes when it is full.
struct BaseRules<T>(Mutex<IndexMap<String, (T, i64)>>);

impl<T> Default for BaseRules<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> BaseRules<T> {
    fn get(&self, key: &str, now: i64) -> Option<T> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (answer, expires_at) = kept.get(key)?;
        (now < *expires_at).then(|| answer.clone())
    }

    /// `rememberForBase`
    fn remember(&self, key: String, answer: T, expires_at: i64) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.shift_remove(&key);
        if kept.len() >= MAX_BASE_RULE_CACHE_ENTRIES {
            kept.shift_remove_index(0);
        }
        kept.insert(key, (answer, expires_at));
    }
}

/// What the connector works with.
pub struct GitHubConnectorParts {
    /// Runs `gh`.
    pub client: Arc<GitHubClient>,
    /// Says which folders are on a host, and which commits a branch has.
    pub git: Git,
    /// The remotes of a repository.
    pub remotes: Arc<dyn Remotes>,
    /// `Date.now()`
    pub clock: Arc<dyn Clock>,
    /// The disk, for the file with a description.
    pub files: Arc<dyn Files>,
    /// `os.tmpdir()`
    pub temp_directory: String,
}

/// `gitHubPRConnector`
pub struct GitHubConnector {
    parts: GitHubConnectorParts,
    turns: Semaphore,
    required_checks_by_base: BaseRules<Option<Vec<String>>>,
    ruleset_bypass_by_base: BaseRules<ViewerBypass>,
}

/// One pull request, and how to ask about it.
#[derive(Clone, Copy)]
struct Question<'call> {
    repo_cwd: &'call str,
    named: Option<&'call GhNamedRepository>,
    options: PrResolveOptions,
}

impl<'call> Question<'call> {
    fn place(&self) -> GhPlace<'call> {
        self.named
            .map_or(GhPlace::Checkout(self.repo_cwd), GhPlace::Named)
    }
}

fn named_repository(remote: &GitHubRemote) -> GhNamedRepository {
    GhNamedRepository {
        repository: remote.spec(),
        hostname: remote.host.clone(),
    }
}

/// `mapState`
fn state_of(item: &GhPrListItem) -> PRState {
    match item.state.as_str() {
        "MERGED" => PRState::Merged,
        "CLOSED" => PRState::Closed,
        _ if item.is_draft => PRState::Draft,
        _ => PRState::Open,
    }
}

/// The owner and the name of the repository its commits are in.
fn head_repository(item: &GhPrListItem) -> Option<(&str, &str)> {
    let filled = |text: &'_ Option<String>| text.as_deref().is_some_and(|text| !text.is_empty());
    if !filled(&item.head_repository_owner) || !filled(&item.head_repository) {
        return None;
    }
    item.head_repository_owner
        .as_deref()
        .zip(item.head_repository.as_deref())
}

/// `headOf`
fn head_of(item: &GhPrListItem, maintainer_can_push: Option<bool>) -> Option<PRHead> {
    let sha = item.head_ref_oid.clone().filter(|sha| !sha.is_empty())?;
    let named = head_repository(item)
        .filter(|_| item.is_cross_repository == Some(true))
        .map(|(owner, name)| format!("{owner}/{name}"));
    Some(PRHead {
        sha: Some(sha),
        branch: Some(item.head_ref_name.clone()).filter(|branch| !branch.is_empty()),
        repository: fork_repository_of(item.is_cross_repository, named.as_deref()),
        maintainer_can_push: maintainer_can_push.filter(|_| named.is_some()),
    })
}

/// `toResolvedPR`
fn resolved(
    item: &GhPrListItem,
    bypass: Option<&ViewerBypass>,
    required_contexts: Option<&[String]>,
    maintainer_can_push: Option<bool>,
) -> ResolvedPr {
    ResolvedPr {
        url: item.url.clone(),
        number: Number::new(item.number as f64),
        state: state_of(item),
        base_ref_name: Some(item.base_ref_name.clone()),
        updated_at: Some(item.updated_at.clone()),
        merge_readiness: merge_readiness(item, bypass, required_contexts),
        head: head_of(item, maintainer_can_push),
    }
}

fn is_open(item: &GhPrListItem) -> bool {
    item.state == "OPEN"
}

/// `baseCacheKey`
fn base_key(item: &GhPrListItem, repo_cwd: &str) -> String {
    let repository = PULL_REQUEST_PATH.replace(&item.url, "");
    let repository = if repository.is_empty() {
        repo_cwd
    } else {
        &repository
    };
    format!("{repository}\n{}", item.base_ref_name)
}

impl GitHubConnector {
    /// The connector over the app's own parts.
    #[must_use]
    pub fn new(parts: GitHubConnectorParts) -> Self {
        Self {
            parts,
            turns: Semaphore::new(GH_CONCURRENCY),
            required_checks_by_base: BaseRules::default(),
            ruleset_bypass_by_base: BaseRules::default(),
        }
    }

    /// `viaGh`: three at a time, in the order they asked.
    async fn via_gh<T>(
        &self,
        asking: impl Future<Output = Result<T, PrError>>,
    ) -> Result<T, PrError> {
        // It only fails once it is closed, and nothing closes it.
        let _turn = self.turns.acquire().await.ok();
        asking.await
    }

    /// The repository of the first remote.
    async fn primary_remote(&self, repo_cwd: &str) -> Result<GitHubRemote, PrError> {
        let remote_urls = self.parts.remotes.read_remote_urls(repo_cwd).await;
        remote_urls
            .and_then(|urls| GitHubRemote::parse(urls.first()?))
            .ok_or_else(|| PrError::Unavailable(NO_REMOTE.to_owned()))
    }

    /// `githubNamedRepositoryFor`: `gh` cannot look into a folder on a host, so it is told the repository.
    async fn named_repository_for(
        &self,
        repo_cwd: &str,
    ) -> Result<Option<GhNamedRepository>, PrError> {
        if self.parts.git.remote_git_runner_for(repo_cwd).is_none() {
            return Ok(None);
        }
        Ok(Some(named_repository(
            &self.primary_remote(repo_cwd).await?,
        )))
    }

    /// `bypassFor`
    async fn bypass_for(
        &self,
        item: &GhPrListItem,
        question: Question<'_>,
    ) -> Option<ViewerBypass> {
        if question.options.bypass_counts_as_ready != Some(true) || !needs_bypass_probe(item) {
            return None;
        }
        let client = &self.parts.client;
        let probe = client
            .resolve_merge_bypass(question.place(), item.number)
            .await?;
        Some(if probe.viewer_can_merge_as_admin {
            ViewerBypass {
                can_bypass: true,
                required_contexts: probe.required_status_check_contexts,
            }
        } else if probe.branch_has_no_classic_rule {
            self.ruleset_bypass_for(item, question).await
        } else {
            ViewerBypass::NO
        })
    }

    /// `rulesetBypassFor`
    async fn ruleset_bypass_for(
        &self,
        item: &GhPrListItem,
        question: Question<'_>,
    ) -> ViewerBypass {
        let key = base_key(item, question.repo_cwd);
        let now = self.parts.clock.now_ms();
        if let Some(bypass) = self.ruleset_bypass_by_base.get(&key, now) {
            return bypass;
        }
        let answer = self
            .read_ruleset_bypass(&item.base_ref_name, question)
            .await;
        let lifetime = if answer.is_none() {
            RULESET_FAILED_READ_TTL_MS
        } else {
            BASE_RULE_CACHE_TTL_MS
        };
        let bypass = answer.unwrap_or(ViewerBypass::NO);
        self.ruleset_bypass_by_base
            .remember(key, bypass.clone(), now + lifetime);
        bypass
    }

    /// `readRulesetBypass`. `None` when GitHub did not say.
    async fn read_ruleset_bypass(
        &self,
        base_ref_name: &str,
        question: Question<'_>,
    ) -> Option<ViewerBypass> {
        let client = &self.parts.client;
        let rules = client
            .resolve_branch_rules(question.place(), base_ref_name)
            .await?;
        let mut can_bypass = !rules.pull_request_ruleset_ids.is_empty();
        if can_bypass {
            for ruleset_id in rules.merge_blocking_ruleset_ids {
                let answer = client
                    .resolve_ruleset_bypass(question.place(), ruleset_id)
                    .await?;
                can_bypass = matches!(
                    answer.current_user_can_bypass,
                    Some(
                        GhRulesetBypassMode::Always
                            | GhRulesetBypassMode::PullRequestsOnly
                            | GhRulesetBypassMode::Exempt
                    )
                );
                if !can_bypass {
                    break;
                }
            }
        }
        Some(ViewerBypass {
            can_bypass,
            required_contexts: Some(rules.required_status_check_contexts),
        })
    }

    /// `requiredChecksFor`
    async fn required_checks_for(
        &self,
        item: &GhPrListItem,
        question: Question<'_>,
    ) -> Option<Vec<String>> {
        if !needs_required_checks(item) {
            return None;
        }
        let key = base_key(item, question.repo_cwd);
        let now = self.parts.clock.now_ms();
        if let Some(contexts) = self.required_checks_by_base.get(&key, now) {
            return contexts;
        }
        let client = &self.parts.client;
        let answer = client
            .resolve_required_status_checks(question.place(), &item.base_ref_name)
            .await?;
        self.required_checks_by_base.remember(
            key,
            answer.contexts.clone(),
            now + BASE_RULE_CACHE_TTL_MS,
        );
        answer.contexts
    }

    /// `headPushRightFor`: whether the user may push to the fork. `None` when that is not known.
    async fn head_push_right_for(
        &self,
        item: &GhPrListItem,
        question: Question<'_>,
    ) -> Option<bool> {
        if item.is_cross_repository != Some(true) {
            return None;
        }
        if item.maintainer_can_modify? {
            return Some(true);
        }
        head_repository(item)?;
        let client = &self.parts.client;
        let permission = client
            .resolve_head_repository_permission(question.place(), item.number)
            .await?;
        match permission.as_str() {
            "ADMIN" | "MAINTAIN" | "WRITE" => Some(true),
            "TRIAGE" | "READ" => Some(false),
            _ => None,
        }
    }

    /// A pull request with everything it takes further questions to know.
    async fn completed(&self, item: &GhPrListItem, question: Question<'_>) -> ResolvedPr {
        let bypass = self.bypass_for(item, question).await;
        let required_checks = self.required_checks_for(item, question).await;
        let maintainer_can_push = self.head_push_right_for(item, question).await;
        resolved(
            item,
            bypass.as_ref(),
            required_checks.as_deref(),
            maintainer_can_push,
        )
    }

    /// `resolveNumberIn`
    async fn resolve_number_in(
        &self,
        pr_number: Number,
        question: Question<'_>,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let Some(number) = whole(pr_number) else {
            return Ok(None);
        };
        let client = &self.parts.client;
        let found = client
            .resolve_pr_by_number(question.place(), number, question.options.lookup_caller)
            .await?;
        Ok(match found {
            Some(item) => Some(self.completed(&item, question).await),
            None => None,
        })
    }

    async fn find_for_branch(
        &self,
        repo_cwd: &str,
        branch_name: &str,
        base_branch: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let named = self.named_repository_for(repo_cwd).await?;
        let question = Question {
            repo_cwd,
            named: named.as_ref(),
            options,
        };
        let client = &self.parts.client;
        let items = client
            .resolve_pr_by_branch(question.place(), branch_name, options.lookup_caller)
            .await?;
        let best = disambiguate_pr_candidates(&items, is_open, base_branch, Some(branch_name));
        Ok(match best {
            Some(best) => Some(self.completed(best, question).await),
            None => None,
        })
    }

    async fn find_by_commit(
        &self,
        repo_cwd: &str,
        commit_sha: &str,
        branch_hint: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let named = self.named_repository_for(repo_cwd).await?;
        let question = Question {
            repo_cwd,
            named: named.as_ref(),
            options,
        };
        let client = &self.parts.client;
        let mut items = client
            .resolve_pr_by_commit(question.place(), commit_sha, options.lookup_caller)
            .await?;
        items.retain(|item| item.merge_commit_oid.as_deref() != Some(commit_sha));
        let survivors = drop_candidates_sharing_base_history(
            &self.parts.git,
            repo_cwd,
            commit_sha,
            items,
            |item| item.state == "MERGED",
            |item| Some(item.base_ref_name.clone()),
        )
        .await;
        let best = disambiguate_pr_candidates(&survivors, is_open, None, branch_hint);
        Ok(best.map(|best| resolved(best, None, None, None)))
    }

    async fn read_checks(
        &self,
        repo_cwd: &str,
        pr_number: Number,
    ) -> Result<Option<PRChecks>, PrError> {
        let named = self.named_repository_for(repo_cwd).await?;
        let place = named
            .as_ref()
            .map_or(GhPlace::Checkout(repo_cwd), GhPlace::Named);
        let Some(number) = whole(pr_number) else {
            return Ok(None);
        };
        let found = self
            .parts
            .client
            .view_pull_request_checks(place, number)
            .await?;
        Ok(found.map(|pull_request| PRChecks {
            checks: normalize_rollup_checks(&pull_request.status_check_rollup.unwrap_or_default()),
            checks_page_url: Some(format!("{}/checks", pull_request.url)),
            sign_in_required: None,
        }))
    }

    async fn read_check_log(
        &self,
        repo_cwd: &str,
        job_id: &str,
        max_units: usize,
    ) -> Result<Option<String>, PrError> {
        let named = self.named_repository_for(repo_cwd).await?;
        let place = named
            .as_ref()
            .map_or(GhPlace::Checkout(repo_cwd), GhPlace::Named);
        let raw = self.parts.client.view_job_failed_log(place, job_id).await?;
        Ok(raw.map(|raw| tail_raw_log(&raw, strip_actions_log_prefix, max_units)))
    }

    async fn create(
        &self,
        remote: &GitHubRemote,
        input: &PrCreateInput,
    ) -> Result<PrCreated, PrError> {
        let repository = remote.spec();
        let parts = &self.parts;
        let printed = with_temp_text_file(
            Arc::clone(&parts.files),
            &parts.temp_directory,
            &input.body,
            async |body_file: String| {
                let new = NewPullRequest {
                    repository: &repository,
                    head: &input.head,
                    base: &input.base,
                    title: &input.title,
                    body_file: &body_file,
                    draft: input.draft,
                };
                Ok::<_, PrError>(parts.client.create_pull_request(&new).await?)
            },
        )
        .await?;
        let created = CREATED_URL.captures(&printed).and_then(|found| {
            Some((
                number_of(found.get(1)?.as_str())?,
                found.get(0)?.as_str().to_owned(),
            ))
        });
        match created {
            Some((number, url)) => Ok(PrCreated { number, url }),
            None if printed.is_empty() => Err(PrError::CreateRefused {
                output: "gh printed no pull request URL".to_owned(),
            }),
            None => Err(PrError::CreateRefused { output: printed }),
        }
    }
}

impl PrConnector for GitHubConnector {
    fn name(&self) -> &'static str {
        "GitHub"
    }

    fn verifies_commit_ownership(&self) -> bool {
        true
    }

    fn matches_remote(&self, remote_urls: &[String]) -> bool {
        remote_urls.iter().any(|url| REMOTE.is_match(url))
    }

    fn commit_web_url(&self, remote_urls: &[String], sha: &str) -> Option<String> {
        GitHubRemote::first_of(remote_urls).map(|remote| remote.commit_web_url(sha))
    }

    fn matches_command(&self, command_detail: &str) -> bool {
        COMMAND.is_match(command_detail)
    }

    fn extract(&self, scrollback: &str) -> Option<DetectedPr> {
        let clean = ANSI_ESCAPE.replace_all(js::last_units(scrollback, SCAN_WINDOW), "");
        let last = PULL_REQUEST_URL.captures_iter(&clean).last()?;
        Some(DetectedPr {
            url: last.get(0)?.as_str().to_owned(),
            number: number_of(last.get(1)?.as_str())?,
        })
    }

    fn resolve_for_branch<'call>(
        &'call self,
        repo_cwd: &'call str,
        branch_name: &'call str,
        base_branch: Option<&'call str>,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        let finding = self.find_for_branch(repo_cwd, branch_name, base_branch, options);
        Some(Box::pin(self.via_gh(finding)))
    }

    fn resolve_by_number<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(self.via_gh(async move {
            let named = self.named_repository_for(repo_cwd).await?;
            let question = Question {
                repo_cwd,
                named: named.as_ref(),
                options,
            };
            self.resolve_number_in(pr_number, question).await
        })))
    }

    fn pull_request_repository(&self, url: &str) -> Option<Option<String>> {
        Some(GitHubRemote::of_pull_request(url).map(|(remote, _)| remote.key()))
    }

    fn remote_repository(&self, remote_url: &str) -> Option<Option<String>> {
        Some(GitHubRemote::parse(remote_url).map(|remote| remote.key()))
    }

    fn head_repository_url(&self, origin_url: &str, repository: &str) -> Option<String> {
        GitHubRemote::parse(origin_url)?;
        remote_url_with_repository(origin_url, 2, repository)
    }

    fn resolve_by_url<'call>(
        &'call self,
        url: &'call str,
        repo_cwd: &'call str,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let Some((remote, number)) = GitHubRemote::of_pull_request(url) else {
                return Ok(None);
            };
            let named = named_repository(&remote);
            let question = Question {
                repo_cwd,
                named: Some(&named),
                options,
            };
            self.via_gh(self.resolve_number_in(number, question)).await
        }))
    }

    fn resolve_by_commit<'call>(
        &'call self,
        repo_cwd: &'call str,
        commit_sha: &'call str,
        branch_hint: Option<&'call str>,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        let finding = self.find_by_commit(repo_cwd, commit_sha, branch_hint, options);
        Some(Box::pin(self.via_gh(finding)))
    }

    fn list_checks<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
    ) -> Supported<'call, Option<PRChecks>> {
        Some(Box::pin(self.via_gh(self.read_checks(repo_cwd, pr_number))))
    }

    fn fetch_check_log<'call>(
        &'call self,
        repo_cwd: &'call str,
        _pr_number: Number,
        check: &'call PRCheck,
        max_units: usize,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async move {
            match actions_job_id(&check.url) {
                Some(job_id) => {
                    self.via_gh(self.read_check_log(repo_cwd, job_id, max_units))
                        .await
                }
                None => Ok(None),
            }
        }))
    }

    fn create_pull_request<'call>(
        &'call self,
        repo_cwd: &'call str,
        input: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        Some(Box::pin(async move {
            let remote = self.primary_remote(repo_cwd).await?;
            self.via_gh(self.create(&remote, input)).await
        }))
    }
}
