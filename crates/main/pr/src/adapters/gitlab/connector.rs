//! `gitlab-connector.ts`: merge requests on GitLab, through its REST API.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use kangentic_agent_common::js_regex::JsRegex;
use kangentic_boards_gitlab::{
    GitLabClient, GitLabCredential, connected_hosts, http_error_of, with_known_scopes,
};
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::unclassified_defect::{
    PrReadProvider, PrReadRun, report_unclassified_defect,
};
use kangentic_shared_domain::js;
use kangentic_shared_domain::terminal::strip_ansi_control_codes;
use kangentic_shared_types::{
    Number, PRCheck, PRCheckStatus, PRChecks, PRCreateBlock, PRCreateBlockKind, PRHead,
    PRMergeReadiness, PRState, UNNAMED_FORK_REPOSITORY,
};
use serde_json::{Value, json};

use super::remote::GitLabRemote;
use crate::adapters::number_of;
use crate::adapters::site::{
    Place, Provider, SEEN_TTL_MS, Site, SiteConnectorParts, filled_in, host_of, id_after, needed,
    number_in, present, text_in,
};
use crate::shared::base_history::drop_candidates_sharing_base_history;
use crate::shared::ci_log_tail::{strip_log_timestamp, tail_raw_log};
use crate::shared::connector::{
    DetectedPr, PrConnector, PrCreateInput, PrCreated, PrResolveOptions, ResolvedPr, Supported,
};
use crate::shared::disambiguate::{Candidate, disambiguate_pr_candidates};
use crate::shared::errors::PrError;
use crate::shared::remote_url_path::remote_url_with_repository;

const NAME: &str = "GitLab";
/// How much of a terminal's text is searched, in UTF-16 units.
const SCAN_WINDOW: usize = 4096;
const DEVELOPER_ACCESS: f64 = 30.0;
const JOB_ID_PREFIX: &str = "job-";
const BRIDGE_ID_PREFIX: &str = "bridge-";
const DRAFT_STATUS: &str = "draft_status";

static PROVIDER: Provider = Provider {
    name: NAME,
    reported_as: PrReadProvider::Gitlab,
    refusal_of: http_error_of,
};

static COMMANDS: LazyLock<[JsRegex; 2]> = LazyLock::new(|| {
    [
        r"^glab\s+mr\s+(create|view|merge|update)",
        r"\/api\/v4\/projects\/\S+\/merge_requests",
    ]
    .map(|source| JsRegex::new(source, ""))
});
static MERGE_REQUEST_URL: LazyLock<JsRegex> = LazyLock::new(|| {
    JsRegex::new(
        r"https?:\/\/[^\s/]+(?:\/[^\s/]+)+?\/-\/merge_requests\/(\d+)",
        "",
    )
});
static RUNNER_LINE_PREFIX: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"^\d{4}-\d{2}-\d{2}T[\d:.]+Z [0-9a-f]{2}[OE][ +]", ""));
static SECTION_MARKER: LazyLock<JsRegex> =
    LazyLock::new(|| JsRegex::new(r"section_(?:start|end):\d+:[^\s]*", "g"));

/// `GitLabMergeRequestRaw`, as much of it as is used.
#[derive(Debug, Clone)]
struct MergeRequest {
    iid: Option<Number>,
    state: String,
    is_draft: bool,
    source_branch: Option<String>,
    target_branch: Option<String>,
    /// The project ids, as they came. A fork that is gone has `null`, which is an id like any other here.
    source_project: Option<Value>,
    target_project: Option<Value>,
    web_url: Option<String>,
    updated_at: Option<String>,
    sha: Option<String>,
    /// The commits that merging made.
    merge_products: [Option<String>; 3],
    allows_collaboration: Option<bool>,
    /// `None` when GitLab sent no such field, `Some(None)` when it is `null`.
    merge_status: Option<Option<String>>,
    has_conflicts: bool,
    head_pipeline: Option<Option<Pipeline>>,
}

#[derive(Debug, Clone)]
struct Pipeline {
    id: Option<Number>,
    status: Option<String>,
    web_url: Option<String>,
}

