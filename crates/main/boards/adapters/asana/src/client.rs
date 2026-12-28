//! Asks Asana: `client.ts`, `constants.ts` and `credential-store.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::{StreamExt as _, stream};
use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_boards_shared::outside::{Clock, Fetched, Http, HttpRequest, fetch};
use kangentic_boards_shared::shared::adapter::{DownloadedAttachment, Downloads};
use kangentic_boards_shared::shared::download_file::download_file;
use kangentic_boards_shared::shared::mapping::extract_inline_image_urls;
use kangentic_boards_shared::shared::rate_limit::{BackoffOptions, with_backoff};
use kangentic_boards_shared::shared::service_parts::ServiceParts;
use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::js::trim;
use kangentic_shared_types::{
    FileAttachmentRef, ImportFetchInput, ImportFetchInputState, Number, Secret,
};
use serde::Serialize;
use serde_json::Value;
use url::{Url, form_urlencoded};

use crate::answer::{body_start, field, filled, parse_json, rows, text};
use crate::js::{lock, to_iso_string};
use crate::secret_file::SignInFile;
use crate::service::{host_of, page_key};

const API_BASE: &str = "https://app.asana.com/api/1.0";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// How many tasks are asked for their files at once.
const ATTACHMENT_CONCURRENCY: usize = 5;
const ATTACHMENT_FIELDS: &str = "name,size,download_url,resource_subtype";
const TASK_FIELDS: &str = "name,notes,html_notes,completed,permalink_url,created_at,modified_at,due_on,num_attachments,assignee.name,tags.name,memberships.section.name,custom_fields.name,custom_fields.type,custom_fields.resource_subtype,custom_fields.display_value,custom_fields.text_value,custom_fields.number_value,custom_fields.enum_value.name,custom_fields.multi_enum_values.name,custom_fields.date_value.date";
pub(super) const NOT_CONNECTED: Message =
    msg!("Not connected to Asana. Click \"Connect Asana\" to paste a Personal Access Token.");

/// `AsanaError`
fn asana_error(message: String, status: u16) -> BoardError {
    BoardError::Service(ServiceError {
        name: "AsanaError",
        message,
        status,
        code: None,
        retry_after_ms: None,
    })
}

/// `isAsanaAuthedDownloadHost`: whether this place gets the token. The address of a file in Asana's storage is signed
/// and needs none.
pub(super) fn is_authed_download_host(host: &str) -> bool {
    host == "app.asana.com"
}

/// The token the user made, in the same file and form as the Electron app's.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct AsanaCredential {
    pub(super) access_token: Secret,
    pub(super) user_email: String,
    pub(super) saved_at: String,
}

/// `parseCredential`: `None` when there is no token in it.
pub(super) fn parse_credential(plaintext: &str) -> Result<Option<AsanaCredential>, BoardError> {
    let stored = parse_json(plaintext)?;
    Ok(filled(&stored["accessToken"]).map(|token| AsanaCredential {
        access_token: Secret(token.to_owned()),
        user_email: text(&stored["userEmail"]),
        saved_at: text(&stored["savedAt"]),
    }))
}

/// Asana with the file of the saved token, which every client reads.
#[derive(Clone)]
pub(super) struct AsanaAccount {
    http: Arc<dyn Http>,
    clock: Arc<dyn Clock>,
    pub(super) file: SignInFile,
}

impl AsanaAccount {
    async fn get(&self, path_and_query: &str, token: &Secret) -> Result<Fetched, BoardError> {
        let request = HttpRequest::get(format!("{API_BASE}{path_and_query}"))
            .header("Authorization", format!("Bearer {}", token.0))
            .header("accept", "application/json");
        fetch(&*self.http, request, REQUEST_TIMEOUT).await
    }

