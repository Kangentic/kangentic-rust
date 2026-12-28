//! `azure-devops-connector.ts`: pull requests on Azure DevOps, through `az`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use kangentic_agent_common::files::Files;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_common::shared::temp_text_file::with_temp_text_file;
use kangentic_boards_azure_devops::{
    AzureCreateError, AzureDevOpsClient, AzurePolicyEvaluation, AzurePrItem,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    Number, PRCheck, PRCheckStatus, PRChecks, PRHead, PRMergeReadiness, PRState,
};
use serde::Serialize;
use tokio::sync::Semaphore;

use super::remote::AzureRemote;
use crate::adapters::{number_of, whole};
use crate::shared::ci_log_tail::{strip_log_timestamp, tail_raw_log};
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, ResolvedPr, Supported,
    fork_repository_of,
};
use crate::shared::disambiguate::{Candidate, disambiguate_pr_candidates};
use crate::shared::errors::PrError;
use crate::shared::remote_url_path::{remote_url_with_segments, split_remote_url};
use crate::shared::remotes::Remotes;

const AZ_CONCURRENCY: usize = 2;
/// How much of a terminal's text is searched, in UTF-16 units.
const SCAN_WINDOW: usize = 4096;
const REVIEWER_POLICY_TYPE_IDS: [&str; 2] = [
    "fa4e907d-c16b-4a4c-9dfa-4906e5d171dd",
    "fd2167ab-b0be-447a-8ec8-39368250530e",
];
/// The build policy and the status policy.
const CHECK_POLICY_TYPE_IDS: [&str; 2] = [
    "0609b952-1397-4640-95ec-e00a01b2c241",
    "cbdc66da-9728-4af8-aada-9a5a32e4a226",
];

static COMMAND: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^az\s+repos\s+pr\s+(create|show|update)", ""));
static PULL_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"https:\/\/(?:dev\.azure\.com\/[^/\s]+\/[^/\s]+|[^/\s.]+\.visualstudio\.com\/(?:[^/\s]+\/)?[^/\s]+)\/_git\/[^/\s]+\/pullrequest\/(\d+)",
        "",
    )
});
static BUILD_ID: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"\/_build\/results\?buildId=(\d+)(?:&|$)", ""));

impl Candidate for AzurePrItem {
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

/// What the connector works with.
pub struct AzureDevOpsConnectorParts {
    /// Runs `az`.
    pub client: Arc<AzureDevOpsClient>,
    /// The remotes of a repository.
    pub remotes: Arc<dyn Remotes>,
    /// The disk, for the file with a request.
    pub files: Arc<dyn Files>,
    /// `os.tmpdir()`
    pub temp_directory: String,
}

/// `azureDevOpsPRConnector`
pub struct AzureDevOpsConnector {
    parts: AzureDevOpsConnectorParts,
    turns: Semaphore,
    /// The project a pull request is in, by organization and number.
    project_ids: Mutex<HashMap<(String, u64), String>>,
}

/// What `az` sends to open a pull request.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct NewPullRequest<'input> {
    source_ref_name: String,
    target_ref_name: String,
    title: &'input str,
    description: &'input str,
    is_draft: bool,
}

/// `mapState`
fn state_of(item: &AzurePrItem) -> PRState {
    match item.state.as_str() {
        "completed" => PRState::Merged,
        "abandoned" => PRState::Closed,
        _ if item.is_draft => PRState::Draft,
        _ => PRState::Open,
    }
}

fn is_open(item: &AzurePrItem) -> bool {
    item.state == "active"
}

/// The project's id, when Azure gave one.
fn project_id_of(item: &AzurePrItem) -> Option<&str> {
    item.project_id
        .as_ref()?
        .as_deref()
        .filter(|project_id| !project_id.is_empty())
}

