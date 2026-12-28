//! Asks Trello, and keeps the boards it has read: `client.ts`.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

use futures_util::future::try_join;
use indexmap::IndexMap;
use kangentic_i18n::{Message, msg};
use kangentic_shared_domain::js::first_units;
use kangentic_shared_types::{ExternalIssue, Secret, TrelloBoardSummary, TrelloConnectKind};
use regex::Regex;
use serde_json::Value;
use url::form_urlencoded;

use super::api::{API_BASE, CARD_FIELDS, CARD_PAGE_LIMIT, authorization, is_authed_download_url};
use super::credential::{self, TrelloCredential};
use crate::answer::{field, filled, text};
use crate::error::{BoardError, ServiceError};
use crate::js::{encode_uri_component, pattern, to_iso_string, trim};
use crate::outside::{Clock, Fetched, Http, HttpRequest, fetch};
use crate::shared::adapter::Downloads;
use crate::shared::download_file::download_file;
use crate::shared::encrypted_secret_file::EncryptedSecretFile;
use crate::shared::in_order::{lock, to_the_end};
use crate::shared::rate_limit::{BackoffOptions, with_backoff};
use crate::shared::service_parts::ServiceParts;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
pub(super) const NOT_CONNECTED: Message =
    msg!("Not connected to Trello. Click \"Connect Trello\" to connect.");

/// The half of a sign-in Trello refuses, as [`ServiceError::code`] has it: `TrelloCredentialField`.
pub(super) const API_KEY_FIELD: &str = "apiKey";
const TOKEN_FIELD: &str = "token";

/// `TrelloError`
fn trello_error(message: String, status: u16, field: Option<&str>) -> BoardError {
    BoardError::Service(ServiceError {
        name: "TrelloError",
        message,
        status,
        code: field.map(str::to_owned),
        retry_after_ms: None,
    })
}

/// `credentialFieldFromRefusal`
pub(super) fn refused_field(refusal: &str) -> &'static str {
    static KEY: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i-u)\bkey\b"));
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i-u)\btoken\b"));
    if KEY.is_match(refusal) && !TOKEN.is_match(refusal) {
        API_KEY_FIELD
    } else {
        TOKEN_FIELD
    }
}

/// `isDeadCredentialRefusal`: whether the sign-in is no good any more. Trello also answers 401 for a board
/// the user may not see.
pub(super) fn is_dead_credential_refusal(refusal: &str) -> bool {
    static DEAD: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i-u)\binvalid (?:token|key)\b|\bexpired token\b"));
    DEAD.is_match(refusal)
}

/// `readBodyText`
fn body_text(answer: &Fetched) -> String {
    trim(&answer.text().unwrap_or_default()).to_owned()
}

fn refused(refusal: &str, instead: &str) -> BoardError {
    let message = if refusal.is_empty() { instead } else { refusal };
    trello_error(message.to_owned(), 401, Some(refused_field(refusal)))
}

fn path_of(path_and_query: &str) -> &str {
    path_and_query
        .split_once('?')
        .map_or(path_and_query, |(path, _)| path)
}

/// The page of a board's cards before this one.
fn cards_path(encoded_board: &str, before: Option<&str>) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    query.extend_pairs([
        ("fields", CARD_FIELDS),
        ("checklists", "all"),
        ("attachments", "true"),
        ("attachment_fields", "name,url,bytes,isUpload"),
        ("members", "true"),
        ("member_fields", "fullName,username"),
        ("limit", &CARD_PAGE_LIMIT.to_string()),
    ]);
    if let Some(before) = before.filter(|before| !before.is_empty()) {
        query.append_pair("before", before);
    }
    format!("/boards/{encoded_board}/cards/all?{}", query.finish())
}

/// `TrelloBoardSnapshot`: a board as Trello sent it.
#[derive(Debug, Default)]
pub(super) struct TrelloBoard {
    pub(super) lists: Vec<Value>,
    pub(super) cards: Vec<Value>,
    /// The cards as the app's issues, once the adapter has asked for them.
    pub(super) issues: OnceLock<Vec<ExternalIssue>>,
}

#[derive(Default)]
struct Saved {
    /// The sign-in, once it was read from the file.
    credential: Option<TrelloCredential>,
    /// Goes up when the file changes, while nothing else can change the file.
    version: u64,
    /// The version the boards and names were read with.
    boards_version: u64,
    boards: HashMap<String, Arc<TrelloBoard>>,
    names: HashMap<String, String>,
}

impl Saved {
    /// The file has changed. The boards go with the next request, which is when the original notices.
    fn changed(&mut self) {
        self.version += 1;
        self.credential = None;
    }

    fn drop_boards(&mut self) {
        self.boards_version = self.version;
        self.boards.clear();
        self.names.clear();
    }
}

/// `TrelloClient`. The app has one, which the adapter and the connection share.
///
/// The original can also be handed a sign-in that is not in the file. Only its tests do that.
pub struct TrelloClient {
    http: Arc<dyn Http>,
    pub(super) clock: Arc<dyn Clock>,
    file: EncryptedSecretFile,
    saved: Arc<Mutex<Saved>>,
}