impl MergeRequest {
    fn read(raw: &Value) -> Result<Self, BoardError> {
        let raw = present(raw)?;
        let is_true = |key: &str| raw[key].as_bool().unwrap_or_default();
        Ok(Self {
            iid: number_in(&raw["iid"]),
            state: text_in(&raw["state"]).unwrap_or_default(),
            is_draft: is_true("draft") || is_true("work_in_progress"),
            source_branch: text_in(&raw["source_branch"]),
            target_branch: text_in(&raw["target_branch"]),
            source_project: raw.get("source_project_id").cloned(),
            target_project: raw.get("target_project_id").cloned(),
            web_url: text_in(&raw["web_url"]),
            updated_at: text_in(&raw["updated_at"]),
            sha: filled_in(&raw["sha"]).map(str::to_owned),
            merge_products: ["merge_commit_sha", "squash_commit_sha", "merged_commit_sha"]
                .map(|key| text_in(&raw[key])),
            allows_collaboration: raw["allow_collaboration"].as_bool(),
            merge_status: raw.get("detailed_merge_status").map(text_in),
            has_conflicts: is_true("has_conflicts"),
            head_pipeline: raw.get("head_pipeline").map(|pipeline| {
                (!pipeline.is_null()).then(|| Pipeline {
                    id: pipeline["id"].as_f64().map(Number::new),
                    status: text_in(&pipeline["status"]),
                    web_url: text_in(&pipeline["web_url"]),
                })
            }),
        })
    }

    /// The project the commits are in, when it is another one.
    fn fork(&self) -> Option<&Value> {
        let (source, target) = (self.source_project.as_ref()?, self.target_project.as_ref()?);
        (source != target).then_some(source)
    }

    fn is_open(&self) -> bool {
        self.state == "opened"
    }

    /// `mapState`
    fn pr_state(&self) -> PRState {
        match self.state.as_str() {
            "merged" => PRState::Merged,
            "closed" | "locked" => PRState::Closed,
            _ if self.is_draft => PRState::Draft,
            _ => PRState::Open,
        }
    }

    /// `foldGitLabMergeReadiness`
    fn merge_readiness(&self) -> Option<PRMergeReadiness> {
        if self.merge_status.is_none() && self.head_pipeline.is_none() {
            return None;
        }
        let status = self.merge_status.as_ref().and_then(Option::as_deref);
        let pipeline = self.head_pipeline.as_ref().and_then(Option::as_ref);
        let pipeline = pipeline.and_then(|pipeline| pipeline.status.as_deref());
        if self.has_conflicts || status == Some("conflict") {
            return Some(PRMergeReadiness::Conflicting);
        }
        let is_red = matches!(pipeline, Some("failed" | "canceled"));
        if is_red && !matches!(status, Some(DRAFT_STATUS | "not_open")) {
            return Some(PRMergeReadiness::Failing);
        }
        let waits_on_ci = matches!(status, Some("ci_still_running" | "ci_must_pass"));
        let waits_on_person = status.is_some_and(waits_on_person);
        if waits_on_ci || waits_on_person {
            if pipeline == Some("running") {
                return Some(PRMergeReadiness::Running);
            }
            if pipeline.is_some_and(is_queued) {
                return Some(PRMergeReadiness::Queued);
            }
        }
        Some(if waits_on_ci {
            if pipeline.is_none() {
                PRMergeReadiness::Queued
            } else {
                PRMergeReadiness::Blocked
            }
        } else if status == Some("mergeable") {
            PRMergeReadiness::Ready
        } else if waits_on_person || status == Some(DRAFT_STATUS) {
            PRMergeReadiness::Blocked
        } else {
            PRMergeReadiness::Unknown
        })
    }

    /// `toResolvedPR`
    fn resolved(&self, head: Option<PRHead>) -> Result<ResolvedPr, BoardError> {
        Ok(ResolvedPr {
            url: needed(self.web_url.clone(), "address")?,
            number: needed(self.iid, "number")?,
            state: self.pr_state(),
            base_ref_name: self.target_branch.clone(),
            updated_at: self.updated_at.clone().filter(|time| !time.is_empty()),
            merge_readiness: self.merge_readiness(),
            head,
        })
    }
}

impl Candidate for MergeRequest {
    fn is_cross_repository(&self) -> bool {
        self.fork().is_some()
    }

