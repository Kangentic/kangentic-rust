//! `remote-client.ts`: what a server of OpenCode 1 is asked. Kilo's server takes the same requests.

use std::sync::LazyLock;
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_agent_launch::launch::{
    no_server_url_status, probe_failure_status, server_http_error_status, unhealthy_server_status,
    wrong_username_or_password_status,
};
use kangentic_boards_shared::outside::{Fetched, Http, HttpRequest, fetch};
use kangentic_i18n::t;
use kangentic_shared_domain::js::encode_uri_component;
use kangentic_shared_types::{
    AgentExecutionServer, AgentExecutionServerAuth, Is, RemoteServerStatus, ResolvedExecutionTarget,
};
use serde_json::Value;
use url::Url;

use super::messages::OpenCodeRemoteMessageEntry;
use crate::js;
use crate::spawn::full;

/// The only user an OpenCode 2 server knows.
pub const OPENCODE_V2_USERNAME: &str = "opencode";
/// `REQUEST_TIMEOUT_MS`: the whole time a server has for an answer.
pub const OPENCODE_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The headers of a request, in order.
pub type RequestHeaders = Vec<(String, String)>;

/// `trimTrailingSlash(url)`: takes off one.
#[must_use]
pub fn trim_trailing_slash(url: &str) -> &str {
    url.strip_suffix('/').unwrap_or(url)
}

/// `openCodeMajorVersion(version)` of `remote-client.ts`, which needs the dot after the number.
#[must_use]
pub fn open_code_server_major_version(version: &str) -> Option<u64> {
    static VERSION: LazyLock<JsRegex> = LazyLock::new(|| JsRegex::new(r"^v?(\d+)\.", "i"));
    let major = VERSION.group(js::trim(version), 1)?;
    Some(major.parse().unwrap_or(u64::MAX))
}

fn basic_auth(username: &str, password: &str) -> RequestHeaders {
    let token = STANDARD.encode(format!("{username}:{password}"));
    vec![("Authorization".to_owned(), format!("Basic {token}"))]
}

/// `authHeaders(auth)`
#[must_use]
pub fn open_code_auth_headers(auth: &AgentExecutionServerAuth) -> RequestHeaders {
    match auth {
        AgentExecutionServerAuth::Basic { username, password } => basic_auth(username, &password.0),
        _ => RequestHeaders::new(),
    }
}

/// `openCodeV2AuthHeaders(auth)`: always as [`OPENCODE_V2_USERNAME`], and nothing without a password.
#[must_use]
pub fn open_code_v2_auth_headers(auth: &AgentExecutionServerAuth) -> RequestHeaders {
    password_of(auth).map_or_else(RequestHeaders::new, |password| {
        basic_auth(OPENCODE_V2_USERNAME, password)
    })
}

pub(crate) fn password_of(auth: &AgentExecutionServerAuth) -> Option<&str> {
    match auth {
        AgentExecutionServerAuth::Basic { password, .. } => full(Some(&password.0)),
        _ => None,
    }
}

/// `fetch(url, init)`. The error is the text of the one JavaScript throws.
///
/// # Errors
/// When the address is none, or no answer came in time.
pub async fn ask_server(
    http: &dyn Http,
    request: HttpRequest,
    limit: Duration,
) -> Result<Fetched, String> {
    let url = Url::parse(&request.url)
        .map_err(|_| format!("Failed to parse URL from {}", request.url))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(format!(
            "Request cannot be constructed from a URL that includes credentials: {}",
            request.url
        ));
    }
    let answer = fetch(http, request, limit).await;
    answer.map_err(|error| error.to_string())
}

/// `GET <server><route>`
pub(crate) async fn get(
    http: &dyn Http,
    server_url: &str,
    route: &str,
    headers: RequestHeaders,
    limit: Duration,
) -> Result<Fetched, String> {
    let url = format!("{}{route}", trim_trailing_slash(server_url));
    let request = HttpRequest {
        headers,
        ..HttpRequest::get(url)
    };
    ask_server(http, request, limit).await
}

/// `response.json()`, or `None` where it throws.
pub(crate) fn json_of(answer: &Fetched) -> Option<Value> {
    js::parse_json(&answer.text().ok()?)
}

pub(crate) const fn is_unauthorized(answer: &Fetched) -> bool {
    matches!(answer.status, 401 | 403)
}

