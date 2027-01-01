//! Runs `gh`: `gh-client.ts`.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use indexmap::IndexSet;
use kangentic_i18n::text;
use kangentic_shared_types::{ExternalIssue, ExternalIssueStateCategory, ExternalSource, Number};
use serde_json::Value;
use url::form_urlencoded;

use super::failures::{self, NOT_INSTALLED, OUTPUT_EMPTY, OUTPUT_UNREADABLE};
use crate::answer::{parse_json, text};
use crate::error::BoardError;
use crate::js::{to_iso_string, trim};
use crate::js_date::parse_date;
use crate::outside::{Clock, CommandOutput, CommandRequest, Commands, Http};
use crate::shared::adapter::{Downloads, PrerequisiteResult};
use crate::shared::download_file::download_all;
use crate::shared::in_order::{OnceFound, lock};
use crate::shared::mapping::extract_inline_image_urls;
use crate::shared::unclassified_defect::{
    DefectReports, PrReadProvider, PrReadRun, exec_failure_without_command_line,
    is_empty_cli_answer, report_unclassified_defect,
};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(15);
const PROJECT_ITEMS_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const PR_MAX_BUFFER: usize = 10 * 1024 * 1024;
/// What Node takes when nobody says how much.
const DEFAULT_MAX_BUFFER: usize = 1024 * 1024;
/// Variables that make `gh` print for a person, and the one that names a repository.
const VARIABLES_GH_MUST_NOT_SEE: [&str; 3] = ["GH_FORCE_TTY", "CLICOLOR_FORCE", "GH_REPO"];

/// A repository `gh` is told by name, because there is no checkout of it here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GhNamedRepository {
    /// `host/owner/name`
    pub repository: String,
    /// The host.
    pub hostname: String,
}

/// Which repository a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GhPlace<'call> {
    /// The one checked out in this folder.
    Checkout(&'call str),
    /// This one.
    Named(&'call GhNamedRepository),
}

/// One run of `gh`.
pub(super) struct GhRun<'call> {
    pub(super) arguments: Vec<String>,
    pub(super) place: Option<GhPlace<'call>>,
    pub(super) time_limit: Duration,
    pub(super) output_limit: usize,
}

impl<'call> GhRun<'call> {
    pub(super) fn new<Argument: Into<String>>(
        arguments: impl IntoIterator<Item = Argument>,
    ) -> Self {
        Self {
            arguments: arguments.into_iter().map(Into::into).collect(),
            place: None,
            time_limit: COMMAND_TIMEOUT,
            output_limit: DEFAULT_MAX_BUFFER,
        }
    }

    pub(super) const fn at(mut self, place: GhPlace<'call>) -> Self {
        self.place = Some(place);
        self
    }

    pub(super) const fn taking(mut self, output_limit: usize) -> Self {
        self.output_limit = output_limit;
        self
    }

    pub(super) const fn within(mut self, time_limit: Duration) -> Self {
        self.time_limit = time_limit;
        self
    }

    fn into_request(
        self,
        program: String,
        mut environment: Vec<(String, String)>,
    ) -> CommandRequest {
        environment
            .retain(|(name, _)| !VARIABLES_GH_MUST_NOT_SEE.contains(&name.to_uppercase().as_str()));
        let (mut arguments, mut folder) = (self.arguments, None);
        match self.place {
            Some(GhPlace::Named(named)) => {
                let is_api = arguments.first().is_some_and(|command| command == "api");
                if is_api {
                    arguments.insert(1, format!("--hostname={}", named.hostname));
                    environment.push(("GH_REPO".to_owned(), named.repository.clone()));
                } else {
                    let place = arguments.len().min(2);
                    arguments.insert(place, format!("--repo={}", named.repository));
                }
            }
            Some(GhPlace::Checkout(path)) if !path.is_empty() => folder = Some(path.to_owned()),
            Some(GhPlace::Checkout(_)) | None => {}
        }
        CommandRequest {
            program,
            arguments,
            environment,
            folder,
            time_limit: self.time_limit,
            output_limit: self.output_limit,
        }
    }
}