    fn head_ref_name(&self) -> Option<&str> {
        self.source_branch.as_deref()
    }

    fn base_ref_name(&self) -> Option<&str> {
        self.target_branch.as_deref()
    }

    fn updated_at(&self) -> Option<&str> {
        self.updated_at.as_deref()
    }
}

/// `PIPELINE_QUEUED`
fn is_queued(pipeline: &str) -> bool {
    matches!(
        pipeline,
        "created"
            | "waiting_for_resource"
            | "preparing"
            | "pending"
            | "scheduled"
            | "waiting_for_callback"
    )
}

/// `WAITS_ON_PERSON_STATUSES`
fn waits_on_person(status: &str) -> bool {
    matches!(
        status,
        "not_approved"
            | "requested_changes"
            | "discussions_not_resolved"
            | "need_rebase"
            | "blocked_status"
            | "external_status_checks"
            | "jira_association_missing"
            | "merge_request_blocked"
            | "merge_time"
            | "security_policy_violations"
            | "security_policy_pipeline_check"
            | "locked_paths"
            | "locked_lfs_files"
            | "title_regex"
            | "commits_status"
    )
}

/// `gitLabCheckStatus`
fn status_of(job: &Value) -> PRCheckStatus {
    match job["status"].as_str() {
        Some("success") => PRCheckStatus::Passed,
        Some("failed") if job["allow_failure"] == true => PRCheckStatus::Skipped,
        Some("failed" | "canceled") => PRCheckStatus::Failed,
        Some("skipped" | "manual") => PRCheckStatus::Skipped,
        _ => PRCheckStatus::Pending,
    }
}

/// `toCheck`. Only a job has a log. A bridge starts the pipeline of another project.
fn check_of(job: &Value, id_prefix: &str, fallback_url: &str) -> Result<PRCheck, BoardError> {
    let job = present(job)?;
    let id = job["id"].as_f64().map(Number::new);
    Ok(PRCheck {
        id: id.map_or_else(|| id_prefix.to_owned(), |id| format!("{id_prefix}{id}")),
        name: text_in(&job["name"]).unwrap_or_default(),
        group: text_in(&job["stage"]),
        url: text_in(&job["web_url"]).unwrap_or_else(|| fallback_url.to_owned()),
        status: status_of(job).into(),
        has_log: id_prefix == JOB_ID_PREFIX,
    })
}

/// `stripGitLabLogLine`: a line as the runner showed it at the end.
pub(super) fn strip_log_line(line: &str) -> String {
    let content = RUNNER_LINE_PREFIX.replace(line, "");
    let content = content.trim_end_matches('\r');
    let shown = content.rsplit('\r').next().unwrap_or(content);
    strip_log_timestamp(&SECTION_MARKER.replace_all(shown, ""))
}

/// `SourceProject`: the fork a merge request comes from.
#[derive(Clone)]
struct SourceProject {
    path: String,
    viewer_can_push: Option<bool>,
}

impl SourceProject {
    /// `None` when GitLab does not name it.
    fn read(raw: &Value) -> Option<Self> {
        let path = filled_in(&raw["path_with_namespace"])?.to_owned();
        let permissions = &raw["permissions"];
        let viewer_can_push = (!permissions.is_null()).then(|| {
            ["project_access", "group_access"].iter().any(|access| {
                let level = permissions[access]["access_level"].as_f64();
                level.is_some_and(|level| level >= DEVELOPER_ACCESS)
            })
        });
        Some(Self {
            path,
            viewer_can_push,
        })
    }
}

/// The forks by server and id, and when each was read. `None` for one that cannot be opened.
type SourceProjects = HashMap<(String, String), (i64, Option<SourceProject>)>;

/// `forkPushRight`
const fn fork_push_right(
    allows_collaboration: Option<bool>,
    viewer_can_push: Option<bool>,
) -> Option<bool> {
    match (allows_collaboration, viewer_can_push) {
        (Some(true), _) | (_, Some(true)) => Some(true),
        (Some(false), Some(false)) => Some(false),
        _ => None,
    }
}

fn place_of(remote: &GitLabRemote) -> Result<Place, BoardError> {
    Ok(Place {
        host: host_of(&remote.origin)?,
        host_name: remote.host_name.clone(),
        web_url: remote.web_url(),
    })
}

