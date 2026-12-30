//! Kangentic's half of the MCP bridge a CLI in a WSL distro runs. It posts one JSON-RPC message to
//! Kangentic's own MCP server on this computer, as an HTTP client does.
//!
//! The server and its token are the ones running now, whatever the request names. A CLI that outlived a
//! restart of the app holds the old ones, and a message must not steer the relay to another local service.

use std::error::Error;
use std::io;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_analytics::analytics::caught::{Caught, Facts};
use kangentic_analytics::analytics::handled_report::ChokepointReporter;
use kangentic_protocol::wire::json_value::{decode_text, parse_json};
use kangentic_shared_content::error_reporting::handled_error_copy::{CaughtError, ErrorCode};
use kangentic_shared_domain::js;
use regex::Regex;
use serde_json::{Value, json};
use url::Url;

use super::at_stage;

/// JSON-RPC's internal error, which its specification gives a failed transport.
const INTERNAL_ERROR_CODE: i32 = -32603;

/// How long one call may take. The longest tool call is a browser step.
pub const MCP_RELAY_TIMEOUT: Duration = Duration::from_millis(120_000);

/// The MCP server that is running now.
#[derive(Clone, PartialEq, Eq)]
pub struct McpRelayServer {
    /// `http://127.0.0.1:<port>/mcp`
    pub base_url: String,
    pub token: String,
}

/// A POST of JSON to the MCP server.
#[derive(Clone, PartialEq, Eq)]
pub struct RelayPost {
    pub url: String,
    pub token: String,
    pub body: String,
    /// For the whole call, the answer's body included.
    pub timeout: Duration,
}

pub struct RelayAnswer {
    pub status: u16,
    /// The `Content-Type` header, or an empty text.
    pub content_type: String,
    /// The body, or why it did not arrive whole.
    pub body: Result<Vec<u8>, Caught>,
}

/// Posts to the MCP server. Dropping the future ends the call.
pub trait RelayHttp {
    /// An error that is called `TimeoutError` means the time was up.
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>>;
}

/// What one message is relayed with.
#[derive(Clone)]
pub struct McpRelay {
    pub http: Rc<dyn RelayHttp>,
    /// Asked for each message, since the app can restart its server. With none running, the message goes to
    /// the address it names.
    pub server: Rc<dyn Fn() -> Option<McpRelayServer>>,
    /// The session manager's own.
    pub reporter: Arc<ChokepointReporter>,
    pub timeout: Duration,
}

impl McpRelay {
    /// Relays one JSON-RPC message. `argument` is `<token> <url>`.
    ///
    /// Answers what the bridge prints: the server's answer, one message a line, or nothing for a
    /// notification. When the call failed it is a JSON-RPC error that says what to do.
    pub async fn relay(&self, argument: &str, body: String) -> String {
        let (requested_token, requested_url) = argument.split_once(' ').unwrap_or(("", argument));
        let requested = match parse_mcp_url(requested_url) {
            Ok(url) => url,
            Err(refusal) => return error_answer(&body, &refusal),
        };
        let server = (self.server)();
        let (url, token) = match &server {
            Some(server) => (
                on_server(requested, &server.base_url),
                server.token.as_str(),
            ),
            None => (requested_url.to_owned(), requested_token),
        };
        let answered = self.http.post(RelayPost {
            url,
            token: token.to_owned(),
            body: body.clone(),
            timeout: self.timeout,
        });
        let seconds = js::round(self.timeout.as_secs_f64());
        let answer = match answered.await {
            Ok(answer) => answer,
            Err(error) if is_timeout(&error) => {
                return error_answer(
                    &body,
                    &format!(
                        "Kangentic did not answer within {seconds} seconds. The call may still be running there, so check what it changed before calling it again."
                    ),
                );
            }
            Err(error) => {
                return error_answer(
                    &body,
                    &format!(
                        "Kangentic's MCP server could not be reached ({}). Retry in a moment. If it keeps failing, the Kangentic app may be restarting.",
                        describe_failure(&error)
                    ),
                );
            }
        };
        let bytes = match answer.body {
            Ok(bytes) => bytes,
            Err(error) if is_timeout(&error) => {
                return error_answer(
                    &body,
                    &format!(
                        "Kangentic did not finish its answer within {seconds} seconds. The call may have run there, so check what it changed before calling it again."
                    ),
                );
            }
            Err(error) => {
                self.reporter.report(&error, at_stage("wsl_mcp_relay"));
                return error_answer(
                    &body,
                    &format!(
                        "Kangentic's answer did not arrive whole ({}). The call may have run there, so check what it changed before calling it again.",
                        describe_failure(&error)
                    ),
                );
            }
        };
        let text = decode_text(&bytes);
        let lines = answer_lines(&text, &answer.content_type);
        if (200..300).contains(&answer.status) || !lines.is_empty() {
            return lines;
        }
        error_answer(&body, &describe_http_failure(answer.status, &text))
    }
}