/// What the client works with.
pub struct GitHubParts {
    /// Runs `gh`.
    pub commands: Arc<dyn Commands>,
    /// Downloads images.
    pub http: Arc<dyn Http>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// The reporter made for reads of pull requests.
    pub reports: Arc<dyn DefectReports>,
}

/// `GitHubImporter`: asks GitHub through `gh`. It looks for the program once, until it finds it.
pub struct GitHubClient {
    parts: GitHubParts,
    program: OnceFound<String>,
    pub(super) bypass_warnings: WarnedCauses,
    pub(super) required_checks_warnings: WarnedCauses,
    pub(super) ruleset_warnings: WarnedCauses,
}

/// `warnOncePerCause`: the causes that are in the log already.
#[derive(Default)]
pub(super) struct WarnedCauses(Mutex<IndexSet<String>>);

const MAX_WARNING_CAUSES_SHOWN: usize = 32;

impl WarnedCauses {
    pub(super) fn is_new(&self, cause: &str) -> bool {
        let mut shown = lock(&self.0);
        if shown.contains(cause) {
            return false;
        }
        if shown.len() >= MAX_WARNING_CAUSES_SHOWN {
            shown.shift_remove_index(0);
        }
        shown.insert(cause.to_owned())
    }
}

/// An issue as GitHub sends it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitHubIssue {
    pub(super) number: String,
    title: String,
    body: String,
    url: String,
    state: String,
    labels: Vec<String>,
    assignee: Option<String>,
    created_at: String,
    updated_at: String,
}

/// An item of a project as `gh` prints it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct GitHubProjectItem {
    pub(super) id: String,
    title: String,
    body: String,
    url: String,
    status: String,
    labels: Vec<String>,
    assignee: Option<String>,
    created_at: Option<String>,
    updated_at: Option<String>,
}

fn texts(value: &Value) -> Vec<String> {
    value.as_array().into_iter().flatten().map(text).collect()
}

/// The rows of a list. Anything else fails, as reading it does in JavaScript.
fn rows(parsed: &Value) -> Result<&Vec<Value>, BoardError> {
    let rows = parsed
        .as_array()
        .ok_or_else(|| BoardError::unexpected_shape("the answer is not a list"))?;
    if rows.iter().any(Value::is_null) {
        return Err(BoardError::unexpected_shape("the answer has an empty row"));
    }
    Ok(rows)
}

impl GitHubIssue {
    /// `None` for a pull request, which GitHub lists among the issues.
    fn read(row: &Value) -> Option<Result<Self, BoardError>> {
        if !row["pull_request"].is_null() {
            return None;
        }
        let Some(labels) = row["labels"].as_array() else {
            return Some(Err(BoardError::unexpected_shape("the issue has no labels")));
        };
        Some(Ok(Self {
            number: row["number"].to_string(),
            title: text(&row["title"]),
            body: text(&row["body"]),
            url: text(&row["html_url"]),
            state: text(&row["state"]),
            labels: labels.iter().map(|label| text(&label["name"])).collect(),
            assignee: row["assignee"]["login"].as_str().map(str::to_owned),
            created_at: text(&row["created_at"]),
            updated_at: text(&row["updated_at"]),
        }))
    }
}

impl GitHubProjectItem {
    fn read(row: &Value) -> Self {
        let content = &row["content"];
        Self {
            id: text(&row["id"]),
            title: text(&row["title"]),
            body: text(&content["body"]),
            url: text(&content["url"]),
            status: row["status"].as_str().unwrap_or("unknown").to_owned(),
            labels: texts(&row["labels"]),
            assignee: row["assignees"][0].as_str().map(str::to_owned),
            created_at: content["createdAt"].as_str().map(str::to_owned),
            updated_at: content["updatedAt"].as_str().map(str::to_owned),
        }
    }
}

