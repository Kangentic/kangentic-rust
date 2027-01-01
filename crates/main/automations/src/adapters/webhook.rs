//! `adapters/webhook/`: calls a server of the user's.

use std::cmp::Ordering;
use std::error::Error as _;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_shared_content::automations::describe::host_of;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationConfig, AutomationType};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde_json::{Value, json};

use crate::adapters::adapter::{AutomationAdapter, AutomationOutcome, RunContext};
use crate::app::Failure;
use crate::js::number_of;
use crate::runner::abort::{AbortReason, AbortSignal};
use crate::runner::errors::AutomationError;

/// A call as `fetch` sends it.
#[derive(Clone, PartialEq, Eq)]
pub struct WebhookRequest {
    pub method: String,
    pub url: String,
    /// Each name once, in lower case.
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// Without the address, the values and the body, which can each hold a token.
impl fmt::Debug for WebhookRequest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = self.headers.iter().map(|(name, _)| name);
        formatter
            .debug_struct("WebhookRequest")
            .field("method", &self.method)
            .field("headers", &names.collect::<Vec<_>>())
            .finish_non_exhaustive()
    }
}

/// The start of a server's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebhookResponse {
    pub status: u16,
    /// `response.headers.get('retry-after')`
    pub retry_after: Option<String>,
}

/// The network. Dropping the answer ends the call.
pub trait Webhooks {
    /// The error's text is the message `fetch` fails with.
    fn send(
        &self,
        request: WebhookRequest,
    ) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>>;
}

#[derive(Clone)]
pub struct WebhookAdapter {
    pub webhooks: Rc<dyn Webhooks>,
}

impl fmt::Debug for WebhookAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebhookAdapter")
            .finish_non_exhaustive()
    }
}

impl AutomationAdapter for WebhookAdapter {
    fn id(&self) -> AutomationType {
        AutomationType::Webhook
    }

    fn execute(
        &self,
        config: AutomationConfig,
        context: RunContext,
    ) -> LocalBoxFuture<'static, Result<AutomationOutcome, Failure>> {
        let webhooks = self.webhooks.clone();
        Box::pin(async move {
            let url = js::trim(config.url.as_deref().unwrap_or_default());
            if url.is_empty() {
                return Ok(AutomationOutcome::new("No URL to call."));
            }
            let unreachable = |error: &str| {
                AutomationError::retryable(format!("Could not reach {}: {error}", host_of(url)))
            };
            let request =
                request_for(url, &config, &context).map_err(|error| unreachable(&error))?;
            let response = match fetch(&*webhooks, request, &context.signal).await {
                Ok(response) => response,
                Err(NoAnswer::Aborted) => return Err(AbortError.into()),
                Err(NoAnswer::Failed(error)) => return Err(unreachable(&error).into()),
            };
            let status = response.status;
            if (200..300).contains(&status) {
                return Ok(AutomationOutcome::new(format!("HTTP {status}")));
            }
            let message = format!("{} answered HTTP {status}.", host_of(url));
            Err(if status == 408 || status == 429 || status >= 500 {
                let header = response.retry_after.filter(|header| !header.is_empty());
                let seconds = header.and_then(|header| number_of(&header));
                AutomationError::Retryable {
                    message,
                    retry_after_seconds: seconds
                        .filter(|seconds| seconds.is_finite() && *seconds >= 0.0),
                }
            } else {
                AutomationError::Permanent(message)
            }
            .into())
        })
    }
}

/// Why `fetch` gave no answer.
enum NoAnswer {
    /// The signal was aborted with no reason, which gives an `AbortError`.
    Aborted,
    Failed(String),
}

async fn fetch(
    webhooks: &dyn Webhooks,
    request: WebhookRequest,
    signal: &AbortSignal,
) -> Result<WebhookResponse, NoAnswer> {
    let aborted = || match signal.reason() {
        Some(AbortReason::Text(reason)) => NoAnswer::Failed(reason.into_owned()),
        _ => NoAnswer::Aborted,
    };
    if signal.is_aborted() {
        return Err(aborted());
    }
    match select(webhooks.send(request), signal.aborted()).await {
        Either::Left((answer, _)) => answer.map_err(|error| NoAnswer::Failed(error.to_string())),
        Either::Right(_) => Err(aborted()),
    }
}

