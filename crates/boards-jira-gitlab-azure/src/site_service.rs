//! Asks a service that runs on many servers. GitLab and Bitbucket differ in little more than their addresses
//! and the shape of a refusal.

use std::sync::Arc;
use std::time::Duration;

use kangentic_boards_github_linear::error::{BoardError, ServiceError};
use kangentic_boards_github_linear::outside::{Clock, Fetched, Http, HttpRequest, fetch};
use kangentic_boards_github_linear::shared::connect_messages::rejected_token_message;
use kangentic_boards_github_linear::shared::rate_limit::{BackoffOptions, retry_after_ms_from, with_backoff};
use serde_json::Value;
use url::Url;

use crate::service::{host_label, sign_in_refused};

/// How long a service has for one answer.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RETRY_DELAY_MS: f64 = 60_000.0;

/// What is particular to one service.
#[derive(Debug)]
pub struct SiteService {
    /// Its name.
    pub(crate) name: &'static str,
    /// The original's class for a refusal.
    pub(crate) error: &'static str,
    /// What a refusal says is wrong.
    pub(crate) message_in: fn(&Value) -> Option<String>,
    /// The page that tells whether a server runs this service.
    pub(crate) probe_path: &'static str,
    /// The statuses that page can have. No other is read.
    pub(crate) probe_statuses: &'static [u16],
    /// Whether that page is this service's.
    pub(crate) is_probe_answer: fn(u16, &Value) -> bool,
}

impl SiteService {
    /// `GitLabHttpError` or `BitbucketHttpError`. Its code is what the service says is wrong.
    pub(crate) fn http_error(
        &self,
        status: u16,
        said: Option<String>,
        retry_after_ms: Option<f64>,
    ) -> BoardError {
        let name = self.name;
        let message = match said.as_deref() {
            Some(said) if !said.is_empty() => format!("{name} {status}: {said}"),
            _ => format!("{name} request failed ({status})"),
        };
        ServiceError {
            name: self.error,
            message,
            status,
            code: said,
            retry_after_ms,
        }
        .into()
    }

    /// The service's own answer that something is wrong.
    pub(crate) fn refusal<'error>(&self, error: &'error BoardError) -> Option<&'error ServiceError> {
        error.service().filter(|error| error.name == self.error)
    }

    pub(crate) fn has_status(&self, error: &BoardError, statuses: &[u16]) -> bool {
        self.refusal(error)
            .is_some_and(|refusal| statuses.contains(&refusal.status))
    }

    /// `isAuthRefusal`
    pub(crate) fn is_auth_refusal(&self, error: &BoardError) -> bool {
        self.has_status(error, &[401])
    }

    /// `refusalFrom`: the failure as Add Source and the import dialog show it.
    pub(crate) fn shown(&self, error: BoardError) -> BoardError {
        let Some(refusal) = self.refusal(&error) else {
            return error;
        };
        let said = refusal.code.clone();
        if refusal.status == 401 {
            return sign_in_refused(said.unwrap_or_else(|| rejected_token_message(self.name).english()));
        }
        BoardError::refusal(said.unwrap_or_else(|| refusal.message.clone()))
    }

    /// Asks a server whether it runs this service. `false` in the second place when the answer can change by
    /// itself.
    pub(crate) async fn probe(&self, http: &dyn Http, base: &str) -> Result<(bool, bool), BoardError> {
        let request =
            HttpRequest::get(format!("{base}{}", self.probe_path)).header("accept", "application/json");
        let answer = fetch(http, request, PROBE_TIMEOUT).await?;
        let status = answer.status;
        let mut is_served = false;
        if self.probe_statuses.contains(&status) {
            let page = crate::answer::parse_json(&answer.text()?).unwrap_or_default();
            is_served = (self.is_probe_answer)(status, &page);
        }
        Ok((is_served, !matches!(status, 408 | 429 | 500..)))
    }
}

/// An answer of a service.
#[derive(Debug)]
pub struct SiteAnswer {
    /// What it says.
    pub data: Value,
    /// Its status.
    pub status: u16,
    headers: Vec<(String, String)>,
}

