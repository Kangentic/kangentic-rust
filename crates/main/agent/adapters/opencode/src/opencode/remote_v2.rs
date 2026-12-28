//! `remote-client-v2.ts`: what a server of OpenCode 2 is asked.

use std::time::Duration;

use kangentic_agent_launch::conversation::MAX_PARSE_SOURCE_BYTES;
use kangentic_agent_launch::launch::{
    no_server_url_status, password_required_status, probe_failure_status, server_http_error_status,
    wrong_password_status,
};
use kangentic_boards_shared::outside::{Fetched, Http, HttpRequest};
use kangentic_i18n::t;
use kangentic_shared_domain::js::{encode_uri_component, stringify};
use kangentic_shared_types::{
    AgentExecutionServer, AgentExecutionServerAuth, Number, RemoteServerStatus,
    ResolvedExecutionTarget, TranscriptBlock, TranscriptEntry,
};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::remote::{
    OPENCODE_REQUEST_TIMEOUT, OPENCODE_V2_USERNAME, ask_server, get, is_unauthorized, json_of,
    not_reachable, open_code_auth_headers, open_code_server_major_version,
    open_code_v2_auth_headers, password_of, reachable, trim_trailing_slash,
};
use crate::js::{self, Record, text_of};
use crate::spawn::full;

const MESSAGE_PAGE_LIMIT: u32 = 100;

/// `probeOpenCodeV2Server(server)`: what the connection test says when the local OpenCode is version 2.
pub async fn probe_open_code_v2_server(
    http: &dyn Http,
    server: &AgentExecutionServer,
) -> RemoteServerStatus {
    let Some(url) = full(server.url.as_deref()) else {
        return no_server_url_status();
    };
    let headers = open_code_v2_auth_headers(&server.auth);
    let answer = match get(http, url, "/api/info", headers, OPENCODE_REQUEST_TIMEOUT).await {
        Ok(answer) => answer,
        Err(error) => return probe_failure_status(Some(&error)),
    };
    if is_unauthorized(&answer) {
        let is_other_user = matches!(
            &server.auth,
            AgentExecutionServerAuth::Basic { username, .. }
                if !username.is_empty() && username != OPENCODE_V2_USERNAME
        );
        if is_other_user && let Some(mismatch) = open_code_1_mismatch(http, url, &server.auth).await
        {
            return mismatch;
        }
        return if password_of(&server.auth).is_some() {
            wrong_password_status()
        } else {
            password_required_status()
        };
    }
    if !answer.is_ok() {
        return server_http_error_status(answer.status);
    }
    match version_of(&answer) {
        Some(version) if open_code_server_major_version(&version) != Some(1) => {
            reachable(Some(version))
        }
        _ => {
            let mismatch = open_code_1_mismatch(http, url, &server.auth).await;
            mismatch.unwrap_or_else(|| {
                not_reachable(t!("The server did not answer as an OpenCode 2 server"))
            })
        }
    }
}

fn version_of(answer: &Fetched) -> Option<String> {
    let body = json_of(answer)?;
    body.get("version")?.as_str().map(str::to_owned)
}

/// Says so when the server is an OpenCode 1.
async fn open_code_1_mismatch(
    http: &dyn Http,
    url: &str,
    auth: &AgentExecutionServerAuth,
) -> Option<RemoteServerStatus> {
    let headers = open_code_auth_headers(auth);
    let answer = get(
        http,
        url,
        "/global/health",
        headers,
        OPENCODE_REQUEST_TIMEOUT,
    )
    .await;
    let version = version_of(&answer.ok().filter(Fetched::is_ok)?)?;
    if open_code_server_major_version(&version) != Some(1) {
        return None;
    }
    Some(not_reachable(t!(
        "The server runs OpenCode {version}, and the local OpenCode is version 2",
        version = version
    )))
}