/// The URL of a request, or why the relay does not post to it.
fn parse_mcp_url(url: &str) -> Result<Url, String> {
    let parsed = Url::parse(url).map_err(|_| format!("Not a URL: {url}"))?;
    let is_ours = parsed.scheme() == "http"
        && parsed.host_str() == Some("127.0.0.1")
        && parsed.path().starts_with("/mcp/");
    if is_ours {
        Ok(parsed)
    } else {
        Err(format!("Not Kangentic's MCP server: {url}"))
    }
}

/// The request's own path and query, on the running server's address.
fn on_server(mut requested: Url, server_base_url: &str) -> String {
    if let Ok(server) = Url::parse(server_base_url) {
        // None of these fails between two `http` addresses. A server on the default port names none, and
        // then the request's stays, as it does when `url.host` is set.
        let _ = requested.set_scheme(server.scheme());
        let _ = requested.set_host(server.host_str());
        if let Some(port) = server.port() {
            // It fails only for an address without a host, which this one has.
            let _ = requested.set_port(Some(port));
        }
    }
    requested.into()
}

fn is_timeout(error: &Caught) -> bool {
    let is_named =
        |error: &Caught, name| error.is_error() && error.error().name.as_deref() == Some(name);
    is_named(error, "TimeoutError")
        || (is_named(error, "AbortError")
            && error
                .cause()
                .is_some_and(|cause| is_named(cause, "TimeoutError")))
}

/// What a status means for the agent, with the status and the body as they came.
fn describe_http_failure(status: u16, body: &str) -> String {
    let body = js::trim(body);
    let raw = if body.is_empty() {
        format!("HTTP {status}")
    } else {
        format!("HTTP {status}: {body}")
    };
    match status {
        401 => format!(
            "{raw}. Kangentic refused this session's token. Restart this session so it starts with the current one."
        ),
        404 => format!(
            "{raw}. Kangentic's MCP server is turned off, or this project is not open in it. Turn it on under Settings, MCP Server, then call the tool again."
        ),
        500.. => format!(
            "{raw}. Kangentic's MCP server failed on this call. Retry once. If it repeats, tell the user."
        ),
        _ => raw,
    }
}

/// The error in place of an answer that is too large for the link to a host, with the answer's own id.
/// `None` when it has no id, because then nobody waits for it.
#[must_use]
pub fn oversize_answer(answer: &str, size_bytes: u64, limit_bytes: u64) -> Option<String> {
    let first_line = answer.split('\n').next().unwrap_or_default();
    let parsed = parse_json(first_line).ok()?;
    let message = match &parsed {
        Value::Array(messages) => messages.first()?,
        message => message,
    };
    let id = message.get("id").filter(|id| is_id(id))?;
    #[expect(clippy::cast_precision_loss, reason = "no answer is that large")]
    let kilobytes = |bytes: u64| js::round(bytes as f64 / 1024.0);
    let text = format!(
        "The result is {} KB, more than the {} KB that can reach this host. Ask for less of it, or have the tool save it to a file (the browser tools take saveToFile) and read the file.",
        kilobytes(size_bytes),
        kilobytes(limit_bytes)
    );
    Some(format!("{}\n", js::stringify(&error_object(id, &text))))
}

