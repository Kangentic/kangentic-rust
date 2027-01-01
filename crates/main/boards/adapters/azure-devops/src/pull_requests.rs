//! What the app asks `az` about pull requests, and the title of a work item: the second half of `client.ts`.
//! `pr` makes the board's answers of it.
//!
//! States stay texts here, spelled as Azure DevOps spells them. The original checks none of them, and a new
//! one reaches the code that maps them, which has an answer for it.

use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::CommandOutput;
use kangentic_boards_shared::shared::unclassified_defect::{
    PrLookupCaller, PrReadProvider, PrReadRun, exec_failure_without_command_line,
    is_empty_cli_answer, report_unclassified_defect, start_pr_read_run,
};
use kangentic_shared_domain::js::{encode_uri_component, is_digits, trim};
use regex::Regex;
use serde::Serialize;
use serde_json::{Value, json};

use super::client::{AzRun, AzureDevOpsClient, RESOURCE_ID};
use super::failures::{self, AzureCreateError};
use crate::answer::{field, filled, parse_json};
use crate::js::{lock, pattern, to_number};

const PR_MAX_BUFFER: usize = 10 * 1024 * 1024;
const BUILD_LOG_MAX_BUFFER: usize = 64 * 1024 * 1024;
const CREATE_PR_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_POLICY_WARNINGS: usize = 32;

const PR_FIELDS: &str = concat!(
    "{id:pullRequestId,status:status,draft:isDraft,src:sourceRefName,tgt:targetRefName,created:creationDate,",
    "closed:closedDate,fork:forkSource,merge:mergeStatus,projectId:repository.project.id,",
    "head:lastMergeSourceCommit.commitId,forkName:forkSource.repository.name,",
    "forkProject:forkSource.repository.project.name}",
);
const PR_FIELDS_OF_A_COMMIT: &str = concat!(
    "{id:pullRequestId,status:status,draft:isDraft,src:sourceRefName,tgt:targetRefName,created:creationDate,",
    "closed:closedDate}",
);
const POLICY_EVALUATION_FIELDS: &str = concat!(
    "{status:status,typeId:configuration.type.id,isBlocking:configuration.isBlocking,",
    "isEnabled:configuration.isEnabled,isDeleted:configuration.isDeleted,evaluationId:evaluationId,",
    "typeName:configuration.type.displayName,displayName:configuration.settings.displayName,",
    "statusGenre:configuration.settings.statusGenre,statusName:configuration.settings.statusName,",
    "buildId:context.buildId,buildDefinitionName:context.buildDefinitionName}",
);

/// The repository a pull request comes from when that is not the one it goes into.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AzureForkRepository {
    /// Its project.
    pub project: String,
    /// Its name.
    pub name: String,
}

/// A pull request: `AzurePrItem`. The outer `None` of a field is that Azure DevOps was not asked for it, as
/// for every pull request found by a commit. The inner one is that it had no answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AzurePrItem {
    /// Its number.
    pub number: u64,
    /// `active`, `completed` or `abandoned`.
    pub state: String,
    /// Whether it is a draft.
    pub is_draft: bool,
    /// The branch it is from.
    pub head_ref_name: String,
    /// The branch it goes into.
    pub base_ref_name: String,
    /// When it was closed, or else when it was made.
    pub updated_at: String,
    /// Whether it comes from another repository.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_cross_repository: Option<bool>,
    /// `succeeded`, `conflicts`, `rejectedByPolicy`, `failure`, `queued` or `notSet`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub merge_status: Option<Option<String>>,
    /// The id of the project it is in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_id: Option<Option<String>>,
    /// The last commit of its branch.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head_sha: Option<Option<String>>,
    /// The repository it comes from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork_repository: Option<Option<AzureForkRepository>>,
}

/// What a rule of a branch says about a pull request: `AzurePolicyEvaluation`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AzurePolicyEvaluation {
    /// `queued`, `running`, `approved`, `rejected`, `notApplicable` or `broken`.
    pub status: String,
    /// The kind of rule.
    pub type_id: String,
    /// Whether it can stop a merge.
    pub is_blocking: bool,
    /// Whether it is on.
    pub is_enabled: bool,
    /// Whether it was deleted.
    pub is_deleted: bool,
    /// Its own id.
    pub evaluation_id: Option<String>,
    /// The name of the kind of rule.
    pub type_name: Option<String>,
    /// The name the project gave it.
    pub display_name: Option<String>,
    /// The group of the status it waits for.
    pub status_genre: Option<String>,
    /// The status it waits for.
    pub status_name: Option<String>,
    /// The build it started.
    pub build_id: Option<i64>,
    /// The name of that build.
    pub build_definition_name: Option<String>,
}

