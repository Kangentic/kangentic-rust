//! Asks Linear, and keeps the sign-in fresh: `client.ts`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};
use indexmap::IndexMap;
use jiff::tz::TimeZone;
use kangentic_i18n::compare_text;
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use url::Url;

use super::credential::{self, LinearCredential, LinearSignIn, LinearTokens};
use super::linear_error;
use super::tokens::refresh_access_token;
use crate::answer::{field, field_of, filled, list, number, text};
use crate::error::BoardError;
use crate::js::to_iso_string;
use crate::js_date::parse_date;
use crate::outside::{Clock, Http, HttpRequest, fetch};
use crate::shared::adapter::Downloads;
use crate::shared::connect_messages::not_connected_message;
use crate::shared::download_file::download_file;
use crate::shared::encrypted_secret_file::EncryptedSecretFile;
use crate::shared::in_order::{lock, unfinished};
use crate::shared::mapping::extract_inline_image_urls;
use crate::shared::rate_limit::{BackoffOptions, retry_after_ms_from, with_backoff};
use crate::shared::service_parts::ServiceParts;
use crate::shared::sign_in_renewal::is_sign_in_renewal_due;

const GRAPHQL_URL: &str = "https://api.linear.app/graphql";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const TOKEN_REFRESH_MARGIN_MS: i64 = 5 * 60_000;
const ISSUE_PAGE_SIZE: f64 = 50.0;
const CURSOR_CACHE_MAX_WALKS: usize = 16;
/// The board's columns, by the kind of state.
const STATE_TYPE_ORDER: [&str; 7] = [
    "triage",
    "backlog",
    "unstarted",
    "started",
    "completed",
    "canceled",
    "duplicate",
];

const VIEWER_QUERY: &str =
    "query Viewer { viewer { id name displayName email organization { urlKey } } }";
const ISSUE_TITLE_QUERY: &str = "query IssueTitle($id: String!) { issue(id: $id) { title } }";
const TEAMS_QUERY: &str = "query Teams($after: String) {
  teams(first: 250, after: $after) {
    nodes { id key name }
    pageInfo { hasNextPage endCursor }
  }
}";
const TEAM_QUERY: &str = "query Team($key: String!) {
  teams(first: 1, filter: { key: { eq: $key } }) {
    nodes {
      id key name
      states(first: 250) { nodes { id name type position } }
    }
  }
}";
const ISSUES_QUERY: &str = "query Issues($filter: IssueFilter, $first: Int!, $after: String) {
  issues(first: $first, after: $after, orderBy: updatedAt, filter: $filter) {
    nodes {
      id identifier title description url priority priorityLabel estimate dueDate
      createdAt updatedAt
      state { id name type position }
      assignee { name displayName }
      labels { nodes { name } }
      cycle { number name }
      project { name }
    }
    pageInfo { hasNextPage endCursor }
  }
}";

/// A team issues are imported from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinearTeam {
    pub(super) id: String,
    pub(super) key: String,
    pub(super) name: String,
}

impl LinearTeam {
    fn read(row: &Value) -> Self {
        Self {
            id: text(&row["id"]),
            key: text(&row["key"]),
            name: text(&row["name"]),
        }
    }
}

/// A team's name, and the ids of its states in the order of the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LinearTeamWithStates {
    pub(super) name: String,
    pub(super) state_ids: Vec<String>,
}

/// One page of a team's issues, as Linear sends them.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LinearIssuePage {
    pub(super) issues: Vec<Value>,
    pub(super) has_next_page: bool,
}

/// `sortStatesInBoardOrder`, as the ids alone.
fn state_ids_in_board_order(states: &[Value]) -> Result<Vec<String>, BoardError> {
    let mut placed = Vec::with_capacity(states.len());
    for state in states {
        let kind = field(state, "type")?.as_str();
        let rank = STATE_TYPE_ORDER
            .iter()
            .position(|known| Some(*known) == kind);
        let position = number(&state["position"]).map_or(0.0, Number::get);
        placed.push((
            rank.unwrap_or(STATE_TYPE_ORDER.len()),
            position,
            text(&state["id"]),
        ));
    }
    placed.sort_by(|left, right| left.0.cmp(&right.0).then(left.1.total_cmp(&right.1)));
    Ok(placed.into_iter().map(|(_, _, id)| id).collect())
}