/// What `fetch` makes of the row, or the message of its `TypeError`.
fn request_for(
    url: &str,
    config: &AutomationConfig,
    context: &RunContext,
) -> Result<WebhookRequest, String> {
    let method = config
        .method
        .as_ref()
        .map_or("POST", |method| method.as_str());
    let body = (method != "GET").then(|| {
        let custom = js::trim(config.body.as_deref().unwrap_or_default());
        if custom.is_empty() {
            default_envelope(context).to_string()
        } else {
            custom.to_owned()
        }
    });
    // Two names that differ in case are two members of the object the original makes, and one header.
    let mut members: Vec<(&str, String)> = vec![
        ("Content-Type", "application/json".to_owned()),
        ("Idempotency-Key", context.run_id.clone()),
        (
            "X-Kangentic-Event",
            format!("automation.{}", context.group.trigger.as_str()),
        ),
    ];
    for (name, value) in config.headers.iter().flatten() {
        match members.iter_mut().find(|(member, _)| member == name) {
            Some((_, member)) => member.clone_from(&value.0),
            None => members.push((name, value.0.clone())),
        }
    }
    for (name, value) in &members {
        check_bytes(name)?;
        check_bytes(value)?;
    }
    check_bytes(method)?;
    let target = url::Url::parse(url).map_err(|_| format!("Failed to parse URL from {url}"))?;
    if !target.username().is_empty() || target.password().is_some() {
        return Err(format!(
            "Request cannot be constructed from a URL that includes credentials: {url}"
        ));
    }
    let method = checked_method(method)?;
    let mut headers: Vec<(String, String)> = Vec::new();
    for (name, value) in members {
        let value = value.trim_matches(['\t', '\n', '\r', ' ']);
        if !is_token(name) {
            return Err(format!(
                "Headers.append: \"{name}\" is an invalid header name."
            ));
        }
        if value.contains(['\0', '\r', '\n']) {
            return Err(format!(
                "Headers.append: \"{value}\" is an invalid header value."
            ));
        }
        let name = name.to_ascii_lowercase();
        match headers.iter_mut().find(|(header, _)| *header == name) {
            Some((_, header)) => *header = format!("{header}, {value}"),
            None => headers.push((name, value.to_owned())),
        }
    }
    if body.is_some() && ["GET", "HEAD"].contains(&method.as_str()) {
        return Err("Request with GET/HEAD method cannot have body.".to_owned());
    }
    Ok(WebhookRequest {
        method,
        url: url.to_owned(),
        headers,
        body,
    })
}

/// A header has one byte for each character.
fn check_bytes(text: &str) -> Result<(), String> {
    let Some((index, unit)) = text
        .encode_utf16()
        .enumerate()
        .find(|(_, unit)| *unit > 0xFF)
    else {
        return Ok(());
    };
    Err(format!(
        "Cannot convert argument to a ByteString because the character at index {index} has a value of {unit} which is greater than 255."
    ))
}

fn is_token(text: &str) -> bool {
    let is_part = |byte: u8| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte);
    !text.is_empty() && text.bytes().all(is_part)
}

/// The method as `Request` takes it. Only a file someone wrote by hand has one the app does not offer.
fn checked_method(method: &str) -> Result<String, String> {
    if !is_token(method) {
        return Err(format!("'{method}' is not a valid HTTP method."));
    }
    let upper = method.to_ascii_uppercase();
    if ["CONNECT", "TRACE", "TRACK"].contains(&upper.as_str()) {
        return Err(format!("'{method}' HTTP method is unsupported."));
    }
    let is_known = ["DELETE", "GET", "HEAD", "OPTIONS", "POST", "PUT"].contains(&upper.as_str());
    Ok(if is_known { upper } else { method.to_owned() })
}