    /// `validateToken`: whose token this is, which is not saved yet.
    pub(super) async fn validate(&self, token: &Secret) -> Result<Value, BoardError> {
        let answer = self.get("/users/me", token).await?;
        if !answer.is_ok() {
            let (status, text) = (answer.status, body_start(&answer, 500));
            return Err(asana_error(
                format!("Asana token validation failed ({status}): {text}"),
                status,
            ));
        }
        answer.json()
    }

    pub(super) async fn load(&self) -> Option<AsanaCredential> {
        self.file.load(parse_credential).await
    }

    /// `saveCredential`
    pub(super) async fn save(
        &self,
        access_token: Secret,
        user_email: String,
    ) -> Result<(), BoardError> {
        let credential = AsanaCredential {
            access_token,
            user_email,
            saved_at: to_iso_string(self.clock.now_ms()).unwrap_or_default(),
        };
        let text = serde_json::to_string(&credential)
            .map_err(|error| BoardError::unreadable_json(&error))?;
        self.file.save(&text).await
    }
}

/// Where each page of one search starts, by the bits of its number.
type Cursors = HashMap<u64, String>;

#[derive(Default)]
struct Remembered {
    credential: Option<AsanaCredential>,
    cursors: HashMap<String, Cursors>,
    projects: HashMap<String, Arc<Value>>,
}

/// The tasks on a page, and whether there is another.
pub(super) struct TaskPage {
    pub(super) tasks: Vec<Value>,
    pub(super) has_next_page: bool,
}

/// `AsanaClient`, which the adapter has one of.
///
/// It keeps the token it read. As in the original, a new token or a Disconnect does not reach it: it goes
/// on with the old one until Asana refuses that.
pub struct AsanaClient {
    pub(super) account: AsanaAccount,
    remembered: Mutex<Remembered>,
}

fn attachment_query() -> String {
    form_urlencoded::Serializer::new(String::new())
        .append_pair("opt_fields", ATTACHMENT_FIELDS)
        .finish()
}

fn task_query(
    input: &ImportFetchInput,
    search: &str,
    state: ImportFetchInputState,
    offset: Option<&str>,
) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("opt_fields", TASK_FIELDS)
        .append_pair("limit", &input.per_page.to_string());
    if let Some(offset) = offset {
        query.append_pair("offset", offset);
    }
    if search.is_empty() {
        if state == ImportFetchInputState::Open {
            query.append_pair("completed_since", "now");
        }
        return query.finish();
    }
    query
        .append_pair("text", search)
        .append_pair("projects.any", &input.repository);
    match state {
        ImportFetchInputState::Open => query.append_pair("completed", "false"),
        ImportFetchInputState::Closed => query.append_pair("completed", "true"),
        ImportFetchInputState::All => &mut query,
    };
    query.finish()
}

impl AsanaClient {
    /// A client over the saved token.
    #[must_use]
    pub fn new(parts: &ServiceParts) -> Self {
        Self {
            account: AsanaAccount {
                http: parts.http.clone(),
                clock: parts.clock.clone(),
                file: SignInFile::new(parts),
            },
            remembered: Mutex::default(),
        }
    }

    pub(super) fn now_ms(&self) -> i64 {
        self.account.clock.now_ms()
    }

    /// `ensureCredential`
    pub(super) async fn credential(&self) -> Option<AsanaCredential> {
        let known = lock(&self.remembered).credential.clone();
        if known.is_some() {
            return known;
        }
        let read = self.account.load().await;
        lock(&self.remembered).credential.clone_from(&read);
        read
    }

    /// `getMe`: whether Asana takes the token.
    pub(super) async fn check(&self) -> Result<(), BoardError> {
        field(&self.request("/users/me").await?, "data").map(|_| ())
    }

    /// `getProject`. Kept for as long as the client is.
    pub(super) async fn project(&self, project: &str) -> Result<Option<Arc<Value>>, BoardError> {
        if let Some(known) = lock(&self.remembered).projects.get(project) {
            return Ok(Some(known.clone()));
        }
        let path = format!("/projects/{project}?opt_fields=name,workspace.gid,workspace.name");
        let answer = self.request(&path).await?;
        let read = field(&answer, "data")?;
        if read.is_null() {
            return Ok(None);
        }
        let read = Arc::new(read.clone());
        lock(&self.remembered)
            .projects
            .insert(project.to_owned(), read.clone());
        Ok(Some(read))
    }