async fn post_graphql(
    account: &LinearAccount,
    authorization: String,
    query: &str,
    variables: &Value,
) -> Result<Value, BoardError> {
    let body = json!({ "query": query, "variables": variables }).to_string();
    let request = HttpRequest::post(GRAPHQL_URL, body)
        .header("Authorization", authorization)
        .header("content-type", "application/json")
        .header("accept", "application/json");
    let answer = fetch(&*account.http, request, REQUEST_TIMEOUT).await?;
    let mut body = answer.json().unwrap_or(Value::Null);
    let first_error = &body["errors"][0];
    if !first_error.is_null() || !answer.is_ok() {
        let message = filled(&first_error["message"]).map_or_else(
            || format!("Linear request failed ({})", answer.status),
            str::to_owned,
        );
        let code = first_error["extensions"]["code"].as_str();
        let clock = &account.clock;
        let retry_after =
            retry_after_ms_from(answer.header("retry-after"), clock.now_ms(), &clock.zone());
        return Err(linear_error(message, answer.status, code, retry_after));
    }
    body.get_mut("data").map(Value::take).ok_or_else(|| {
        let message = format!("Linear request returned no data ({})", answer.status);
        linear_error(message, answer.status, None, None)
    })
}

fn is_authentication_failure(error: &BoardError) -> bool {
    error.service().is_some_and(|error| {
        error.status == 401 || error.code.as_deref() == Some("AUTHENTICATION_ERROR")
    })
}

fn is_refresh_token_refused(error: &BoardError) -> bool {
    error
        .service()
        .is_some_and(|error| matches!(error.status, 400 | 401))
}

type Renewal = Shared<BoxFuture<'static, Result<LinearCredential, BoardError>>>;

/// The saved sign-in, and the one renewal of it that may run. Its clones are the same account.
#[derive(Clone)]
pub(super) struct LinearAccount {
    pub(super) http: Arc<dyn Http>,
    pub(super) clock: Arc<dyn Clock>,
    file: EncryptedSecretFile,
    renewal: Arc<Mutex<Option<Renewal>>>,
}

/// Lets the next renewal start, also when this one panicked.
struct RenewalEnds(Arc<Mutex<Option<Renewal>>>);

impl Drop for RenewalEnds {
    fn drop(&mut self) {
        *lock(&self.0) = None;
    }
}

impl LinearAccount {
    /// `loadLinearCredential`
    pub(super) async fn load(&self) -> Option<LinearCredential> {
        let read = self.file.read(credential::parse).await?;
        if read.should_rewrite {
            self.file.rewrite(&read).await;
        }
        Some(read.value)
    }

    /// `saveLinearCredential`
    pub(super) async fn save(&self, credential: &LinearCredential) -> Result<(), BoardError> {
        let text = serde_json::to_string(credential)
            .map_err(|error| BoardError::unreadable_json(&error))?;
        self.file.write(&text).await
    }

    /// `refreshCredential`: trades the refresh token for a new pair and saves that. Callers that come while
    /// one renewal runs get its result, because Linear takes a refresh token only once.
    ///
    /// The work goes on when nobody waits for it any more, or the new pair would be lost.
    async fn renew(
        &self,
        before: &LinearCredential,
        tokens: &LinearTokens,
    ) -> Result<LinearCredential, BoardError> {
        let renewal = {
            let mut running = lock(&self.renewal);
            running
                .get_or_insert_with(|| {
                    let (account, before, tokens) = (self.clone(), before.clone(), tokens.clone());
                    let work = tokio::spawn(async move {
                        let _ends = RenewalEnds(account.renewal.clone());
                        account.trade(before, &tokens).await
                    });
                    work.map(|result| result.unwrap_or_else(|error| Err(unfinished(&error))))
                        .boxed()
                        .shared()
                })
                .clone()
        };
        renewal.await
    }

