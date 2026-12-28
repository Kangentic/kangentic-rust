//! What the app asks `gh` about pull requests. `pr` makes the board's answers of it.
//!
//! States stay texts here, spelled as GitHub spells them. The original checks none of them, and a new one
//! reaches the code that maps them, which has an answer for it.

use std::time::Duration;

use indexmap::IndexSet;
use serde::Serialize;
use serde_json::Value;

use super::client::{GhPlace, GhRun, GitHubClient, PR_MAX_BUFFER};
use super::failures;
use crate::answer::{filled, parse_json};
use crate::error::BoardError;
use crate::js::{encode_uri_component, trim};
use crate::shared::unclassified_defect::{PrLookupCaller, PrReadRun, start_pr_read_run};

const PR_JSON_FIELDS: &str = concat!(
    "number,url,state,isDraft,headRefName,baseRefName,updatedAt,isCrossRepository,mergeable,mergeStateStatus,",
    "reviewDecision,statusCheckRollup,headRefOid,headRepository,headRepositoryOwner,maintainerCanModify",
);
const CREATE_PR_TIMEOUT: Duration = Duration::from_secs(60);
const JOB_LOG_TIMEOUT: Duration = Duration::from_secs(60);
const JOB_LOG_MAX_BUFFER: usize = 64 * 1024 * 1024;
const BRANCH_RULES_PAGE_SIZE: usize = 100;

const MERGE_BYPASS_QUERY: &str = concat!(
    "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){",
    "pullRequest(number:$number){viewerCanMergeAsAdmin baseRef{branchProtectionRule{",
    "requiredStatusCheckContexts}}}}}",
);
const REQUIRED_STATUS_CHECKS_QUERY: &str = concat!(
    "query($owner:String!,$name:String!,$ref:String!){repository(owner:$owner,name:$name){",
    "ref(qualifiedName:$ref){branchProtectionRule{requiredStatusCheckContexts}}}}",
);
const HEAD_PERMISSION_QUERY: &str = concat!(
    "query($owner:String!,$name:String!,$number:Int!){repository(owner:$owner,name:$name){",
    "pullRequest(number:$number){headRepository{viewerPermission}}}}",
);

/// One check of a pull request: `GhStatusCheckRollupItem`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "__typename", rename_all_fields = "camelCase")]
pub enum GhStatusCheck {
    /// A job of GitHub Actions or of an app.
    CheckRun {
        /// Its name.
        name: String,
        /// `QUEUED`, `IN_PROGRESS`, `COMPLETED`, `WAITING`, `PENDING` or `REQUESTED`.
        status: String,
        /// How it ended: `ACTION_REQUIRED`, `TIMED_OUT`, `CANCELLED`, `FAILURE`, `SUCCESS`, `NEUTRAL`,
        /// `SKIPPED`, `STARTUP_FAILURE` or `STALE`.
        conclusion: Option<String>,
        /// Its page.
        #[serde(skip_serializing_if = "Option::is_none")]
        details_url: Option<String>,
        /// The workflow it is in.
        #[serde(skip_serializing_if = "Option::is_none")]
        workflow_name: Option<String>,
        /// When it started.
        #[serde(skip_serializing_if = "Option::is_none")]
        started_at: Option<String>,
    },
    /// A state another service set on the commit.
    StatusContext {
        /// Its name.
        context: String,
        /// `EXPECTED`, `ERROR`, `FAILURE`, `PENDING` or `SUCCESS`.
        state: String,
        /// Its page.
        #[serde(skip_serializing_if = "Option::is_none")]
        target_url: Option<String>,
        /// When it started.
        #[serde(skip_serializing_if = "Option::is_none")]
        started_at: Option<String>,
    },
    /// Something newer than this app.
    Other,
}

/// The checks of a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhPrChecks {
    /// The pull request's page.
    pub url: String,
    /// The checks, when GitHub named any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_check_rollup: Option<Vec<GhStatusCheck>>,
}