/// Which issues of a repository to list.
#[derive(Debug, Clone, Copy)]
pub(super) struct IssueQuery<'call> {
    pub(super) repository: &'call str,
    pub(super) page: Number,
    pub(super) per_page: Number,
    pub(super) search: Option<&'call str>,
    pub(super) state: Option<&'call str>,
    pub(super) since: Option<&'call str>,
}

fn query_string(pairs: &[(&str, &str)]) -> String {
    form_urlencoded::Serializer::new(String::new())
        .extend_pairs(pairs)
        .finish()
}

/// `rewindOneSecond`: GitHub leaves out what changed in the very second it is asked about.
fn rewind_one_second(moment: &str) -> String {
    // The app's own timestamps, which are all in UTC.
    parse_date(moment, &jiff::tz::TimeZone::UTC)
        .and_then(|moment| to_iso_string(moment - 1000))
        .unwrap_or_else(|| moment.to_owned())
}

impl GitHubClient {
    /// A client that has not looked for `gh` yet.
    #[must_use]
    pub fn new(parts: GitHubParts) -> Self {
        Self {
            parts,
            program: OnceFound::default(),
            bypass_warnings: WarnedCauses::default(),
            required_checks_warnings: WarnedCauses::default(),
            ruleset_warnings: WarnedCauses::default(),
        }
    }

    /// `detect`: where `gh` is. A search that finds nothing is made again the next time.
    pub async fn detect(&self) -> Option<&str> {
        let search = self.parts.commands.find("gh");
        self.program.get_or_find(search).await.map(String::as_str)
    }

    /// Where `gh` is, for work that is no use without it.
    pub(super) async fn installed(&self) -> Result<&str, BoardError> {
        self.detect()
            .await
            .ok_or_else(|| failures::unavailable(NOT_INSTALLED))
    }

    pub(super) async fn run(
        &self,
        program: &str,
        run: GhRun<'_>,
    ) -> Result<CommandOutput, BoardError> {
        let commands = &self.parts.commands;
        let request = run.into_request(program.to_owned(), commands.environment());
        commands.run(request).await
    }

    /// Runs `gh` and reads its output, and turns a failure into what the caller of a read gets: `None` when
    /// `gh` says there is no such thing.
    pub(super) async fn read<T>(
        &self,
        run: GhRun<'_>,
        stage: &str,
        finished: impl Fn() -> PrReadRun,
        parse: impl FnOnce(&str) -> Result<T, BoardError>,
    ) -> Result<Option<T>, BoardError> {
        let program = self.installed().await?;
        let (error, output) = match self.run(program, run).await {
            Ok(CommandOutput { stdout, .. }) => match parse(&stdout) {
                Ok(value) => return Ok(Some(value)),
                Err(error) => (error, Some(stdout)),
            },
            Err(error) => (error, None),
        };
        self.read_failure(&error, stage, output.as_deref(), finished())
    }

    /// `ghReadFailureToThrow`
    pub(super) fn read_failure<T>(
        &self,
        error: &BoardError,
        stage: &str,
        output: Option<&str>,
        run: PrReadRun,
    ) -> Result<Option<T>, BoardError> {
        if is_empty_cli_answer(error, output) {
            return Err(failures::transient(OUTPUT_EMPTY));
        }
        let reports = &*self.parts.reports;
        if report_unclassified_defect(reports, error, PrReadProvider::Github, stage, output, run) {
            return Err(failures::transient(OUTPUT_UNREADABLE));
        }
        failures::read_failure(error).map_or(Ok(None), Err)
    }

    /// `checkAuth`: `None` when the user is signed in, or else what to tell them.
    pub(super) async fn sign_in_problem(&self) -> Option<String> {
        let Some(program) = self.detect().await else {
            return Some(not_installed());
        };
        let error = self
            .run(program, GhRun::new(["auth", "status"]))
            .await
            .err()?;
        let advice = text!("gh CLI not authenticated. Run: gh auth login").show();
        Some(format!("{advice}\n{error}"))
    }

