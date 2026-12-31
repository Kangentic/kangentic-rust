//! `JiraAdapter`

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use async_trait::async_trait;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use kangentic_boards_shared::error::BoardError;
use kangentic_boards_shared::shared::adapter::{
    BoardAdapter, DownloadedAttachment, Downloads, FindImported, PreparedSource,
    PrerequisiteResult, SourceProject, Supported, look_up_imported,
};
use kangentic_boards_shared::shared::comments_section::{ImportedComment, format_comments_section};
use kangentic_boards_shared::shared::connect_messages::{
    not_connected_message, rejected_token_message,
};
use kangentic_boards_shared::shared::download_file::download_file;
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::network_error::{is_no_answer_status, network_code};
use kangentic_shared_domain::issue_links::{IssueLookupResult, ParsedIssueLink};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    BoardConnectPrefill, ExternalSource, FileAttachmentRef, ImportExecuteInputIssue,
    ImportFetchInput, ImportFetchResult, IssueTracker, JiraAuthStatus, JiraAuthStatusReason,
    Number,
};
use serde_json::{Value, json};
use url::Url;

use super::accounts::{JiraAccounts, JiraCredential, is_refresh_unavailable};
use super::client::{JiraClient, JiraPage, Listing, as_http_error};
use super::jql::with_updated_since;
use super::mapper::{JiraBoardColumn, board_columns, to_external_issue};
use super::site;
use super::source::{JiraSource, SourceKind, is_source, parse};
use crate::answer::{field, text};
use crate::downloads::run_downloads;
use crate::js::lock;
use crate::service::{page_key, server_label, sign_in_refused};

const COMMENT_CONCURRENCY: usize = 4;
const ID_PAGE_SIZE: Number = Number::new(1000.0);

/// Where each page of a list starts, by the list and the bits of the page's number.
type Starts<T> = Mutex<HashMap<String, HashMap<u64, T>>>;

fn start_of<T: Clone>(starts: &Starts<T>, list: &str, page: Number) -> Option<T> {
    lock(starts).get(list)?.get(&page_key(page.get())).cloned()
}

/// Notes where the next page starts, or forgets the list after its last page.
fn note_next<T>(starts: &Starts<T>, list: String, page: Number, next: Option<T>, has_next: bool) {
    let mut starts = lock(starts);
    if !has_next {
        starts.remove(&list);
    } else if let Some(next) = next {
        let next_page = page_key(page.get() + 1.0);
        starts.entry(list).or_default().insert(next_page, next);
    }
}

fn asked_too_early(page: Number) -> BoardError {
    let before = Number::new(page.get() - 1.0);
    BoardError::refusal(format!(
        "Jira page {page} was asked for before page {before}."
    ))
}

/// A page of issues, and the columns of the board they are on.
struct Fetched {
    page: JiraPage,
    columns: Vec<JiraBoardColumn>,
}

/// `JiraAdapter`. The app has one, which remembers where the pages of a list start.
pub struct JiraAdapter {
    accounts: JiraAccounts,
    cursors: Starts<String>,
    offsets: Starts<usize>,
    time_zones: Mutex<HashMap<String, Option<String>>>,
    filters: Mutex<HashMap<String, String>>,
    columns: Mutex<HashMap<String, Vec<JiraBoardColumn>>>,
}

fn rejected_saved_token() -> BoardError {
    sign_in_refused(rejected_token_message("Jira").english())
}

