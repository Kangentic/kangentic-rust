//! `mcp-relay-bridge.js`: an MCP server on stdin and stdout that forwards to Kangentic's own HTTP one, for a CLI
//! that cannot be given an address and a token for each session.
//!
//! Each line of stdin is one JSON-RPC message. It is posted as it came, and the answer goes out on one line.
//! Calls run side by side, so a slow one holds up no other. A call that fails is answered with an error and the
//! relay goes on, since a CLI may never restart a server that stopped. There is no time limit: the CLI has its
//! own.
//!
//! With no address it connects and lists no tools, so nobody sees an error for a server that was never meant to
//! be there.

use std::error::Error as _;
use std::io::{self, BufRead, Write};

use http_body_util::{BodyExt, Full};
use hyper::Request;
use hyper::body::Bytes;
use hyper::header::{ACCEPT, CONNECTION, CONTENT_TYPE, HOST, HeaderValue};
use hyper_util::rt::TokioIo;
use tokio::net::TcpStream;
use tokio::sync::mpsc;
use url::{Host, Url};

use kangentic_agent_common::agent::hooks::mcp_relay_env::{
    KANGENTIC_MCP_TOKEN_ENV, KANGENTIC_MCP_URL_ENV,
};
use kangentic_remote_link::node_error::code_of;
use kangentic_shared_domain::js;

use super::json::{Json, Members, units};

/// JSON-RPC's "internal error", which the spec gives a transport failure, and its "method not found".
const INTERNAL_ERROR: f64 = -32603.0;
const METHOD_NOT_FOUND: f64 = -32601.0;

/// The version answered to an `initialize` that names none.
const FALLBACK_PROTOCOL_VERSION: &str = "2025-06-18";

/// What a call gets when Kangentic took it and its answer cannot be read.
const UNREADABLE_ANSWER: &str = "Kangentic's answer did not arrive whole. The call may have run there, so check what it changed before calling it again.";

const FOREIGN_SERVER: &str = "KANGENTIC_MCP_URL does not name Kangentic's MCP server.";

/// The server a session's relay talks to, out of the environment its CLI passes on.
#[derive(Debug, Clone, Default)]
pub struct RelayServer {
    pub url: String,
    pub token: String,
}

