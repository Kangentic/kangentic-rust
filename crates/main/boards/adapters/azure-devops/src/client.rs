//! Runs `az` for the import: the first half of `client.ts`.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::future::join_all;
use indexmap::{IndexMap, IndexSet};
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::outside::{Clock, CommandOutput, CommandRequest, Commands, Http};
use kangentic_boards_shared::shared::adapter::PrerequisiteResult;
use kangentic_boards_shared::shared::comments_section::{ImportedComment, format_comments_section};
use kangentic_boards_shared::shared::html_to_markdown::convert_html_to_markdown;
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::unclassified_defect::DefectReports;
use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::js::{parse_date, trim};
use kangentic_shared_types::{
    ExternalIssue, ExternalIssueStateCategory, ExternalSource, FileAttachmentRef, Number,
};
use serde_json::Value;
use tokio::sync::OnceCell;

use super::failures;
use super::wiql::{self, CLOSED_STATES, WorkItemQuery};
use crate::answer::{field, filled, id_text, items, number, parse_json, text};
use crate::js::{lock, to_iso_string};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(30);
/// The original counts on Node's 1 MiB here, but it hands on `undefined`, and that takes the limit away.
const NO_OUTPUT_LIMIT: usize = usize::MAX;
const WORK_ITEMS_MAX_BUFFER: usize = 50 * 1024 * 1024;
const QUERY_CACHE_TTL_MS: i64 = 60_000;
const QUERY_CACHE_SIZE: usize = 10;
const COMMENT_FETCH_CONCURRENCY: usize = 5;
/// How many work items `az` prints for one query, whatever it finds.
const WORK_ITEMS_PER_PAGE: usize = 1000;
const MAX_PAGES: usize = 25;
/// The largest whole number JavaScript keeps exactly.
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;
/// How many work items one request asks the relations of.
const RELATIONS_PER_REQUEST: usize = 200;
/// A token is renewed this long before it runs out.
const TOKEN_REFRESH_BUFFER_MS: i64 = 5 * 60_000;
/// Azure DevOps, among everything `az` can sign in to.
pub(super) const RESOURCE_ID: &str = "499b84ac-1321-427f-aa17-267ca6975798";

const NOT_INSTALLED: Message =
    msg!("Azure CLI not found. Install it from https://aka.ms/azure-cli");

/// One run of `az`.
pub(super) struct AzRun {
    arguments: Vec<String>,
    folder: Option<String>,
    time_limit: Duration,
    output_limit: usize,
}

impl AzRun {
    pub(super) fn new<Argument: Into<String>>(
        arguments: impl IntoIterator<Item = Argument>,
    ) -> Self {
        Self {
            arguments: arguments.into_iter().map(Into::into).collect(),
            folder: None,
            time_limit: COMMAND_TIMEOUT,
            output_limit: NO_OUTPUT_LIMIT,
        }
    }

    pub(super) const fn taking(mut self, output_limit: usize) -> Self {
        self.output_limit = output_limit;
        self
    }

    pub(super) const fn within(mut self, time_limit: Duration) -> Self {
        self.time_limit = time_limit;
        self
    }

    pub(super) fn in_folder(mut self, folder: String) -> Self {
        self.folder = Some(folder);
        self
    }
}

/// What the client works with.
pub struct AzureParts {
    /// Runs `az`.
    pub commands: Arc<dyn Commands>,
    /// Downloads images and files.
    pub http: Arc<dyn Http>,
    /// The time. Comments show its zone, and `az` writes in it when a token runs out.
    pub clock: Arc<dyn Clock>,
    /// The reporter made for reads of pull requests.
    pub reports: Arc<dyn DefectReports>,
}

struct Token {
    text: String,
    /// When it runs out. `None` when `az` did not say, and then it is never used again.
    expires_at: Option<i64>,
}

struct CachedQuery {
    work_items: Arc<Vec<Value>>,
    asked_at: i64,
}