/// A pull request: `GhPrListItem`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhPrListItem {
    /// Its number.
    pub number: u64,
    /// Its page.
    pub url: String,
    /// `OPEN`, `CLOSED` or `MERGED`.
    pub state: String,
    /// Whether it is a draft.
    pub is_draft: bool,
    /// The branch it is from.
    pub head_ref_name: String,
    /// The branch it goes into.
    pub base_ref_name: String,
    /// When it last changed.
    pub updated_at: String,
    /// Whether it comes from another repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_cross_repository: Option<bool>,
    /// The commit that merged it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_commit_oid: Option<String>,
    /// `MERGEABLE`, `CONFLICTING` or `UNKNOWN`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mergeable: Option<String>,
    /// `BEHIND`, `BLOCKED`, `CLEAN`, `DIRTY`, `DRAFT`, `HAS_HOOKS`, `UNKNOWN` or `UNSTABLE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_state_status: Option<String>,
    /// `APPROVED`, `CHANGES_REQUESTED`, `REVIEW_REQUIRED` or nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review_decision: Option<String>,
    /// Its checks.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_check_rollup: Option<Vec<GhStatusCheck>>,
    /// The last commit of its branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_ref_oid: Option<String>,
    /// The name of the repository it comes from, `headRepository.name`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_repository: Option<String>,
    /// The owner of that repository, `headRepositoryOwner.login`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_repository_owner: Option<String>,
    /// Whether those who maintain the repository may push to its branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maintainer_can_modify: Option<bool>,
}

/// Whether a person may merge past the rules of a branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhMergeBypass {
    /// Whether they may.
    pub viewer_can_merge_as_admin: bool,
    /// The checks the branch's own rule asks for. `None` when that is not known.
    pub required_status_check_contexts: Option<Vec<String>>,
    /// Whether GitHub says that the branch has no such rule.
    pub branch_has_no_classic_rule: bool,
}

/// The checks a branch asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GhRequiredStatusChecks {
    /// Their names. `None` when that is not known.
    pub contexts: Option<Vec<String>>,
}

/// What the rulesets of a repository ask of a branch.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhBranchRules {
    /// The rulesets that ask for a pull request.
    pub pull_request_ruleset_ids: Vec<i64>,
    /// The rulesets with a rule that can stop a merge.
    pub merge_blocking_ruleset_ids: Vec<i64>,
    /// The checks they ask for.
    pub required_status_check_contexts: Vec<String>,
}

/// When a person may pass a ruleset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GhRulesetBypassMode {
    /// Always.
    Always,
    /// For a pull request.
    PullRequestsOnly,
    /// The ruleset is not for them.
    Exempt,
    /// Never.
    Never,
}

/// Whether a person may pass a ruleset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GhRulesetBypass {
    /// When. `None` when GitHub did not say.
    pub current_user_can_bypass: Option<GhRulesetBypassMode>,
}

/// A pull request to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewPullRequest<'call> {
    /// The repository.
    pub repository: &'call str,
    /// The branch it is from.
    pub head: &'call str,
    /// The branch it goes into.
    pub base: &'call str,
    /// Its title.
    pub title: &'call str,
    /// The file its text is in.
    pub body_file: &'call str,
    /// Whether it is a draft.
    pub draft: bool,
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

/// `Number.isInteger(value)`, which also takes `7.0`.
fn whole_number(value: &Value) -> Option<i64> {
    const LARGEST_EXACT: f64 = 9_007_199_254_740_991.0;
    let as_float = || {
        value
            .as_f64()
            .filter(|number| number.fract() == 0.0 && number.abs() <= LARGEST_EXACT)
    };
    value
        .as_i64()
        .or_else(|| as_float().map(|number| number as i64))
}

fn read_checks(rollup: &Value) -> Option<Vec<GhStatusCheck>> {
    let read = |check: &Value| {
        let known = |key: &str| text(&check[key]).unwrap_or_default();
        match check["__typename"].as_str() {
            Some("CheckRun") => GhStatusCheck::CheckRun {
                name: known("name"),
                status: known("status"),
                conclusion: text(&check["conclusion"]),
                details_url: text(&check["detailsUrl"]),
                workflow_name: text(&check["workflowName"]),
                started_at: text(&check["startedAt"]),
            },
            Some("StatusContext") => GhStatusCheck::StatusContext {
                context: known("context"),
                state: known("state"),
                target_url: text(&check["targetUrl"]),
                started_at: text(&check["startedAt"]),
            },
            _ => GhStatusCheck::Other,
        }
    };
    Some(rollup.as_array()?.iter().map(read).collect())
}