    async fn trade(
        &self,
        before: LinearCredential,
        tokens: &LinearTokens,
    ) -> Result<LinearCredential, BoardError> {
        if let Some(stored) = self.load().await
            && !stored.sign_in.is_same(&before.sign_in)
        {
            return Ok(stored);
        }
        let tokens = refresh_access_token(&*self.http, &tokens.refresh_token, &*self.clock).await?;
        let renewed = LinearCredential {
            saved_at: to_iso_string(self.clock.now_ms()).unwrap_or_default(),
            sign_in: LinearSignIn::Oauth(tokens),
            ..before
        };
        self.save(&renewed).await?;
        Ok(renewed)
    }

    /// `refreshOrDisconnect`
    pub(super) async fn renew_or_disconnect(
        &self,
        credential: &LinearCredential,
        tokens: &LinearTokens,
    ) -> Result<LinearCredential, BoardError> {
        let renewed = self.renew(credential, tokens).await;
        if renewed.as_ref().is_err_and(is_refresh_token_refused) {
            self.disconnect(credential).await;
        }
        renewed
    }

    /// Forgets a sign-in Linear refused, unless another has been saved since.
    pub(super) async fn disconnect(&self, refused: &LinearCredential) {
        let stored = self.load().await;
        if stored.is_some_and(|stored| !stored.sign_in.is_same(&refused.sign_in)) {
            return;
        }
        if let Err(error) = self.file.remove().await {
            tracing::warn!(
                error = error.name(),
                "[linear/client] could not clear the refused credential"
            );
        }
    }

    /// `freshCredential`: the saved sign-in, renewed when it is about to run out.
    async fn fresh(&self) -> Result<LinearCredential, BoardError> {
        let Some(credential) = self.load().await else {
            return Err(BoardError::Refusal(
                not_connected_message("Linear").english(),
            ));
        };
        let LinearSignIn::Oauth(tokens) = &credential.sign_in else {
            return Ok(credential);
        };
        let expires_at = parse_date(&tokens.expires_at, &TimeZone::UTC);
        if expires_at
            .is_some_and(|expires_at| expires_at - self.clock.now_ms() >= TOKEN_REFRESH_MARGIN_MS)
        {
            return Ok(credential);
        }
        self.renew_or_disconnect(&credential, tokens).await
    }

    async fn graphql_once(&self, query: &str, variables: &Value) -> Result<Value, BoardError> {
        let ask = |credential: &LinearCredential| {
            post_graphql(self, credential.sign_in.authorization(), query, variables)
        };
        let credential = self.fresh().await?;
        let answer = ask(&credential).await;
        if !answer.as_ref().is_err_and(is_authentication_failure) {
            return answer;
        }
        let LinearSignIn::Oauth(tokens) = &credential.sign_in else {
            self.disconnect(&credential).await;
            return answer;
        };
        let renewed = self.renew_or_disconnect(&credential, tokens).await?;
        let answer = ask(&renewed).await;
        if answer.as_ref().is_err_and(is_authentication_failure) {
            self.disconnect(&renewed).await;
        }
        answer
    }

    /// `validateApiKey` and `validateAccessToken`: who a sign-in that is not saved yet belongs to, as Linear
    /// sent it. A sign-in that belongs to nobody passes here, and fails when it is saved.
    pub(super) async fn validate(
        &self,
        sign_in: &LinearSignIn,
    ) -> Result<Option<Value>, BoardError> {
        let data = post_graphql(self, sign_in.authorization(), VIEWER_QUERY, &json!({})).await?;
        Ok(field_of(Some(&data), "viewer")?.cloned())
    }
}

/// The page after each page of one walk through a team's issues.
type Cursors = Arc<Mutex<HashMap<u64, String>>>;

/// `LinearClient`. The app has one, which the adapter and the connection share.
///
/// The original can also be handed a sign-in that is not in the file. Only its tests do that.
pub struct LinearClient {
    pub(super) account: LinearAccount,
    walks: Mutex<IndexMap<String, Cursors>>,
}