fn object(members: impl IntoIterator<Item = (&'static str, Json)>) -> Json {
    Json::Object(
        members
            .into_iter()
            .map(|(name, value)| (units(name), value))
            .collect(),
    )
}

/// One answer for each call that wants one, in the shape the message came in.
fn answer_each(
    message: Option<&Json>,
    answer_of: impl Fn(&Json) -> (&'static str, Json),
) -> Option<String> {
    let message = message?;
    let entries = message.as_list().unwrap_or(std::slice::from_ref(message));
    // A method with an id. A notification has none.
    let wants_answer = |entry: &&Json| {
        matches!(entry.named("method"), Some(Json::Text(_)))
            && matches!(entry.named("id"), Some(Json::Text(_) | Json::Number(_)))
    };
    let mut answers = entries.iter().filter(wants_answer).map(|call| {
        let mut answer = Members::new();
        answer.set("jsonrpc", "2.0");
        answer.set("id", call.named("id").cloned().unwrap_or(Json::Null));
        let (name, value) = answer_of(call);
        answer.set(name, value);
        Json::Object(answer)
    });
    if message.as_list().is_none() {
        return Some(answers.next()?.stringify());
    }
    let answers: Vec<Json> = answers.collect();
    (!answers.is_empty()).then(|| Json::List(answers).stringify())
}

fn error_of(code: f64, message: &str) -> (&'static str, Json) {
    (
        "error",
        object([("code", code.into()), ("message", message.into())]),
    )
}

fn error_answer(line: &str, text: &str) -> Option<String> {
    let message = Json::parse(line).ok();
    answer_each(message.as_ref(), |_| error_of(INTERNAL_ERROR, text))
}

/// What a server with no tools answers.
fn empty_server_answer(line: &str) -> Option<String> {
    let none = || Json::Object(Members::new());
    let message = Json::parse(line).ok();
    answer_each(message.as_ref(), |call| {
        let method = call
            .named("method")
            .map(|method| super::json::plain_text(&method.to_text()));
        match method.as_deref() {
            Some("initialize") => {
                let requested = call
                    .named("params")
                    .and_then(|params| params.named("protocolVersion"));
                let version = requested
                    .filter(|version| version.as_text().is_some())
                    .cloned();
                let result = object([
                    (
                        "protocolVersion",
                        version.unwrap_or_else(|| FALLBACK_PROTOCOL_VERSION.into()),
                    ),
                    ("capabilities", object([("tools", none())])),
                    (
                        "serverInfo",
                        object([("name", "kangentic".into()), ("version", "0.0.0".into())]),
                    ),
                ]);
                ("result", result)
            }
            Some("ping") => ("result", none()),
            Some("tools/list") => ("result", object([("tools", Json::List(Vec::new()))])),
            // A client may try a newer handshake first, and falls back on this answer.
            _ => error_of(METHOD_NOT_FOUND, "Method not found"),
        }
    })
}

/// The address, when it is Kangentic's own server on this computer. A token never goes anywhere else.
fn kangentic_server(url: &str) -> Option<Url> {
    let url = Url::parse(url).ok()?;
    let is_local =
        matches!(url.host(), Some(Host::Ipv4(address)) if address.octets() == [127, 0, 0, 1]);
    (url.scheme() == "http" && is_local && url.path().starts_with("/mcp/")).then_some(url)
}

/// What an HTTP status means for the agent. It names no address, token or body.
fn describe_status(status: u16) -> String {
    match status {
        401 => "HTTP 401. Kangentic refused this session's token. Restart this session so it starts with the current one.".to_owned(),
        404 => "HTTP 404. Kangentic's MCP server is turned off, or this project is not open in it. Turn it on under Settings, MCP Server, then call the tool again.".to_owned(),
        500.. => format!("HTTP {status}. Kangentic's MCP server failed on this call. Retry once. If it repeats, tell the user."),
        _ => format!("HTTP {status} from Kangentic's MCP server."),
    }
}

/// A body as one line, or `None` when it holds no JSON-RPC message, as a notification's 202 does.
fn answer_line(body: &str) -> Option<String> {
    let text = js::trim(body);
    let parsed = Json::parse(text).ok()?;
    let entries = parsed.as_list().unwrap_or(std::slice::from_ref(&parsed));
    if !entries
        .iter()
        .all(|entry| entry.named("jsonrpc") == Some(&"2.0".into()))
    {
        return None;
    }
    Some(if text.contains(['\r', '\n']) {
        parsed.stringify()
    } else {
        text.to_owned()
    })
}

/// How a post ended.
enum Posted {
    Answered {
        status: u16,
        body: String,
    },
    /// The status arrived, and the body was cut off.
    CutOff,
    /// Node's code for it, where it has one.
    Unreachable(Option<String>),
}

/// Node's code of the system error behind a failed request.
fn node_code(error: &hyper::Error) -> Option<String> {
    let mut source = error.source();
    while let Some(cause) = source {
        if let Some(error) = cause.downcast_ref::<io::Error>() {
            return Some(code_of(error));
        }
        source = cause.source();
    }
    // Node calls a connection that closed before the answer a hang-up, with this code.
    (error.is_incomplete_message() || error.is_closed() || error.is_canceled())
        .then(|| "ECONNRESET".to_owned())
}

/// Posts one message on a connection of its own. One that is kept open can be closed by the server just as a
/// call goes out on it, and that call cannot safely run twice. It follows no redirect and uses no proxy.
///
/// `None` is a token no header can carry. The original leaves such a call unanswered.
async fn post(line: &str, url: &Url, token: &str) -> Option<Posted> {
    // A header has one byte for each character, as Node writes it.
    let token: Result<Vec<u8>, _> = token
        .chars()
        .map(|character| u8::try_from(u32::from(character)))
        .collect();
    let token = HeaderValue::from_bytes(&token.ok()?).ok()?;
    let port = url.port_or_known_default().unwrap_or(80);
    let target = url.query().map_or_else(
        || url.path().to_owned(),
        |query| format!("{}?{query}", url.path()),
    );
    let host = url.port().map_or_else(
        || "127.0.0.1".to_owned(),
        |port| format!("127.0.0.1:{port}"),
    );
    let request = Request::post(target)
        .header(HOST, host)
        .header(CONTENT_TYPE, "application/json")
        .header(ACCEPT, "application/json, text/event-stream")
        .header("X-Kangentic-Token", token)
        .header(CONNECTION, "close")
        .body(Full::new(Bytes::copy_from_slice(line.as_bytes())))
        .ok()?;

    let stream = match TcpStream::connect(("127.0.0.1", port)).await {
        Ok(stream) => stream,
        Err(error) => return Some(Posted::Unreachable(Some(code_of(&error)))),
    };
    let (mut sender, connection) =
        match hyper::client::conn::http1::handshake(TokioIo::new(stream)).await {
            Ok(opened) => opened,
            Err(error) => return Some(Posted::Unreachable(node_code(&error))),
        };
    tokio::spawn(connection);
    let response = match sender.send_request(request).await {
        Ok(response) => response,
        Err(error) => return Some(Posted::Unreachable(node_code(&error))),
    };
    let status = response.status().as_u16();
    Some(match response.into_body().collect().await {
        Ok(body) => Posted::Answered {
            status,
            body: String::from_utf8_lossy(&body.to_bytes()).into_owned(),
        },
        Err(_) => Posted::CutOff,
    })
}

/// The line to print for a message that is answered here, without the server. `Err` is the address to post to.
fn answer_here(line: &str, server: &RelayServer) -> Result<Option<String>, Url> {
    let url = js::trim(&server.url);
    if url.is_empty() {
        return Ok(empty_server_answer(line));
    }
    match kangentic_server(url) {
        Some(url) => Err(url),
        None => Ok(error_answer(line, FOREIGN_SERVER)),
    }
}

async fn answer_from(line: &str, url: &Url, token: &str) -> Option<String> {
    match post(line, url, token).await? {
        Posted::Answered { status, body } => answer_line(&body).or_else(|| {
            // A notification's 202 has no answer, and it gets none here either.
            if (200..300).contains(&status) {
                error_answer(line, UNREADABLE_ANSWER)
            } else {
                error_answer(line, &describe_status(status))
            }
        }),
        Posted::CutOff => error_answer(line, UNREADABLE_ANSWER),
        Posted::Unreachable(code) => {
            let code = code.as_deref().unwrap_or("no connection");
            let text = format!(
                "Kangentic's MCP server could not be reached ({code}). Retry in a moment. If it keeps failing, the Kangentic app may be restarting."
            );
            error_answer(line, &text)
        }
    }
}

/// Prints one answer. When nobody reads them any more, the relay ends.
fn print_answer(answer: Option<String>) {
    let Some(mut answer) = answer else {
        return;
    };
    answer.push('\n');
    let mut output = io::stdout().lock();
    if output
        .write_all(answer.as_bytes())
        .and_then(|()| output.flush())
        .is_err()
    {
        std::process::exit(0);
    }
}

/// The whole lines of stdin. The last one is left out when no line end follows it, as in the original.
fn read_lines(lines: &mpsc::UnboundedSender<String>) {
    let mut input = io::stdin().lock();
    loop {
        let mut line = Vec::new();
        match input.read_until(b'\n', &mut line) {
            Ok(_) if line.pop_if(|byte| *byte == b'\n').is_some() => {}
            _ => return,
        }
        line.pop_if(|byte| *byte == b'\r');
        let line = String::from_utf8_lossy(&line).into_owned();
        if !js::trim(&line).is_empty() && lines.send(line).is_err() {
            return;
        }
    }
}

/// Runs until stdin closes. Nobody is left to read an answer then, so a call that still runs is not waited for.
pub(super) fn run() {
    let variable = |name: &str| {
        let value = std::env::var_os(name).unwrap_or_default();
        value.to_string_lossy().into_owned()
    };
    let server = RelayServer {
        url: variable(KANGENTIC_MCP_URL_ENV),
        token: variable(KANGENTIC_MCP_TOKEN_ENV),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build();
    let Ok(runtime) = runtime else {
        return;
    };
    let (sender, mut lines) = mpsc::unbounded_channel();
    std::thread::spawn(move || read_lines(&sender));
    runtime.block_on(async {
        while let Some(line) = lines.recv().await {
            match answer_here(&line, &server) {
                Ok(answer) => print_answer(answer),
                Err(url) => {
                    let token = server.token.clone();
                    tokio::spawn(
                        async move { print_answer(answer_from(&line, &url, &token).await) },
                    );
                }
            }
        }
    });
    runtime.shutdown_background();
}
