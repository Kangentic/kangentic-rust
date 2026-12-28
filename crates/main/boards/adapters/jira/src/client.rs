//! Asks one Jira: `client.ts`.

use std::sync::Mutex;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_boards_shared::error::{BoardError, ServiceError};
use kangentic_boards_shared::outside::{Http, HttpRequest, fetch};
use kangentic_boards_shared::shared::rate_limit::{
    BackoffOptions, retry_after_ms_from, with_backoff,
};
use kangentic_shared_domain::js::{encode_uri_component, first_units};
use kangentic_shared_types::{JiraConnectMethod, JiraDeployment, Number};
use serde_json::Value;
use url::Url;

use super::accounts::{JiraAccounts, JiraCredential, is_refresh_rejected};
use crate::answer::{field, filled, parse_json, rows};
use crate::js::lock;
use crate::service::host_of;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_RETRY_AFTER_MS: f64 = 10_000.0;
const GATEWAY: &str = "https://api.atlassian.com/ex/jira";
const HTTP_ERROR: &str = "JiraHttpError";
const ISSUE_FIELDS: &str = "summary,status,issuetype,priority,labels,assignee,duedate,created,updated,attachment,description";

/// `JiraHttpError`. Its code is what Jira says is wrong.
pub(super) fn http_error(message: String, status: u16) -> ServiceError {
    ServiceError {
        name: HTTP_ERROR,
        message,
        status,
        code: None,
        retry_after_ms: None,
    }
}

/// Jira's own answer that something is wrong. A renewal that failed is none.
pub(super) fn as_http_error(error: &BoardError) -> Option<&ServiceError> {
    error.service().filter(|error| error.name == HTTP_ERROR)
}

/// `jiraMessage`: the first thing Jira says is wrong.
fn message_in(body: &str) -> Option<String> {
    let body = parse_json(body).ok()?;
    let first = body["errorMessages"][0].as_str().or_else(|| {
        let first = match &body["errors"] {
            Value::Object(errors) => errors.values().next(),
            Value::Array(errors) => errors.first(),
            _ => None,
        };
        first?.as_str()
    });
    first.map(str::to_owned)
}

/// One page of issues.
pub(super) struct JiraPage {
    pub(super) issues: Vec<Value>,
    pub(super) next_page_token: Option<String>,
    pub(super) is_last: Option<bool>,
    /// Whether Jira said anything about a cursor, even that there is none.
    pages_by_cursor: bool,
    pub(super) total: Option<f64>,
    /// How many issues come before it.
    pub(super) start_at: f64,
}

impl JiraPage {
    fn read(mut answer: Value) -> Result<Self, BoardError> {
        field(&answer, "issues")?;
        let Value::Array(issues) = answer["issues"].take() else {
            return Err(BoardError::unexpected_shape("`issues` is not a list"));
        };
        Ok(Self {
            issues,
            next_page_token: filled(&answer["nextPageToken"]).map(str::to_owned),
            is_last: answer["isLast"].as_bool(),
            pages_by_cursor: answer
                .get("nextPageToken")
                .or_else(|| answer.get("isLast"))
                .is_some(),
            total: answer["total"].as_f64(),
            start_at: answer["startAt"].as_f64().unwrap_or(0.0),
        })
    }

    /// `hasNextPage`
    pub(super) fn has_next(&self) -> bool {
        if self.pages_by_cursor {
            return self.is_last != Some(true) && self.next_page_token.is_some();
        }
        !self.issues.is_empty()
            && self
                .total
                .is_some_and(|total| self.start_at + (self.issues.len() as f64) < total)
    }

    pub(super) fn ids(&self) -> Result<Vec<String>, BoardError> {
        let id = |issue| field(issue, "id").map(crate::answer::text);
        self.issues.iter().map(id).collect()
    }
}

/// A list Jira pages through by how many came before.
pub(super) enum Listing {
    /// The issues of a board, narrowed by a search.
    Board { id: String, jql: String },
    /// The issues of a search, on a server that is not Atlassian's.
    Search { jql: String },
}

/// Why Jira turned a request down, as far as it says.
#[derive(Default, Clone)]
pub(super) struct Refusal {
    /// Its word for it.
    pub(super) login_reason: Option<String>,
    pub(super) body: String,
}