/// `getAuthStatus`: whether the user is signed in to the Jira that a link, a search or a saved source names.
pub(super) async fn auth_status(
    accounts: &JiraAccounts,
    target: Option<&str>,
) -> Result<JiraAuthStatus, BoardError> {
    let mut credentials = accounts.load().await;
    let status = |connected, reason| JiraAuthStatus {
        connected,
        account: None,
        reason,
        site: None,
        prefill: None,
        sign_in_available: true,
    };
    let none = status(false, Some(JiraAuthStatusReason::None));
    let connected = |credential: JiraCredential| JiraAuthStatus {
        prefill: Some(BoardConnectPrefill {
            site: Some(server_label(&credential.site).to_owned()),
            method: Some(credential.method.as_str().to_owned()),
            email: credential.email,
            username: credential.username,
        }),
        site: Some(credential.site),
        account: Some(credential.account),
        ..status(true, None)
    };
    let Some(target) = target.filter(|target| !trim(target).is_empty()) else {
        return Ok(if credentials.is_empty() {
            none
        } else {
            status(true, None)
        });
    };
    let source = if is_source(target) {
        JiraSource::decode(target)?
    } else {
        parse(target)?
    };
    if source.site.is_empty() {
        return Ok(match credentials.len() {
            0 => none,
            1 => credentials
                .pop()
                .map_or(none, |(_, credential)| connected(credential)),
            _ => status(false, Some(JiraAuthStatusReason::AmbiguousSite)),
        });
    }
    Ok(match credentials.shift_remove(&source.site) {
        Some(credential) => connected(credential),
        None => JiraAuthStatus {
            prefill: Some(BoardConnectPrefill {
                site: Some(server_label(&source.site).to_owned()),
                ..BoardConnectPrefill::default()
            }),
            site: Some(source.site),
            ..none
        },
    })
}

/// The name of a source as Jira has it.
fn name_in(answer: &Value) -> Result<Option<String>, BoardError> {
    let name = trim(field(answer, "name")?.as_str().unwrap_or_default());
    Ok(Some(name.to_owned()).filter(|name| !name.is_empty()))
}

/// `sourceRefusal`: what is wrong with a source the user wants to add.
fn source_refusal(error: BoardError, source: &JiraSource, client: &JiraClient) -> BoardError {
    let Some(refusal) = as_http_error(&error) else {
        return error;
    };
    let is = |kind| source.kind == kind;
    match refusal.status {
        401 if is(SourceKind::Board) && client.is_scoped_api_token() => {
            sign_in_refused("This token's scopes can't read boards.")
        }
        401 => rejected_saved_token(),
        403 if is(SourceKind::Board) => {
            BoardError::refusal("This account has no Jira Software access.")
        }
        status if status == 404 || (is(SourceKind::Filter) && status == 400) => {
            let noun = match source.kind {
                SourceKind::Board => "board",
                SourceKind::Filter => "filter",
                SourceKind::Project | SourceKind::Jql => "project",
            };
            BoardError::refusal(format!(
                "No {noun} {} that this account can open.",
                source.value
            ))
        }
        400 if is(SourceKind::Jql) => {
            let message = refusal.code.as_deref().unwrap_or_default();
            if message.to_ascii_lowercase().contains("unbounded") {
                return BoardError::refusal("Jira won't run JQL with no search condition.");
            }
            BoardError::refusal(if message.is_empty() {
                &refusal.message
            } else {
                message
            })
        }
        _ => BoardError::refusal(refusal.code.as_ref().unwrap_or(&refusal.message)),
    }
}

impl JiraAdapter {
    /// An adapter over the app's sign-ins.
    #[must_use]
    pub fn new(accounts: JiraAccounts) -> Self {
        Self {
            accounts,
            cursors: Starts::default(),
            offsets: Starts::default(),
            time_zones: Mutex::default(),
            filters: Mutex::default(),
            columns: Mutex::default(),
        }
    }

    async fn client_for(&self, site: &str) -> Result<JiraClient, BoardError> {
        match self.accounts.load().await.shift_remove(site) {
            Some(credential) => Ok(JiraClient::new(self.accounts.clone(), credential)),
            None => Err(BoardError::refusal(
                not_connected_message(server_label(site)).english(),
            )),
        }
    }

    async fn all_clients(&self) -> Vec<JiraClient> {
        let credentials = self.accounts.load().await.into_values();
        credentials
            .map(|credential| JiraClient::new(self.accounts.clone(), credential))
            .collect()
    }