impl TrelloClient {
    /// A client over the saved sign-in.
    #[must_use]
    pub fn new(parts: &ServiceParts) -> Self {
        Self {
            http: parts.http.clone(),
            clock: parts.clock.clone(),
            file: parts.secret_file(
                "trello-credentials.json",
                "trello_credential",
                "[trello/credential-store]",
                "credential",
            ),
            saved: Arc::default(),
        }
    }

    /// `getCredential`: the saved sign-in.
    pub async fn credential(&self) -> Option<TrelloCredential> {
        self.credential_and_version().await.0
    }

    /// `loadCredentialEntry`
    pub(super) async fn credential_and_version(&self) -> (Option<TrelloCredential>, u64) {
        let version = {
            let mut saved = lock(&self.saved);
            if saved.boards_version != saved.version {
                saved.drop_boards();
            }
            if saved.credential.is_some() {
                return (saved.credential.clone(), saved.version);
            }
            saved.version
        };
        let read = self.file.read(credential::parse).await;
        if let Some(read) = read.as_ref().filter(|read| read.should_rewrite) {
            self.file.rewrite(read).await;
        }
        let credential = read.map(|read| read.value);
        let mut saved = lock(&self.saved);
        if saved.version == version {
            saved.credential.clone_from(&credential);
        }
        (credential, version)
    }

    /// `saveCredential`. When it cannot be encrypted, the old sign-in and its boards stay.
    pub(super) async fn save_credential(
        &self,
        kind: TrelloConnectKind,
        api_key: Secret,
        token: Secret,
    ) -> Result<(), BoardError> {
        let credential = TrelloCredential {
            kind,
            api_key,
            token,
            saved_at: to_iso_string(self.clock.now_ms()).unwrap_or_default(),
        };
        let text = serde_json::to_string(&credential)
            .map_err(|error| BoardError::unreadable_json(&error))?;
        let saved = self.saved.clone();
        self.file
            .write_and(&text, move || lock(&saved).changed())
            .await
    }

    /// `clearTrelloCredential`
    pub(super) async fn clear_credential(&self) -> Result<(), BoardError> {
        let saved = self.saved.clone();
        self.file
            .remove_if(|| true, move || lock(&saved).changed())
            .await
    }

    /// `validate`: asks Trello whether it takes this key and token, which are not saved yet.
    pub(super) async fn validate(
        &self,
        api_key: &Secret,
        token: &Secret,
    ) -> Result<(), BoardError> {
        let answer = self
            .get("/members/me/boards?filter=open&fields=id", api_key, token)
            .await?;
        if answer.is_ok() {
            return Ok(());
        }
        let (text, status) = (body_text(&answer), answer.status);
        if status == 401 {
            return Err(refused(&text, "Trello refused the key or token."));
        }
        let text = first_units(&text, 200);
        let message = format!("Trello could not check the token ({status}): {text}");
        Err(trello_error(message, status, None))
    }

    /// `listBoards`
    pub(super) async fn list_boards(&self) -> Result<Vec<TrelloBoardSummary>, BoardError> {
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("filter", "open")
            .append_pair("fields", "name,shortLink,url,idOrganization")
            .append_pair("organization", "true")
            .append_pair("organization_fields", "displayName")
            .finish();
        let boards = self
            .request_list(&format!("/members/me/boards?{query}"))
            .await?;
        let mut summaries = Vec::with_capacity(boards.len());
        for board in &boards {
            let Some(short_link) = filled(field(board, "shortLink")?) else {
                continue;
            };
            let trimmed = |value: &Value| {
                Some(trim(value.as_str()?).to_owned()).filter(|text| !text.is_empty())
            };
            summaries.push(TrelloBoardSummary {
                id: text(&board["id"]),
                name: trimmed(&board["name"]).unwrap_or_else(|| short_link.to_owned()),
                url: board["url"].as_str().map_or_else(
                    || format!("https://trello.com/b/{short_link}"),
                    str::to_owned,
                ),
                workspace_name: trimmed(&board["organization"]["displayName"]),
                short_link: short_link.to_owned(),
            });
        }
        Ok(summaries)
    }

    /// `getBoardName`: `None` for a board with no name.
    pub(super) async fn board_name(&self, board: &str) -> Result<Option<String>, BoardError> {
        if let Some(name) = lock(&self.saved).names.get(board) {
            return Ok(Some(name.clone()));
        }
        let path = format!("/boards/{}?fields=name", encode_uri_component(board));
        let answer = self.request(&path).await?;
        let name = trim(field(&answer, "name")?.as_str().unwrap_or_default());
        if name.is_empty() {
            return Ok(None);
        }
        lock(&self.saved)
            .names
            .insert(board.to_owned(), name.to_owned());
        Ok(Some(name.to_owned()))
    }