/// `createOpenCodeV2Session(server, { directory: server.workingDirectory })`: the id of a new session, or `None`
/// when the server made none.
pub async fn create_open_code_v2_session(
    http: &dyn Http,
    server: &ResolvedExecutionTarget,
) -> Option<String> {
    let url = full(Some(&server.url))?;
    let body = full(server.working_directory.as_deref()).map_or_else(
        || json!({}),
        |directory| json!({ "location": { "directory": directory } }),
    );
    let url = format!("{}/api/session", trim_trailing_slash(url));
    let mut headers = open_code_v2_auth_headers(&server.auth);
    headers.push(("content-type".to_owned(), "application/json".to_owned()));
    let request = HttpRequest {
        headers,
        ..HttpRequest::post(url, stringify(&body))
    };
    let answer = ask_server(http, request, OPENCODE_REQUEST_TIMEOUT).await;
    let body = json_of(&answer.ok().filter(Fetched::is_ok)?)?;
    let id = js::full_text(body.get("data")?.get("id"))?;
    Some(id.to_owned())
}

/// How much of a conversation a server is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenCodeV2Paging {
    /// No further page once the messages are this long.
    pub budget: u64,
    pub max_pages: u32,
    pub deadline: Duration,
}

impl Default for OpenCodeV2Paging {
    fn default() -> Self {
        Self {
            budget: MAX_PARSE_SOURCE_BYTES,
            max_pages: 20,
            deadline: Duration::from_secs(30),
        }
    }
}

/// `OpenCodeV2SessionMessages`
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpenCodeV2SessionMessages {
    /// The oldest first.
    pub messages: Vec<Value>,
    /// Whether nothing older was left out.
    pub complete: bool,
}

/// `fetchOpenCodeV2SessionMessages(server, sessionId, options)`: the newest messages, page by page.
pub async fn fetch_open_code_v2_session_messages(
    http: &dyn Http,
    server: &ResolvedExecutionTarget,
    session_id: &str,
    paging: OpenCodeV2Paging,
) -> OpenCodeV2SessionMessages {
    let mut read = OpenCodeV2SessionMessages::default();
    if server.url.is_empty() {
        return read;
    }
    let started = Instant::now();
    let mut length = 0;
    let mut cursor: Option<String> = None;
    for _ in 0..paging.max_pages {
        let left = paging.deadline.saturating_sub(started.elapsed());
        if left.is_zero() {
            break;
        }
        let limit = left.min(OPENCODE_REQUEST_TIMEOUT);
        let page = messages_page(http, server, session_id, cursor.as_deref(), limit).await;
        let Some((messages, next)) = page else { break };
        length += messages
            .iter()
            .map(|message| js::length(&stringify(message)) as u64)
            .sum::<u64>();
        let is_empty = messages.is_empty();
        read.messages.extend(messages);
        if is_empty || next.is_none() {
            read.complete = true;
            break;
        }
        if length >= paging.budget {
            break;
        }
        cursor = next;
    }
    read.messages.reverse();
    read
}

/// The messages of a page, the newest first, and the cursor of the next one.
async fn messages_page(
    http: &dyn Http,
    server: &ResolvedExecutionTarget,
    session_id: &str,
    cursor: Option<&str>,
    limit: Duration,
) -> Option<(Vec<Value>, Option<String>)> {
    let query = cursor.map_or_else(
        || format!("order=desc&limit={MESSAGE_PAGE_LIMIT}"),
        |cursor| {
            format!(
                "limit={MESSAGE_PAGE_LIMIT}&cursor={}",
                encode_uri_component(cursor)
            )
        },
    );
    let route = format!(
        "/api/session/{}/message?{query}",
        encode_uri_component(session_id)
    );
    let headers = open_code_v2_auth_headers(&server.auth);
    let answer = get(http, &server.url, &route, headers, limit).await;
    let Value::Object(mut body) = json_of(&answer.ok().filter(Fetched::is_ok)?)? else {
        return None;
    };
    let next = js::full_text(js::record(&body, "cursor").get("next")).map(str::to_owned);
    match body.remove("data")? {
        Value::Array(messages) => Some((messages, next)),
        _ => None,
    }
}