    async fn prepare(&self, repository: &str) -> Result<PreparedSource, BoardError> {
        let mut source = JiraSource::decode(repository)?;
        if source.site.is_empty() {
            let credentials = self.accounts.load().await;
            let mut sites = credentials.into_keys();
            source.site = sites
                .next()
                .ok_or_else(|| BoardError::refusal(not_connected_message("Jira").english()))?;
            if sites.next().is_some() {
                return Err(BoardError::refusal(
                    "Paste a search link so the site is known.",
                ));
            }
        }
        let client = self.client_for(&source.site).await?;
        let value = &source.value;
        let label = async {
            Ok(match source.kind {
                SourceKind::Board => name_in(&client.board(value).await?)?,
                SourceKind::Project => name_in(&client.project(value).await?)?,
                SourceKind::Filter => name_in(&client.filter(value).await?)?,
                SourceKind::Jql => {
                    client.check_search(value).await?;
                    None
                }
            })
        };
        let label = label
            .await
            .map_err(|error| source_refusal(error, &source, &client))?;
        Ok(PreparedSource {
            label: label.unwrap_or_else(|| source.label()),
            repository: Some(source.encode()),
            ..PreparedSource::default()
        })
    }

    async fn fetch_page(
        &self,
        client: &JiraClient,
        source: &JiraSource,
        input: &ImportFetchInput,
    ) -> Result<Fetched, BoardError> {
        let is_first = input.page == 1.0;
        let since = input.since.as_deref().filter(|since| !since.is_empty());
        let zone = match since {
            Some(_) => self.time_zone_for(client, is_first).await?,
            None => None,
        };
        let site = client.site();
        if source.kind == SourceKind::Board {
            let columns = self.columns_for(client, &source.value, is_first).await?;
            let jql = with_updated_since("", since, zone.as_deref());
            let list = format!("{site}|board|{}|{jql}", source.value);
            let listing = Listing::Board {
                id: source.value.clone(),
                jql,
            };
            let page = self.offset_page(client, list, &listing, input).await?;
            return Ok(Fetched { page, columns });
        }
        let jql = self.jql_of(client, source, is_first).await?;
        let jql = with_updated_since(&jql, since, zone.as_deref());
        let list = format!("{site}|{jql}");
        if !client.is_cloud() {
            let page = self
                .offset_page(client, list, &Listing::Search { jql }, input)
                .await?;
            return Ok(Fetched {
                page,
                columns: Vec::new(),
            });
        }
        let cursor = if is_first {
            None
        } else {
            let cursor = start_of(&self.cursors, &list, input.page);
            Some(cursor.ok_or_else(|| asked_too_early(input.page))?)
        };
        let page = client
            .search_cloud(&jql, input.per_page, cursor.as_deref(), None)
            .await?;
        let next = page.next_page_token.clone();
        note_next(&self.cursors, list, input.page, next, page.has_next());
        Ok(Fetched {
            page,
            columns: Vec::new(),
        })
    }

    async fn offset_page(
        &self,
        client: &JiraClient,
        list: String,
        listing: &Listing,
        input: &ImportFetchInput,
    ) -> Result<JiraPage, BoardError> {
        let start_at = if input.page == 1.0 {
            0
        } else {
            start_of(&self.offsets, &list, input.page).ok_or_else(|| asked_too_early(input.page))?
        };
        let page = client.list(listing, start_at, input.per_page, None).await?;
        let next = start_at + page.issues.len();
        note_next(&self.offsets, list, input.page, Some(next), page.has_next());
        Ok(page)
    }