/// `AzureDevOpsImporter`: asks Azure DevOps through `az`. It looks for the program once, until it finds it.
pub struct AzureDevOpsClient {
    pub(super) parts: AzureParts,
    /// Whether `az` is a script that only `cmd.exe` can run.
    is_windows: bool,
    found: OnceCell<()>,
    failed_searches: AtomicU64,
    queries: Mutex<IndexMap<String, CachedQuery>>,
    token: Mutex<Option<Token>>,
    /// The policy warnings that are in the log already.
    pub(super) policy_warnings: Mutex<IndexSet<String>>,
}

fn organization_url(organization: &str) -> String {
    format!("https://dev.azure.com/{organization}")
}

fn boards_query(wiql: &str, organization: &str, project: &str) -> AzRun {
    let organization = organization_url(organization);
    AzRun::new([
        "boards",
        "query",
        "--wiql",
        wiql,
        "--organization",
        &organization,
        "--project",
        project,
        "--output",
        "json",
    ])
    .taking(WORK_ITEMS_MAX_BUFFER)
}

impl AzureDevOpsClient {
    /// A client that has not looked for `az` yet.
    #[must_use]
    pub fn new(parts: AzureParts) -> Self {
        Self::on(parts, cfg!(windows))
    }

    pub(super) fn on(parts: AzureParts, is_windows: bool) -> Self {
        Self {
            parts,
            is_windows,
            found: OnceCell::new(),
            failed_searches: AtomicU64::new(0),
            queries: Mutex::default(),
            token: Mutex::default(),
            policy_warnings: Mutex::default(),
        }
    }

    fn now(&self) -> i64 {
        self.parts.clock.now_ms()
    }

    /// `detect`: whether `az` is there. Callers that wait together share one search, and one that finds
    /// nothing is made again the next time.
    pub async fn detect(&self) -> bool {
        let failed = self.failed_searches.load(Ordering::SeqCst);
        let search = async || {
            // The search this caller waited for has failed.
            if self.failed_searches.load(Ordering::SeqCst) != failed {
                return Err(());
            }
            if self.parts.commands.find("az").await.is_none() {
                self.failed_searches.fetch_add(1, Ordering::SeqCst);
                return Err(());
            }
            Ok(())
        };
        self.found.get_or_try_init(search).await.is_ok()
    }

    /// `execAz`. The original starts `az` by its name, not from where it found it.
    pub(super) async fn run(&self, run: AzRun) -> Result<CommandOutput, BoardError> {
        let commands = &self.parts.commands;
        let (program, mut arguments) = if self.is_windows {
            ("cmd.exe", vec!["/c".to_owned(), "az".to_owned()])
        } else {
            ("az", Vec::new())
        };
        arguments.extend(run.arguments);
        let request = CommandRequest {
            program: program.to_owned(),
            arguments,
            environment: commands.environment(),
            folder: run.folder,
            time_limit: run.time_limit,
            output_limit: run.output_limit,
        };
        commands.run(request).await
    }

    async fn run_for_import(&self, run: AzRun) -> Result<CommandOutput, BoardError> {
        self.run(run).await.map_err(failures::import_failure)
    }

    /// `checkPrerequisites` of the adapter: whether `az` is there, signed in, and has its extension.
    pub(super) async fn check_prerequisites(&self) -> PrerequisiteResult {
        let cli_ok = self.detect().await;
        let message = if !cli_ok {
            Some(NOT_INSTALLED.show())
        } else if let Err(error) = self.run(AzRun::new(["account", "show"])).await {
            let advice = msg!("Azure CLI not authenticated. Run: az login").show();
            Some(format!("{advice}\n{error}"))
        } else {
            let extension = AzRun::new(["extension", "show", "--name", "azure-devops"]);
            let advice = msg!(
                "Azure DevOps CLI extension required. Run: az extension add --name azure-devops"
            );
            self.run(extension).await.err().map(|_| advice.show())
        };
        PrerequisiteResult {
            cli_ok,
            auth_ok: message.is_none(),
            message,
        }
    }

    async fn installed_for_import(&self) -> Result<(), BoardError> {
        if self.detect().await {
            return Ok(());
        }
        Err(BoardError::refusal("Azure CLI not found"))
    }