/// `JiraClient`
pub(super) struct JiraClient {
    accounts: JiraAccounts,
    credential: Mutex<JiraCredential>,
    /// Whether it may renew the sign-in, which one that is not saved yet must not.
    renews: bool,
    refusal: Mutex<Refusal>,
}

type Query<'call> = [(&'call str, String)];

fn as_query<'call>(fields: Option<&str>) -> Vec<(&'call str, String)> {
    match fields {
        Some(fields) => vec![("fields", fields.to_owned())],
        None => vec![
            ("fields", ISSUE_FIELDS.to_owned()),
            ("expand", "renderedFields".to_owned()),
        ],
    }
}

/// `authorizationHeader`
fn authorization(credential: &JiraCredential) -> String {
    let secret = &credential.secret.0;
    let basic = |user: Option<&String>| {
        let user = user.map_or("", String::as_str);
        format!("Basic {}", STANDARD.encode(format!("{user}:{secret}")))
    };
    match credential.method {
        JiraConnectMethod::ApiToken => basic(credential.email.as_ref()),
        JiraConnectMethod::Password => basic(credential.username.as_ref()),
        JiraConnectMethod::Pat | JiraConnectMethod::Oauth => format!("Bearer {secret}"),
    }
}

impl JiraClient {
    pub(super) fn new(accounts: JiraAccounts, credential: JiraCredential) -> Self {
        Self {
            accounts,
            credential: Mutex::new(credential),
            renews: true,
            refusal: Mutex::default(),
        }
    }

    /// A client for a sign-in that is not saved yet.
    pub(super) fn for_new_sign_in(accounts: JiraAccounts, credential: JiraCredential) -> Self {
        Self {
            renews: false,
            ..Self::new(accounts, credential)
        }
    }

    fn with<T>(&self, read: impl FnOnce(&JiraCredential) -> T) -> T {
        read(&lock(&self.credential))
    }

    pub(super) fn site(&self) -> String {
        self.with(|credential| credential.site.clone())
    }

    pub(super) fn is_cloud(&self) -> bool {
        self.with(|credential| credential.deployment == JiraDeployment::Cloud)
    }

    pub(super) fn is_scoped_api_token(&self) -> bool {
        self.with(|credential| {
            credential.method == JiraConnectMethod::ApiToken && credential.via_gateway == Some(true)
        })
    }

    /// Why the last request was turned down.
    pub(super) fn refusal(&self) -> Refusal {
        lock(&self.refusal).clone()
    }

    fn api_base(&self) -> String {
        self.with(|credential| match &credential.cloud_id {
            Some(cloud_id) if credential.via_gateway == Some(true) => {
                format!("{GATEWAY}/{cloud_id}")
            }
            _ => credential.site.clone(),
        })
    }

    fn api(&self, path: &str) -> String {
        format!(
            "/rest/api/{}/{path}",
            if self.is_cloud() { '3' } else { '2' }
        )
    }

    fn can_renew(&self) -> bool {
        self.renews && self.with(|credential| credential.method == JiraConnectMethod::Oauth)
    }

    async fn renew_sign_in(&self, force: bool) -> Result<(), BoardError> {
        if !self.can_renew() {
            return Ok(());
        }
        let credential = self.with(JiraCredential::clone);
        match self.accounts.fresh(credential, force, None).await {
            Ok(renewed) => {
                *lock(&self.credential) = renewed;
                Ok(())
            }
            Err(error) if is_refresh_rejected(&error) => {
                Err(http_error("Atlassian refused the saved sign-in".to_owned(), 401).into())
            }
            Err(error) => Err(error),
        }
    }

    /// `freshAuthorizationHeader`
    pub(super) async fn fresh_authorization(&self) -> Result<String, BoardError> {
        self.renew_sign_in(false).await?;
        Ok(self.with(authorization))
    }

    /// `ownsUrl`: whether this address may have the sign-in.
    pub(super) fn owns_url(&self, url: &str) -> bool {
        let (Ok(target), Ok(site)) = (Url::parse(url), Url::parse(&self.site())) else {
            return false;
        };
        let is_on =
            |scheme: &str, host: &str| target.scheme() == scheme && host_of(&target) == host;
        is_on(site.scheme(), &host_of(&site))
            || (self.with(|credential| credential.via_gateway == Some(true))
                && is_on("https", "api.atlassian.com"))
    }