    /// `loadBoard`. Without `refresh` a board that was read before is not read again.
    ///
    /// The first of the two reads to fail is the answer. The other goes on, and can still find that the
    /// sign-in is no good any more.
    pub(super) async fn load_board(
        self: &Arc<Self>,
        board: &str,
        refresh: bool,
    ) -> Result<Arc<TrelloBoard>, BoardError> {
        let cached = lock(&self.saved).boards.get(board).cloned();
        if let Some(cached) = cached.filter(|_| !refresh) {
            return Ok(cached);
        }
        let encoded = encode_uri_component(board);
        let path = format!("/boards/{encoded}/lists?filter=all&fields=name,closed,pos");
        let trello = self.clone();
        let lists = to_the_end(async move { trello.request_list(&path).await });
        let trello = self.clone();
        let cards = to_the_end(async move { trello.load_all_cards(&encoded).await });
        let (lists, cards) = try_join(lists, cards).await?;
        let loaded = Arc::new(TrelloBoard {
            lists,
            cards,
            issues: OnceLock::new(),
        });
        lock(&self.saved)
            .boards
            .insert(board.to_owned(), loaded.clone());
        Ok(loaded)
    }

    /// `loadAllCards`. Trello pages from the newest card to the oldest.
    async fn load_all_cards(&self, encoded_board: &str) -> Result<Vec<Value>, BoardError> {
        let mut cards = IndexMap::new();
        let mut before: Option<String> = None;
        loop {
            let path = cards_path(encoded_board, before.as_deref());
            let page = self.request_list(&path).await?;
            let (page_length, known) = (page.len(), cards.len());
            before = None;
            for card in page {
                let id = text(field(&card, "id")?);
                if before.as_ref().is_none_or(|oldest| id < *oldest) {
                    before = Some(id.clone());
                }
                cards.entry(id).or_insert(card);
            }
            if page_length < CARD_PAGE_LIMIT || cards.len() == known {
                return Ok(cards.into_values().collect());
            }
        }
    }

    /// `downloadAll`, one after the other. Only Trello's own files need the sign-in.
    pub(super) async fn download_all(
        &self,
        files: Vec<(&str, &str)>,
    ) -> Result<Downloads, BoardError> {
        let mut downloads = Downloads::default();
        for (url, filename) in files {
            let headers = match self.credential().await {
                Some(TrelloCredential { api_key, token, .. }) if is_authed_download_url(url) => {
                    vec![("Authorization".to_owned(), authorization(&api_key, &token))]
                }
                _ => Vec::new(),
            };
            match download_file(&*self.http, url, filename, &headers).await? {
                Some(file) => downloads.attachments.push(file),
                None => downloads.skipped_count += 1,
            }
        }
        Ok(downloads)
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

    async fn request_list(&self, path_and_query: &str) -> Result<Vec<Value>, BoardError> {
        match self.request(path_and_query).await? {
            Value::Array(rows) => Ok(rows),
            _ => {
                let path = path_of(path_and_query);
                Err(trello_error(
                    format!("Trello GET {path} did not return a list."),
                    200,
                    None,
                ))
            }
        }
    }

    async fn request_once(&self, path_and_query: &str) -> Result<Value, BoardError> {
        let (Some(credential), version) = self.credential_and_version().await else {
            return Err(BoardError::Refusal(NOT_CONNECTED.english()));
        };
        let answer = self
            .get(path_and_query, &credential.api_key, &credential.token)
            .await?;
        let status = answer.status;
        if status == 401 {
            let refusal = body_text(&answer);
            if is_dead_credential_refusal(&refusal) {
                self.forget_dead_credential(version).await;
            }
            return Err(refused(&refusal, "Trello refused the stored token."));
        }
        let path = path_of(path_and_query);
        if !answer.is_ok() {
            let text = body_text(&answer);
            let message = format!(
                "Trello GET {path} failed ({status}): {}",
                first_units(&text, 300)
            );
            return Err(trello_error(message, status, None));
        }
        answer.json().map_err(|_| {
            let message = format!("Trello GET {path} returned a body that is not JSON.");
            trello_error(message, status, None)
        })
    }

    /// Deletes the sign-in Trello refused, unless another was saved since the request.
    pub(super) async fn forget_dead_credential(&self, version: u64) {
        let (saved, forgotten) = (self.saved.clone(), self.saved.clone());
        let is_refused_one = move || lock(&saved).version == version;
        let forget = move || {
            let mut saved = lock(&forgotten);
            saved.changed();
            saved.drop_boards();
        };
        if let Err(error) = self.file.remove_if(is_refused_one, forget).await {
            tracing::warn!(
                error = error.name(),
                "[trello/client] could not delete the dead credential"
            );
        }
    }

    async fn get(
        &self,
        path_and_query: &str,
        api_key: &Secret,
        token: &Secret,
    ) -> Result<Fetched, BoardError> {
        let request = HttpRequest::get(format!("{API_BASE}{path_and_query}"))
            .header("Authorization", authorization(api_key, token))
            .header("accept", "application/json");
        fetch(&*self.http, request, REQUEST_TIMEOUT).await
    }
}