    async fn columns_for(
        &self,
        client: &JiraClient,
        board: &str,
        is_first: bool,
    ) -> Result<Vec<JiraBoardColumn>, BoardError> {
        let key = format!("{}|{board}", client.site());
        let known = lock(&self.columns).get(&key).cloned();
        if let Some(known) = known.filter(|_| !is_first) {
            return Ok(known);
        }
        let configuration = client
            .board_configuration(board)
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(
                    error = error.name(),
                    "[jira/adapter] board configuration unavailable; showing Jira statuses"
                );
                json!({})
            });
        let columns = board_columns(&configuration)?;
        lock(&self.columns).insert(key, columns.clone());
        Ok(columns)
    }

    async fn jql_of(
        &self,
        client: &JiraClient,
        source: &JiraSource,
        is_first: bool,
    ) -> Result<String, BoardError> {
        let value = &source.value;
        match source.kind {
            SourceKind::Project => {
                return Ok(format!("project = \"{value}\" ORDER BY updated DESC"));
            }
            SourceKind::Jql => return Ok(value.clone()),
            SourceKind::Board | SourceKind::Filter => {}
        }
        let key = format!("{}|{value}", client.site());
        let known = lock(&self.filters).get(&key).cloned();
        if let Some(known) = known.filter(|_| !is_first) {
            return Ok(known);
        }
        let filter = client.filter(value).await?;
        let jql = match trim(field(&filter, "jql")?.as_str().unwrap_or_default()) {
            "" => format!("filter = {value}"),
            jql => jql.to_owned(),
        };
        lock(&self.filters).insert(key, jql.clone());
        Ok(jql)
    }

    /// The zone Jira reads the dates of this user's searches in.
    async fn time_zone_for(
        &self,
        client: &JiraClient,
        is_first: bool,
    ) -> Result<Option<String>, BoardError> {
        let site = client.site();
        let known = lock(&self.time_zones).get(&site).cloned();
        if let Some(known) = known.filter(|_| !is_first) {
            return Ok(known);
        }
        let myself = client.myself().await?;
        let zone = field(&myself, "timeZone")?.as_str().map(str::to_owned);
        lock(&self.time_zones).insert(site, zone.clone());
        Ok(zone)
    }

    async fn external_ids(&self, repository: &str) -> Result<Vec<String>, BoardError> {
        let source = JiraSource::decode(repository)?;
        let client = self.client_for(&source.site).await?;
        let listing = if source.kind == SourceKind::Board {
            Listing::Board {
                id: source.value,
                jql: String::new(),
            }
        } else {
            let jql = self.jql_of(&client, &source, true).await?;
            if client.is_cloud() {
                return cloud_ids(&client, &jql).await;
            }
            Listing::Search { jql }
        };
        let mut ids = Vec::new();
        loop {
            let page = client
                .list(&listing, ids.len(), ID_PAGE_SIZE, Some("id"))
                .await?;
            ids.extend(page.ids()?);
            let is_done = |total: f64| ids.len() as f64 >= total;
            if page.issues.is_empty() || page.total.is_some_and(is_done) {
                return Ok(ids);
            }
        }
    }

    async fn hydrate(
        &self,
        repository: &str,
        issues: Vec<ImportExecuteInputIssue>,
    ) -> Result<Vec<ImportExecuteInputIssue>, BoardError> {
        let source = JiraSource::decode(repository)?;
        let client = self.client_for(&source.site).await?;
        let ids: Vec<String> = issues
            .iter()
            .map(|issue| issue.external_id.clone())
            .collect();
        let reads: Vec<_> = ids.iter().map(|id| self.comments_of(&client, id)).collect();
        let sections: Vec<_> = stream::iter(reads)
            .buffer_unordered(COMMENT_CONCURRENCY)
            .try_collect()
            .await?;
        let sections: HashMap<String, String> = sections.into_iter().flatten().collect();
        let with_comments = |mut issue: ImportExecuteInputIssue| {
            if let Some(section) = sections.get(&issue.external_id) {
                if !issue.body.is_empty() {
                    issue.body.push_str("\n\n");
                }
                issue.body.push_str(section);
            }
            issue
        };
        Ok(issues.into_iter().map(with_comments).collect())
    }

    /// The comments of one issue as text, with its id. `None` when it has none, or they are not for this user.
    async fn comments_of(
        &self,
        client: &JiraClient,
        id: &str,
    ) -> Result<Option<(String, String)>, BoardError> {
        let comments = match client.comments(id).await {
            Err(error)
                if as_http_error(&error).is_some_and(|error| matches!(error.status, 403 | 404)) =>
            {
                return Ok(None);
            }
            comments => comments?,
        };
        let mut shown = Vec::new();
        for comment in &comments {
            let html = text(field(comment, "renderedBody")?);
            if !trim(&html).is_empty() {
                shown.push(ImportedComment {
                    author: comment["author"]["displayName"].as_str().map(str::to_owned),
                    created_at: text(&comment["created"]),
                    html,
                });
            }
        }
        let section = || format_comments_section(&shown, &self.accounts.clock.zone());
        Ok((!shown.is_empty()).then(|| (id.to_owned(), section())))
    }

    async fn look_up(&self, link: &ParsedIssueLink) -> Result<IssueLookupResult, BoardError> {
        let is_for_jira = link.tracker == IssueTracker::Jira;
        if !is_for_jira || link.repository.as_ref().is_none_or(String::is_empty) {
            return Ok(IssueLookupResult::Unavailable);
        }
        let url = Url::parse(&link.url).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
        let mut credentials = self.accounts.load().await;
        let Some(credential) = credentials.shift_remove(&site::base_of(&url)) else {
            return Ok(IssueLookupResult::Unavailable);
        };
        let client = JiraClient::new(self.accounts.clone(), credential);
        match client.issue_title(&link.issue_id).await {
            Ok(Some(title)) => Ok(IssueLookupResult::Found { title }),
            Ok(None) => Ok(IssueLookupResult::NotFound),
            // A page that is not JSON has a status that says all is well.
            Err(error)
                if as_http_error(&error).is_some_and(|error| {
                    (200..300).contains(&error.status) || is_no_answer_status(error.status)
                }) || is_refresh_unavailable(&error)
                    || network_code(&error).is_some() =>
            {
                Ok(IssueLookupResult::Unavailable)
            }
            Err(error) => Err(error),
        }
    }

    /// Downloads one file, with the sign-in of the Jira it is on.
    async fn download(
        &self,
        url: String,
        filename: String,
        owner: Option<&JiraClient>,
    ) -> Result<Option<DownloadedAttachment>, BoardError> {
        let headers = match owner {
            Some(owner) => vec![(
                "Authorization".to_owned(),
                owner.fresh_authorization().await?,
            )],
            None => Vec::new(),
        };
        download_file(&*self.accounts.http, &url, &filename, &headers).await
    }
}