    /// `attachmentDownloadUrl`: from Atlassian the file itself, because a redirect would lose the sign-in.
    pub(super) fn attachment_download_url(&self, id: &str, content_url: &str) -> String {
        if self.is_cloud() {
            let (base, id) = (self.api_base(), encode_uri_component(id));
            return format!("{base}/rest/api/3/attachment/content/{id}?redirect=false");
        }
        content_url.to_owned()
    }

    pub(super) async fn myself(&self) -> Result<Value, BoardError> {
        self.get(&self.api("myself"), &[]).await
    }

    pub(super) async fn board(&self, id: &str) -> Result<Value, BoardError> {
        let id = encode_uri_component(id);
        self.get(&format!("/rest/agile/1.0/board/{id}"), &[]).await
    }

    pub(super) async fn board_configuration(&self, id: &str) -> Result<Value, BoardError> {
        let id = encode_uri_component(id);
        self.get(&format!("/rest/agile/1.0/board/{id}/configuration"), &[])
            .await
    }

    pub(super) async fn project(&self, key: &str) -> Result<Value, BoardError> {
        let path = format!("project/{}", encode_uri_component(key));
        self.get(&self.api(&path), &[]).await
    }

    pub(super) async fn filter(&self, id: &str) -> Result<Value, BoardError> {
        let path = format!("filter/{}", encode_uri_component(id));
        self.get(&self.api(&path), &[]).await
    }

    /// `issueTitle`: `None` when there is no such issue.
    pub(super) async fn issue_title(&self, key: &str) -> Result<Option<String>, BoardError> {
        let path = format!("issue/{}", encode_uri_component(key));
        let query = [("fields", "summary".to_owned())];
        let issue = match self.get(&self.api(&path), &query).await {
            Err(error) if as_http_error(&error).is_some_and(|error| error.status == 404) => {
                return Ok(None);
            }
            issue => issue?,
        };
        match field(&issue, "fields")?["summary"].as_str() {
            Some(summary) => Ok(Some(summary.to_owned())),
            None => Err(BoardError::Other(
                "Jira answered an issue with no summary".to_owned(),
            )),
        }
    }

    pub(super) async fn comments(&self, issue_id: &str) -> Result<Vec<Value>, BoardError> {
        let path = self.api(&format!("issue/{}/comment", encode_uri_component(issue_id)));
        let mut all = Vec::new();
        loop {
            let query = [
                ("expand", "renderedBody".to_owned()),
                ("maxResults", "100".to_owned()),
                ("orderBy", "created".to_owned()),
                ("startAt", all.len().to_string()),
            ];
            let answer = self.get(&path, &query).await?;
            let page = rows(field(&answer, "comments")?)?;
            all.extend_from_slice(page);
            let is_done = |total: f64| all.len() as f64 >= total;
            if page.is_empty() || answer["total"].as_f64().is_none_or(is_done) {
                return Ok(all);
            }
        }
    }

    /// `boardIssues`, or `search` on a server that is not Atlassian's. `fields` is everything an import
    /// needs when it is not given.
    pub(super) async fn list(
        &self,
        listing: &Listing,
        start_at: usize,
        max_results: Number,
        fields: Option<&str>,
    ) -> Result<JiraPage, BoardError> {
        let start_at_text = start_at.to_string();
        let (path, query) = match listing {
            Listing::Board { id, jql } => {
                let mut query = vec![
                    ("startAt", start_at_text),
                    ("maxResults", max_results.to_string()),
                    ("jql", jql.clone()),
                ];
                query.extend(as_query(fields));
                let id = encode_uri_component(id);
                (format!("/rest/agile/1.0/board/{id}/issue"), query)
            }
            Listing::Search { jql } => {
                let mut query = vec![("jql", jql.clone())];
                query.extend(as_query(fields));
                query.push(("maxResults", max_results.to_string()));
                query.push(("startAt", start_at_text));
                ("/rest/api/2/search".to_owned(), query)
            }
        };
        let page = JiraPage::read(self.get(&path, &query).await?)?;
        Ok(JiraPage {
            start_at: start_at as f64,
            ..page
        })
    }