impl SiteAnswer {
    /// A header, whatever the case of its name.
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut headers = self.headers.iter();
        headers
            .find(|(given, _)| given.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// An address of a service, with a query. A name can come more than once.
pub(crate) fn address(base: &str, path: &str, query: &[(&str, String)]) -> Result<Url, BoardError> {
    let mut url =
        Url::parse(&format!("{base}{path}")).map_err(|_| BoardError::unexpected_shape("Invalid URL"))?;
    if !query.is_empty() {
        url.query_pairs_mut().extend_pairs(query);
    }
    Ok(url)
}

/// Asks one server with one sign-in.
#[derive(Clone)]
pub(crate) struct SiteClient {
    pub(crate) service: &'static SiteService,
    pub(crate) http: Arc<dyn Http>,
    pub(crate) clock: Arc<dyn Clock>,
    /// The server's address.
    pub(crate) site: String,
    /// The value of its `Authorization` header.
    pub(crate) authorization: String,
}

impl SiteClient {
    /// The refusal for a page that is somebody else's.
    pub(crate) fn unlike(&self) -> BoardError {
        let (host, name) = (host_label(&self.site), self.service.name);
        BoardError::refusal(format!("{host} did not answer like {name}."))
    }

    fn sign(&self, request: HttpRequest) -> HttpRequest {
        request.header("Authorization", self.authorization.as_str())
    }

    async fn answer(&self, request: HttpRequest) -> Result<Fetched, BoardError> {
        fetch(&*self.http, request, REQUEST_TIMEOUT).await
    }

    fn error_for(&self, answer: &Fetched) -> BoardError {
        let said = answer
            .json()
            .ok()
            .and_then(|body| (self.service.message_in)(&body));
        let now = self.clock.now_ms();
        let retry_after = retry_after_ms_from(answer.header("retry-after"), now, &self.clock.zone());
        self.service.http_error(answer.status, said, retry_after)
    }

    async fn with_retries<T, Work: Future<Output = Result<T, BoardError>>>(
        &self,
        work: impl FnMut() -> Work,
    ) -> Result<T, BoardError> {
        let options = BackoffOptions {
            max_attempts: 3,
            max_delay_ms: MAX_RETRY_DELAY_MS,
            should_retry: &|error, _| {
                let refusal = self.service.refusal(error);
                refusal.is_some_and(|refusal| matches!(refusal.status, 429 | 500..))
            },
            retry_after_ms: &|error| self.service.refusal(error)?.retry_after_ms,
            ..BackoffOptions::default()
        };
        with_backoff(work, &options).await
    }

    /// Asks once, and gives any answer that is not a refusal.
    pub(crate) async fn get_once(&self, url: &Url, accept: &str) -> Result<Fetched, BoardError> {
        let request = self.sign(HttpRequest::get(url.clone()).header("accept", accept));
        let answer = self.answer(request).await?;
        if answer.is_ok() {
            Ok(answer)
        } else {
            Err(self.error_for(&answer))
        }
    }

    /// Reads one page, again when the service is busy.
    pub(crate) async fn get(&self, url: &Url) -> Result<SiteAnswer, BoardError> {
        let read = || async {
            let answer = self.get_once(url, "application/json").await?;
            Ok(SiteAnswer {
                data: answer.json().map_err(|_| self.unlike())?,
                status: answer.status,
                headers: answer.headers,
            })
        };
        self.with_retries(read).await
    }

    /// Reads a text, such as the log of a job. `None` when there is none.
    pub(crate) async fn get_text(&self, url: &Url, accept: &str) -> Result<Option<String>, BoardError> {
        let read = || async {
            match self.get_once(url, accept).await {
                Err(error) if self.service.has_status(&error, &[404]) => Ok(None),
                answer => answer?.text().map(Some),
            }
        };
        self.with_retries(read).await
    }

    /// Sends something new. Never twice, because the first one can have arrived.
    pub(crate) async fn post(&self, url: &Url, body: &Value) -> Result<Value, BoardError> {
        let request = HttpRequest::post(url.clone(), body.to_string())
            .header("accept", "application/json")
            .header("content-type", "application/json");
        let answer = self.answer(self.sign(request)).await?;
        if answer.is_ok() {
            answer.json().map_err(|_| self.unlike())
        } else {
            Err(self.error_for(&answer))
        }
    }
}