impl GhPrListItem {
    /// From `gh pr list` and `gh pr view`.
    fn read(item: &Value) -> Self {
        let known = |key: &str| text(&item[key]).unwrap_or_default();
        Self {
            number: item["number"].as_u64().unwrap_or_default(),
            url: known("url"),
            state: known("state"),
            is_draft: item["isDraft"].as_bool().unwrap_or_default(),
            head_ref_name: known("headRefName"),
            base_ref_name: known("baseRefName"),
            updated_at: known("updatedAt"),
            is_cross_repository: item["isCrossRepository"].as_bool(),
            merge_commit_oid: text(&item["mergeCommitOid"]),
            mergeable: text(&item["mergeable"]),
            merge_state_status: text(&item["mergeStateStatus"]),
            review_decision: text(&item["reviewDecision"]),
            status_check_rollup: read_checks(&item["statusCheckRollup"]),
            head_ref_oid: text(&item["headRefOid"]),
            head_repository: text(&item["headRepository"]["name"]),
            head_repository_owner: text(&item["headRepositoryOwner"]["login"]),
            maintainer_can_modify: item["maintainerCanModify"].as_bool(),
        }
    }

    /// `normalizeCommitPull`: from GitHub's REST API, which has other names for the same things.
    fn read_commit_pull(pull: &Value) -> Result<Self, BoardError> {
        if pull.is_null() {
            return Err(BoardError::unexpected_shape("the answer has an empty row"));
        }
        let (head, base) = (&pull["head"], &pull["base"]);
        let head_repository = head["repo"]["full_name"].as_str();
        let base_repository = base["repo"]["full_name"].as_str();
        let is_cross_repository =
            head_repository.is_none_or(|head| base_repository.is_some_and(|base| head != base));
        let mut names = head_repository.unwrap_or_default().split('/');
        let (owner, name) = (names.next(), names.next());
        let named = owner
            .zip(name)
            .filter(|(owner, name)| !owner.is_empty() && !name.is_empty());
        let state = if filled(&pull["merged_at"]).is_some() {
            "MERGED"
        } else if pull["state"] == "closed" {
            "CLOSED"
        } else {
            "OPEN"
        };
        Ok(Self {
            number: pull["number"].as_u64().unwrap_or_default(),
            url: text(&pull["html_url"]).unwrap_or_default(),
            state: state.to_owned(),
            is_draft: pull["draft"].as_bool().unwrap_or_default(),
            head_ref_name: text(&head["ref"]).unwrap_or_default(),
            base_ref_name: text(&base["ref"]).unwrap_or_default(),
            updated_at: text(&pull["updated_at"]).unwrap_or_default(),
            is_cross_repository: Some(is_cross_repository),
            merge_commit_oid: text(&pull["merge_commit_sha"]),
            head_ref_oid: filled(&head["sha"]).map(str::to_owned),
            head_repository: named.map(|(_, name)| name.to_owned()),
            head_repository_owner: named.map(|(owner, _)| owner.to_owned()),
            maintainer_can_modify: pull["maintainer_can_modify"].as_bool(),
            ..Self::default()
        })
    }
}

/// `readRequiredContexts`
fn read_required_contexts(contexts: &Value) -> Option<Vec<String>> {
    contexts.as_array()?.iter().map(text).collect()
}

/// `readBranchRules`. `None` when anything in it is not understood, because a rule that was passed over
/// could be the one that stops the merge.
fn read_branch_rules(rules: &Value) -> Option<GhBranchRules> {
    let rules = rules.as_array()?;
    if rules.len() >= BRANCH_RULES_PAGE_SIZE {
        return None;
    }
    let (mut pull_request, mut blocking) = (IndexSet::new(), IndexSet::new());
    let mut contexts = IndexSet::new();
    for rule in rules {
        let kind = rule["type"].as_str();
        if kind == Some("required_status_checks") {
            for check in rule["parameters"]["required_status_checks"].as_array()? {
                contexts.insert(text(&check["context"])?);
            }
        }
        // Rules that never stop a person who may pass them.
        if let Some(
            "creation"
            | "deletion"
            | "non_fast_forward"
            | "required_status_checks"
            | "copilot_code_review",
        ) = kind
        {
            continue;
        }
        let ruleset_id = whole_number(&rule["ruleset_id"])?;
        blocking.insert(ruleset_id);
        if kind == Some("pull_request") {
            pull_request.insert(ruleset_id);
        }
    }
    Some(GhBranchRules {
        pull_request_ruleset_ids: pull_request.into_iter().collect(),
        merge_blocking_ruleset_ids: blocking.into_iter().collect(),
        required_status_check_contexts: contexts.into_iter().collect(),
    })
}

