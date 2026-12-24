//! `remote-client.ts`: what a `kilo serve` elsewhere is asked. It answers the requests of OpenCode 1.

use std::borrow::Cow;

use kangentic_agent_launch::launch::{
    FreshLaunch, no_server_url_status, probe_failure_status, server_http_error_status,
    unhealthy_server_status, wrong_username_or_password_status,
};
use kangentic_agents_opencode_goose::opencode::{
    OPENCODE_REQUEST_TIMEOUT, RequestHeaders, ask_server, open_code_auth_headers, trim_trailing_slash,
};
use kangentic_boards_github_linear::error::NetworkFailure;
use kangentic_boards_github_linear::outside::{Fetched, Http, HttpMethod, HttpRequest};
use kangentic_i18n::t;
use kangentic_shared_domain::js;
use kangentic_shared_types::{
    AgentExecutionServer, AgentExecutionServerAuth, Is, PermissionMode, RemoteServerStatus,
    ResolvedExecutionTarget,
};
use serde_json::{Value, json};

use super::command::{kilo_agent_for, kilo_server_username};
use crate::adapter::filled;

const AUTH_FAILED: &str =
    "The Kilo CLI server refused the username or password. Check them with Test connection.";

/// The login with the username the server has when none was given.
fn with_username(auth: &AgentExecutionServerAuth) -> Cow<'_, AgentExecutionServerAuth> {
    match auth {
        AgentExecutionServerAuth::Basic { username, password } => {
            Cow::Owned(AgentExecutionServerAuth::Basic {
                username: kilo_server_username(username).to_owned(),
                password: password.clone(),
            })
        }
        _ => Cow::Borrowed(auth),
    }
}

/// `kiloAuthHeaders(auth)`
#[must_use]
pub fn kilo_auth_headers(auth: &AgentExecutionServerAuth) -> RequestHeaders {
    open_code_auth_headers(&with_username(auth))
}

/// `kiloServerTarget(target)`
#[must_use]
pub fn kilo_server_target(target: &ResolvedExecutionTarget) -> ResolvedExecutionTarget {
    ResolvedExecutionTarget {
        auth: with_username(&target.auth).into_owned(),
        ..target.clone()
    }
}

/// `response.json()`, or `None` where it throws.
fn json_of(answer: &Fetched) -> Option<Value> {
    serde_json::from_slice(answer.body.as_ref().ok()?).ok()
}

const fn is_refused(answer: &Fetched) -> bool {
    matches!(answer.status, 401 | 403)
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(false) => false,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

/// `probeKiloServer(server)`: what the connection test says.
pub async fn probe_kilo_server(http: &dyn Http, server: &AgentExecutionServer) -> RemoteServerStatus {
    let Some(url) = filled(server.url.as_deref()) else {
        return no_server_url_status();
    };
    let request = HttpRequest {
        headers: kilo_auth_headers(&server.auth),
        ..HttpRequest::get(format!("{}/global/health", trim_trailing_slash(url)))
    };
    let answer = match ask_server(http, request, OPENCODE_REQUEST_TIMEOUT).await {
        Ok(answer) => answer,
        Err(error) => return probe_failure_status(Some(&error)),
    };
    if is_refused(&answer) {
        return wrong_username_or_password_status();
    }
    if !answer.is_ok() {
        return server_http_error_status(answer.status);
    }
    let Some(body) = json_of(&answer) else {
        return RemoteServerStatus::NotReachable {
            reachable: Is,
            reason: t!("The server did not answer as a Kilo CLI server"),
        };
    };
    if body.is_null() {
        // The original reads into it, and shows what JavaScript says about that.
        return probe_failure_status(Some("Cannot read properties of null (reading 'healthy')"));
    }
    if !body.get("healthy").is_some_and(is_truthy) {
        return unhealthy_server_status();
    }
    RemoteServerStatus::Reachable {
        reachable: Is,
        version: body.get("version").and_then(Value::as_str).map(str::to_owned),
        latency_ms: None,
    }
}

/// The requests about one session's folder.
struct FolderRequests<'a> {
    http: &'a dyn Http,
    base: &'a str,
    headers: RequestHeaders,
    folder: Option<&'a str>,
}

impl<'a> FolderRequests<'a> {
    fn new(http: &'a dyn Http, target: &'a ResolvedExecutionTarget) -> Self {
        Self {
            http,
            base: trim_trailing_slash(&target.url),
            headers: kilo_auth_headers(&target.auth),
            folder: filled(target.working_directory.as_deref().map(js::trim)),
        }
    }