    /// What both adapters check first.
    pub(super) async fn check_prerequisites(&self) -> PrerequisiteResult {
        if self.detect().await.is_none() {
            return PrerequisiteResult {
                cli_ok: false,
                auth_ok: false,
                message: Some(not_installed()),
            };
        }
        let message = self.sign_in_problem().await;
        PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        }
    }

    /// `checkProjectScope`: `None` when projects can be read, or else what to tell the user.
    pub(super) async fn project_scope_problem(&self) -> Option<String> {
        let Some(program) = self.detect().await else {
            return Some(text!("gh CLI not found").show());
        };
        let list = [
            "project", "list", "--owner", "@me", "--limit", "1", "--format", "json",
        ];
        let message = self.run(program, GhRun::new(list)).await.err()?.to_string();
        ["scope", "permission", "401"]
            .iter()
            .any(|word| message.contains(word))
            .then(|| {
                text!("GitHub Projects requires the \"project\" scope. Run: gh auth refresh -s project")
                    .show()
            })
    }

    /// `viewIssue`: the title of an issue or a pull request. `None` when there is none.
    ///
    /// # Errors
    ///
    /// When GitHub could not be asked.
    pub async fn view_issue(
        &self,
        repository: &str,
        issue_number: &str,
    ) -> Result<Option<String>, BoardError> {
        let is_number = (1..=9).contains(&issue_number.len())
            && issue_number.bytes().all(|digit| digit.is_ascii_digit());
        if !is_number || repository.starts_with('-') {
            return Ok(None);
        }
        let program = self.installed().await?;
        let arguments = [
            "issue",
            "view",
            issue_number,
            "--repo",
            repository,
            "--json",
            "title",
        ];
        let run = GhRun::new(arguments).taking(PR_MAX_BUFFER);
        let (error, output) = match self.run(program, run).await {
            Ok(CommandOutput { stdout, .. }) => match parse_json(&stdout) {
                Ok(Value::Null) => (
                    BoardError::unexpected_shape("the answer is empty"),
                    Some(stdout),
                ),
                Ok(issue) => return Ok(issue["title"].as_str().map(str::to_owned)),
                Err(error) => (error, Some(stdout)),
            },
            // Only what `gh` said counts here, because a repository can be named `oauth-app`.
            Err(error) => (exec_failure_without_command_line(error), None),
        };
        self.read_failure(
            &error,
            "issue_by_number",
            output.as_deref(),
            PrReadRun::default(),
        )
    }

    async fn run_for_import(&self, run: GhRun<'_>) -> Result<Value, BoardError> {
        let program = self
            .detect()
            .await
            .ok_or_else(|| BoardError::refusal("gh CLI not found"))?;
        let output = self
            .run(program, run)
            .await
            .map_err(failures::import_failure)?;
        parse_json(&output.stdout)
    }

    /// `fetchIssues`: one page of issues, and whether there is another.
    pub(super) async fn fetch_issues(
        &self,
        query: IssueQuery<'_>,
    ) -> Result<(Vec<GitHubIssue>, bool), BoardError> {
        let state = query.state.unwrap_or("open");
        let (page, per_page) = (query.page.to_string(), query.per_page.to_string());
        let search = query.search.filter(|search| !search.is_empty());
        let run = if let Some(search) = search {
            let state = if state == "all" {
                String::new()
            } else {
                format!("is:{state}")
            };
            let words = format!("repo:{} is:issue {state} {search}", query.repository);
            let parameters = query_string(&[
                ("q", trim(&words)),
                ("page", &page),
                ("per_page", &per_page),
            ]);
            GhRun::new([
                "api",
                &format!("search/issues?{parameters}"),
                "--jq",
                ".items",
            ])
        } else {
            let since = query
                .since
                .filter(|since| !since.is_empty())
                .map(rewind_one_second);
            let mut parameters = vec![
                ("state", state),
                ("page", &page),
                ("per_page", &per_page),
                ("sort", "updated"),
                ("direction", "desc"),
            ];
            parameters.extend(since.as_deref().map(|since| ("since", since)));
            let parameters = query_string(&parameters);
            GhRun::new([
                "api",
                &format!("repos/{}/issues?{parameters}", query.repository),
            ])
        };
        let parsed = self.run_for_import(run).await?;
        let listed = rows(&parsed)?;
        let issues = listed
            .iter()
            .filter_map(GitHubIssue::read)
            .collect::<Result<Vec<_>, _>>()?;
        // A search answers with issues only. A list counts its pull requests, or it would end early.
        let count = if search.is_some() {
            issues.len()
        } else {
            listed.len()
        };
        Ok((issues, count as f64 >= query.per_page.get()))
    }

    /// `fetchProjectItems`: what a project holds, but its pull requests.
    pub(super) async fn fetch_project_items(
        &self,
        owner: &str,
        project_number: Number,
    ) -> Result<Vec<GitHubProjectItem>, BoardError> {
        let number = project_number.to_string();
        let run = GhRun::new([
            "project",
            "item-list",
            &number,
            "--owner",
            owner,
            "--format",
            "json",
            "--limit",
            "500",
        ]);
        let parsed = self
            .run_for_import(run.within(PROJECT_ITEMS_TIMEOUT))
            .await?;
        Ok(rows(&parsed["items"])?
            .iter()
            .filter(|item| item["content"]["type"] != "PullRequest")
            .map(GitHubProjectItem::read)
            .collect())
    }

    /// `mapToExternalIssues`
    pub(super) fn to_external_issues(
        &self,
        issues: Vec<GitHubIssue>,
        already_imported: &HashSet<String>,
    ) -> Vec<ExternalIssue> {
        let external = |issue: GitHubIssue| ExternalIssue {
            already_imported: already_imported.contains(&issue.number),
            attachment_count: self.count_images(&issue.body),
            external_id: issue.number,
            external_source: ExternalSource::GithubIssues.into(),
            external_url: issue.url,
            title: issue.title,
            body: issue.body,
            labels: issue.labels,
            assignee: issue.assignee,
            state_category: if issue.state == "closed" {
                ExternalIssueStateCategory::Closed.into()
            } else {
                ExternalIssueStateCategory::Open.into()
            },
            state: issue.state,
            work_item_type: None,
            display_id: None,
            priority: None,
            due_date: None,
            state_order: None,
            created_at: issue.created_at,
            updated_at: issue.updated_at,
            file_attachments: None,
        };
        issues.into_iter().map(external).collect()
    }

    /// `mapProjectItemsToExternalIssues`. An item is open whatever its column is called.
    pub(super) fn to_external_project_items(
        &self,
        items: Vec<GitHubProjectItem>,
        already_imported: &HashSet<String>,
    ) -> Vec<ExternalIssue> {
        let now = || to_iso_string(self.parts.clock.now_ms()).unwrap_or_default();
        let external = |item: GitHubProjectItem| ExternalIssue {
            already_imported: already_imported.contains(&item.id),
            attachment_count: self.count_images(&item.body),
            external_id: item.id,
            external_source: ExternalSource::GithubProjects.into(),
            external_url: item.url,
            title: item.title,
            body: item.body,
            labels: item.labels,
            assignee: item.assignee,
            state: item.status,
            state_category: ExternalIssueStateCategory::Open.into(),
            work_item_type: None,
            display_id: None,
            priority: None,
            due_date: None,
            state_order: None,
            created_at: item.created_at.unwrap_or_else(now),
            updated_at: item.updated_at.unwrap_or_else(now),
            file_attachments: None,
        };
        items.into_iter().map(external).collect()
    }

    fn count_images(&self, body: &str) -> Number {
        Number::new(extract_inline_image_urls(body, self.parts.clock.now_ms()).len() as f64)
    }

    /// `downloadInlineImages`
    pub(super) async fn download_inline_images(&self, markdown: &str) -> Downloads {
        let images = extract_inline_image_urls(markdown, self.parts.clock.now_ms());
        let images: Vec<_> = images
            .into_iter()
            .map(|image| (image.url, image.filename))
            .collect();
        download_all(&*self.parts.http, &images, &[]).await
    }
}

fn not_installed() -> String {
    text!("gh CLI not found. Install it from https://cli.github.com").show()
}