/// The server's answer as a CLI reads it: one JSON-RPC message a line. Empty when the body has none.
fn answer_lines(text: &str, content_type: &str) -> String {
    let messages = if content_type.contains("text/event-stream") {
        stream_messages(text)
    } else {
        vec![text.to_owned()]
    };
    let payloads = messages
        .iter()
        .filter_map(|message| parse_json(message).ok());
    payloads
        .filter(is_json_rpc_payload)
        .map(|payload| format!("{}\n", js::stringify(&payload)))
        .collect()
}

/// The `data:` of each event in a stream of server-sent events.
fn stream_messages(text: &str) -> Vec<String> {
    #[expect(clippy::unwrap_used, reason = "the pattern is fixed")]
    static BETWEEN_EVENTS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n\r?\n").unwrap());
    let data_of = |event: &str| {
        let lines = event.split('\n').collect::<Vec<_>>();
        let last = lines.len() - 1;
        let data = lines.iter().enumerate().filter_map(|(index, line)| {
            // The last line has no line break of its own, so its carriage return stays.
            let line = if index < last {
                line.strip_suffix('\r').unwrap_or(line)
            } else {
                line
            };
            let data = line.strip_prefix("data:")?;
            Some(data.strip_prefix(' ').unwrap_or(data))
        });
        let data: Vec<&str> = data.collect();
        (!data.is_empty()).then(|| data.join("\n"))
    };
    BETWEEN_EVENTS.split(text).filter_map(data_of).collect()
}

/// The messages in a payload, which is one or a batch.
fn messages_in(payload: &Value) -> &[Value] {
    match payload {
        Value::Array(messages) => messages,
        message => std::slice::from_ref(message),
    }
}

fn is_json_rpc_payload(payload: &Value) -> bool {
    let messages = messages_in(payload);
    let is_json_rpc =
        |message: &Value| message.get("jsonrpc").and_then(Value::as_str) == Some("2.0");
    !messages.is_empty() && messages.iter().all(is_json_rpc)
}

fn is_id(id: &Value) -> bool {
    id.is_string() || id.is_number()
}

fn error_object(id: &Value, message: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": INTERNAL_ERROR_CODE, "message": message } })
}

/// A JSON-RPC error for each request in `body`, on one line. Nothing for a notification, which has no id.
fn error_answer(body: &str, message: &str) -> String {
    let Ok(parsed) = parse_json(body) else {
        return String::new();
    };
    let ids = messages_in(&parsed)
        .iter()
        .filter(|message| message.get("method").is_some_and(Value::is_string))
        .filter_map(|message| message.get("id").filter(|id| is_id(id)));
    let mut errors: Vec<Value> = ids.map(|id| error_object(id, message)).collect();
    if errors.is_empty() {
        return String::new();
    }
    let answer = if parsed.is_array() {
        Value::Array(errors)
    } else {
        errors.remove(0)
    };
    format!("{}\n", js::stringify(&answer))
}

/// The failure's own text and that of its cause. Node's `fetch` says only that it failed.
fn describe_failure(error: &Caught) -> String {
    let message = &error.error().message;
    let cause = error
        .cause()
        .filter(|cause| cause.is_error())
        .map(|cause| &cause.error().message);
    match cause {
        Some(cause) if error.is_error() && !cause.is_empty() && cause != message => {
            format!("{message}: {cause}")
        }
        _ => message.clone(),
    }
}

/// [`RelayHttp`] of this computer. It has to be used inside a tokio runtime.
#[derive(Debug, Clone)]
pub struct SystemRelayHttp(reqwest::Client);

