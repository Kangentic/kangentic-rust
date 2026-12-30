//! `bitbucket-connector.ts`: pull requests on Bitbucket Cloud and Data Center, through their REST APIs.

use std::sync::{Arc, LazyLock};

use indexmap::IndexMap;
use jiff::Timestamp;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_boards_bitbucket::{
    BitbucketClient, BitbucketCredential, connected_by_host, http_error_of,
};
use kangentic_boards_shared::error::{BoardError, DefectKind};
use kangentic_boards_shared::shared::unclassified_defect::PrReadProvider;
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    Number, PRCheck, PRCheckStatus, PRChecks, PRCreateBlock, PRCreateBlockKind, PRHead,
    PRMergeReadiness, PRState,
};
use serde_json::{Value, json};

use super::remote::{BitbucketFlavor, BitbucketRemote};
use crate::adapters::number_of;
use crate::adapters::site::{
    Place, Provider, Site, SiteConnectorParts, filled_in, host_of, id_after, needed, number_in,
    present, text_in,
};
use crate::shared::base_history::drop_candidates_sharing_base_history;
use crate::shared::ci_log_tail::{strip_log_timestamp, tail_raw_log};
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, ResolvedPr, Supported,
    fork_repository_of,
};
use crate::shared::disambiguate::{Candidate, disambiguate_pr_candidates};
use crate::shared::errors::PrError;
use crate::shared::remote_url_path::remote_url_with_repository;

const NAME: &str = "Bitbucket";
/// How much of a terminal's text is searched, in UTF-16 units.
const SCAN_WINDOW: usize = 4096;
const BRANCH_CANDIDATE_LIMIT: usize = 100;
const PIPELINE_ID_PREFIX: &str = "pipeline-";
const STATUS_ID_PREFIX: &str = "status-";

static PROVIDER: Provider = Provider {
    name: NAME,
    reported_as: PrReadProvider::Bitbucket,
    refusal_of: http_error_of,
};

static COMMANDS: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
    [
        r"\/2\.0\/repositories\/\S+\/pullrequests",
        r"\/rest\/api\/(?:1\.0|latest)\/(?:projects|users)\/\S+\/pull-requests",
    ]
    .map(|source| JsRegex::new(source, ""))
});
static PULL_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"https?:\/\/[^\s/]+(?:\/[^\s/]+)+?\/pull-requests\/(\d+)(?![\w-])",
        "",
    )
});
static PIPELINE_RESULT_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"^https:\/\/bitbucket\.org\/([^/?#]+)\/([^/?#]+)\/(?:pipelines\/results|addon\/pipelines\/home#!\/results)\/(\d+)(?:[/?#]|$)",
        "i",
    )
});

/// `String(value ?? '').toUpperCase()`
fn upper(value: &Value) -> String {
    value.as_str().unwrap_or_default().to_uppercase()
}

/// `branchOf`
fn branch_of(reference: &Value) -> String {
    let id = || {
        let id = reference["id"].as_str().unwrap_or_default();
        id.strip_prefix("refs/heads/").unwrap_or(id)
    };
    filled_in(&reference["displayId"])
        .unwrap_or_else(id)
        .to_owned()
}

/// The key of the project and the name of the repository, in Data Center's answer.
fn repository_parts(reference: &Value) -> (&str, &str) {
    let repository = &reference["repository"];
    let key = repository["project"]["key"].as_str().unwrap_or_default();
    (key, repository["slug"].as_str().unwrap_or_default())
}

fn web_url_of(remote: &BitbucketRemote, number: Number) -> String {
    format!("{}/pull-requests/{number}", remote.web_url())
}

/// `PullRequestView`: a pull request, whichever of the two products it is on.
#[derive(Debug, Clone)]
struct View {
    number: Option<Number>,
    raw_state: String,
    is_draft: bool,
    head_ref_name: String,
    base_ref_name: String,
    head_sha: Option<String>,
    merge_sha: Option<String>,
    is_cross_repository: bool,
    head_repository: Option<String>,
    url: Option<String>,
    updated_at: Option<String>,
}