/// The arguments of a GraphQL question about a repository.
fn graphql(variable: &str, query: &str) -> [String; 10] {
    let flag = if variable.starts_with("number=") {
        "-F"
    } else {
        "-f"
    };
    [
        "api",
        "graphql",
        "-F",
        "owner={owner}",
        "-F",
        "name={repo}",
        flag,
        variable,
        "-f",
        &format!("query={query}"),
    ]
    .map(str::to_owned)
}

impl GitHubClient {
    /// Starts the time of a read, which leaves out the search for `gh`.
    async fn start_read(
        &self,
        caller: Option<PrLookupCaller>,
    ) -> Result<impl Fn() -> PrReadRun + Send + Sync + use<>, BoardError> {
        self.installed().await?;
        Ok(start_pr_read_run(caller))
    }

    /// `resolvePRByBranch`: the pull requests from a branch.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn resolve_pr_by_branch(
        &self,
        place: GhPlace<'_>,
        branch_name: &str,
        caller: Option<PrLookupCaller>,
    ) -> Result<Vec<GhPrListItem>, BoardError> {
        let run = GhRun::new([
            "pr",
            "list",
            "--head",
            branch_name,
            "--state",
            "all",
            "--json",
            PR_JSON_FIELDS,
            "--limit",
            "30",
        ]);
        let parse = |output: &str| {
            let parsed = parse_json(output)?;
            let items = parsed.as_array().into_iter().flatten();
            Ok(items.map(GhPrListItem::read).collect())
        };
        let run = run.at(place).taking(PR_MAX_BUFFER);
        let finished = self.start_read(caller).await?;
        let found = self.read(run, "pr_by_branch", finished, parse).await?;
        Ok(found.unwrap_or_default())
    }

    /// `resolvePRByNumber`. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn resolve_pr_by_number(
        &self,
        place: GhPlace<'_>,
        pr_number: u64,
        caller: Option<PrLookupCaller>,
    ) -> Result<Option<GhPrListItem>, BoardError> {
        let run = GhRun::new([
            "pr",
            "view",
            &pr_number.to_string(),
            "--json",
            PR_JSON_FIELDS,
        ]);
        let run = run.at(place).taking(PR_MAX_BUFFER);
        let parse = |output: &str| {
            let parsed = parse_json(output)?;
            Ok((!parsed.is_null()).then(|| GhPrListItem::read(&parsed)))
        };
        let finished = self.start_read(caller).await?;
        let found = self.read(run, "pr_by_number", finished, parse).await?;
        Ok(found.flatten())
    }

    /// `resolvePRByCommit`: the pull requests a commit is in.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn resolve_pr_by_commit(
        &self,
        place: GhPlace<'_>,
        commit_sha: &str,
        caller: Option<PrLookupCaller>,
    ) -> Result<Vec<GhPrListItem>, BoardError> {
        let run = GhRun::new([
            "api",
            &format!("repos/{{owner}}/{{repo}}/commits/{commit_sha}/pulls"),
        ]);
        let parse = |output: &str| {
            let parsed = parse_json(output)?;
            let pulls = parsed.as_array().into_iter().flatten();
            pulls.map(GhPrListItem::read_commit_pull).collect()
        };
        let finished = self.start_read(caller).await?;
        let found = self
            .read(run.at(place), "pr_by_commit", finished, parse)
            .await?;
        Ok(found.unwrap_or_default())
    }

    /// `viewPullRequestChecks`. `None` when there is no such pull request.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn view_pull_request_checks(
        &self,
        place: GhPlace<'_>,
        pr_number: u64,
    ) -> Result<Option<GhPrChecks>, BoardError> {
        let run = GhRun::new([
            "pr",
            "view",
            &pr_number.to_string(),
            "--json",
            "url,statusCheckRollup",
        ]);
        let run = run.at(place).taking(PR_MAX_BUFFER);
        let parse = |output: &str| {
            let parsed = parse_json(output)?;
            Ok((!parsed.is_null()).then(|| GhPrChecks {
                url: text(&parsed["url"]).unwrap_or_default(),
                status_check_rollup: read_checks(&parsed["statusCheckRollup"]),
            }))
        };
        Ok(self
            .read(run, "pr_checks", PrReadRun::default, parse)
            .await?
            .flatten())
    }

    /// `viewJobFailedLog`: what the failed steps of a job printed. `None` when there is no such job.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn view_job_failed_log(
        &self,
        place: GhPlace<'_>,
        job_id: &str,
    ) -> Result<Option<String>, BoardError> {
        let run = GhRun::new(["run", "view", "--job", job_id, "--log-failed"]);
        let run = run
            .at(place)
            .within(JOB_LOG_TIMEOUT)
            .taking(JOB_LOG_MAX_BUFFER);
        let program = self.installed().await?;
        match self.run(program, run).await {
            Ok(output) => Ok(Some(output.stdout)),
            Err(error) => self.read_failure(&error, "job_log", None, PrReadRun::default()),
        }
    }

    /// `createPullRequest`: the address of the new pull request.
    ///
    /// # Errors
    ///
    /// [`BoardError::PullRequestRefused`] when GitHub says no, or when it could not be asked.
    pub async fn create_pull_request(
        &self,
        new: &NewPullRequest<'_>,
    ) -> Result<String, BoardError> {
        let program = self.installed().await?;
        let mut arguments = vec![
            "pr".to_owned(),
            "create".to_owned(),
            format!("--repo={}", new.repository),
            format!("--head={}", new.head),
            format!("--base={}", new.base),
            format!("--title={}", new.title),
            format!("--body-file={}", new.body_file),
        ];
        if new.draft {
            arguments.push("--draft".to_owned());
        }
        let run = GhRun::new(arguments)
            .within(CREATE_PR_TIMEOUT)
            .taking(PR_MAX_BUFFER);
        match self.run(program, run).await {
            Ok(output) => Ok(trim(&output.stdout).to_owned()),
            Err(error) => Err(failures::create_failure(&error)),
        }
    }

    /// Asks for something a pull request can be shown without. A failure is only an answer that is missing.
    async fn probe(&self, place: GhPlace<'_>, run: GhRun<'_>) -> Option<Result<Value, BoardError>> {
        let program = self.detect().await?;
        Some(match self.run(program, run.at(place)).await {
            Ok(output) => parse_json(&output.stdout),
            Err(error) => Err(error),
        })
    }

    async fn probe_pull_request(
        &self,
        place: GhPlace<'_>,
        pr_number: u64,
        query: &str,
    ) -> Option<Value> {
        if pr_number == 0 {
            return None;
        }
        let run = GhRun::new(graphql(&format!("number={pr_number}"), query));
        match self.probe(place, run).await? {
            Ok(mut parsed) => {
                let pull_request = parsed.pointer_mut("/data/repository/pullRequest");
                Some(pull_request.map(Value::take).unwrap_or_default())
            }
            Err(error) => {
                let message = failures::describe(&error);
                if self.bypass_warnings.is_new(&message) {
                    tracing::warn!(
                        "[github] merge bypass probe failed for PR #{pr_number}, merge readiness stays blocked: {message}"
                    );
                }
                None
            }
        }
    }

    /// `resolveMergeBypass`: whether the user may merge past the branch's rules. `None` when that is not
    /// known.
    pub async fn resolve_merge_bypass(
        &self,
        place: GhPlace<'_>,
        pr_number: u64,
    ) -> Option<GhMergeBypass> {
        let pull_request = self
            .probe_pull_request(place, pr_number, MERGE_BYPASS_QUERY)
            .await?;
        let rule = pull_request["baseRef"].get("branchProtectionRule");
        Some(GhMergeBypass {
            viewer_can_merge_as_admin: pull_request["viewerCanMergeAsAdmin"].as_bool()?,
            required_status_check_contexts: rule
                .and_then(|rule| read_required_contexts(&rule["requiredStatusCheckContexts"])),
            branch_has_no_classic_rule: rule.is_some_and(Value::is_null),
        })
    }

    /// `resolveHeadRepositoryPermission`: what the user may do in the repository a pull request comes from,
    /// in GitHub's words. `None` when that is not known.
    pub async fn resolve_head_repository_permission(
        &self,
        place: GhPlace<'_>,
        pr_number: u64,
    ) -> Option<String> {
        let pull_request = self
            .probe_pull_request(place, pr_number, HEAD_PERMISSION_QUERY)
            .await?;
        text(&pull_request["headRepository"]["viewerPermission"])
    }

    /// `resolveRequiredStatusChecks`: the checks the branch's own rule asks for. `None` when GitHub could not
    /// be asked.
    pub async fn resolve_required_status_checks(
        &self,
        place: GhPlace<'_>,
        base_ref_name: &str,
    ) -> Option<GhRequiredStatusChecks> {
        if base_ref_name.is_empty() || base_ref_name.starts_with('-') {
            return None;
        }
        let reference = format!("ref=refs/heads/{base_ref_name}");
        let run = GhRun::new(graphql(&reference, REQUIRED_STATUS_CHECKS_QUERY));
        match self.probe(place, run).await? {
            Ok(parsed) => {
                let repository = &parsed["data"]["repository"];
                (!repository.is_null()).then(|| GhRequiredStatusChecks {
                    contexts: read_required_contexts(
                        &repository["ref"]["branchProtectionRule"]["requiredStatusCheckContexts"],
                    ),
                })
            }
            Err(error) => {
                let message = failures::describe(&error);
                if self.required_checks_warnings.is_new(&message) {
                    tracing::warn!(
                        "[github] required status checks read failed for base \"{base_ref_name}\", merge readiness keeps GitHub's own verdict: {message}"
                    );
                }
                None
            }
        }
    }

    /// `resolveBranchRules`: what the rulesets ask of a branch. `None` when that is not known for sure.
    pub async fn resolve_branch_rules(
        &self,
        place: GhPlace<'_>,
        base_ref_name: &str,
    ) -> Option<GhBranchRules> {
        if base_ref_name.is_empty() || base_ref_name.starts_with('-') {
            return None;
        }
        let branch = encode_uri_component(base_ref_name);
        let path = format!(
            "repos/{{owner}}/{{repo}}/rules/branches/{branch}?per_page={BRANCH_RULES_PAGE_SIZE}"
        );
        match self.probe(place, GhRun::new(["api", &path])).await? {
            Ok(parsed) => read_branch_rules(&parsed),
            Err(error) => {
                self.warn_ruleset_read(&format!("base \"{base_ref_name}\""), &error);
                None
            }
        }
    }

    /// `resolveRulesetBypass`: whether the user may pass a ruleset. `None` when GitHub could not be asked.
    pub async fn resolve_ruleset_bypass(
        &self,
        place: GhPlace<'_>,
        ruleset_id: i64,
    ) -> Option<GhRulesetBypass> {
        if ruleset_id <= 0 {
            return None;
        }
        let path = format!("repos/{{owner}}/{{repo}}/rulesets/{ruleset_id}");
        match self.probe(place, GhRun::new(["api", &path])).await? {
            Ok(parsed) => Some(GhRulesetBypass {
                current_user_can_bypass: match parsed["current_user_can_bypass"].as_str() {
                    Some("always") => Some(GhRulesetBypassMode::Always),
                    Some("pull_requests_only") => Some(GhRulesetBypassMode::PullRequestsOnly),
                    Some("exempt") => Some(GhRulesetBypassMode::Exempt),
                    Some("never") => Some(GhRulesetBypassMode::Never),
                    _ => None,
                },
            }),
            Err(error) => {
                self.warn_ruleset_read(&format!("ruleset {ruleset_id}"), &error);
                None
            }
        }
    }

    fn warn_ruleset_read(&self, subject: &str, error: &BoardError) {
        let message = failures::describe(error);
        if self.ruleset_warnings.is_new(&message) {
            tracing::warn!(
                "[github] ruleset read failed for {subject}, merge readiness stays blocked: {message}"
            );
        }
    }
}