    /// Whether Jira runs a search. It fails when Jira does not, and nothing else in the answer counts.
    pub(super) async fn check_search(&self, jql: &str) -> Result<(), BoardError> {
        let mut query = vec![
            ("jql", jql.to_owned()),
            ("fields", "id".to_owned()),
            ("maxResults", "1".to_owned()),
        ];
        let path = if self.is_cloud() {
            "/rest/api/3/search/jql"
        } else {
            query.push(("startAt", "0".to_owned()));
            "/rest/api/2/search"
        };
        self.get(path, &query).await.map(|_| ())
    }

    /// `search`, at Atlassian, which pages by a cursor.
    pub(super) async fn search_cloud(
        &self,
        jql: &str,
        max_results: Number,
        next_page_token: Option<&str>,
        fields: Option<&str>,
    ) -> Result<JiraPage, BoardError> {
        let mut query = vec![("jql", jql.to_owned())];
        query.extend(as_query(fields));
        query.push(("maxResults", max_results.to_string()));
        query.push((
            "nextPageToken",
            next_page_token.unwrap_or_default().to_owned(),
        ));
        JiraPage::read(self.get("/rest/api/3/search/jql", &query).await?)
    }

    async fn get(&self, path: &str, query: &Query<'_>) -> Result<Value, BoardError> {
        let options = BackoffOptions {
            max_attempts: 3,
            max_delay_ms: MAX_RETRY_AFTER_MS,
            should_retry: &|error, _| {
                as_http_error(error).is_some_and(|error| matches!(error.status, 429 | 500..))
            },
            retry_after_ms: &|error| as_http_error(error)?.retry_after_ms,
            ..BackoffOptions::default()
        };
        with_backoff(|| self.get_once(path, query), &options).await
    }

    async fn get_once(&self, path: &str, query: &Query<'_>) -> Result<Value, BoardError> {
        self.renew_sign_in(false).await?;
        let secret = || self.with(|credential| credential.secret.clone());
        let sent = secret();
        let answer = self.request(path, query).await;
        let is_refused =
            |error: &BoardError| as_http_error(error).is_some_and(|error| error.status == 401);
        if !self.can_renew() || !answer.as_ref().is_err_and(is_refused) {
            return answer;
        }
        // Another request can have renewed it meanwhile.
        if secret() == sent {
            self.renew_sign_in(true).await?;
        }
        self.request(path, query).await
    }

    async fn request(&self, path: &str, query: &Query<'_>) -> Result<Value, BoardError> {
        let mut url = Url::parse(&format!("{}{path}", self.api_base()))
            .map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
        let query: Vec<_> = query
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .collect();
        if !query.is_empty() {
            url.query_pairs_mut()
                .extend_pairs(query.iter().map(|(name, value)| (*name, value)));
        }
        let request = HttpRequest::get(url)
            .header("Authorization", self.with(authorization))
            .header("accept", "application/json");
        let answer = fetch(&*self.accounts.http, request, REQUEST_TIMEOUT).await?;
        let status = answer.status;
        let (message, body) = if answer.is_ok() {
            let body = answer.text()?;
            if let Ok(answer) = parse_json(&body) {
                return Ok(answer);
            }
            let message =
                format!("Jira GET {path} answered with a page that is not JSON ({status})");
            (message, body)
        } else {
            let message = format!("Jira GET {path} failed ({status})");
            (message, answer.text().unwrap_or_default())
        };
        let body = first_units(&body, 2000);
        *lock(&self.refusal) = Refusal {
            login_reason: answer.header("x-seraph-loginreason").map(str::to_owned),
            body: body.to_owned(),
        };
        let retry_after = (status == 429)
            .then(|| {
                let clock = &self.accounts.clock;
                retry_after_ms_from(answer.header("retry-after"), clock.now_ms(), &clock.zone())
            })
            .flatten();
        Err(ServiceError {
            code: message_in(body),
            retry_after_ms: retry_after.filter(|wait| *wait > 0.0),
            ..http_error(message, status)
        }
        .into())
    }
}

/// `fetchCloudId`: Atlassian's id for a site, when the site has one.
pub(super) async fn fetch_cloud_id(
    http: &dyn Http,
    site: &str,
) -> Result<Option<String>, BoardError> {
    let request =
        HttpRequest::get(format!("{site}/_edge/tenant_info")).header("accept", "application/json");
    let answer = fetch(http, request, REQUEST_TIMEOUT).await?;
    if !answer.is_ok() {
        return Ok(None);
    }
    Ok(filled(field(&answer.json()?, "cloudId")?).map(str::to_owned))
}