    /// `listTasks`. Asana only goes from a page to the next one.
    pub(super) async fn list_tasks(
        &self,
        input: &ImportFetchInput,
    ) -> Result<TaskPage, BoardError> {
        let project = &input.repository;
        let search = trim(input.search_query.as_deref().unwrap_or_default());
        let state = input.state.unwrap_or(ImportFetchInputState::All);
        let is_searching = !search.is_empty();
        let key = format!("{project}|{search}|{state:?}");
        let page = input.page.get();
        let offset = {
            let mut remembered = lock(&self.remembered);
            if page == 1.0 {
                remembered.cursors.insert(key.clone(), Cursors::new());
            }
            remembered
                .cursors
                .get(&key)
                .and_then(|cursors| cursors.get(&page_key(page)))
                .cloned()
        };
        if page > 1.0 && offset.is_none() {
            return Err(BoardError::Other(format!(
                "Asana pagination skipped: caller asked for page {} without first fetching page {}.",
                input.page,
                Number::new(page - 1.0)
            )));
        }
        let path = if is_searching {
            format!(
                "/workspaces/{}/tasks/search",
                self.workspace_of(project).await?
            )
        } else {
            format!("/projects/{project}/tasks")
        };
        let query = task_query(input, search, state, offset.as_deref());
        let answer = self.request(&format!("{path}?{query}")).await?;
        let mut tasks = rows(field(&answer, "data")?)?.to_vec();
        // A project's tasks cannot be asked for by state.
        if !is_searching && state == ImportFetchInputState::Closed {
            let mut closed = Vec::new();
            for task in tasks {
                if *field(&task, "completed")? == true {
                    closed.push(task);
                }
            }
            tasks = closed;
        }
        let next = answer["next_page"]["offset"].as_str();
        if let Some(next) = next.filter(|offset| !offset.is_empty()) {
            lock(&self.remembered)
                .cursors
                .entry(key)
                .or_default()
                .insert(page_key(page + 1.0), next.to_owned());
        }
        Ok(TaskPage {
            tasks,
            has_next_page: next.is_some(),
        })
    }

    async fn workspace_of(&self, project: &str) -> Result<String, BoardError> {
        let read = self.project(project).await?;
        read.as_ref()
            .and_then(|read| filled(&read["workspace"]["gid"]))
            .map(str::to_owned)
            .ok_or_else(|| {
                BoardError::refusal(format!(
                    "Unable to resolve Asana workspace for project {project}."
                ))
            })
    }

    /// `fetchAttachmentsForTasks`: the files of every task that has some. A task that cannot be asked has
    /// none.
    pub(super) async fn attachments_of(
        &self,
        tasks: &[Value],
    ) -> Result<HashMap<String, Vec<Value>>, BoardError> {
        let mut asked = Vec::new();
        for task in tasks {
            if field(task, "num_attachments")?.as_f64().unwrap_or_default() > 0.0 {
                asked.push(text(&task["gid"]));
            }
        }
        let reads = asked.into_iter().map(async |task| {
            let read = self.list_attachments(&task).await.unwrap_or_else(|error| {
                tracing::warn!(
                    error = error.name(),
                    "[asana/client] failed to list the attachments of a task"
                );
                Vec::new()
            });
            (task, read)
        });
        Ok(stream::iter(reads)
            .buffer_unordered(ATTACHMENT_CONCURRENCY)
            .collect()
            .await)
    }

    async fn list_attachments(&self, task: &str) -> Result<Vec<Value>, BoardError> {
        let path = format!("/tasks/{task}/attachments?{}", attachment_query());
        let answer = self.request(&path).await?;
        Ok(rows(field(&answer, "data")?)?.to_vec())
    }