impl View {
    /// `viewOfCloud`
    fn of_cloud(raw: &Value, remote: &BitbucketRemote) -> Result<Self, BoardError> {
        let raw = present(raw)?;
        let (source, destination) = (&raw["source"], &raw["destination"]);
        let source_name = source["repository"]["full_name"].as_str();
        let destination_name = destination["repository"]["full_name"].as_str();
        let destination_name = destination_name.map(str::to_lowercase);
        let is_elsewhere = source_name.map(str::to_lowercase) != destination_name;
        let number = number_in(&raw["id"]);
        let own_url = || number.map(|number| web_url_of(remote, number));
        Ok(Self {
            number,
            raw_state: upper(&raw["state"]),
            is_draft: raw["draft"] == true,
            head_ref_name: text_in(&source["branch"]["name"]).unwrap_or_default(),
            base_ref_name: text_in(&destination["branch"]["name"]).unwrap_or_default(),
            head_sha: text_in(&source["commit"]["hash"]),
            merge_sha: text_in(&raw["merge_commit"]["hash"]),
            is_cross_repository: destination_name.is_some() && is_elsewhere,
            head_repository: source_name.filter(|_| is_elsewhere).map(str::to_owned),
            url: text_in(&raw["links"]["html"]["href"]).or_else(own_url),
            updated_at: text_in(&raw["updated_on"]),
        })
    }

    /// `viewOfDataCenter`
    fn of_data_center(raw: &Value, remote: &BitbucketRemote) -> Result<Self, BoardError> {
        let raw = present(raw)?;
        let (from, to) = (&raw["fromRef"], &raw["toRef"]);
        let (source, target) = (repository_parts(from), repository_parts(to));
        let joined = |(key, slug): (&str, &str)| format!("{key}/{slug}").to_lowercase();
        let is_fork = !to["repository"].is_null() && joined(source) != joined(target);
        let is_named = !source.0.is_empty() && !source.1.is_empty();
        let number = number_in(&raw["id"]);
        let own_url = || number.map(|number| web_url_of(remote, number));
        Ok(Self {
            number,
            raw_state: upper(&raw["state"]),
            is_draft: raw["draft"] == true,
            head_ref_name: branch_of(from),
            base_ref_name: branch_of(to),
            head_sha: text_in(&from["latestCommit"]),
            merge_sha: text_in(&raw["properties"]["mergeCommit"]["id"]),
            is_cross_repository: is_fork,
            head_repository: (is_fork && is_named).then(|| format!("{}/{}", source.0, source.1)),
            url: text_in(&raw["links"]["self"][0]["href"]).or_else(own_url),
            updated_at: raw["updatedDate"].as_f64().map(iso_time).transpose()?,
        })
    }

    fn is_open(&self) -> bool {
        self.raw_state == "OPEN"
    }

    fn is_merged(&self) -> bool {
        self.raw_state == "MERGED"
    }

    /// `mapBitbucketState`
    fn state(&self) -> PRState {
        match self.raw_state.as_str() {
            "MERGED" => PRState::Merged,
            "DECLINED" | "SUPERSEDED" => PRState::Closed,
            _ if self.is_draft => PRState::Draft,
            _ => PRState::Open,
        }
    }

    /// `headOfView`
    fn head(&self) -> Option<PRHead> {
        let sha = self.head_sha.clone().filter(|sha| !sha.is_empty())?;
        Some(PRHead {
            sha: Some(sha),
            branch: Some(self.head_ref_name.clone()).filter(|branch| !branch.is_empty()),
            repository: fork_repository_of(
                Some(self.is_cross_repository),
                self.head_repository.as_deref(),
            ),
            maintainer_can_push: None,
        })
    }

    /// `toResolvedPR`
    fn resolved(
        &self,
        merge_readiness: Option<PRMergeReadiness>,
    ) -> Result<ResolvedPr, BoardError> {
        Ok(ResolvedPr {
            url: needed(self.url.clone(), "address")?,
            number: needed(self.number, "number")?,
            state: self.state(),
            base_ref_name: Some(self.base_ref_name.clone()).filter(|base| !base.is_empty()),
            updated_at: self.updated_at.clone().filter(|time| !time.is_empty()),
            merge_readiness,
            head: self.head(),
        })
    }
}

impl Candidate for View {
    fn is_cross_repository(&self) -> bool {
        self.is_cross_repository
    }

    fn head_ref_name(&self) -> Option<&str> {
        Some(&self.head_ref_name)
    }

    fn base_ref_name(&self) -> Option<&str> {
        Some(&self.base_ref_name)
    }

    fn updated_at(&self) -> Option<&str> {
        self.updated_at.as_deref()
    }
}

/// `new Date(milliseconds).toISOString()`
fn iso_time(milliseconds: f64) -> Result<String, BoardError> {
    Timestamp::from_millisecond(milliseconds as i64)
        .map(js::to_iso_string)
        .map_err(|_| BoardError::Defect {
            kind: DefectKind::Range,
            message: "Invalid time value".to_owned(),
        })
}

