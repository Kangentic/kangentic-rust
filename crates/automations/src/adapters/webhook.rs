//! `adapters/webhook/`: calls a server of the user's.

use std::error::Error as _;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{Either, LocalBoxFuture, select};
use kangentic_agent_common::shared::abort_utils::AbortError;
use kangentic_shared_content::automations::describe::host_of;
use kangentic_shared_domain::js;
use kangentic_shared_types::{AutomationConfig, AutomationType};
use serde_json::{Value, json};

use crate::abort::{AbortReason, AbortSignal};
use crate::adapter::{AutomationAdapter, AutomationOutcome, RunContext};
use crate::app::Failure;
use crate::errors::AutomationError;
use crate::js::number_of;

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
    fn send(&self, request: WebhookRequest) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>>;
}

#[derive(Clone)]
pub struct WebhookAdapter {
    pub webhooks: Rc<dyn Webhooks>,
}

impl fmt::Debug for WebhookAdapter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("WebhookAdapter").finish_non_exhaustive()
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
            let request = request_for(url, &config, &context).map_err(|error| unreachable(&error))?;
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
                    retry_after_seconds: seconds.filter(|seconds| seconds.is_finite() && *seconds >= 0.0),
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
fn request_for(url: &str, config: &AutomationConfig, context: &RunContext) -> Result<WebhookRequest, String> {
    let method = config.method.as_ref().map_or("POST", |method| method.as_str());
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
            return Err(format!("Headers.append: \"{name}\" is an invalid header name."));
        }
        if value.contains(['\0', '\r', '\n']) {
            return Err(format!("Headers.append: \"{value}\" is an invalid header value."));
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
    let Some((index, unit)) = text.encode_utf16().enumerate().find(|(_, unit)| *unit > 0xFF) else {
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
        // `fetch` names itself `node`, never says where it was sent from, and gives up after 20 redirects, or
        // after 10 seconds without a connection.
        let client = reqwest::Client::builder()
            .no_proxy()
            .user_agent("node")
            .referer(false)
            .redirect(reqwest::redirect::Policy::limited(20))
            .connect_timeout(Duration::from_secs(10));
        client.build().map(Self)
    }
}

impl Webhooks for SystemWebhooks {
    fn send(&self, request: WebhookRequest) -> LocalBoxFuture<'static, Result<WebhookResponse, Failure>> {
        let client = self.0.clone();
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())?;
            let mut sending = client
                .request(method, &request.url)
                .header("accept", "*/*")
                .header("accept-language", "*")
                .header("accept-encoding", "gzip, deflate")
                .header("sec-fetch-mode", "cors");
            for (name, value) in &request.headers {
                // A header holds one byte for each character, as in Node.
                let bytes: Vec<u8> = value
                    .chars()
                    .filter_map(|character| character.try_into().ok())
                    .collect();
                let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())?;
                let value = reqwest::header::HeaderValue::from_bytes(&bytes)?;
                // One of the row's own takes the place of a usual one.
                sending = sending.headers(std::iter::once((name, value)).collect());
            }
            if let Some(body) = request.body {
                sending = sending.body(body);
            }
            let response = sending.send().await.map_err(|error| {
                // The original's log has the cause, and its message does not.
                tracing::debug!("[automations] a webhook got no answer: {:?}", error.source());
                AutomationError::Other("fetch failed".to_owned())
            })?;
            let retry_after = response.headers().get("retry-after");
            let retry_after =
                retry_after.map(|value| value.as_bytes().iter().copied().map(char::from).collect());
            Ok(WebhookResponse {
                status: response.status().as_u16(),
                retry_after,
            })
        })
    }
}