/// `projectPathFor`: the project as its server names it, which may live under a path itself.
fn project_path_for(site: &str, remote: &GitLabRemote) -> String {
    let project_url = remote.web_url();
    let base = format!("{}/", site.to_lowercase());
    let is_under = project_url.to_lowercase().starts_with(&base);
    let path = project_url.get(base.len()..).filter(|_| is_under);
    path.unwrap_or(&remote.path).to_owned()
}

/// One project, with the sign-in for it.
struct Session {
    client: Arc<GitLabClient>,
    project_path: String,
    project_route: String,
    host: String,
}

/// What the connector works with.
pub type GitLabConnectorParts = SiteConnectorParts<GitLabCredential>;

/// `gitLabMRConnector`
pub struct GitLabConnector {
    site: Site<GitLabCredential>,
    source_projects: Mutex<SourceProjects>,
}

impl GitLabConnector {
    /// The connector over the app's own parts.
    #[must_use]
    pub fn new(parts: GitLabConnectorParts) -> Self {
        Self {
            site: Site::new(&PROVIDER, parts),
            source_projects: Mutex::default(),
        }
    }

    fn first_remote(&self, remote_urls: &[String]) -> Option<GitLabRemote> {
        GitLabRemote::first_of(remote_urls, &connected_hosts(&self.site.parts.accounts))
    }

    /// `remoteFor`
    async fn remote_for(&self, repo_cwd: &str) -> Option<GitLabRemote> {
        let remote_urls = self.site.parts.remotes.read_remote_urls(repo_cwd).await?;
        self.first_remote(&remote_urls)
    }

    /// `primaryRemoteFor`: the first remote only, which is the one a push goes to.
    async fn primary_remote_for(&self, repo_cwd: &str) -> Option<GitLabRemote> {
        let remote_urls = self.site.parts.remotes.read_remote_urls(repo_cwd).await?;
        self.first_remote(remote_urls.get(..1)?)
    }

    fn session(
        &self,
        credential: &GitLabCredential,
        remote: &GitLabRemote,
    ) -> Result<Session, BoardError> {
        let project_path = project_path_for(&credential.site, remote);
        Ok(Session {
            client: Arc::new(GitLabClient::new(&self.site.parts.accounts, credential)),
            project_route: format!("/projects/{}", js::encode_uri_component(&project_path)),
            project_path,
            host: host_of(&remote.origin)?,
        })
    }

    /// A session on a project that this sign-in can open.
    async fn open(
        &self,
        credential: &GitLabCredential,
        remote: &GitLabRemote,
    ) -> Result<Session, PrError> {
        let session = self.session(credential, remote)?;
        let (client, route) = (Arc::clone(&session.client), session.project_route.clone());
        let read = async move { client.request(&route, &[]).await.map(drop) };
        let key = format!("{}\0{}", session.client.base(), session.project_path);
        let named = format!("project {}", session.project_path);
        self.site
            .ensure_visible(key, &named, &session.host, read)
            .await?;
        Ok(session)
    }