impl LinearClient {
    /// A client over the saved sign-in.
    #[must_use]
    pub fn new(parts: &ServiceParts) -> Self {
        Self {
            account: LinearAccount {
                http: parts.http.clone(),
                clock: parts.clock.clone(),
                file: parts.secret_file(
                    "linear-credentials.json",
                    "linear_credential",
                    "[linear/credential-store]",
                    "credential",
                ),
                renewal: Arc::default(),
            },
            walks: Mutex::default(),
        }
    }

    /// `getCredential`: the saved sign-in.
    pub async fn credential(&self) -> Option<LinearCredential> {
        self.account.load().await
    }

    /// `keepSignInAlive`: renews a sign-in in the browser that is a week old. One Linear refuses is
    /// forgotten, and is no failure.
    pub(super) async fn keep_sign_in_alive(&self, now: i64) -> Result<(), BoardError> {
        let Some(credential) = self.credential().await else {
            return Ok(());
        };
        let LinearSignIn::Oauth(tokens) = &credential.sign_in else {
            return Ok(());
        };
        if !is_sign_in_renewal_due(&credential.saved_at, now) {
            return Ok(());
        }
        match self.account.renew_or_disconnect(&credential, tokens).await {
            Err(error) if !is_refresh_token_refused(&error) => Err(error),
            _ => Ok(()),
        }
    }

    async fn graphql(&self, query: &str, variables: Value) -> Result<Value, BoardError> {
        let options = BackoffOptions {
            max_attempts: 3,
            should_retry: &|error, _| {
                error
                    .service()
                    .is_some_and(|error| matches!(error.status, 429 | 500..=599))
            },
            retry_after_ms: &|error| error.service()?.retry_after_ms,
            ..Default::default()
        };
        with_backoff(|| self.account.graphql_once(query, &variables), &options).await
    }

    /// `getViewer`, for whether it works at all.
    pub(super) async fn check_viewer(&self) -> Result<(), BoardError> {
        let data = self.graphql(VIEWER_QUERY, json!({})).await?;
        field(&data, "viewer").map(|_| ())
    }

    /// `listTeams`, by name.
    pub(super) async fn list_teams(&self) -> Result<Vec<LinearTeam>, BoardError> {
        let mut teams = Vec::new();
        let mut after: Option<String> = None;
        loop {
            let data = self.graphql(TEAMS_QUERY, json!({ "after": after })).await?;
            let page = field(&data, "teams")?;
            teams.extend(list(page, "nodes")?.iter().map(LinearTeam::read));
            let info = field(page, "pageInfo")?;
            let has_next = field(info, "hasNextPage")?.as_bool() == Some(true);
            after = filled(&info["endCursor"])
                .filter(|_| has_next)
                .map(str::to_owned);
            if after.is_none() {
                break;
            }
        }
        teams.sort_by(|left, right| compare_text(&left.name, &right.name));
        Ok(teams)
    }

    /// `getTeam`: `None` when this sign-in sees no team with this key.
    pub(super) async fn team(&self, key: &str) -> Result<Option<LinearTeamWithStates>, BoardError> {
        let data = self.graphql(TEAM_QUERY, json!({ "key": key })).await?;
        let Some(team) = list(field(&data, "teams")?, "nodes")?.first() else {
            return Ok(None);
        };
        Ok(Some(LinearTeamWithStates {
            name: text(&team["name"]),
            state_ids: state_ids_in_board_order(list(field(team, "states")?, "nodes")?)?,
        }))
    }

    /// `issueTitle`: `None` when there is no such issue.
    pub(super) async fn issue_title(&self, identifier: &str) -> Result<Option<String>, BoardError> {
        let data = match self
            .graphql(ISSUE_TITLE_QUERY, json!({ "id": identifier }))
            .await
        {
            Err(BoardError::Service(error))
                if error
                    .message
                    .to_ascii_lowercase()
                    .contains("entity not found") =>
            {
                return Ok(None);
            }
            answer => answer?,
        };
        field(&data, "issue")?;
        match data.get("issue") {
            Some(Value::Null) => Ok(None),
            issue => issue
                .and_then(|issue| issue["title"].as_str())
                .map(|title| Some(title.to_owned()))
                .ok_or_else(|| {
                    BoardError::Other("Linear answered an issue with no title".to_owned())
                }),
        }
    }