/// `foldCloudMergeReadiness`. `checks` is `None` when Bitbucket could not tell.
fn fold_cloud(is_draft: bool, checks: Option<&[Value]>, statuses: &[Value]) -> PRMergeReadiness {
    let stopping: Vec<&Value> = checks
        .unwrap_or_default()
        .iter()
        .filter(|check| upper(&check["status"]) != "PASSED" && check["blocking"] != false)
        .collect();
    let evaluated: Vec<&Value> = stopping
        .iter()
        .copied()
        .filter(|check| upper(&check["status"]) != "UNKNOWN")
        .collect();
    let stops_by = |kind: &str| evaluated.iter().any(|check| check["type"] == kind);
    if stops_by("git_mergeability_check") {
        return PRMergeReadiness::Conflicting;
    }
    let states: Vec<String> = statuses
        .iter()
        .map(|status| upper(&status["state"]))
        .collect();
    let has_failed = states
        .iter()
        .any(|state| matches!(state.as_str(), "FAILED" | "STOPPED"));
    if !is_draft && has_failed {
        PRMergeReadiness::Failing
    } else if checks.is_none() {
        PRMergeReadiness::Unknown
    } else if stopping.is_empty() {
        if is_draft {
            PRMergeReadiness::Blocked
        } else {
            PRMergeReadiness::Ready
        }
    } else if evaluated.is_empty() {
        PRMergeReadiness::Unknown
    } else if states.iter().any(|state| state == "INPROGRESS") {
        PRMergeReadiness::Running
    } else if stops_by("merge_queue_check")
        || (states.is_empty() && stops_by("standard_merge_check"))
    {
        PRMergeReadiness::Queued
    } else {
        PRMergeReadiness::Blocked
    }
}

/// `foldDataCenterMergeReadiness`. Either is `null` when the server could not tell.
fn fold_data_center(is_draft: bool, merge: &Value, stats: &Value) -> PRMergeReadiness {
    let count = |key: &str| stats[key].as_f64().unwrap_or_default();
    if merge["conflicted"] == true {
        PRMergeReadiness::Conflicting
    } else if !is_draft && count("failed") + count("cancelled") > 0.0 {
        PRMergeReadiness::Failing
    } else if merge.is_null() {
        PRMergeReadiness::Unknown
    } else if merge["canMerge"] == true {
        if is_draft {
            PRMergeReadiness::Blocked
        } else {
            PRMergeReadiness::Ready
        }
    } else if count("inProgress") > 0.0 {
        PRMergeReadiness::Running
    } else {
        PRMergeReadiness::Blocked
    }
}

/// `latestCloudStatuses`: the newest result of each build.
fn latest_of(statuses: Vec<Value>) -> Result<Vec<Value>, BoardError> {
    let time_of = |status: &Value| text_in(&status["updated_on"]).unwrap_or_default();
    let mut by_key: IndexMap<String, Value> = IndexMap::new();
    for status in statuses {
        let key = key_of(present(&status)?);
        let is_newer = by_key
            .get(&key)
            .is_none_or(|known| js::compare_units(&time_of(&status), &time_of(known)).is_gt());
        if is_newer {
            by_key.insert(key, status);
        }
    }
    Ok(by_key.into_values().collect())
}

/// `status.key ?? status.name ?? ''`
fn key_of(status: &Value) -> String {
    text_in(&status["key"])
        .or_else(|| text_in(&status["name"]))
        .unwrap_or_default()
}

/// `status.name || status.key || 'Build'`
fn name_of(status: &Value) -> String {
    filled_in(&status["name"])
        .or_else(|| filled_in(&status["key"]))
        .unwrap_or("Build")
        .to_owned()
}

/// `bitbucketCheckStatus`
fn status_of(status: &Value) -> PRCheckStatus {
    match upper(&status["state"]).as_str() {
        "SUCCESSFUL" => PRCheckStatus::Passed,
        "FAILED" | "STOPPED" | "CANCELLED" => PRCheckStatus::Failed,
        _ => PRCheckStatus::Pending,
    }
}

/// `pipelineBuildNumberOf`: the number of a build in this repository's own Pipelines.
fn pipeline_build_number(url: &str, remote: &BitbucketRemote) -> Option<String> {
    let found = PIPELINE_RESULT_URL.captures(url)?;
    let is_same = |group: usize, name: &str| {
        let part = found.get(group).map(|part| part.as_str().to_lowercase());
        part == Some(name.to_lowercase())
    };
    let number = found.get(3)?.as_str().to_owned();
    (is_same(1, &remote.owner) && is_same(2, &remote.repo)).then_some(number)
}