/// `foldPolicyEvaluations`
fn fold_policy_evaluations(evaluations: Option<&[AzurePolicyEvaluation]>) -> PRMergeReadiness {
    let Some(evaluations) = evaluations else {
        return PRMergeReadiness::Unknown;
    };
    let blocking: Vec<&AzurePolicyEvaluation> = evaluations
        .iter()
        .filter(|evaluation| {
            evaluation.is_blocking && evaluation.is_enabled && !evaluation.is_deleted
        })
        .collect();
    let is_one_of = |evaluation: &AzurePolicyEvaluation, statuses: [&str; 2]| {
        statuses.contains(&evaluation.status.as_str())
    };
    let mut rejected = blocking
        .iter()
        .filter(|evaluation| is_one_of(evaluation, ["rejected", "broken"]))
        .peekable();
    if rejected.peek().is_some() {
        return if rejected.any(|evaluation| is_check(evaluation)) {
            PRMergeReadiness::Failing
        } else {
            PRMergeReadiness::Blocked
        };
    }
    let in_flight: Vec<_> = blocking
        .iter()
        .filter(|evaluation| is_one_of(evaluation, ["queued", "running"]))
        .collect();
    let mut checks_in_flight = in_flight
        .iter()
        .filter(|evaluation| !REVIEWER_POLICY_TYPE_IDS.contains(&evaluation.type_id.as_str()))
        .peekable();
    if checks_in_flight.peek().is_some() {
        return if checks_in_flight.any(|evaluation| evaluation.status == "running") {
            PRMergeReadiness::Running
        } else {
            PRMergeReadiness::Queued
        };
    }
    if !in_flight.is_empty() {
        return PRMergeReadiness::Blocked;
    }
    let is_settled = blocking
        .iter()
        .all(|evaluation| is_one_of(evaluation, ["approved", "notApplicable"]));
    if is_settled {
        PRMergeReadiness::Ready
    } else {
        PRMergeReadiness::Unknown
    }
}

fn is_check(evaluation: &AzurePolicyEvaluation) -> bool {
    CHECK_POLICY_TYPE_IDS.contains(&evaluation.type_id.as_str())
}

/// `mapMergeReadiness`
fn merge_readiness(
    item: &AzurePrItem,
    policy_verdict: Option<PRMergeReadiness>,
) -> Option<PRMergeReadiness> {
    Some(match item.merge_status.as_ref()?.as_deref() {
        Some("conflicts") => PRMergeReadiness::Conflicting,
        Some("rejectedByPolicy" | "failure") => PRMergeReadiness::Blocked,
        Some("succeeded") => policy_verdict.unwrap_or(PRMergeReadiness::Unknown),
        _ => PRMergeReadiness::Unknown,
    })
}

/// `headOfItem`
fn head_of(item: &AzurePrItem) -> Option<PRHead> {
    let sha = item
        .head_sha
        .clone()
        .flatten()
        .filter(|sha| !sha.is_empty())?;
    let fork = item.fork_repository.as_ref().and_then(Option::as_ref);
    let named = fork.map(|fork| format!("{}/{}", fork.project, fork.name));
    Some(PRHead {
        sha: Some(sha),
        branch: Some(item.head_ref_name.clone()).filter(|branch| !branch.is_empty()),
        repository: fork_repository_of(item.is_cross_repository, named.as_deref()),
        maintainer_can_push: None,
    })
}

/// `toResolvedPR`
fn resolved(
    item: &AzurePrItem,
    remote: &AzureRemote,
    policy_verdict: Option<PRMergeReadiness>,
) -> ResolvedPr {
    let number = Number::new(item.number as f64);
    ResolvedPr {
        url: remote.pull_request_web_url(number),
        number,
        state: state_of(item),
        base_ref_name: Some(item.base_ref_name.clone()),
        updated_at: Some(item.updated_at.clone()),
        merge_readiness: merge_readiness(item, policy_verdict),
        head: head_of(item),
    }
}

/// `buildIdFromResultsUrl`
fn build_id_of(url: &str) -> Option<i64> {
    BUILD_ID.captures(url)?.get(1)?.as_str().parse().ok()
}

/// `policyChecks`: the build and the status policies, as checks.
fn policy_checks(
    evaluations: &[AzurePolicyEvaluation],
    remote: &AzureRemote,
    pull_request_url: &str,
) -> Vec<PRCheck> {
    evaluations
        .iter()
        .filter(|evaluation| {
            evaluation.is_enabled && !evaluation.is_deleted && is_check(evaluation)
        })
        .enumerate()
        .map(|(index, evaluation)| PRCheck {
            id: evaluation
                .evaluation_id
                .clone()
                .unwrap_or_else(|| format!("policy-{index}")),
            name: name_of(evaluation),
            group: None,
            url: evaluation.build_id.map_or_else(
                || pull_request_url.to_owned(),
                |build_id| remote.build_results_url(Number::new(build_id as f64)),
            ),
            status: status_of(evaluation).into(),
            has_log: evaluation.build_id.is_some(),
        })
        .collect()
}