    /// `listIssues`. Linear pages by a cursor, so a page can only follow the one before it.
    pub(super) async fn list_issues(
        &self,
        team_key: &str,
        page: Number,
        per_page: Number,
        since: Option<&str>,
    ) -> Result<LinearIssuePage, BoardError> {
        let walk = format!("{team_key}|{}", since.unwrap_or_default());
        let is_first = page.get() <= 1.0;
        let page_number = page.get() as u64;
        let cursors = self.cursors_of(&walk, is_first);
        let after = if is_first {
            None
        } else {
            let after = lock(&cursors).get(&page_number).cloned();
            Some(after.ok_or_else(|| {
                let before = Number::new(page.get() - 1.0);
                BoardError::refusal(format!(
                    "Linear page {page} was requested before page {before}."
                ))
            })?)
        };
        let mut filter = json!({ "team": { "key": { "eq": team_key } } });
        if let Some(since) = since.filter(|since| !since.is_empty()) {
            filter["updatedAt"] = json!({ "gte": since });
        }
        let first = Number::new(per_page.get().min(ISSUE_PAGE_SIZE));
        let variables = json!({ "filter": filter, "first": first, "after": after });
        let mut data = self.graphql(ISSUES_QUERY, variables).await?;
        let page_info = field(field(&data, "issues")?, "pageInfo")?;
        let has_next_page = field(page_info, "hasNextPage")?.as_bool() == Some(true);
        // The original compares with `null` alone, so a page with no cursor at all has a next one, which then
        // cannot be asked for.
        let is_last = !has_next_page || page_info.get("endCursor").is_some_and(Value::is_null);
        if let Some(cursor) = filled(&page_info["endCursor"]).filter(|_| has_next_page) {
            // `page + 1` of a page before the first is the first, whose cursor nothing reads.
            lock(&cursors).insert(page_number + 1, cursor.to_owned());
        }
        lock(&self.walks).insert(walk, cursors);
        let Value::Array(issues) = data["issues"]["nodes"].take() else {
            return Err(BoardError::unexpected_shape("`nodes` is not a list"));
        };
        Ok(LinearIssuePage {
            issues,
            has_next_page: !is_last,
        })
    }

    /// The cursors of a walk. A first page starts a new one, and the oldest of too many is dropped.
    fn cursors_of(&self, walk: &str, is_first: bool) -> Cursors {
        let mut walks = lock(&self.walks);
        if !is_first {
            return walks.get(walk).cloned().unwrap_or_default();
        }
        walks.shift_remove(walk);
        if walks.len() >= CURSOR_CACHE_MAX_WALKS {
            walks.shift_remove_index(0);
        }
        walks.entry(walk.to_owned()).or_default().clone()
    }

    /// `downloadInlineImages`, one after the other. Only Linear's own files need the sign-in.
    pub(super) async fn download_inline_images(
        &self,
        markdown: &str,
    ) -> Result<Downloads, BoardError> {
        let mut downloads = Downloads::default();
        for image in extract_inline_image_urls(markdown, self.account.clock.now_ms()) {
            match self.download_image(&image.url, &image.filename).await? {
                Some(file) => downloads.attachments.push(file),
                None => downloads.skipped_count += 1,
            }
        }
        Ok(downloads)
    }

    async fn download_image(
        &self,
        url: &str,
        filename: &str,
    ) -> Result<Option<crate::shared::adapter::DownloadedAttachment>, BoardError> {
        let Ok(address) = Url::parse(url) else {
            return Ok(None);
        };
        let is_linears = address.scheme() == "https"
            && address.host_str() == Some("uploads.linear.app")
            && address.port().is_none();
        let headers = if is_linears {
            let sign_in = self.account.fresh().await?.sign_in;
            vec![("Authorization".to_owned(), sign_in.authorization())]
        } else {
            Vec::new()
        };
        download_file(&*self.account.http, url, filename, &headers).await
    }
}