    /// `getAttachment`: the address to download a file from, which is good for two minutes.
    async fn fresh_download_url(&self, attachment: &str) -> Option<String> {
        let path = format!("/attachments/{attachment}?{}", attachment_query());
        let read = async {
            let answer = self.request(&path).await?;
            Ok(filled(&field(&answer, "data")?["download_url"]).map(str::to_owned))
        };
        read.await.unwrap_or_else(|error: BoardError| {
            tracing::warn!(
                error = error.name(),
                "[asana/client] failed to fetch an attachment"
            );
            None
        })
    }

    /// `downloadInlineImages`
    pub(super) async fn download_images(&self, markdown: &str) -> Result<Downloads, BoardError> {
        let mut downloads = Downloads::default();
        for image in extract_inline_image_urls(markdown, self.now_ms()) {
            self.download_into(&mut downloads, &image.url, &image.filename)
                .await?;
        }
        Ok(downloads)
    }

    /// `downloadFileAttachments`
    pub(super) async fn download_files(
        &self,
        files: &[FileAttachmentRef],
    ) -> Result<Downloads, BoardError> {
        let mut downloads = Downloads::default();
        for file in files {
            // The address in the list may have run out while the user looked at it.
            let fresh = match file.external_ref.as_deref().filter(|id| !id.is_empty()) {
                Some(attachment) => self.fresh_download_url(attachment).await,
                None => None,
            };
            let url = fresh.as_deref().unwrap_or(&file.url);
            self.download_into(&mut downloads, url, &file.filename)
                .await?;
        }
        Ok(downloads)
    }

    async fn download_into(
        &self,
        downloads: &mut Downloads,
        url: &str,
        filename: &str,
    ) -> Result<(), BoardError> {
        match self.download_one(url, filename).await? {
            Some(file) => downloads.attachments.push(file),
            None => downloads.skipped_count += 1,
        }
        Ok(())
    }

    async fn download_one(
        &self,
        url: &str,
        filename: &str,
    ) -> Result<Option<DownloadedAttachment>, BoardError> {
        let credential = self.credential().await;
        let Ok(address) = Url::parse(url) else {
            return Ok(None);
        };
        let gets_token = address.scheme() == "https" && is_authed_download_host(&host_of(&address));
        let headers: Vec<(String, String)> = credential
            .filter(|_| gets_token)
            .map(|credential| {
                let token = format!("Bearer {}", credential.access_token.0);
                ("Authorization".to_owned(), token)
            })
            .into_iter()
            .collect();
        download_file(&*self.account.http, url, filename, &headers).await
    }

    async fn request(&self, path_and_query: &str) -> Result<Value, BoardError> {
        let options = BackoffOptions {
            max_attempts: 3,
            should_retry: &|error, _| {
                error
                    .service()
                    .is_some_and(|error| matches!(error.status, 429 | 500..=599))
            },
            ..Default::default()
        };
        with_backoff(|| self.request_once(path_and_query), &options).await
    }

    async fn request_once(&self, path_and_query: &str) -> Result<Value, BoardError> {
        let Some(credential) = self.credential().await else {
            return Err(BoardError::Refusal(NOT_CONNECTED.english()));
        };
        let answer = self
            .account
            .get(path_and_query, &credential.access_token)
            .await?;
        let status = answer.status;
        if status == 401 {
            // Also a newer token that was saved since. The original does not look.
            self.account.file.clear().await?;
            lock(&self.remembered).credential = None;
            let text = body_start(&answer, 200);
            return Err(asana_error(
                format!(
                    "Asana authentication failed. Re-paste your Personal Access Token. ({text})"
                ),
                401,
            ));
        }
        if !answer.is_ok() {
            let text = body_start(&answer, 500);
            return Err(asana_error(
                format!("Asana GET {path_and_query} failed ({status}): {text}"),
                status,
            ));
        }
        answer.json()
    }
}