    /// `queryAllWorkItemPages`: what every page of a query has. `az` stops at a thousand work items and does not
    /// say so, so the next page is what comes after the highest id.
    async fn all_pages(
        &self,
        organization: &str,
        query: &WorkItemQuery<'_>,
        page_after: fn(&WorkItemQuery<'_>, Option<i64>) -> String,
        failure: fn(BoardError) -> BoardError,
    ) -> Result<Vec<Value>, BoardError> {
        let mut work_items = Vec::new();
        let mut after_id = None;
        for _ in 0..MAX_PAGES {
            let run = boards_query(&page_after(query, after_id), organization, query.project);
            let output = self.run(run).await.map_err(failure)?.stdout;
            // `az` prints nothing when it finds nothing.
            let page = if trim(&output).is_empty() {
                Vec::new()
            } else {
                match parse_json(&output)? {
                    Value::Null => Vec::new(),
                    Value::Array(page) => page,
                    _ => return Err(BoardError::unexpected_shape("the answer is not a list")),
                }
            };
            let is_last = page.len() < WORK_ITEMS_PER_PAGE;
            let ids = page.iter().filter_map(|item| item["id"].as_i64());
            let highest = ids.filter(|id| id.abs() <= MAX_SAFE_INTEGER).max();
            work_items.extend(page);
            if is_last {
                return Ok(work_items);
            }
            // `None` is less than any id, so this also ends a page without ids.
            if highest <= after_id {
                return Err(BoardError::Other(
                    "az boards query paging did not advance past the last page".to_owned(),
                ));
            }
            after_id = highest;
        }
        Err(BoardError::Other(format!(
            "az boards query paging passed {MAX_PAGES} pages"
        )))
    }

    /// `fetchWorkItems`: every work item of a query. Kept for a minute.
    pub(super) async fn fetch_work_items(
        &self,
        organization: &str,
        query: &WorkItemQuery<'_>,
    ) -> Result<Arc<Vec<Value>>, BoardError> {
        self.installed_for_import().await?;
        let key = format!(
            "{organization}/{}:{:?}:{}:{}:{}",
            query.project,
            query.state,
            query.search.unwrap_or_default(),
            query.iteration.unwrap_or_default(),
            query.changed_since.unwrap_or_default(),
        );
        let now = self.now();
        let is_fresh = |cached: &CachedQuery| now - cached.asked_at < QUERY_CACHE_TTL_MS;
        if let Some(cached) = lock(&self.queries)
            .get(&key)
            .filter(|cached| is_fresh(cached))
        {
            return Ok(cached.work_items.clone());
        }
        let work_items = self
            .all_pages(
                organization,
                query,
                wiql::work_items,
                failures::import_failure,
            )
            .await?;
        if let Some(first) = work_items.first()
            && field(first, "fields")?.is_null()
        {
            return Err(BoardError::Other(
                "az boards query returned work items with no fields".to_owned(),
            ));
        }
        let work_items = Arc::new(work_items);
        let mut queries = lock(&self.queries);
        queries.retain(|_, cached| is_fresh(cached));
        if queries.len() >= QUERY_CACHE_SIZE {
            queries.shift_remove_index(0);
        }
        let cached = CachedQuery {
            work_items: work_items.clone(),
            asked_at: now,
        };
        queries.insert(key, cached);
        Ok(work_items)
    }

    /// `fetchWorkItemIds`. Unlike the import, a failure keeps the text of the program.
    pub(super) async fn fetch_work_item_ids(
        &self,
        organization: &str,
        query: &WorkItemQuery<'_>,
    ) -> Result<Vec<String>, BoardError> {
        self.installed_for_import().await?;
        let work_items = self
            .all_pages(organization, query, wiql::work_item_ids, |error| error)
            .await?;
        let ids = work_items.iter().filter_map(|item| number(&item["id"]));
        Ok(ids.map(|id| id.to_string()).collect())
    }

    /// `getAccessToken`: a token for downloads.
    pub(super) async fn access_token(&self) -> Result<String, BoardError> {
        if let Some(token) = &*lock(&self.token)
            && token
                .expires_at
                .is_some_and(|expires_at| self.now() < expires_at - TOKEN_REFRESH_BUFFER_MS)
        {
            return Ok(token.text.clone());
        }
        let run = AzRun::new([
            "account",
            "get-access-token",
            "--resource",
            RESOURCE_ID,
            "--output",
            "json",
        ]);
        let answer = parse_json(&self.run_for_import(run).await?.stdout)?;
        let token = text(field(&answer, "accessToken")?);
        // `az` writes it as `2026-12-01 10:00:00.000000`, in the computer's own time.
        let expires_on = text(&answer["expiresOn"]).replacen(' ', "T", 1);
        *lock(&self.token) = Some(Token {
            text: token.clone(),
            expires_at: parse_date(&expires_on, &self.parts.clock.zone()),
        });
        Ok(token)
    }

    /// `fetchWorkItemsWithRelations`: what each work item is linked to, by its id.
    pub(super) async fn fetch_relations(
        &self,
        organization: &str,
        project: &str,
        work_items: &[Value],
    ) -> Result<HashMap<String, Value>, BoardError> {
        let url = format!(
            "{}/{project}/_apis/wit/workitems",
            organization_url(organization)
        );
        let mut relations = HashMap::new();
        for batch in work_items.chunks(RELATIONS_PER_REQUEST) {
            // `join` writes nothing for a work item without an id.
            let ids = batch.iter().map(|item| match &item["id"] {
                Value::Null => String::new(),
                id => id_text(id),
            });
            let ids = ids.collect::<Vec<_>>();
            // The parameters are arguments of their own, because `cmd.exe` ends a command at an `&`.
            let ids = format!("ids={}", ids.join(","));
            let run = AzRun::new([
                "rest",
                "--method",
                "get",
                "--url",
                &url,
                "--resource",
                RESOURCE_ID,
                "--url-parameters",
                &ids,
                "$expand=relations",
                "api-version=7.0",
            ]);
            let output = self
                .run_for_import(run.taking(WORK_ITEMS_MAX_BUFFER))
                .await?;
            let answer = parse_json(&output.stdout)?;
            let rows = field(&answer, "value")?
                .as_array()
                .ok_or_else(|| BoardError::unexpected_shape("parsed.value is not iterable"))?;
            for row in rows {
                let linked = field(row, "relations")?;
                if !linked.is_null() {
                    relations.insert(id_text(&row["id"]), linked.clone());
                }
            }
        }
        Ok(relations)
    }

    /// `fetchCommentSectionsForItems`: the comments of each work item as text, by its id. A work item that
    /// cannot be asked has none.
    pub(super) async fn fetch_comment_sections(
        &self,
        organization: &str,
        project: &str,
        ids: &[String],
    ) -> HashMap<String, String> {
        let mut sections = HashMap::new();
        for batch in ids.chunks(COMMENT_FETCH_CONCURRENCY) {
            let reads = batch.iter().map(async |id| {
                let comments = self.fetch_comments(organization, project, id).await.ok()?;
                (!comments.is_empty()).then(|| {
                    let section = format_comments_section(&comments, &self.parts.clock.zone());
                    (id.clone(), section)
                })
            });
            sections.extend(join_all(reads).await.into_iter().flatten());
        }
        sections
    }

    async fn fetch_comments(
        &self,
        organization: &str,
        project: &str,
        id: &str,
    ) -> Result<Vec<ImportedComment>, BoardError> {
        let url = format!(
            "{}/{project}/_apis/wit/workitems/{id}/comments",
            organization_url(organization)
        );
        let run = AzRun::new([
            "rest",
            "--method",
            "get",
            "--url",
            &url,
            "--resource",
            RESOURCE_ID,
            "--url-parameters",
            "api-version=7.0-preview.4",
        ]);
        let answer = parse_json(&self.run(run).await?.stdout)?;
        let comment = |comment: &Value| ImportedComment {
            author: comment["createdBy"]["displayName"]
                .as_str()
                .map(str::to_owned),
            created_at: text(&comment["createdDate"]),
            html: text(&comment["text"]),
        };
        Ok(items(field(&answer, "comments")?)
            .iter()
            .map(comment)
            .collect())
    }

    /// `mapToExternalIssues`. The original can also add comments here, which nothing asks for: they come
    /// when the user picked the work items.
    pub(super) fn to_external_issues(
        &self,
        work_items: &[Value],
        (organization, project): (&str, &str),
        already_imported: &HashSet<String>,
        relations: &HashMap<String, Value>,
    ) -> Vec<ExternalIssue> {
        let now = self.now();
        let external = |item: &Value| {
            let id = id_text(&item["id"]);
            let fields = &item["fields"];
            let body = convert_html_to_markdown(&description(fields));
            let files = relations.get(&id).map_or(&[][..], |linked| items(linked));
            let files: Vec<_> = files
                .iter()
                .filter_map(|linked| file_of(linked, now))
                .collect();
            let images = extract_inline_image_urls(&body, now).len();
            let state = fields["System.State"].as_str().unwrap_or("Unknown");
            let moment = |name: &str| {
                fields[name]
                    .as_str()
                    .map_or_else(|| to_iso_string(now).unwrap_or_default(), str::to_owned)
            };
            let state_category = if CLOSED_STATES.contains(&state) {
                ExternalIssueStateCategory::Closed
            } else {
                ExternalIssueStateCategory::Open
            };
            ExternalIssue {
                external_source: ExternalSource::AzureDevops.into(),
                external_url: format!(
                    "{}/{project}/_workitems/edit/{id}",
                    organization_url(organization)
                ),
                title: fields["System.Title"]
                    .as_str()
                    .map_or_else(|| format!("Work Item {id}"), str::to_owned),
                body,
                labels: tags(&fields["System.Tags"]),
                assignee: filled(&fields["System.AssignedTo"])
                    .or_else(|| fields["System.AssignedTo"]["displayName"].as_str())
                    .map(str::to_owned),
                state: state.to_owned(),
                state_category: state_category.into(),
                work_item_type: fields["System.WorkItemType"].as_str().map(str::to_owned),
                display_id: None,
                priority: None,
                due_date: None,
                state_order: None,
                created_at: moment("System.CreatedDate"),
                updated_at: moment("System.ChangedDate"),
                already_imported: already_imported.contains(&id),
                attachment_count: Number::new((images + files.len()) as f64),
                file_attachments: Some(files).filter(|files| !files.is_empty()),
                external_id: id,
            }
        };
        work_items.iter().map(external).collect()
    }
}

/// The texts of a work item. Which ones it has depends on its type.
fn description(fields: &Value) -> String {
    let texts = [
        ("Description", "System.Description"),
        ("Repro Steps", "Microsoft.VSTS.TCM.ReproSteps"),
        (
            "Acceptance Criteria",
            "Microsoft.VSTS.Common.AcceptanceCriteria",
        ),
        ("System Info", "Microsoft.VSTS.TCM.SystemInfo"),
    ];
    let texts = texts.map(|(label, name)| Some((label, filled(&fields[name])?)));
    let texts: Vec<_> = texts.into_iter().flatten().collect();
    if let [(_, only)] = texts[..] {
        return only.to_owned();
    }
    let sections = texts
        .iter()
        .map(|(label, html)| format!("<h3>{label}</h3>\n{html}"));
    sections.collect::<Vec<_>>().join("\n")
}

fn tags(tags: &Value) -> Vec<String> {
    let tags = tags.as_str().unwrap_or_default().split(';').map(trim);
    tags.filter(|tag| !tag.is_empty())
        .map(str::to_owned)
        .collect()
}

/// `extractFileAttachments`, for one link of a work item.
fn file_of(linked: &Value, now: i64) -> Option<FileAttachmentRef> {
    if linked["rel"] != "AttachedFile" {
        return None;
    }
    let (url, attributes) = (text(&linked["url"]), &linked["attributes"]);
    // Without a version, Azure DevOps does not send the file.
    let separator = if url.contains('?') { '&' } else { '?' };
    Some(FileAttachmentRef {
        url: format!("{url}{separator}api-version=7.0"),
        filename: attributes["name"]
            .as_str()
            .map_or_else(|| format!("attachment_{now}"), str::to_owned),
        size_bytes: number(&attributes["resourceSize"]).unwrap_or(Number::ZERO),
        external_ref: None,
    })
}