/// `cloudCheck` and `dataCenterCheck`. Only a build of this repository's own Pipelines has a log.
fn check_of(status: &Value, fallback_url: &str, pipelines_of: Option<&BitbucketRemote>) -> PRCheck {
    let url = text_in(&status["url"]).unwrap_or_else(|| fallback_url.to_owned());
    let build_number = pipelines_of.and_then(|remote| pipeline_build_number(&url, remote));
    PRCheck {
        has_log: build_number.is_some(),
        id: build_number.map_or_else(
            || format!("{STATUS_ID_PREFIX}{}", key_of(status)),
            |number| format!("{PIPELINE_ID_PREFIX}{number}"),
        ),
        name: name_of(status),
        group: None,
        url,
        status: status_of(status).into(),
    }
}

/// `sameCommit`: Bitbucket cuts some hashes short.
fn is_same_commit(first: Option<&str>, second: &str) -> bool {
    let Some(first) = first else { return false };
    let (shorter, longer) = if first.len() <= second.len() {
        (first, second)
    } else {
        (second, first)
    };
    shorter.len() >= 7 && longer.to_lowercase().starts_with(&shorter.to_lowercase())
}

/// `cloudQueryString`
fn quoted(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn place_of(remote: &BitbucketRemote) -> Result<Place, BoardError> {
    Ok(Place {
        host: host_of(&remote.web_base)?,
        host_name: remote.host_name.clone(),
        web_url: remote.web_url(),
    })
}

/// One repository, with the sign-in for it.
struct Session<'remote> {
    client: Arc<BitbucketClient>,
    remote: &'remote BitbucketRemote,
    route: String,
    host: String,
}

impl Session<'_> {
    /// `pullRequestRoute`
    fn pull_request_route(&self, number: Number) -> String {
        format!("{}/{number}", self.pull_requests_route())
    }

    fn pull_requests_route(&self) -> String {
        let name = if self.client.is_cloud() {
            "pullrequests"
        } else {
            "pull-requests"
        };
        format!("{}/{name}", self.route)
    }

    fn view(&self, raw: &Value) -> Result<View, BoardError> {
        if self.client.is_cloud() {
            View::of_cloud(raw, self.remote)
        } else {
            View::of_data_center(raw, self.remote)
        }
    }

    fn views(&self, raws: &[Value]) -> Result<Vec<View>, BoardError> {
        raws.iter().map(|raw| self.view(raw)).collect()
    }

    fn unlike(&self) -> BoardError {
        BoardError::refusal(format!("{} did not answer like Bitbucket.", self.host))
    }

    /// `cloudStatuses`, the newest of each build.
    async fn statuses(&self, number: Number) -> Result<Vec<Value>, BoardError> {
        let route = format!("{}/statuses", self.pull_request_route(number));
        latest_of(self.client.paginate(&route, &[], None).await?)
    }
}

/// What the connector works with.
pub type BitbucketConnectorParts = SiteConnectorParts<BitbucketCredential>;

/// `bitbucketPRConnector`
pub struct BitbucketConnector {
    site: Site<BitbucketCredential>,
}

impl BitbucketConnector {
    /// The connector over the app's own parts.
    #[must_use]
    pub fn new(parts: BitbucketConnectorParts) -> Self {
        Self {
            site: Site::new(&PROVIDER, parts),
        }
    }

    fn sites(&self) -> IndexMap<String, String> {
        connected_by_host(&self.site.parts.accounts)
    }

    /// `remoteFor`
    async fn remote_for(&self, repo_cwd: &str) -> Option<BitbucketRemote> {
        let remote_urls = self.site.parts.remotes.read_remote_urls(repo_cwd).await?;
        BitbucketRemote::first_of(&remote_urls, &self.sites())
    }

    /// `primaryRemoteFor`: the first remote only, which is the one a push goes to.
    async fn primary_remote_for(&self, repo_cwd: &str) -> Option<BitbucketRemote> {
        let remote_urls = self.site.parts.remotes.read_remote_urls(repo_cwd).await?;
        BitbucketRemote::parse(remote_urls.first()?, &self.sites())
    }