/// `mapOpenCodeV2Messages(messages)`. `now_ms` is the time of a message that has none.
#[must_use]
pub fn map_open_code_v2_messages(messages: &[Value], now_ms: Number) -> Vec<TranscriptEntry> {
    let entries = messages.iter().filter_map(|message| {
        let message = message.as_object()?;
        let uuid = text_of(message, "id")?;
        let ts = js::number(js::record(message, "time").get("created")).unwrap_or(now_ms);
        match text_of(message, "type")? {
            "user" => {
                let text = full(text_of(message, "text").map(js::trim))?;
                Some(vec![TranscriptEntry::User {
                    uuid: uuid.to_owned(),
                    ts,
                    ts_precision: None,
                    text: text.to_owned(),
                    origin: None,
                    interrupt: None,
                }])
            }
            "assistant" => {
                let model = text_of(js::record(message, "model"), "id");
                Some(answer_entries(
                    uuid,
                    ts,
                    model,
                    message.get("content")?.as_array()?,
                ))
            }
            _ => None,
        }
    });
    entries.flatten().collect()
}

/// The answer, and then the result of each tool that is done.
fn answer_entries(
    uuid: &str,
    ts: Number,
    model: Option<&str>,
    content: &[Value],
) -> Vec<TranscriptEntry> {
    let mut blocks = Vec::new();
    let mut results = Vec::new();
    let shown = |part: &Record| {
        let text = text_of(part, "text").filter(|text| !js::trim(text).is_empty());
        text.map(str::to_owned)
    };
    for part in content.iter().filter_map(Value::as_object) {
        match text_of(part, "type") {
            Some("text") => blocks.extend(shown(part).map(|text| TranscriptBlock::Text { text })),
            Some("reasoning") => {
                blocks.extend(shown(part).map(|text| TranscriptBlock::Thinking { text }))
            }
            Some("tool") => {
                let Some(state) = part.get("state").and_then(Value::as_object) else {
                    continue;
                };
                let id = text_of(part, "id").unwrap_or_default();
                blocks.push(TranscriptBlock::ToolUse {
                    id: id.to_owned(),
                    name: text_of(part, "name").unwrap_or("tool").to_owned(),
                    input: tool_input(state),
                    asks_user: None,
                });
                let (content, is_error) = match text_of(state, "status") {
                    Some("completed") => (content_text(state.get("content")), false),
                    Some("error") => {
                        let error =
                            text_of(js::record(state, "error"), "message").map(str::to_owned);
                        (
                            error.unwrap_or_else(|| content_text(state.get("content"))),
                            true,
                        )
                    }
                    _ => continue,
                };
                results.push(TranscriptEntry::ToolResult {
                    uuid: uuid.to_owned(),
                    ts,
                    ts_precision: None,
                    tool_use_id: id.to_owned(),
                    content,
                    is_error: Some(is_error),
                    approval: None,
                    plan: None,
                    answers: None,
                    origin: None,
                });
            }
            _ => {}
        }
    }
    let answer = (!blocks.is_empty()).then(|| TranscriptEntry::Assistant {
        uuid: uuid.to_owned(),
        ts,
        ts_precision: None,
        model: model.map(str::to_owned),
        agent_name: None,
        usage: None,
        blocks,
        origin: None,
    });
    answer.into_iter().chain(results).collect()
}

/// `toolInput(state)`: a call that is still being written has the text of its input.
fn tool_input(state: &Record) -> Value {
    let input = state.get("input").cloned().unwrap_or_default();
    match (&input, text_of(state, "status")) {
        (Value::String(text), Some("streaming")) => js::parse_json(text).unwrap_or(input),
        _ => input,
    }
}

/// `toolContentText(content)`: the texts, and the name or the address of a file.
fn content_text(content: Option<&Value>) -> String {
    let parts = content.and_then(Value::as_array).into_iter().flatten();
    let texts = parts.filter_map(Value::as_object).filter_map(|part| {
        let text = match text_of(part, "type")? {
            "text" => text_of(part, "text"),
            "file" => text_of(part, "name").or_else(|| text_of(part, "uri")),
            _ => None,
        };
        full(text)
    });
    texts.collect::<Vec<_>>().join("\n")
}