    /// `sourceProject`
    async fn source_project(
        &self,
        session: &Session,
        project_id: &Value,
    ) -> Result<Option<SourceProject>, BoardError> {
        let key = (session.client.base().to_owned(), project_id.to_string());
        let known = self
            .source_projects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned();
        if let Some((read_at, project)) = known
            && self.site.now() - read_at < SEEN_TTL_MS
        {
            return Ok(project);
        }
        let route = format!("/projects/{}", key.1);
        let project = match session.client.request(&route, &[]).await {
            Ok(answer) => SourceProject::read(&answer.data),
            Err(error) if self.site.has_status(&error, &[403, 404]) => None,
            Err(error) => return Err(error),
        };
        let read = (self.site.now(), project.clone());
        self.source_projects
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key, read);
        Ok(project)
    }

    /// `headFor`
    async fn head_of(
        &self,
        session: &Session,
        raw: &MergeRequest,
    ) -> Result<Option<PRHead>, BoardError> {
        let Some(sha) = raw.sha.clone() else {
            return Ok(None);
        };
        let (repository, maintainer_can_push) = match raw.fork() {
            None => (None, None),
            Some(fork) => match self.source_project(session, fork).await? {
                None => (Some(UNNAMED_FORK_REPOSITORY.to_owned()), None),
                Some(project) => {
                    let right = fork_push_right(raw.allows_collaboration, project.viewer_can_push);
                    (Some(project.path), right)
                }
            },
        };
        Ok(Some(PRHead {
            sha: Some(sha),
            branch: raw
                .source_branch
                .clone()
                .filter(|branch| !branch.is_empty()),
            repository,
            maintainer_can_push,
        }))
    }

    /// `mergeRequest`. `None` when the project has none with this number.
    async fn merge_request(
        &self,
        session: &Session,
        iid: Number,
    ) -> Result<Option<MergeRequest>, BoardError> {
        let route = format!("{}/merge_requests/{iid}", session.project_route);
        match session.client.request(&route, &[]).await {
            Ok(answer) if answer.data.is_null() => Ok(None),
            Ok(answer) => MergeRequest::read(&answer.data).map(Some),
            Err(error) if self.site.is_not_found(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn resolved(&self, session: &Session, raw: &MergeRequest) -> Result<ResolvedPr, PrError> {
        Ok(raw.resolved(self.head_of(session, raw).await?)?)
    }

    async fn find_by_number(
        &self,
        remote: &GitLabRemote,
        stage: &'static str,
        iid: Number,
        options: PrResolveOptions,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let find = async |credential: GitLabCredential| {
            let session = self.open(&credential, remote).await?;
            match self.merge_request(&session, iid).await? {
                Some(raw) => self.resolved(&session, &raw).await.map(Some),
                None => Ok(None),
            }
        };
        let caller = options.lookup_caller;
        self.site.ask(&place_of(remote)?, stage, caller, find).await
    }

    async fn find_for_branch(
        &self,
        session: &Session,
        branch_name: &str,
        base_branch: Option<&str>,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let route = format!("{}/merge_requests", session.project_route);
        let query = [
            ("source_branch", branch_name.to_owned()),
            ("state", "all".to_owned()),
            ("per_page", "100".to_owned()),
        ];
        let answer = session.client.request(&route, &query).await?;
        let items = merge_requests_in(session, &answer.data)?;
        let best = disambiguate_pr_candidates(
            &items,
            MergeRequest::is_open,
            base_branch,
            Some(branch_name),
        );
        let Some(best) = best else { return Ok(None) };
        // The list leaves out what tells whether it can merge.
        let full = self
            .merge_request(session, needed(best.iid, "number")?)
            .await?;
        let found = self
            .resolved(session, full.as_ref().unwrap_or(best))
            .await?;
        Ok(Some(found))
    }

    async fn find_by_commit(
        &self,
        session: &Session,
        repo_cwd: &str,
        commit_sha: &str,
        branch_hint: Option<&str>,
    ) -> Result<Option<ResolvedPr>, PrError> {
        let sha = js::encode_uri_component(commit_sha);
        let route = format!(
            "{}/repository/commits/{sha}/merge_requests",
            session.project_route
        );
        let answer = match session.client.request(&route, &[]).await {
            Err(error) if self.site.is_not_found(&error) => return Ok(None),
            answer => answer?,
        };
        let is_owned = |item: &MergeRequest| {
            let is_product = item
                .merge_products
                .iter()
                .any(|product| product.as_deref() == Some(commit_sha));
            // Merged without a merge commit, so every branch that started later has this commit too.
            let is_fast_forward = item.state == "merged"
                && item.sha.as_deref() == Some(commit_sha)
                && item.source_branch.as_deref() != branch_hint;
            !is_product && !is_fast_forward
        };
        let items = merge_requests_in(session, &answer.data)?;
        let owned = items.into_iter().filter(is_owned).collect();
        let survivors = drop_candidates_sharing_base_history(
            &self.site.parts.git,
            repo_cwd,
            commit_sha,
            owned,
            |item: &MergeRequest| item.state == "merged",
            |item| item.target_branch.clone(),
        )
        .await;
        let best = disambiguate_pr_candidates(&survivors, MergeRequest::is_open, None, branch_hint);
        let Some(best) = best else { return Ok(None) };
        Ok(Some(ResolvedPr {
            merge_readiness: None,
            ..best.resolved(None)?
        }))
    }

    async fn read_checks(
        &self,
        session: &Session,
        iid: Number,
    ) -> Result<Option<PRChecks>, PrError> {
        let Some(raw) = self.merge_request(session, iid).await? else {
            return Ok(None);
        };
        let page_url = format!("{}/pipelines", needed(raw.web_url, "address")?);
        let mut checks = Vec::new();
        let pipeline = raw.head_pipeline.flatten();
        if let Some((id, pipeline)) = pipeline.and_then(|pipeline| Some((pipeline.id?, pipeline))) {
            let route = format!("{}/pipelines/{id}", session.project_route);
            let jobs = session
                .client
                .paginate(&format!("{route}/jobs"), &[])
                .await?;
            let bridges = session
                .client
                .paginate(&format!("{route}/bridges"), &[])
                .await?;
            let fallback_url = pipeline.web_url.as_deref().unwrap_or(&page_url);
            for (rows, id_prefix) in [(jobs, JOB_ID_PREFIX), (bridges, BRIDGE_ID_PREFIX)] {
                for row in &rows {
                    checks.push(check_of(row, id_prefix, fallback_url)?);
                }
            }
        }
        Ok(Some(PRChecks {
            checks,
            checks_page_url: Some(page_url),
            sign_in_required: None,
        }))
    }

    async fn create(&self, session: &Session, input: &PrCreateInput) -> Result<PrCreated, PrError> {
        let title = &input.title;
        let title = if input.draft {
            format!("Draft: {title}")
        } else {
            title.clone()
        };
        let body = json!({
            "source_branch": input.head,
            "target_branch": input.base,
            "title": title,
            "description": input.body,
        });
        let route = format!("{}/merge_requests", session.project_route);
        let created = session.client.send(&route, &body).await;
        let created = created.map_err(|error| self.site.create_error(error))?;
        let created = present(&created)?;
        match (created["iid"].as_f64(), text_in(&created["web_url"])) {
            (Some(iid), Some(url)) => Ok(PrCreated {
                number: Number::new(iid),
                url,
            }),
            _ => Err(PrError::Transient(format!(
                "{} created the merge request but did not say which.",
                session.host
            ))),
        }
    }

    /// `createBlockedReasonFor`
    async fn blocked_reason(&self, repo_cwd: &str) -> Option<PRCreateBlock> {
        let remote = self.primary_remote_for(repo_cwd).await?;
        let blocked = |kind| {
            Some(PRCreateBlock {
                kind,
                provider: NAME.to_owned(),
            })
        };
        let site = &self.site;
        let credential = site
            .account_for(&remote.web_url(), Some(&remote.host_name))
            .await;
        let Some(credential) = credential.filter(|credential| !site.was_refused(credential)) else {
            return blocked(PRCreateBlockKind::SignInMissing);
        };
        if credential.scopes.is_none() {
            // It is saved with the sign-in, so the next look knows. Nobody waits for it.
            let (accounts, reports) =
                (site.parts.accounts.clone(), Arc::clone(&site.parts.reports));
            tokio::spawn(async move {
                if let Err(error) = with_known_scopes(&accounts, credential).await {
                    let (provider, run) = (PrReadProvider::Gitlab, PrReadRun::default());
                    report_unclassified_defect(&*reports, &error, provider, "mr_scopes", None, run);
                }
            });
            return None;
        }
        if credential.is_read_only() {
            blocked(PRCreateBlockKind::SignInReadOnly)
        } else {
            None
        }
    }
}

fn merge_requests_in(session: &Session, data: &Value) -> Result<Vec<MergeRequest>, BoardError> {
    let rows = data.as_array().ok_or_else(|| {
        BoardError::refusal(format!("{} did not answer like GitLab.", session.host))
    })?;
    rows.iter().map(MergeRequest::read).collect()
}

impl PrConnector for GitLabConnector {
    fn name(&self) -> &'static str {
        NAME
    }

    fn verifies_commit_ownership(&self) -> bool {
        true
    }

    fn matches_remote(&self, remote_urls: &[String]) -> bool {
        self.first_remote(remote_urls).is_some()
    }

    fn commit_web_url(&self, remote_urls: &[String], sha: &str) -> Option<String> {
        self.first_remote(remote_urls)
            .map(|remote| remote.commit_web_url(sha))
    }

    fn matches_command(&self, command_detail: &str) -> bool {
        COMMANDS
            .iter()
            .any(|pattern| pattern.is_match(command_detail))
    }

    fn extract(&self, scrollback: &str) -> Option<DetectedPr> {
        let clean = strip_ansi_control_codes(js::last_units(scrollback, SCAN_WINDOW));
        let last = MERGE_REQUEST_URL.captures_iter(&clean).last()?;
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
            let find = async |credential: GitLabCredential| {
                let session = self.open(&credential, &remote).await?;
                self.find_for_branch(&session, branch_name, base_branch)
                    .await
            };
            let place = place_of(&remote)?;
            self.site
                .ask(&place, "mr_branch", options.lookup_caller, find)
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
            self.find_by_number(&remote, "mr_number", pr_number, options)
                .await
        }))
    }

    fn pull_request_repository(&self, url: &str) -> Option<Option<String>> {
        let accounts = &self.site.parts.accounts;
        let parsed = GitLabRemote::of_merge_request(url, &connected_hosts(accounts));
        Some(parsed.map(|(remote, _)| remote.key(accounts.connected_sites())))
    }

    fn remote_repository(&self, remote_url: &str) -> Option<Option<String>> {
        let accounts = &self.site.parts.accounts;
        let remote = GitLabRemote::parse(remote_url, &connected_hosts(accounts));
        Some(remote.map(|remote| remote.key(accounts.connected_sites())))
    }

    fn head_repository_url(&self, origin_url: &str, repository: &str) -> Option<String> {
        let hosts = connected_hosts(&self.site.parts.accounts);
        let remote = GitLabRemote::parse(origin_url, &hosts)?;
        remote_url_with_repository(origin_url, remote.path.split('/').count(), repository)
    }

    fn resolve_by_url<'call>(
        &'call self,
        url: &'call str,
        _repo_cwd: &'call str,
        options: PrResolveOptions,
    ) -> Supported<'call, Option<ResolvedPr>> {
        Some(Box::pin(async move {
            let hosts = connected_hosts(&self.site.parts.accounts);
            let Some((remote, iid)) = GitLabRemote::of_merge_request(url, &hosts) else {
                return Ok(None);
            };
            self.find_by_number(&remote, "mr_url", iid, options).await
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
            let find = async |credential: GitLabCredential| {
                let session = self.open(&credential, &remote).await?;
                self.find_by_commit(&session, repo_cwd, commit_sha, branch_hint)
                    .await
            };
            let place = place_of(&remote)?;
            self.site
                .ask(&place, "mr_commit", options.lookup_caller, find)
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
            let read = async |credential: GitLabCredential| {
                let session = self.open(&credential, &remote).await?;
                self.read_checks(&session, pr_number).await
            };
            self.site
                .ask(&place_of(&remote)?, "mr_checks", None, read)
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
            let Some(job_id) = id_after(JOB_ID_PREFIX, &check.id) else {
                return Ok(None);
            };
            let Some(remote) = self.primary_remote_for(repo_cwd).await else {
                return Ok(None);
            };
            let read = async |credential: GitLabCredential| {
                let session = self.open(&credential, &remote).await?;
                let route = format!("{}/jobs/{job_id}/trace", session.project_route);
                let raw = session.client.request_text(&route).await?;
                Ok(raw.map(|raw| tail_raw_log(&raw, strip_log_line, max_units)))
            };
            self.site
                .ask(&place_of(&remote)?, "mr_log", None, read)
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
                PrError::Unavailable("This repository has no GitLab remote.".to_owned())
            })?;
            let create = async |credential: GitLabCredential| {
                self.create(&self.session(&credential, &remote)?, input)
                    .await
            };
            self.site
                .ask(&place_of(&remote)?, "mr_create", None, create)
                .await
        }))
    }

    fn create_blocked_reason<'call>(
        &'call self,
        repo_cwd: &'call str,
    ) -> Supported<'call, Option<PRCreateBlock>> {
        Some(Box::pin(
            async move { Ok(self.blocked_reason(repo_cwd).await) },
        ))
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