impl SystemRelayHttp {
    /// # Errors
    /// When the system's certificates cannot be read.
    pub fn new() -> Result<Self, reqwest::Error> {
        // As Node's `fetch`: it reads no proxy settings, and follows 20 redirects.
        let client = reqwest::Client::builder()
            .no_proxy()
            .user_agent("node")
            .referer(false)
            .redirect(reqwest::redirect::Policy::limited(20))
            .build()?;
        Ok(Self(client))
    }
}

impl RelayHttp for SystemRelayHttp {
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        // Node's `fetch` sends none of these, and `reqwest` would send what stands before the `@`.
        let has_credentials = |url: Url| !url.username().is_empty() || url.password().is_some();
        if Url::parse(&post.url).is_ok_and(has_credentials) {
            let message = format!(
                "Request cannot be constructed from a URL that includes credentials: {}",
                post.url
            );
            return Box::pin(std::future::ready(Err(Caught::named(
                "TypeError",
                &message,
            ))));
        }
        let sending = self
            .0
            .post(&post.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("X-Kangentic-Token", &post.token)
            .timeout(post.timeout)
            .body(post.body);
        Box::pin(async move {
            let response = sending
                .send()
                .await
                .map_err(|error| node_failure(&error, "fetch failed", &post.url))?;
            let content_type = response.headers().get(reqwest::header::CONTENT_TYPE);
            Ok(RelayAnswer {
                status: response.status().as_u16(),
                content_type: content_type
                    .map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
                    .unwrap_or_default(),
                body: match response.bytes().await {
                    Ok(bytes) => Ok(bytes.to_vec()),
                    Err(error) => Err(node_failure(&error, "terminated", &post.url)),
                },
            })
        })
    }
}

/// The system's error, by the code Node gives it.
fn node_code(kind: io::ErrorKind) -> Option<&'static str> {
    match kind {
        io::ErrorKind::ConnectionRefused => Some("ECONNREFUSED"),
        io::ErrorKind::ConnectionReset => Some("ECONNRESET"),
        io::ErrorKind::ConnectionAborted => Some("ECONNABORTED"),
        io::ErrorKind::TimedOut => Some("ETIMEDOUT"),
        _ => None,
    }
}

/// A failure as Node's `fetch` gives it: a `TypeError` with a fixed text, and a cause that says why.
fn node_failure(error: &reqwest::Error, message: &str, url: &str) -> Caught {
    if error.is_timeout() {
        return Caught::named("TimeoutError", "The operation was aborted due to timeout");
    }
    let causes = std::iter::successors(error.source(), |cause| (*cause).source());
    let systems = causes.filter_map(|cause| cause.downcast_ref::<io::Error>());
    let code = systems.map(io::Error::kind).find_map(node_code);
    let address = Url::parse(url).ok().map(|url| {
        let port = url.port_or_known_default().unwrap_or_default();
        format!("{}:{port}", url.host_str().unwrap_or_default())
    });
    let (name, code, text) = match (code, address) {
        (Some(code), Some(address)) if error.is_connect() => {
            ("Error", code, format!("connect {code} {address}"))
        }
        (Some(code), _) => ("Error", code, format!("read {code}")),
        // Node's words for a connection that ended early.
        (None, _) => (
            "SocketError",
            "UND_ERR_SOCKET",
            "other side closed".to_owned(),
        ),
    };
    let cause = Caught::new(
        Facts {
            error: CaughtError {
                name: Some(name.to_owned()),
                message: text,
                code: Some(ErrorCode::Text(code.to_owned())),
                ..CaughtError::default()
            },
            ..Facts::default()
        },
        None,
    );
    let error = CaughtError {
        name: Some("TypeError".to_owned()),
        message: message.to_owned(),
        ..CaughtError::default()
    };
    Caught::new(
        Facts {
            error,
            ..Facts::default()
        },
        Some(cause),
    )
}

#[cfg(test)]
mod tests;