fn default_envelope(context: &RunContext) -> Value {
    let group = &context.group;
    let task = &group.task;
    json!({
        "event": format!("automation.{}", group.trigger.as_str()),
        "trigger": group.trigger,
        "column": group.column.name,
        "fromColumn": group.from_column.as_ref().map(|column| &column.name),
        "toColumn": group.to_column.as_ref().map(|column| &column.name),
        "task": {
            "id": task.id,
            "number": task.display_id,
            "title": task.title,
            "labels": task.labels,
            "branch": task.branch_name,
            "prUrl": task.pr_url,
            "prNumber": task.pr_number,
            "prState": task.pr_state,
            "externalUrl": task.external_url,
        },
        "project": {
            "id": group.project_id,
            "name": group.project_name,
        },
    })
}

/// The real network. Like the original it uses no proxy, and keeps no cookies.
#[derive(Debug, Clone)]
pub struct SystemWebhooks(reqwest::Client);

impl SystemWebhooks {
    /// # Errors
    /// When the system's certificates cannot be read.
    pub fn new() -> Result<Self, reqwest::Error> {
        // `fetch` speaks HTTP/1.1, never says where it was sent from, and gives up after 20 redirects, or after
        // 10 seconds without a connection.
        let client = reqwest::Client::builder()
            .no_proxy()
            .http1_only()
            .referer(false)
            .redirect(reqwest::redirect::Policy::limited(20))
            .connect_timeout(Duration::from_secs(10));
        client.build().map(Self)
    }
}

/// The original's log has the cause, and its message does not.
fn fetch_failed(cause: &dyn fmt::Debug) -> Failure {
    tracing::debug!("[automations] a webhook got no answer: {cause:?}");
    AutomationError::Other("fetch failed".to_owned()).into()
}

/// What an own `Content-Length` makes of the call. The one that goes out is always the body's.
#[derive(Debug, PartialEq, Eq)]
enum OwnLength {
    Fits,
    Refused,
    /// Shorter than the body.
    NeverAnswers,
}

impl OwnLength {
    fn of(value: &str, request: &WebhookRequest) -> Self {
        let Some(length) = js::parse_int(value) else {
            return Self::Refused;
        };
        let Some(body) = &request.body else {
            return Self::Fits;
        };
        let takes_payload = ["PATCH", "POST", "PUT"].contains(&request.method.as_str());
        if length == 0.0 && !takes_payload {
            return Self::Fits;
        }
        #[expect(
            clippy::cast_precision_loss,
            reason = "a body is far shorter than 2^53"
        )]
        match length.total_cmp(&(body.len() as f64)) {
            Ordering::Equal => Self::Fits,
            Ordering::Greater => Self::Refused,
            Ordering::Less => Self::NeverAnswers,
        }
    }
}

/// The headers as Node's `fetch` sends them: the usual ones, and the row's own in their place. `None` for one that
/// `fetch` does not send, which fails the call.
fn sent_headers(request: &WebhookRequest) -> Option<HeaderMap> {
    let encodings = if js::trim(&request.url)
        .to_ascii_lowercase()
        .starts_with("https:")
    {
        "br, gzip, deflate"
    } else {
        "gzip, deflate"
    };
    let mut headers = HeaderMap::new();
    for (name, value) in [
        ("connection", "keep-alive"),
        ("accept", "*/*"),
        ("accept-language", "*"),
        ("sec-fetch-mode", "cors"),
        ("user-agent", "node"),
        ("accept-encoding", encodings),
    ] {
        headers.insert(name, HeaderValue::from_static(value));
    }
    for (name, value) in &request.headers {
        let value = match name.as_str() {
            "expect" | "keep-alive" | "transfer-encoding" | "upgrade" => return None,
            "connection" => {
                let value = value.to_ascii_lowercase();
                if value != "close" && value != "keep-alive" {
                    return None;
                }
                value
            }
            "content-length" | "host" | "sec-fetch-mode" => continue,
            _ => value.clone(),
        };
        // A header holds one byte for each character, as in Node.
        let bytes: Option<Vec<u8>> = value
            .chars()
            .map(|character| character.try_into().ok())
            .collect();
        let name = HeaderName::from_bytes(name.as_bytes()).ok()?;
        headers.insert(name, HeaderValue::from_bytes(&bytes?).ok()?);
    }
    Some(headers)
}