fn name_of(evaluation: &AzurePolicyEvaluation) -> String {
    let status_name = || {
        let name = evaluation
            .status_name
            .as_deref()
            .filter(|name| !name.is_empty())?;
        let genre = evaluation
            .status_genre
            .as_deref()
            .filter(|genre| !genre.is_empty());
        Some(genre.map_or_else(|| name.to_owned(), |genre| format!("{genre}/{name}")))
    };
    evaluation
        .display_name
        .clone()
        .or_else(|| evaluation.build_definition_name.clone())
        .or_else(status_name)
        .or_else(|| evaluation.type_name.clone())
        .unwrap_or_else(|| "Policy".to_owned())
}

/// `policyCheckStatus`
fn status_of(evaluation: &AzurePolicyEvaluation) -> PRCheckStatus {
    match evaluation.status.as_str() {
        "approved" => PRCheckStatus::Passed,
        "rejected" | "broken" => PRCheckStatus::Failed,
        "notApplicable" => PRCheckStatus::Skipped,
        _ => PRCheckStatus::Pending,
    }
}

impl From<AzureCreateError> for PrError {
    fn from(error: AzureCreateError) -> Self {
        match error {
            AzureCreateError::Refused { output } => Self::CreateRefused { output },
            AzureCreateError::NotAsked(error) => error.into(),
        }
    }
}

impl AzureDevOpsConnector {
    /// The connector over the app's own parts.
    #[must_use]
    pub fn new(parts: AzureDevOpsConnectorParts) -> Self {
        Self {
            parts,
            turns: Semaphore::new(AZ_CONCURRENCY),
            project_ids: Mutex::default(),
        }
    }

    /// `viaAz`: two at a time, in the order they asked.
    async fn via_az<T>(
        &self,
        asking: impl Future<Output = Result<T, PrError>>,
    ) -> Result<T, PrError> {
        // It only fails once it is closed, and nothing closes it.
        let _turn = self.turns.acquire().await.ok();
        asking.await
    }

    /// `remoteFor`
    async fn remote_for(&self, repo_cwd: &str) -> Option<AzureRemote> {
        let remote_urls = self.parts.remotes.read_remote_urls(repo_cwd).await?;
        AzureRemote::first_of(&remote_urls)
    }

    /// `policyVerdictFor`
    async fn policy_verdict_for(
        &self,
        item: &AzurePrItem,
        remote: &AzureRemote,
    ) -> Option<PRMergeReadiness> {
        let is_mergeable =
            matches!(&item.merge_status, Some(Some(status)) if status == "succeeded");
        if !is_open(item) || item.is_draft || !is_mergeable {
            return None;
        }
        let project_id = project_id_of(item)?;
        let client = &self.parts.client;
        let evaluations = client
            .resolve_policy_evaluations(&remote.org, project_id, item.number)
            .await;
        Some(fold_policy_evaluations(evaluations.as_deref()))
    }

    /// `resolveIdIn`
    async fn resolve_id_in(
        &self,
        remote: &AzureRemote,
        pr_number: Number,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let Some(number) = whole(pr_number) else {
            return Ok(None);
        };
        let client = &self.parts.client;
        let found = client
            .resolve_pr_by_number(&remote.org, number, options.lookup_caller)
            .await?;
        let Some(item) = found else { return Ok(None) };
        let verdict = self.policy_verdict_for(&item, remote).await;
        Ok(Some(resolved(&item, remote, verdict)))
    }

    async fn find_for_branch(
        &self,
        remote: &AzureRemote,
        branch_name: &str,
        base_branch: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let AzureRemote { org, project, repo } = remote;
        let client = &self.parts.client;
        let items = client
            .resolve_pr_by_branch(org, project, repo, branch_name, options.lookup_caller)
            .await?;
        let best = disambiguate_pr_candidates(&items, is_open, base_branch, Some(branch_name));
        let Some(best) = best else { return Ok(None) };
        let verdict = self.policy_verdict_for(best, remote).await;
        Ok(Some(resolved(best, remote, verdict)))
    }