/// A step a build failed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AzureFailedBuildStep {
    /// Its name.
    pub name: String,
    /// Its log.
    pub log_id: i64,
}

/// `azureOrgUrl`
fn organization_url(organization: &str) -> String {
    format!(
        "https://dev.azure.com/{}",
        encode_uri_component(organization)
    )
}

fn repository_url(organization: &str, project: &str, repository: &str) -> String {
    format!(
        "{}/{}/_apis/git/repositories/{}",
        organization_url(organization),
        encode_uri_component(project),
        encode_uri_component(repository)
    )
}

/// `/^\d{1,9}$/`
fn is_id(id: &str) -> bool {
    id.len() <= 9 && is_digits(id)
}

fn is_guid(id: &str) -> bool {
    static GUID: LazyLock<Regex> =
        LazyLock::new(|| pattern("^(?i-u:[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})$"));
    GUID.is_match(id)
}

fn owned(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

impl AzurePrItem {
    /// `normalizeAzurePr`. `None` for a row without a number or a state.
    fn read(row: &Value) -> Result<Option<Self>, BoardError> {
        let (Some(number), Some(state)) = (field(row, "id")?.as_u64(), filled(&row["status"]))
        else {
            return Ok(None);
        };
        let branch = |key: &str| {
            let name = row[key].as_str().unwrap_or_default();
            name.strip_prefix("refs/heads/").unwrap_or(name).to_owned()
        };
        let fork = || {
            Some(AzureForkRepository {
                project: filled(&row["forkProject"])?.to_owned(),
                name: filled(&row["forkName"])?.to_owned(),
            })
        };
        Ok(Some(Self {
            number,
            state: state.to_owned(),
            is_draft: row["draft"] == true,
            head_ref_name: branch("src"),
            base_ref_name: branch("tgt"),
            updated_at: owned(&row["closed"])
                .or_else(|| owned(&row["created"]))
                .unwrap_or_default(),
            is_cross_repository: row.get("fork").map(|fork| !fork.is_null()),
            merge_status: row.get("merge").map(owned),
            project_id: row.get("projectId").map(owned),
            head_sha: row.get("head").map(owned),
            fork_repository: row.get("fork").map(|_| fork()),
        }))
    }

    /// `parseAzurePrList`
    fn read_list(output: &str) -> Result<Vec<Self>, BoardError> {
        let parsed = parse_json(output)?;
        let rows = parsed.as_array().into_iter().flatten();
        rows.filter_map(|row| Self::read(row).transpose()).collect()
    }
}

impl AzurePolicyEvaluation {
    /// `normalizeAzurePolicyEvaluation`. `None` for one without a status.
    fn read(row: &Value) -> Result<Option<Self>, BoardError> {
        let Some(status) = owned(field(row, "status")?) else {
            return Ok(None);
        };
        let known = |key: &str| filled(&row[key]).map(str::to_owned);
        Ok(Some(Self {
            status,
            type_id: owned(&row["typeId"]).unwrap_or_default(),
            is_blocking: row["isBlocking"] == true,
            is_enabled: row["isEnabled"] == true,
            is_deleted: row["isDeleted"] == true,
            evaluation_id: known("evaluationId"),
            type_name: known("typeName"),
            display_name: known("displayName"),
            status_genre: known("statusGenre"),
            status_name: known("statusName"),
            build_id: row["buildId"].as_i64(),
            build_definition_name: known("buildDefinitionName"),
        }))
    }
}

impl AzureDevOpsClient {
    /// `requireAz`
    async fn installed(&self) -> Result<(), BoardError> {
        if self.detect().await {
            return Ok(());
        }
        Err(failures::unavailable(
            "Azure CLI not found. Install it from https://aka.ms/azure-cli",
        ))
    }

    /// `azReadFailureToThrow`: `Ok` when the failure is an answer of `az`.
    fn read_failure(
        &self,
        error: &BoardError,
        stage: &str,
        output: Option<&str>,
        run: PrReadRun,
    ) -> Result<(), BoardError> {
        if is_empty_cli_answer(error, output) {
            return Err(failures::transient(failures::OUTPUT_EMPTY));
        }
        let reports = &*self.parts.reports;
        if report_unclassified_defect(
            reports,
            error,
            PrReadProvider::AzureDevops,
            stage,
            output,
            run,
        ) {
            return Err(failures::transient(failures::OUTPUT_UNREADABLE));
        }
        failures::read_failure(error).map_or(Ok(()), Err)
    }

    /// Runs `az` and reads its output. `None` when `az` says that there is no such thing.
    async fn read<T>(
        &self,
        run: AzRun,
        stage: &str,
        caller: Option<PrLookupCaller>,
        parse: impl FnOnce(&str) -> Result<T, BoardError>,
    ) -> Result<Option<T>, BoardError> {
        self.installed().await?;
        let finished = start_pr_read_run(caller);
        let (error, output) = match self.run(run.taking(PR_MAX_BUFFER)).await {
            Ok(CommandOutput { stdout, .. }) => match parse(&stdout) {
                Ok(value) => return Ok(Some(value)),
                Err(error) => (error, Some(stdout)),
            },
            Err(error) => (error, None),
        };
        self.read_failure(&error, stage, output.as_deref(), finished())?;
        Ok(None)
    }

    /// `resolvePRByBranch`: the pull requests from this branch.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn resolve_pr_by_branch(
        &self,
        organization: &str,
        project: &str,
        repository: &str,
        branch: &str,
        caller: Option<PrLookupCaller>,
    ) -> Result<Vec<AzurePrItem>, BoardError> {
        if branch.is_empty() || branch.starts_with('-') {
            return Ok(Vec::new());
        }
        let run = AzRun::new([
            "repos",
            "pr",
            "list",
            "--organization",
            &organization_url(organization),
            "--project",
            project,
            "--repository",
            repository,
            "--source-branch",
            branch,
            "--status",
            "all",
            "--detect",
            "false",
            "--output",
            "json",
            "--query",
            &format!("[].{PR_FIELDS}"),
        ]);
        let found = self
            .read(run, "pr_by_branch", caller, AzurePrItem::read_list)
            .await?;
        Ok(found.unwrap_or_default())
    }

    /// `resolvePRByNumber`. A number is unique in its organization.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn resolve_pr_by_number(
        &self,
        organization: &str,
        number: u64,
        caller: Option<PrLookupCaller>,
    ) -> Result<Option<AzurePrItem>, BoardError> {
        let run = AzRun::new([
            "repos",
            "pr",
            "show",
            "--organization",
            &organization_url(organization),
            "--id",
            &number.to_string(),
            "--detect",
            "false",
            "--output",
            "json",
            "--query",
            PR_FIELDS,
        ]);
        let parse = |output: &str| match parse_json(output)? {
            Value::Null => Ok(None),
            row => AzurePrItem::read(&row),
        };
        Ok(self
            .read(run, "pr_by_number", caller, parse)
            .await?
            .flatten())
    }

    /// `resolvePRByCommit`: the completed pull requests with this commit. Azure DevOps notes the commits of
    /// a pull request when it is completed.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn resolve_pr_by_commit(
        &self,
        organization: &str,
        project: &str,
        repository: &str,
        commit: &str,
        caller: Option<PrLookupCaller>,
    ) -> Result<Vec<AzurePrItem>, BoardError> {
        let is_commit = (7..=40).contains(&commit.len())
            && commit.bytes().all(|digit| digit.is_ascii_hexdigit());
        if !is_commit {
            return Ok(Vec::new());
        }
        let url = repository_url(organization, project, repository);
        let run = AzRun::new([
            "rest",
            "--method",
            "post",
            "--resource",
            RESOURCE_ID,
            "--url",
            &format!("{url}/pullrequestquery?api-version=7.0"),
            "--headers",
            "Content-Type=application/json",
            "--body",
            &json!({ "queries": [{ "type": "commit", "items": [commit] }] }).to_string(),
            "--output",
            "json",
            "--query",
            &format!("results[0].*[][].{PR_FIELDS_OF_A_COMMIT}"),
        ]);
        let found = self
            .read(run, "pr_by_commit", caller, AzurePrItem::read_list)
            .await?;
        Ok(found.unwrap_or_default())
    }

    /// Runs `az` for one title. When `az` refuses, its failure comes back as it was.
    async fn read_title(
        &self,
        run: AzRun,
        stage: &str,
        title_of: impl FnOnce(&Value) -> Option<String>,
    ) -> Result<Result<Option<String>, BoardError>, BoardError> {
        self.installed().await?;
        let (error, output) = match self.run(run.taking(PR_MAX_BUFFER)).await {
            Ok(CommandOutput { stdout, .. }) => match parse_json(&stdout) {
                Ok(answer) => return Ok(Ok(title_of(&answer))),
                Err(error) => (error, Some(stdout)),
            },
            Err(error) => (error, None),
        };
        // Only what `az` said counts here, because an organization can be named `network`.
        let own_words = exec_failure_without_command_line(error.clone());
        self.read_failure(&own_words, stage, output.as_deref(), PrReadRun::default())?;
        Ok(Err(error))
    }

    /// `viewPullRequestTitle`. `None` when there is no such pull request.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn view_pull_request_title(
        &self,
        organization: &str,
        id: &str,
    ) -> Result<Option<String>, BoardError> {
        if !is_id(id) {
            return Ok(None);
        }
        let run = AzRun::new([
            "repos",
            "pr",
            "show",
            "--organization",
            &organization_url(organization),
            "--id",
            id,
            "--detect",
            "false",
            "--output",
            "json",
            "--query",
            "title",
        ]);
        let title = self.read_title(run, "pr_title_by_id", owned).await?;
        Ok(title.unwrap_or_default())
    }

    /// `viewWorkItemTitle`. `None` when there is no such work item.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked, or refused for any other reason.
    pub async fn view_work_item_title(
        &self,
        organization: &str,
        id: &str,
    ) -> Result<Option<String>, BoardError> {
        if !is_id(id) {
            return Ok(None);
        }
        let run = AzRun::new([
            "boards",
            "work-item",
            "show",
            "--organization",
            &organization_url(organization),
            "--id",
            id,
            "--fields",
            "System.Title",
            "--expand",
            "none",
            "--detect",
            "false",
            "--output",
            "json",
        ]);
        let title_of = |answer: &Value| owned(&answer["fields"]["System.Title"]);
        match self.read_title(run, "work_item_by_id", title_of).await? {
            Err(error) if !failures::is_missing_work_item(&error) => Err(error),
            title => Ok(title.unwrap_or_default()),
        }
    }

    /// `createPullRequest`: its number. The request is in `body_file`.
    ///
    /// # Errors
    ///
    /// When Azure DevOps refused, or could not be asked.
    pub async fn create_pull_request(
        &self,
        organization: &str,
        project: &str,
        repository: &str,
        body_file: &Path,
    ) -> Result<u64, AzureCreateError> {
        self.installed().await?;
        let name = body_file.file_name().unwrap_or_default().to_string_lossy();
        let folder = body_file.parent().unwrap_or(body_file).to_string_lossy();
        let run = AzRun::new([
            "rest",
            "--method",
            "post",
            "--url",
            &format!(
                "{}/pullrequests",
                repository_url(organization, project, repository)
            ),
            "--resource",
            RESOURCE_ID,
            "--url-parameters",
            "api-version=7.1",
            "--headers",
            "Content-Type=application/json",
            "--body",
            &format!("@{name}"),
            "--output",
            "json",
            "--query",
            "pullRequestId",
        ])
        .taking(PR_MAX_BUFFER)
        .within(CREATE_PR_TIMEOUT)
        .in_folder(folder.into_owned());
        let output = self
            .run(run)
            .await
            .map_err(|error| failures::create_failure(&error))?;
        let printed = trim(&output.stdout);
        match to_number(printed) {
            Some(number) if number > 0.0 && number.fract() == 0.0 && number.is_finite() => {
                Ok(number as u64)
            }
            _ => Err(AzureCreateError::Refused {
                output: match printed {
                    "" => "Azure DevOps returned no pull request id".to_owned(),
                    printed => printed.to_owned(),
                },
            }),
        }
    }

    /// `resolvePolicyEvaluations`: what the rules of the branch say. `None` when that is not known, and the
    /// log has the reason once.
    pub async fn resolve_policy_evaluations(
        &self,
        organization: &str,
        project_id: &str,
        number: u64,
    ) -> Option<Vec<AzurePolicyEvaluation>> {
        if !is_guid(project_id) || number == 0 {
            return None;
        }
        let run = AzRun::new([
            "rest",
            "--method",
            "get",
            "--url",
            &format!(
                "{}/{project_id}/_apis/policy/evaluations",
                organization_url(organization)
            ),
            "--resource",
            RESOURCE_ID,
            "--url-parameters",
            &format!("artifactId=vstfs:///CodeReview/CodeReviewId/{project_id}/{number}"),
            "api-version=7.0-preview.1",
            "--output",
            "json",
            "--query",
            &format!("value[].{POLICY_EVALUATION_FIELDS}"),
        ]);
        let read = async {
            let answer = parse_json(&self.run(run.taking(PR_MAX_BUFFER)).await?.stdout)?;
            let read = |row| AzurePolicyEvaluation::read(row).transpose();
            answer
                .as_array()
                .map(|rows| rows.iter().filter_map(read).collect())
                .transpose()
        };
        read.await.unwrap_or_else(|error: BoardError| {
            let message = failures::describe(&error);
            if self.is_new_policy_warning(&message) {
                tracing::warn!(
                    "[azure-devops] policy evaluations unavailable for PR #{number}, merge readiness stays unknown: {message}"
                );
            }
            None
        })
    }

    /// `warnPolicyEvaluationOnce`
    pub(super) fn is_new_policy_warning(&self, message: &str) -> bool {
        let mut shown = lock(&self.policy_warnings);
        if shown.contains(message) {
            return false;
        }
        if shown.len() >= MAX_POLICY_WARNINGS {
            shown.shift_remove_index(0);
        }
        shown.insert(message.to_owned())
    }

    /// `resolveFailedBuildSteps`: the steps a build failed at. `None` when that is not known.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn resolve_failed_build_steps(
        &self,
        organization: &str,
        project_id: &str,
        build_id: i64,
    ) -> Result<Option<Vec<AzureFailedBuildStep>>, BoardError> {
        if !is_guid(project_id) || build_id <= 0 {
            return Ok(None);
        }
        let query = "records[?result=='failed' && type=='Task'].{name:name,logId:log.id}";
        let path = format!("{project_id}/_apis/build/builds/{build_id}/timeline");
        let output = self
            .get_build(
                organization,
                &path,
                PR_MAX_BUFFER,
                &["--output", "json", "--query", query],
            )
            .await?;
        let Some(answer) = output.and_then(|output| parse_json(&output).ok()) else {
            return Ok(None);
        };
        let Some(records) = answer.as_array() else {
            return Ok(None);
        };
        let read = |record: &Value| {
            let name = owned(field(record, "name")?);
            Ok(name
                .zip(record["logId"].as_i64())
                .map(|(name, log_id)| AzureFailedBuildStep { name, log_id }))
        };
        let steps = records.iter().filter_map(|record| read(record).transpose());
        steps.collect::<Result<_, _>>().map(Some)
    }

    /// `fetchBuildLog`: the log of one step. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When Azure DevOps could not be asked.
    pub async fn fetch_build_log(
        &self,
        organization: &str,
        project_id: &str,
        build_id: i64,
        log_id: i64,
    ) -> Result<Option<String>, BoardError> {
        if !is_guid(project_id) {
            return Ok(None);
        }
        let path = format!("{project_id}/_apis/build/builds/{build_id}/logs/{log_id}");
        self.get_build(organization, &path, BUILD_LOG_MAX_BUFFER, &[])
            .await
    }

    /// `buildApiGet`
    async fn get_build(
        &self,
        organization: &str,
        path: &str,
        output_limit: usize,
        more: &[&str],
    ) -> Result<Option<String>, BoardError> {
        let url = format!("{}/{path}", organization_url(organization));
        let get = [
            "rest",
            "--method",
            "get",
            "--url",
            &url,
            "--resource",
            RESOURCE_ID,
            "--url-parameters",
            "api-version=7.1",
        ];
        let run = AzRun::new(get.iter().chain(more).copied());
        match self.run(run.taking(output_limit)).await {
            Ok(output) => Ok(Some(output.stdout)),
            Err(error) => {
                self.read_failure(&error, "build_read", None, PrReadRun::default())?;
                Ok(None)
            }
        }
    }
}