/// `listExternalIds` at Atlassian.
async fn cloud_ids(client: &JiraClient, jql: &str) -> Result<Vec<String>, BoardError> {
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let page = client
            .search_cloud(jql, ID_PAGE_SIZE, cursor.as_deref(), Some("id"))
            .await?;
        ids.extend(page.ids()?);
        cursor = page.next_page_token.filter(|_| page.is_last != Some(true));
        let Some(cursor) = &cursor else {
            return Ok(ids);
        };
        if !seen.insert(cursor.clone()) {
            return Err(BoardError::Other(
                "Jira returned the same search cursor twice".to_owned(),
            ));
        }
    }
}

#[async_trait]
impl BoardAdapter for JiraAdapter {
    fn id(&self) -> ExternalSource {
        ExternalSource::Jira
    }

    fn display_name(&self) -> &'static str {
        "Jira"
    }

    fn icon(&self) -> &'static str {
        "square-kanban"
    }

    fn work_item_type_is_item_type(&self) -> bool {
        true
    }

    async fn check_prerequisites(
        &self,
        repository: Option<&str>,
    ) -> Result<PrerequisiteResult, BoardError> {
        let mut credentials = self.accounts.load().await;
        let result = |message: Option<String>| PrerequisiteResult {
            cli_ok: true,
            auth_ok: message.is_none(),
            message,
        };
        let Some(repository) = repository.filter(|repository| !repository.is_empty()) else {
            let missing = credentials.is_empty();
            return Ok(result(
                missing.then(|| not_connected_message("Jira").show()),
            ));
        };
        let source = JiraSource::decode(repository)?;
        let Some(credential) = credentials.shift_remove(&source.site) else {
            let message = not_connected_message(server_label(&source.site));
            return Ok(result(Some(message.show())));
        };
        let client = JiraClient::new(self.accounts.clone(), credential);
        // Anything but a refusal shows when the issues are read.
        let is_refused = client
            .myself()
            .await
            .is_err_and(|error| as_http_error(&error).is_some_and(|error| error.status == 401));
        Ok(result(
            is_refused.then(|| rejected_token_message("Jira").show()),
        ))
    }

    fn prepare_source<'call>(
        &'call self,
        repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, PreparedSource> {
        Some(Box::pin(self.prepare(repository)))
    }

    async fn fetch(
        &self,
        input: &ImportFetchInput,
        find_already_imported: FindImported,
        _project: Option<&SourceProject>,
    ) -> Result<ImportFetchResult, BoardError> {
        let source = JiraSource::decode(&input.repository)?;
        let client = self.client_for(&source.site).await?;
        let shown = |error: BoardError| match as_http_error(&error) {
            Some(refusal) if refusal.status == 401 => rejected_saved_token(),
            Some(refusal) => BoardError::refusal(refusal.code.as_ref().unwrap_or(&refusal.message)),
            None => error,
        };
        let Fetched { page, columns } = self
            .fetch_page(&client, &source, input)
            .await
            .map_err(shown)?;
        let already_imported =
            look_up_imported(find_already_imported, self.id(), page.ids()?).await?;
        let own_zone = self.accounts.clock.zone();
        let issue =
            |raw| to_external_issue(raw, &source.site, &columns, &already_imported, &own_zone);
        let issues = page
            .issues
            .iter()
            .map(issue)
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ImportFetchResult {
            total_count: Number::new(page.total.unwrap_or(issues.len() as f64)),
            has_next_page: page.has_next(),
            issues,
        })
    }

    fn hydrate_for_import<'call>(
        &'call self,
        repository: &'call str,
        issues: Vec<ImportExecuteInputIssue>,
    ) -> Supported<'call, Vec<ImportExecuteInputIssue>> {
        Some(Box::pin(self.hydrate(repository, issues)))
    }

    fn list_external_ids<'call>(
        &'call self,
        _source: ExternalSource,
        repository: &'call str,
        _project: Option<&'call SourceProject>,
    ) -> Supported<'call, Vec<String>> {
        Some(Box::pin(self.external_ids(repository)))
    }

    async fn download_images(&self, markdown_body: &str) -> Result<Downloads, BoardError> {
        let images = extract_inline_image_urls(markdown_body, self.accounts.clock.now_ms());
        if images.is_empty() {
            return Ok(Downloads::default());
        }
        let clients = self.all_clients().await;
        let downloads: Vec<_> = images
            .into_iter()
            .map(|image| {
                let owner = clients.iter().find(|client| client.owns_url(&image.url));
                self.download(image.url, image.filename, owner)
            })
            .collect();
        run_downloads(downloads).await
    }

    fn download_file_attachments<'call>(
        &'call self,
        attachments: &'call [FileAttachmentRef],
    ) -> Supported<'call, Downloads> {
        Some(Box::pin(async move {
            let clients = self.all_clients().await;
            let downloads: Vec<_> = attachments
                .iter()
                .map(|file| {
                    let owner = clients.iter().find(|client| client.owns_url(&file.url));
                    let id = file.external_ref.as_deref().filter(|id| !id.is_empty());
                    let url = match (owner, id) {
                        (Some(owner), Some(id)) => owner.attachment_download_url(id, &file.url),
                        _ => file.url.clone(),
                    };
                    self.download(url, file.filename.clone(), owner)
                })
                .collect();
            run_downloads(downloads).await
        }))
    }

    fn keep_sign_in_alive(&self, now: Option<i64>) -> Supported<'_, ()> {
        Some(Box::pin(self.accounts.keep_alive(now)))
    }

    fn get_issue<'call>(
        &'call self,
        link: &'call ParsedIssueLink,
    ) -> Supported<'call, IssueLookupResult> {
        Some(Box::pin(self.look_up(link)))
    }
}