    fn session<'remote>(
        &self,
        credential: &BitbucketCredential,
        remote: &'remote BitbucketRemote,
    ) -> Result<Session<'remote>, BoardError> {
        Ok(Session {
            client: Arc::new(BitbucketClient::new(&self.site.parts.accounts, credential)),
            remote,
            route: remote.route(),
            host: host_of(&remote.web_base)?,
        })
    }

    /// A session on a repository that this sign-in can open.
    async fn open<'remote>(
        &self,
        credential: &BitbucketCredential,
        remote: &'remote BitbucketRemote,
    ) -> Result<Session<'remote>, PrError> {
        let session = self.session(credential, remote)?;
        let (client, route) = (Arc::clone(&session.client), session.route.clone());
        let read = async move { client.request(&route, &[]).await.map(drop) };
        let key = format!(
            "{}\0{}\0{}",
            session.client.site(),
            session.route,
            credential.saved_at
        );
        let named = format!("repository {}/{}", remote.owner, remote.repo);
        self.site
            .ensure_visible(key, &named, &session.host, read)
            .await?;
        Ok(session)
    }

    /// `pullRequest`. `None` when the repository has none with this number.
    async fn pull_request(
        &self,
        session: &Session<'_>,
        number: Number,
    ) -> Result<Option<View>, BoardError> {
        let route = session.pull_request_route(number);
        match session.client.request(&route, &[]).await {
            Ok(answer) if answer.data["id"].is_number() => session.view(&answer.data).map(Some),
            Ok(_) => Err(session.unlike()),
            Err(error) if self.site.is_not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// `cloudReadiness`
    async fn cloud_readiness(
        &self,
        session: &Session<'_>,
        view: &View,
    ) -> Result<PRMergeReadiness, BoardError> {
        let number = needed(view.number, "number")?;
        let route = format!("{}/mergeability/checks", session.pull_request_route(number));
        let checks = match session.client.paginate(&route, &[], None).await {
            Ok(checks) => Some(checks),
            Err(error) if http_error_of(&error).is_some_and(|refusal| refusal.status >= 500) => {
                None
            }
            Err(error) => return Err(error),
        };
        let statuses = session.statuses(number).await?;
        let mut rows = checks.iter().flatten();
        rows.try_for_each(|check| present(check).map(drop))?;
        Ok(fold_cloud(view.is_draft, checks.as_deref(), &statuses))
    }

    /// `dataCenterReadiness`
    async fn data_center_readiness(
        &self,
        session: &Session<'_>,
        view: &View,
    ) -> Result<PRMergeReadiness, BoardError> {
        let number = needed(view.number, "number")?;
        let route = format!("{}/merge", session.pull_request_route(number));
        let merge = match session.client.request(&route, &[]).await {
            Ok(answer) => answer.data,
            Err(error) if self.site.has_status(&error, &[409]) => Value::Null,
            Err(error) => return Err(error),
        };
        let stats = match view.head_sha.as_deref().filter(|sha| !sha.is_empty()) {
            None => Value::Null,
            Some(sha) => {
                let sha = js::encode_uri_component(sha);
                let path = format!("/rest/build-status/1.0/commits/stats/{sha}");
                match session.client.request_on_site(&path, &[]).await {
                    Ok(answer) => answer.data,
                    Err(error) if self.site.is_not_found(&error) => Value::Null,
                    Err(error) => return Err(error),
                }
            }
        };
        Ok(fold_data_center(view.is_draft, &merge, &stats))
    }

    /// `resolved`
    async fn resolved(&self, session: &Session<'_>, view: &View) -> Result<ResolvedPr, PrError> {
        let readiness = if !view.is_open() {
            None
        } else if session.client.is_cloud() {
            Some(self.cloud_readiness(session, view).await?)
        } else {
            Some(self.data_center_readiness(session, view).await?)
        };
        Ok(view.resolved(readiness)?)
    }

    async fn find_by_number(
        &self,
        remote: &BitbucketRemote,
        stage: &'static str,
        number: Number,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let find = async |credential: BitbucketCredential| {
            let session = self.open(&credential, remote).await?;
            match self.pull_request(&session, number).await? {
                Some(view) => self.resolved(&session, &view).await.map(Some),
                None => Ok(None),
            }
        };
        let caller = options.lookup_caller;
        self.site.ask(&place_of(remote)?, stage, caller, find).await
    }

    async fn find_for_branch(
        &self,
        session: &Session<'_>,
        branch_name: &str,
        base_branch: Option<&str>,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let query = if session.client.is_cloud() {
            let mut query = vec![("q", format!("source.branch.name = {}", quoted(branch_name)))];
            let states = ["OPEN", "MERGED", "DECLINED", "SUPERSEDED"];
            query.extend(states.map(|state| ("state", state.to_owned())));
            query.push(("sort", "-updated_on".to_owned()));
            query
        } else {
            vec![
                ("at", format!("refs/heads/{branch_name}")),
                ("direction", "OUTGOING".to_owned()),
                ("state", "ALL".to_owned()),
                ("order", "NEWEST".to_owned()),
            ]
        };
        let route = session.pull_requests_route();
        let raws = session
            .client
            .paginate(&route, &query, Some(BRANCH_CANDIDATE_LIMIT))
            .await?;
        let views = session.views(&raws)?;
        match disambiguate_pr_candidates(&views, View::is_open, base_branch, Some(branch_name)) {
            Some(best) => self.resolved(session, best).await.map(Some),
            None => Ok(None),
        }
    }

    /// `pullRequestsForCommit`. `None` when the server does not know the commit.
    async fn for_commit(
        &self,
        session: &Session<'_>,
        commit_sha: &str,
    ) -> Result<Option<Vec<View>>, PrError> {
        let sha = js::encode_uri_component(commit_sha);
        let raws = if session.client.is_cloud() {
            let route = format!("{}/commit/{sha}/pullrequests", session.route);
            let query = [("pagelen", "50".to_owned())];
            match session.client.request(&route, &query).await {
                Ok(answer) if answer.status == 202 => {
                    return Err(PrError::Transient(format!(
                        "{} is still indexing this repository's commits.",
                        session.host
                    )));
                }
                Ok(answer) => match &answer.data["values"] {
                    Value::Array(raws) => Ok(raws.clone()),
                    _ => Err(session.unlike()),
                },
                Err(error) => Err(error),
            }
        } else {
            let route = format!("{}/commits/{sha}/pull-requests", session.route);
            session
                .client
                .paginate(&route, &[], Some(BRANCH_CANDIDATE_LIMIT))
                .await
        };
        match raws {
            Ok(raws) => Ok(Some(session.views(&raws)?)),
            Err(error) if self.site.is_not_found(&error) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    async fn find_by_commit(
        &self,
        session: &Session<'_>,
        repo_cwd: &str,
        commit_sha: &str,
        branch_hint: Option<&str>,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let Some(views) = self.for_commit(session, commit_sha).await? else {
            return Ok(None);
        };
        let is_owned = |view: &View| {
            // Merged without a merge commit, so every branch that started later has this commit too.
            let is_fast_forward = view.is_merged()
                && is_same_commit(view.head_sha.as_deref(), commit_sha)
                && Some(view.head_ref_name.as_str()) != branch_hint;
            !is_same_commit(view.merge_sha.as_deref(), commit_sha) && !is_fast_forward
        };
        let owned = views.into_iter().filter(is_owned).collect();
        let survivors = drop_candidates_sharing_base_history(
            &self.site.parts.git,
            repo_cwd,
            commit_sha,
            owned,
            View::is_merged,
            |view| Some(view.base_ref_name.clone()).filter(|base| !base.is_empty()),
        )
        .await;
        let best = disambiguate_pr_candidates(&survivors, View::is_open, None, branch_hint);
        Ok(best.map(|best| best.resolved(None)).transpose()?)
    }

    async fn read_checks(
        &self,
        session: &Session<'_>,
        number: Number,
    ) -> Result<Option<PRChecks>, PrError> {
        let Some(view) = self.pull_request(session, number).await? else {
            return Ok(None);
        };
        let (rows, pipelines_of) = if session.client.is_cloud() {
            (session.statuses(number).await?, Some(session.remote))
        } else {
            let sha = view.head_sha.as_deref().unwrap_or_default();
            (self.data_center_builds(session, sha).await?, None)
        };
        let url = needed(view.url, "address")?;
        let checks = rows.iter().map(|row| check_of(row, &url, pipelines_of));
        Ok(Some(PRChecks {
            checks: checks.collect(),
            checks_page_url: Some(url),
            sign_in_required: None,
        }))
    }

    /// The builds of a commit. A server without that service has none.
    async fn data_center_builds(
        &self,
        session: &Session<'_>,
        sha: &str,
    ) -> Result<Vec<Value>, BoardError> {
        if sha.is_empty() {
            return Ok(Vec::new());
        }
        let path = format!(
            "/rest/build-status/1.0/commits/{}",
            js::encode_uri_component(sha)
        );
        let query = [("limit", "100".to_owned())];
        let mut data = match session.client.request_on_site(&path, &query).await {
            Ok(answer) => answer.data,
            Err(error) if self.site.is_not_found(&error) => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        let Some(Value::Array(builds)) = data.get_mut("values").map(Value::take) else {
            return Ok(Vec::new());
        };
        builds
            .iter()
            .try_for_each(|build| present(build).map(drop))?;
        Ok(builds)
    }

    /// The log of the last failed step, or of the last one when none failed.
    async fn read_log(
        &self,
        session: &Session<'_>,
        build_number: u64,
        max_units: usize,
    ) -> Result<Option<String>, PrError> {
        let route = format!("{}/pipelines/{build_number}", session.route);
        let pipeline = match session.client.request(&route, &[]).await {
            Err(error) if self.site.is_not_found(&error) => return Ok(None),
            answer => answer?.data,
        };
        let Some(uuid) = pipeline["uuid"].as_str() else {
            return Ok(None);
        };
        let route = format!(
            "{}/pipelines/{}",
            session.route,
            js::encode_uri_component(uuid)
        );
        let steps = session
            .client
            .paginate(&format!("{route}/steps"), &[], None)
            .await?;
        let has_failed = |step: &&Value| {
            let result = upper(&step["state"]["result"]["name"]);
            matches!(result.as_str(), "FAILED" | "ERROR" | "STOPPED")
        };
        steps.iter().try_for_each(|step| present(step).map(drop))?;
        let step = steps.iter().rfind(has_failed).or_else(|| steps.last());
        let Some(uuid) = step.and_then(|step| filled_in(&step["uuid"])) else {
            return Ok(None);
        };
        let route = format!("{route}/steps/{}/log", js::encode_uri_component(uuid));
        let raw = session.client.request_text(&route).await?;
        Ok(raw.map(|raw| tail_raw_log(&raw, strip_log_timestamp, max_units)))
    }

    async fn create(
        &self,
        session: &Session<'_>,
        input: &PrCreateInput,
    ) -> Result<PrCreated, PrError> {
        let is_cloud = session.client.is_cloud();
        let body = if is_cloud {
            json!({
                "title": input.title,
                "description": input.body,
                "source": { "branch": { "name": input.head } },
                "destination": { "branch": { "name": input.base } },
                "draft": input.draft,
            })
        } else {
            let repository =
                json!({ "slug": session.remote.repo, "project": { "key": session.remote.owner } });
            json!({
                "title": input.title,
                "description": input.body,
                "fromRef": { "id": format!("refs/heads/{}", input.head), "repository": repository },
                "toRef": { "id": format!("refs/heads/{}", input.base), "repository": repository },
                "draft": input.draft,
            })
        };
        let created = session
            .client
            .send(&session.pull_requests_route(), &body)
            .await;
        let created = created.map_err(|error| self.site.create_error(error))?;
        let created = present(&created)?;
        let number = created["id"].as_f64().map(Number::new).ok_or_else(|| {
            PrError::Transient(format!(
                "{} created the pull request but did not say which.",
                session.host
            ))
        })?;
        let links = &created["links"];
        let href = if is_cloud {
            &links["html"]["href"]
        } else {
            &links["self"][0]["href"]
        };
        Ok(PrCreated {
            number,
            url: text_in(href).unwrap_or_else(|| web_url_of(session.remote, number)),
        })
    }
}

impl PrConnector for BitbucketConnector {
    fn name(&self) -> &'static str {
        NAME
    }

    fn verifies_commit_ownership(&self) -> bool {
        true
    }

    fn matches_remote(&self, remote_urls: &[String]) -> bool {
        BitbucketRemote::first_of(remote_urls, &self.sites()).is_some()
    }

    fn commit_web_url(&self, remote_urls: &[String], sha: &str) -> Option<String> {
        BitbucketRemote::first_of(remote_urls, &self.sites())
            .map(|remote| remote.commit_web_url(sha))
    }

    fn matches_command(&self, command_detail: &str) -> bool {
        COMMANDS
            .iter()
            .any(|pattern| pattern.is_match(command_detail))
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
            let find = async |credential: BitbucketCredential| {
                let session = self.open(&credential, &remote).await?;
                self.find_for_branch(&session, branch_name, base_branch)
                    .await
            };
            let place = place_of(&remote)?;
            self.site
                .ask(&place, "pr_branch", options.lookup_caller, find)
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
            self.find_by_number(&remote, "pr_number", pr_number, options)
                .await
        }))
    }

    fn pull_request_repository(&self, url: &str) -> Option<Option<String>> {
        let parsed = BitbucketRemote::of_pull_request(url, &self.sites());
        Some(parsed.map(|(remote, _)| remote.key()))
    }

    fn remote_repository(&self, remote_url: &str) -> Option<Option<String>> {
        Some(BitbucketRemote::parse(remote_url, &self.sites()).map(|remote| remote.key()))
    }

    fn head_repository_url(&self, origin_url: &str, repository: &str) -> Option<String> {
        BitbucketRemote::parse(origin_url, &self.sites())?;
        remote_url_with_repository(origin_url, 2, repository)
    }

    fn resolve_by_url<'call>(
        &'call self,
        url: &'call str,
        _repo_cwd: &'call str,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let Some((remote, number)) = BitbucketRemote::of_pull_request(url, &self.sites())
            else {
                return Ok(None);
            };
            self.find_by_number(&remote, "pr_url", number, options)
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
            let find = async |credential: BitbucketCredential| {
                let session = self.open(&credential, &remote).await?;
                self.find_by_commit(&session, repo_cwd, commit_sha, branch_hint)
                    .await
            };
            let place = place_of(&remote)?;
            self.site
                .ask(&place, "pr_commit", options.lookup_caller, find)
                .await
        }))
    }

    fn list_checks<'call>(
        &'call self,
        repo_cwd: &'call str,
        pr_number: Number,
    ) -> Supported<'call, Option<PRChecks>> {
        Some(Box::pin(async move {
            let Some(remote) = self.primary_remote_for(repo_cwd).await else {
                return Ok(None);
            };
            let read = async |credential: BitbucketCredential| {
                let session = self.open(&credential, &remote).await?;
                self.read_checks(&session, pr_number).await
            };
            self.site
                .ask(&place_of(&remote)?, "pr_checks", None, read)
                .await
        }))
    }

    fn fetch_check_log<'call>(
        &'call self,
        repo_cwd: &'call str,
        _pr_number: Number,
        check: &'call PRCheck,
        max_units: usize,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async move {
            let Some(build_number) = id_after(PIPELINE_ID_PREFIX, &check.id) else {
                return Ok(None);
            };
            let remote = self.primary_remote_for(repo_cwd).await;
            let Some(remote) = remote.filter(|remote| remote.flavor == BitbucketFlavor::Cloud)
            else {
                return Ok(None);
            };
            let read = async |credential: BitbucketCredential| {
                let session = self.open(&credential, &remote).await?;
                self.read_log(&session, build_number, max_units).await
            };
            self.site
                .ask(&place_of(&remote)?, "pr_log", None, read)
                .await
        }))
    }

    fn create_pull_request<'call>(
        &'call self,
        repo_cwd: &'call str,
        input: &'call PrCreateInput,
    ) -> Supported<'call, PrCreated> {
        Some(Box::pin(async move {
            let remote = self.primary_remote_for(repo_cwd).await.ok_or_else(|| {
                PrError::Unavailable("This repository has no Bitbucket remote.".to_owned())
            })?;
            let create = async |credential: BitbucketCredential| {
                self.create(&self.session(&credential, &remote)?, input)
                    .await
            };
            self.site
                .ask(&place_of(&remote)?, "pr_create", None, create)
                .await
        }))
    }

    /// `createBlockedReasonFor`
    fn create_blocked_reason<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> Supported<'call, Option<PRCreateBlock>> {
        Some(Box::pin(async move {
            let Some(remote) = self.primary_remote_for(repo_cwd).await else {
                return Ok(None);
            };
            let site = &self.site;
            let account = site
                .account_for(&remote.web_url(), Some(&remote.host_name))
                .await;
            let is_usable = account.is_some_and(|account| !site.was_refused(&account));
            Ok((!is_usable).then(|| PRCreateBlock {
                kind: PRCreateBlockKind::SignInMissing,
                provider: NAME.to_owned(),
            }))
        }))
    }

    fn sign_in_missing_for<'call>(
        &'call self,
        pr_url: &'call str,
    ) -> Supported<'call, Option<String>> {
        Some(Box::pin(async move {
            Ok(self.site.sign_in_missing_for(pr_url).await)
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cloud cuts the hashes in a pull request to twelve characters.
    #[test]
    fn a_hash_that_bitbucket_cut_short_still_names_its_commit() {
        let whole = "0123456789abcdef0123456789abcdef01234567";
        assert!(is_same_commit(Some("0123456789AB"), whole));
        assert!(is_same_commit(Some(whole), "0123456"));
        assert!(!is_same_commit(Some("012345"), whole));
        assert!(!is_same_commit(Some("1123456789ab"), whole));
        assert!(!is_same_commit(None, whole));
    }
}