    async fn find_by_commit(
        &self,
        remote: &AzureRemote,
        commit_sha: &str,
        branch_hint: Option<&str>,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let AzureRemote { org, project, repo } = remote;
        let client = &self.parts.client;
        let items = client
            .resolve_pr_by_commit(org, project, repo, commit_sha, options.lookup_caller)
            .await?;
        let best = disambiguate_pr_candidates(&items, is_open, None, branch_hint);
        Ok(best.map(|best| resolved(best, remote, None)))
    }

    /// `prProjectId`: it never changes, so it is asked for once.
    async fn project_id(&self, organization: &str, number: u64) -> Result<Option<String>, PrError> {
        let key = (organization.to_owned(), number);
        let known = self
            .project_ids
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        if known.is_some() {
            return Ok(known);
        }
        let client = &self.parts.client;
        let item = client
            .resolve_pr_by_number(organization, number, None)
            .await?;
        let project_id = item.as_ref().and_then(project_id_of).map(str::to_owned);
        if let Some(project_id) = &project_id {
            self.project_ids
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(key, project_id.clone());
        }
        Ok(project_id)
    }

    async fn read_checks(
        &self,
        remote: &AzureRemote,
        pr_number: Number,
    ) -> Result<Option<PRChecks>, PrError> {
        let Some(number) = whole(pr_number) else {
            return Ok(None);
        };
        let Some(project_id) = self.project_id(&remote.org, number).await? else {
            return Ok(None);
        };
        let client = &self.parts.client;
        let evaluations = client
            .resolve_policy_evaluations(&remote.org, &project_id, number)
            .await;
        Ok(evaluations.map(|evaluations| {
            let url = remote.pull_request_web_url(pr_number);
            PRChecks {
                checks: policy_checks(&evaluations, remote, &url),
                checks_page_url: Some(url),
                sign_in_required: None,
            }
        }))
    }

    /// The end of the last failed step's log.
    async fn read_check_log(
        &self,
        remote: &AzureRemote,
        pr_number: Number,
        build_id: i64,
        max_units: usize,
    ) -> Result<Option<String>, PrError> {
        let Some(number) = whole(pr_number) else {
            return Ok(None);
        };
        let Some(project_id) = self.project_id(&remote.org, number).await? else {
            return Ok(None);
        };
        let client = &self.parts.client;
        let steps = client
            .resolve_failed_build_steps(&remote.org, &project_id, build_id)
            .await?;
        let Some(step) = steps.as_deref().and_then(<[_]>::last) else {
            return Ok(None);
        };
        let raw = client
            .fetch_build_log(&remote.org, &project_id, build_id, step.log_id)
            .await?;
        Ok(raw.map(|raw| tail_raw_log(&raw, strip_log_timestamp, max_units)))
    }

    async fn create(
        &self,
        remote: &AzureRemote,
        input: &PrCreateInput,
    ) -> Result<PrCreated, PrError> {
        let request = serde_json::to_string(&NewPullRequest {
            source_ref_name: format!("refs/heads/{}", input.head),
            target_ref_name: format!("refs/heads/{}", input.base),
            title: &input.title,
            description: &input.body,
            is_draft: input.draft,
        })
        .map_err(std::io::Error::from)?;
        let parts = &self.parts;
        let number = with_temp_text_file(
            Arc::clone(&parts.files),
            &parts.temp_directory,
            &request,
            async |body_file: String| {
                let AzureRemote { org, project, repo } = remote;
                let created =
                    parts
                        .client
                        .create_pull_request(org, project, repo, Path::new(&body_file));
                Ok::<_, PrError>(created.await?)
            },
        )
        .await?;
        let number = Number::new(number as f64);
        Ok(PrCreated {
            number,
            url: remote.pull_request_web_url(number),
        })
    }
}