pub(crate) const fn not_reachable(reason: String) -> RemoteServerStatus {
    RemoteServerStatus::NotReachable {
        reachable: Is,
        reason,
    }
}

pub(crate) const fn reachable(version: Option<String>) -> RemoteServerStatus {
    RemoteServerStatus::Reachable {
        reachable: Is,
        version,
        latency_ms: None,
    }
}

/// Whether JavaScript takes a value for true.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(value) => *value,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// `probeOpenCodeServer(server)`: what the connection test says when the local OpenCode is version 1.
pub async fn probe_open_code_server(
    http: &dyn Http,
    server: &AgentExecutionServer,
) -> RemoteServerStatus {
    let Some(url) = full(server.url.as_deref()) else {
        return no_server_url_status();
    };
    let headers = open_code_auth_headers(&server.auth);
    let answer = get(
        http,
        url,
        "/global/health",
        headers,
        OPENCODE_REQUEST_TIMEOUT,
    )
    .await;
    let answer = match answer {
        Ok(answer) => answer,
        Err(error) => return probe_failure_status(Some(&error)),
    };
    if is_unauthorized(&answer) {
        let is_other_user = matches!(
            &server.auth,
            AgentExecutionServerAuth::Basic { username, .. } if username != OPENCODE_V2_USERNAME
        );
        let mismatch = if is_other_user {
            open_code_2_mismatch(http, url, &server.auth).await
        } else {
            None
        };
        return mismatch.unwrap_or_else(wrong_username_or_password_status);
    }
    if !answer.is_ok() {
        return server_http_error_status(answer.status);
    }
    let Some(body) = json_of(&answer) else {
        let mismatch = open_code_2_mismatch(http, url, &server.auth).await;
        return mismatch.unwrap_or_else(|| {
            not_reachable(t!("The server did not answer as an OpenCode server"))
        });
    };
    if body.is_null() {
        // The original reads into it, and shows what JavaScript says about that.
        let error = "Cannot read properties of null (reading 'healthy')";
        return probe_failure_status(Some(error));
    }
    if !body.get("healthy").is_some_and(is_truthy) {
        return unhealthy_server_status();
    }
    reachable(
        body.get("version")
            .and_then(Value::as_str)
            .map(str::to_owned),
    )
}

/// Says so when the server is an OpenCode 2, which has a route of its own for its version.
async fn open_code_2_mismatch(
    http: &dyn Http,
    url: &str,
    auth: &AgentExecutionServerAuth,
) -> Option<RemoteServerStatus> {
    let headers = open_code_v2_auth_headers(auth);
    let answer = get(http, url, "/api/info", headers, OPENCODE_REQUEST_TIMEOUT).await;
    let answer = answer.ok().filter(Fetched::is_ok)?;
    let body = json_of(&answer)?;
    let version = body.get("version")?.as_str()?;
    if open_code_server_major_version(version)? < 2 {
        return None;
    }
    Some(not_reachable(t!(
        "The server runs OpenCode {openCode2Version}, and the local OpenCode is version 1",
        openCode2Version = version
    )))
}

/// `fetchOpenCodeSessionMessages(server, sessionId)`: empty when the server does not answer.
pub async fn fetch_open_code_session_messages(
    http: &dyn Http,
    server: &ResolvedExecutionTarget,
    session_id: &str,
) -> Vec<OpenCodeRemoteMessageEntry> {
    let Some(url) = full(Some(&server.url)) else {
        return Vec::new();
    };
    let route = format!("/session/{}/message", encode_uri_component(session_id));
    let headers = open_code_auth_headers(&server.auth);
    let answer = get(http, url, &route, headers, OPENCODE_REQUEST_TIMEOUT).await;
    let body = answer.ok().filter(Fetched::is_ok);
    let Some(Value::Array(messages)) = body.as_ref().and_then(json_of) else {
        return Vec::new();
    };
    messages.into_iter().filter_map(message_entry).collect()
}

/// A message and its parts. `None` for anything else, which no reader of these shows.
pub(crate) fn message_entry(value: Value) -> Option<OpenCodeRemoteMessageEntry> {
    let Value::Object(mut message) = value else {
        return None;
    };
    match (message.remove("info")?, message.remove("parts")?) {
        (Value::Object(info), Value::Array(parts)) => {
            Some(OpenCodeRemoteMessageEntry { info, parts })
        }
        _ => None,
    }
}