    async fn ask(&self, method: HttpMethod, route: &str, body: Option<String>) -> Result<Fetched, String> {
        let mut url = format!("{}{route}", self.base);
        if let Some(folder) = self.folder {
            // As in the original, a `?` in the server's own address counts too.
            url.push(if url.contains('?') { '&' } else { '?' });
            url.push_str("directory=");
            url.push_str(&js::encode_uri_component(folder));
        }
        let mut headers = self.headers.clone();
        if body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        let request = HttpRequest {
            method,
            headers,
            body,
            ..HttpRequest::get(url)
        };
        ask_server(self.http, request, OPENCODE_REQUEST_TIMEOUT).await
    }
}

/// `createKiloServerSession(target, launch)`: makes the session in the server's folder and starts its first turn, with
/// the session's id as the answer.
///
/// The original leaves a session whose first turn did not start on the server, and so does this.
///
/// # Errors
/// Why there is no session, in words for the user.
pub async fn create_kilo_server_session(
    http: &dyn Http,
    target: &ResolvedExecutionTarget,
    launch: Option<&FreshLaunch>,
) -> Result<String, String> {
    let unreached = |error: String| {
        let detail = if error == NetworkFailure::TimedOut.to_string() {
            "did not answer in time"
        } else {
            "could not be reached"
        };
        format!("The Kilo CLI server {detail}. Check its URL with Test connection.")
    };
    let requests = FolderRequests::new(http, target);
    if let Some(folder) = requests.folder {
        let check = requests.ask(HttpMethod::Get, "/file?path=.", None).await;
        let check = check.map_err(unreached)?;
        if is_refused(&check) {
            return Err(AUTH_FAILED.to_owned());
        }
        if !check.is_ok() {
            return Err(format!(
                "The folder {folder} was not found on the Kilo CLI server."
            ));
        }
    }
    let created = requests.ask(HttpMethod::Post, "/session", Some("{}".to_owned()));
    let created = created.await.map_err(unreached)?;
    if is_refused(&created) {
        return Err(AUTH_FAILED.to_owned());
    }
    if !created.is_ok() {
        return Err(format!(
            "The Kilo CLI server answered HTTP {} when asked for a session.",
            created.status
        ));
    }
    let body = match &created.body {
        Ok(body) => serde_json::from_slice::<Value>(body).map_err(|error| error.to_string()),
        Err(failure) => Err(failure.to_string()),
    };
    let body = body.map_err(unreached)?;
    let Some(session_id) = filled(body.get("id").and_then(Value::as_str)) else {
        return Err("The Kilo CLI server answered with no session id.".to_owned());
    };
    let prompt = launch.and_then(|launch| launch.prompt.as_deref());
    let Some(prompt) = prompt.filter(|prompt| !js::trim(prompt).is_empty()) else {
        return Ok(session_id.to_owned());
    };
    let mode = launch.map_or(PermissionMode::Default, |launch| launch.permission_mode);
    let mut turn = json!({ "parts": [{ "type": "text", "text": prompt }] });
    if let Some(agent) = kilo_agent_for(&mode.into()) {
        turn = json!({ "agent": agent, "parts": turn["parts"] });
    }
    let route = format!("/session/{}/prompt_async", js::encode_uri_component(session_id));
    let started = requests.ask(HttpMethod::Post, &route, Some(js::stringify(&turn)));
    let started = started.await.map_err(unreached)?;
    if !started.is_ok() {
        return Err(format!(
            "The Kilo CLI server made a session but answered HTTP {} to its first prompt.",
            started.status
        ));
    }
    Ok(session_id.to_owned())
}

/// `abandonKiloServerSession(target, sessionId)`: stops the first turn and deletes the session. A server that cannot
/// be reached keeps both.
pub async fn abandon_kilo_server_session(
    http: &dyn Http,
    target: &ResolvedExecutionTarget,
    session_id: &str,
) {
    let requests = FolderRequests::new(http, target);
    let session = format!("/session/{}", js::encode_uri_component(session_id));
    let abort = format!("{session}/abort");
    if requests.ask(HttpMethod::Post, &abort, None).await.is_ok() {
        // What the server says to it changes nothing here.
        let _ = requests.ask(HttpMethod::Delete, &session, None).await;
    }
}