impl PrConnector for AzureDevOpsConnector {
    fn name(&self) -> &'static str {
        "Azure DevOps"
    }

    fn verifies_commit_ownership(&self) -> bool {
        true
    }

    fn matches_remote(&self, remote_urls: &[String]) -> bool {
        AzureRemote::first_of(remote_urls).is_some()
    }

    fn commit_web_url(&self, remote_urls: &[String], sha: &str) -> Option<String> {
        AzureRemote::first_of(remote_urls).map(|remote| remote.commit_web_url(sha))
    }

    fn matches_command(&self, command_detail: &str) -> bool {
        COMMAND.is_match(command_detail)
    }

    fn extract(&self, scrollback: &str) -> Option<DetectedPr> {
        let clean = strip_ansi_control_codes(js::last_units(scrollback, SCAN_WINDOW));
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
        Some(Box::pin(async move {
            let Some(remote) = self.remote_for(repo_cwd).await else {
                return Ok(None);
            };
            self.via_az(self.find_for_branch(&remote, branch_name, base_branch, options))
                .await
        }))
    }

    fn resolve_by_number<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let Some(remote) = self.remote_for(repo_cwd).await else {
                return Ok(None);
            };
            self.via_az(self.resolve_id_in(&remote, pr_number, options))
                .await
        }))
    }

    fn pull_request_repository(&self, url: &str) -> Option<Option<String>> {
        Some(AzureRemote::of_pull_request(url).map(|(remote, _)| remote.key()))
    }

    fn remote_repository(&self, remote_url: &str) -> Option<Option<String>> {
        Some(AzureRemote::parse(remote_url).map(|remote| remote.key()))
    }

    /// `azureHeadRepositoryUrl`
    fn head_repository_url(&self, origin_url: &str, repository: &str) -> Option<String> {
        AzureRemote::parse(origin_url)?;
        let (project, name) = repository.split_once('/')?;
        if project.is_empty() || name.is_empty() || name.contains('/') {
            return None;
        }
        let parts = split_remote_url(origin_url)?;
        let (project, name) = (
            js::encode_uri_component(project),
            js::encode_uri_component(name),
        );
        let is_https = parts
            .segments
            .iter()
            .rev()
            .nth(1)
            .is_some_and(|part| part == "_git");
        if is_https {
            remote_url_with_segments(origin_url, 3, &[project.as_str(), "_git", &name])
        } else {
            remote_url_with_segments(origin_url, 2, &[&project, &name])
        }
    }

    fn resolve_by_url<'call>(
        &'call self,
        url: &'call str,
        _repo_cwd: &'call str,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let Some((remote, number)) = AzureRemote::of_pull_request(url) else {
                return Ok(None);
            };
            self.via_az(self.resolve_id_in(&remote, number, options))
                .await
        }))
    }

    fn resolve_by_commit<'call>(
        &'call self,
        repo_cwd: &'call str,
        commit_sha: &'call str,
        branch_hint: Option<&'call str>,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let Some(remote) = self.remote_for(repo_cwd).await else {
                return Ok(None);
            };
            self.via_az(self.find_by_commit(&remote, commit_sha, branch_hint, options))
                .await
        }))
    }

    fn list_checks<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
    ) -> Supported<'call, Option<PRChecks>> {
        Some(Box::pin(async move {
            let Some(remote) = self.remote_for(repo_cwd).await else {
                return Ok(None);
            };
            self.via_az(self.read_checks(&remote, pr_number)).await
        }))
    }

    fn fetch_check_log<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
        check: &'call PRCheck,
        max_units: usize,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async move {
            let Some(build_id) = build_id_of(&check.url) else {
                return Ok(None);
            };
            let Some(remote) = self.remote_for(repo_cwd).await else {
                return Ok(None);
            };
            self.via_az(self.read_check_log(&remote, pr_number, build_id, max_units))
                .await
        }))
    }

    fn create_pull_request<'call>(
        &'call self,
        repo_cwd: &'call str,
        input: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        Some(Box::pin(async move {
            let remote_urls = self.parts.remotes.read_remote_urls(repo_cwd).await;
            let remote = remote_urls
                .and_then(|urls| AzureRemote::parse(urls.first()?))
                .ok_or_else(|| {
                    PrError::Unavailable("This repository has no Azure DevOps remote.".to_owned())
                })?;
            self.via_az(self.create(&remote, input)).await
        }))
    }
}