/// `response.headers.get('retry-after')`
fn retry_after_of(headers: &HeaderMap) -> Option<String> {
    let values = headers.get_all("retry-after").iter();
    let values: Vec<String> = values
        .map(|value| value.as_bytes().iter().copied().map(char::from).collect())
        .collect();
    (!values.is_empty()).then(|| values.join(", "))
}

impl Webhooks for SystemWebhooks {
    fn send(
        &self,
        request: WebhookRequest,
    ) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>> {
        let client = self.0.clone();
        Box::pin(async move {
            let own_length = request
                .headers
                .iter()
                .find(|(name, _)| name == "content-length");
            match own_length.map(|(_, value)| OwnLength::of(value, &request)) {
                None | Some(OwnLength::Fits) => {}
                Some(OwnLength::Refused) => return Err(fetch_failed(&"an own Content-Length")),
                // Kept from the original: `fetch` stops halfway and tells nobody, so the row's time limit ends it.
                Some(OwnLength::NeverAnswers) => std::future::pending().await,
            }
            let headers =
                sent_headers(&request).ok_or_else(|| fetch_failed(&"a header it does not send"))?;
            let method = reqwest::Method::from_bytes(request.method.as_bytes())?;
            let mut sending = client.request(method, &request.url).headers(headers);
            if let Some(body) = request.body {
                sending = sending.body(body);
            }
            let response = sending
                .send()
                .await
                .map_err(|error| fetch_failed(&error.source()))?;
            let status = response.status().as_u16();
            // The client gives a redirect back when it cannot follow it. `fetch` fails then.
            if [301, 302, 303, 307, 308].contains(&status)
                && response.headers().contains_key("location")
            {
                return Err(fetch_failed(&"a redirect to nowhere"));
            }
            Ok(WebhookResponse {
                status,
                retry_after: retry_after_of(response.headers()),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    //! Every answer here was measured with the `fetch` of Node 24.15 against a server on the same computer. The
    //! recorder lets no original reach the network.

    use std::collections::BTreeMap;

    use futures_util::FutureExt as _;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    const BODY: &str = "{\"\u{e9}\":1}";

    #[test]
    fn a_request_that_is_written_out_keeps_its_address_values_and_body_to_itself() {
        let request = WebhookRequest {
            method: "POST".to_owned(),
            url: "https://example.com/hook/url-marker".to_owned(),
            headers: vec![("authorization".to_owned(), "header-marker".to_owned())],
            body: Some("body-marker".to_owned()),
        };
        let written = format!("{request:?}");
        assert!(written.contains("POST"), "{written}");
        assert!(written.contains("authorization"), "{written}");
        for held_back in ["url-marker", "example.com", "header-marker", "body-marker"] {
            assert!(!written.contains(held_back), "{held_back}: {written}");
        }
    }

    /// A network that no call may reach.
    struct NoNetwork;

    impl Webhooks for NoNetwork {
        fn send(
            &self,
            _: WebhookRequest,
        ) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>> {
            unreachable!("a call that was stopped is never sent")
        }
    }

    /// A row whose time is over calls nobody, and says why it stopped.
    #[tokio::test]
    async fn a_call_that_was_stopped_before_it_starts_is_not_sent() {
        let controller = crate::runner::abort::AbortController::new();
        controller.abort_with("too slow");
        let answer = fetch(&NoNetwork, request("POST", &[]), controller.signal()).await;
        assert!(matches!(answer, Err(NoAnswer::Failed(reason)) if reason == "too slow"));
    }

    /// Kept from 0.74.0: a length shorter than the body leaves the call without an end.
    #[test]
    fn a_length_that_is_too_short_never_answers() {
        let sent = SystemWebhooks::new()
            .unwrap()
            .send(request("POST", &[("content-length", "7")]));
        assert!(sent.now_or_never().is_none());
    }

    #[derive(Debug, PartialEq)]
    struct Heard {
        line: String,
        headers: BTreeMap<String, String>,
        body: String,
    }

    impl Heard {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers.get(name).map(String::as_str)
        }
    }

    async fn hear(listener: &TcpListener, answer: &str) -> Heard {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        loop {
            assert_ne!(stream.read_buf(&mut bytes).await.unwrap(), 0, "it hung up");
            let Some(end) = bytes.windows(4).position(|part| part == b"\r\n\r\n") else {
                continue;
            };
            let head: String = bytes[..end].iter().copied().map(char::from).collect();
            let mut lines = head.split("\r\n").map(str::to_owned);
            let line = lines.next().unwrap();
            let headers = lines.map(|line| {
                let (name, value) = line.split_once(':').unwrap();
                (
                    name.to_ascii_lowercase(),
                    value.trim_matches(' ').to_owned(),
                )
            });
            let headers: BTreeMap<String, String> = headers.collect();
            let length: usize = headers
                .get("content-length")
                .map_or(0, |length| length.parse().unwrap());
            let body = &bytes[end + 4..];
            if body.len() < length {
                continue;
            }
            let body = String::from_utf8(body.to_vec()).unwrap();
            let answer =
                format!("HTTP/1.1 {answer}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            stream.write_all(answer.as_bytes()).await.unwrap();
            return Heard {
                line,
                headers,
                body,
            };
        }
    }

    fn request(method: &str, headers: &[(&str, &str)]) -> WebhookRequest {
        let headers = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        WebhookRequest {
            method: method.to_owned(),
            url: String::new(),
            headers: headers.collect(),
            body: (method != "GET").then(|| BODY.to_owned()),
        }
    }

    /// What a server of its own heard, and what came of the call.
    async fn call(
        mut request: WebhookRequest,
        answers: &[&str],
    ) -> (Vec<Heard>, Result<WebhookResponse, String>) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        request.url = format!("http://{address}/0");
        let mut heard = Vec::new();
        let answer = {
            let serve = async {
                for answer in answers {
                    heard.push(hear(&listener, answer).await);
                }
                std::future::pending::<()>().await;
            };
            let sent = SystemWebhooks::new().unwrap().send(request);
            match select(sent, std::pin::pin!(serve)).await {
                Either::Left((answer, _)) => answer.map_err(|error| error.to_string()),
                Either::Right(((), _)) => unreachable!(),
            }
        };
        for heard in &mut heard {
            assert_eq!(heard.headers.remove("host"), Some(address.to_string()));
        }
        (heard, answer)
    }

    fn members(headers: &[(&str, &str)]) -> BTreeMap<String, String> {
        let headers = headers
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()));
        headers.collect()
    }

    // runs-here: it asks a server of its own on this computer, as every test below does.
    #[tokio::test]
    async fn a_call_carries_the_headers_that_fetch_sends() {
        let (heard, answer) = call(
            request("POST", &[("content-type", "application/json")]),
            &["200 OK"],
        )
        .await;
        assert_eq!(heard[0].line, "POST /0 HTTP/1.1");
        assert_eq!(heard[0].body, BODY);
        let usual = [
            ("accept", "*/*"),
            ("accept-encoding", "gzip, deflate"),
            ("accept-language", "*"),
            ("connection", "keep-alive"),
            ("sec-fetch-mode", "cors"),
            ("user-agent", "node"),
        ];
        let mut sent = members(&usual);
        sent.extend(members(&[
            ("content-length", "8"),
            ("content-type", "application/json"),
        ]));
        assert_eq!(heard[0].headers, sent);
        assert_eq!(answer.unwrap().status, 200);
        let (heard, _) = call(request("GET", &[]), &["200 OK"]).await;
        assert_eq!(
            (heard[0].headers.clone(), heard[0].body.as_str()),
            (members(&usual), "")
        );
    }

    #[tokio::test]
    async fn a_header_of_the_row_takes_the_place_of_a_usual_one() {
        let own = [
            ("accept", "text/plain"),
            ("accept-encoding", "br"),
            ("accept-language", "nl"),
            ("connection", "Close"),
            ("cookie", "a=1"),
            ("user-agent", "mine"),
            ("x-empty", ""),
            ("x-latin", "caf\u{e9}"),
            ("x-tab", "a\tb"),
        ];
        // These two stay as `fetch` makes them.
        let kept = [("host", "other.example"), ("sec-fetch-mode", "navigate")];
        let (heard, _) = call(request("GET", &[&own[..], &kept[..]].concat()), &["200 OK"]).await;
        let mut sent = members(&own);
        sent.extend(members(&[
            ("connection", "close"),
            ("sec-fetch-mode", "cors"),
        ]));
        assert_eq!(heard[0].headers, sent);
    }

    #[tokio::test]
    async fn a_header_that_fetch_does_not_send_fails_the_call() {
        for (name, value) in [
            ("connection", ""),
            ("connection", "close, te"),
            ("connection", "upgrade"),
            ("content-length", ""),
            ("content-length", "9"),
            ("content-length", "abc"),
            ("expect", "100-continue"),
            ("keep-alive", "chunked"),
            ("transfer-encoding", "chunked"),
            ("upgrade", "chunked"),
            ("x-control", "\u{1}"),
            ("x-control", "a\u{7f}"),
        ] {
            let (heard, answer) = call(request("POST", &[(name, value)]), &["200 OK"]).await;
            assert_eq!(
                (heard, answer),
                (vec![], Err("fetch failed".to_owned())),
                "{name}: {value:?}"
            );
        }
    }

    #[tokio::test]
    async fn an_own_length_never_goes_out() {
        for (method, value, sent) in [
            ("POST", "8", Some("8")),
            ("POST", "8x", Some("8")),
            ("GET", "0", None),
            ("GET", "5", None),
        ] {
            let (heard, _) = call(request(method, &[("content-length", value)]), &["200 OK"]).await;
            assert_eq!(heard[0].header("content-length"), sent, "{method} {value}");
        }
        for (method, value, own) in [
            ("GET", "abc", OwnLength::Refused),
            ("POST", "0", OwnLength::NeverAnswers),
            ("POST", "7", OwnLength::NeverAnswers),
            ("DELETE", "0", OwnLength::Fits),
        ] {
            assert_eq!(
                OwnLength::of(value, &request(method, &[])),
                own,
                "{method} {value}"
            );
        }
    }

    #[tokio::test]
    async fn a_repeated_retry_after_is_one_text() {
        for (answer, retry_after) in [
            (
                "503 Busy\r\nretry-after: 5\r\nretry-after: 10",
                Some("5, 10"),
            ),
            ("429 Slow\r\nretry-after: 7", Some("7")),
            ("500 Broken", None),
        ] {
            let (_, response) = call(request("POST", &[]), &[answer]).await;
            assert_eq!(response.unwrap().retry_after.as_deref(), retry_after);
        }
    }

    #[tokio::test]
    async fn a_redirect_is_followed_as_fetch_does() {
        for (status, method, body) in [
            (301, "GET", ""),
            (302, "GET", ""),
            (303, "GET", ""),
            (307, "POST", BODY),
            (308, "POST", BODY),
        ] {
            let own = [
                ("authorization", "mine"),
                ("content-type", "application/json"),
            ];
            let first = format!("{status} Moved\r\nlocation: /1");
            let (heard, answer) = call(request("POST", &own), &[&first, "200 OK"]).await;
            assert_eq!(heard[1].line, format!("{method} /1 HTTP/1.1"));
            assert_eq!(heard[1].body, body);
            assert_eq!(heard[1].header("authorization"), Some("mine"));
            let has_content = heard[1].header("content-type").is_some();
            assert_eq!(has_content, method == "POST", "{status}");
            assert_eq!(answer.unwrap().status, 200);
        }
        let (_, answer) = call(request("POST", &[]), &["302 Moved\r\nlocation: http://%"]).await;
        assert_eq!(answer, Err("fetch failed".to_owned()));
        let (_, answer) = call(request("POST", &[]), &["302 Moved"]).await;
        assert_eq!(answer.unwrap().status, 302);
    }

    /// From the source of Node's `fetch`: a server with a certificate is offered one encoding more.
    #[test]
    fn a_safe_address_is_offered_brotli_too() {
        for (url, encodings) in [
            ("https://example.com/", "br, gzip, deflate"),
            (" HTTPS://example.com/", "br, gzip, deflate"),
            ("http://example.com/https:", "gzip, deflate"),
        ] {
            let url = url.to_owned();
            let headers = sent_headers(&WebhookRequest {
                url,
                ..request("GET", &[])
            })
            .unwrap();
            assert_eq!(headers["accept-encoding"], encodings);
        }
    }
}
