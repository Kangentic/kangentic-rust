//! The HTTP server itself.

use std::convert::Infallible;
use std::fmt::Write as _;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures_util::stream;
use http::StatusCode;
use http::header::{ALLOW, CACHE_CONTROL, CONNECTION, CONTENT_TYPE, HOST, HeaderName, HeaderValue};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full, StreamBody};
use hyper::body::{Frame, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::Value;
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::{TcpListener, TcpStream, lookup_host};
use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::sync::CancellationToken;

use crate::javascript::parse_json;
use crate::protocol::{PARSE_ERROR, error_message};
use crate::refusal::{Accepted, Caller, Head, Refusal, accept, allowed_hosts, caller_of, is_same_token};
use crate::session;
use crate::tool::Tools;

/// How often an open stream says it is still there.
const KEEPALIVE: Duration = Duration::from_secs(15);

/// Gives each caller its tools.
pub trait ToolHost: Send + Sync + 'static {
    /// The tools of one request, or `None` for a project it does not know.
    ///
    /// It is asked once per request, so the tools always match the settings of the moment. It may
    /// block: it runs on a thread that can wait.
    fn tools(&self, caller: &Caller) -> Option<Tools>;
}

/// Where the server listens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkConfig {
    /// The address to listen on. `127.0.0.1` keeps it on this computer.
    pub bind_address: String,
    /// One more name an agent may reach it by, for a computer on the same network.
    pub callback_host: Option<String>,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            bind_address: "127.0.0.1".to_owned(),
            callback_host: None,
        }
    }
}

/// Why the server did not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("no address found for {0}")]
    UnknownAddress(String),
    #[error("could not listen on {address}")]
    Listen { address: String, source: io::Error },
    #[error("no random bytes for the token")]
    Token(#[from] getrandom::Error),
}

/// A running server. It ends when this is closed or dropped.
#[derive(Debug)]
pub struct McpServer {
    base_url: String,
    token: String,
    closed: CancellationToken,
}

impl McpServer {
    /// Listens on a free port.
    ///
    /// # Errors
    /// When the address cannot be listened on.
    pub async fn start(host: Arc<dyn ToolHost>, network: &NetworkConfig) -> Result<Self, StartError> {
        let token = random_token()?;
        let (listener, port) = listen(&network.bind_address).await?;
        // Loopback whatever it listens on: every agent on this computer reaches it there. An address of
        // one other network card leaves loopback out, and then this names nothing, as in the original.
        let base_url = format!("http://127.0.0.1:{port}/mcp");
        tracing::info!(%base_url, bind = %network.bind_address, "the MCP server listens");
        let closed = CancellationToken::new();
        let gate = Arc::new(Gate {
            token: token.clone(),
            allowed_hosts: allowed_hosts(port, network),
            host,
        });
        tokio::spawn(accept_connections(listener, gate, closed.clone()));
        Ok(Self {
            base_url,
            token,
            closed,
        })
    }

    /// `http://127.0.0.1:<port>/mcp`
    #[must_use]
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The secret of this launch. A client sends it as `X-Kangentic-Token`, or as a bearer token.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// The address an agent of this project gets.
    #[must_use]
    pub fn url_for_project(&self, project_id: &str) -> String {
        format!("{}/{project_id}", self.base_url)
    }

    /// Stops listening and drops every connection. A tool that runs goes on to its end.
    pub fn close(&self) {
        self.closed.cancel();
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.close();
    }
}

fn random_token() -> Result<String, getrandom::Error> {
    let mut bytes = [0_u8; 32];
    getrandom::fill(&mut bytes)?;
    Ok(bytes.iter().fold(String::with_capacity(64), |mut token, byte| {
        let _ = write!(token, "{byte:02x}");
        token
    }))
}

async fn listen(bind_address: &str) -> Result<(TcpListener, u16), StartError> {
    // An empty address means every one, in Node too.
    let name = if bind_address.is_empty() {
        "::"
    } else {
        bind_address
    };
    let failed = |source| StartError::Listen {
        address: name.to_owned(),
        source,
    };
    let mut addresses = lookup_host((name, 0)).await.map_err(failed)?;
    let address = addresses
        .next()
        .ok_or_else(|| StartError::UnknownAddress(name.to_owned()))?;
    let listener = TcpListener::from_std(bind(address).map_err(failed)?).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    Ok((listener, port))
}

fn bind(address: SocketAddr) -> io::Result<std::net::TcpListener> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, Some(Protocol::TCP))?;
    if address.is_ipv6() {
        // `::` takes IPv4 as well, as it does in Node. Windows leaves that off by itself.
        socket.set_only_v6(false)?;
    }
    socket.bind(&address.into())?;
    socket.listen(511)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

async fn accept_connections(listener: TcpListener, gate: Arc<Gate>, closed: CancellationToken) {
    loop {
        let accepted = tokio::select! {
            () = closed.cancelled() => return,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok((stream, _)) => {
                tokio::spawn(serve_connection(stream, gate.clone(), closed.clone()));
            }
            Err(error) => {
                // Too many open files, most likely. The next one may work.
                tracing::error!(%error, "the MCP server could not take a connection");
                sleep(Duration::from_millis(100)).await;
            }
        }
    }
}

async fn serve_connection(stream: TcpStream, gate: Arc<Gate>, closed: CancellationToken) {
    if let Err(error) = stream.set_nodelay(true) {
        tracing::debug!(%error, "a connection stays without TCP_NODELAY");
    }
    let service = service_fn(move |request| {
        let gate = gate.clone();
        async move { Ok::<_, Infallible>(gate.handle(request).await) }
    });
    let mut http = http1::Builder::new();
    let connection = http
        .timer(TokioTimer::new())
        .serve_connection(TokioIo::new(stream), service);
    tokio::select! {
        () = closed.cancelled() => {}
        result = connection => {
            if let Err(error) = result {
                tracing::debug!(%error, "a connection to the MCP server ended early");
            }
        }
    }
}

/// An answer, before it is written as HTTP.
#[derive(Debug)]
struct Reply {
    status: u16,
    headers: Vec<(HeaderName, &'static str)>,
    body: ReplyBody,
}

#[derive(Debug)]
enum ReplyBody {
    Nothing,
    Text(String),
    /// A stream that stays open and says nothing.
    Stream,
}

impl Reply {
    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: ReplyBody::Nothing,
        }
    }

    fn json(status: u16, body: String) -> Self {
        Self {
            status,
            headers: vec![(CONTENT_TYPE, "application/json")],
            body: ReplyBody::Text(body),
        }
    }

    fn stream() -> Self {
        let headers = vec![
            (CACHE_CONTROL, "no-cache, no-transform"),
            (CONNECTION, "keep-alive"),
            (CONTENT_TYPE, "text/event-stream"),
            (HeaderName::from_static("x-accel-buffering"), "no"),
        ];
        Self {
            status: 200,
            headers,
            body: ReplyBody::Stream,
        }
    }
}

impl From<Refusal> for Reply {
    fn from(refusal: Refusal) -> Self {
        let mut reply = Self::json(refusal.status(), refusal.body());
        if refusal == Refusal::Method {
            reply.headers.push((ALLOW, "GET, POST, DELETE"));
        }
        reply
    }
}

impl From<Reply> for Response<BoxBody<Bytes, Infallible>> {
    fn from(reply: Reply) -> Self {
        let body = match reply.body {
            ReplyBody::Nothing => Empty::new().boxed(),
            ReplyBody::Text(text) => Full::new(Bytes::from(text)).boxed(),
            ReplyBody::Stream => {
                let beats = stream::unfold(Instant::now() + KEEPALIVE, |next| async move {
                    sleep_until(next).await;
                    let beat = Frame::data(Bytes::from_static(b": keepalive\n\n"));
                    Some((Ok(beat), next + KEEPALIVE))
                });
                BodyExt::boxed(StreamBody::new(beats))
            }
        };
        let mut response = Response::new(body);
        *response.status_mut() =
            StatusCode::from_u16(reply.status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        for (name, value) in reply.headers {
            response
                .headers_mut()
                .insert(name, HeaderValue::from_static(value));
        }
        response
    }
}

/// What stands between a connection and the tools.
struct Gate {
    token: String,
    allowed_hosts: Vec<String>,
    host: Arc<dyn ToolHost>,
}

impl Gate {
    async fn handle(&self, request: Request<Incoming>) -> Response<BoxBody<Bytes, Infallible>> {
        let (parts, body) = request.into_parts();
        if !parts.headers.contains_key(HOST) {
            // Node refuses this before the app sees it.
            return Reply::empty(400).into();
        }
        let head = Head {
            method: parts.method.to_string(),
            target: parts.uri.to_string(),
            headers: parts
                .headers
                .iter()
                // One character per byte, which is how Node reads a header.
                .map(|(name, value)| {
                    (
                        name.to_string(),
                        value.as_bytes().iter().copied().map(char::from).collect(),
                    )
                })
                .collect(),
        };
        let body = async { body.collect().await.map(|body| body.to_bytes()).ok() };
        self.answer(&head, body).await.into()
    }

    /// The checks of the app's own, then the protocol's.
    async fn answer(&self, head: &Head, body: impl Future<Output = Option<Bytes>>) -> Reply {
        if !head
            .token()
            .is_some_and(|token| is_same_token(&token, &self.token))
        {
            return Reply::empty(401);
        }
        let caller = match caller_of(&head.target) {
            Ok(Some(caller)) => caller,
            Ok(None) => return Reply::empty(404),
            Err(_) => return Reply::empty(500),
        };
        let host = self.host.clone();
        let tools = match tokio::task::spawn_blocking(move || host.tools(&caller)).await {
            Ok(Some(tools)) => tools,
            Ok(None) => return Reply::empty(404),
            Err(error) => {
                tracing::error!(%error, "the tools of a request could not be set up");
                return Reply::empty(500);
            }
        };
        let message = if head.method == "POST" {
            match body.await.as_deref().and_then(parse_json) {
                Some(message) => Some(message),
                None => return Reply::json(400, error_message(PARSE_ERROR, "Parse error")),
            }
        } else {
            None
        };
        exchange(head, message, tools, &self.allowed_hosts).await
    }
}

/// The part of the protocol, for a caller who may be here.
async fn exchange(head: &Head, message: Option<Value>, mut tools: Tools, allowed_hosts: &[String]) -> Reply {
    if let (Some(look), Some(message)) = (tools.on_message.take(), &message) {
        look(message);
    }
    match accept(head, message.as_ref(), allowed_hosts) {
        Err(refusal) => refusal.into(),
        Ok(Accepted::Stream) => Reply::stream(),
        Ok(Accepted::Goodbye) => Reply::empty(200),
        Ok(Accepted::Nothing) => Reply::empty(202),
        Ok(Accepted::Requests(messages)) => {
            let answer = session::answer(Arc::new(tools), messages).await;
            Reply::json(200, answer.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{recorded, test_tools};
    use kangentic_port_fixtures::{Case, load};
    use serde_json::{Map, json};
    use std::collections::BTreeMap;

    fn head(case: &Case, method: &str, target: &str) -> (Head, Bytes) {
        let request: Value = case.argument(0);
        let text = |key: &str, default: &str| request[key].as_str().unwrap_or(default).to_owned();
        let headers = request["headers"].as_object().cloned().unwrap_or_default();
        let head = Head {
            method: text("method", method),
            target: text("path", target),
            headers: headers
                .into_iter()
                .map(|(name, value)| (name, value.as_str().unwrap().to_owned()))
                .collect(),
        };
        (head, Bytes::from(text("body", "")))
    }

    fn headers(reply: &Reply) -> BTreeMap<String, String> {
        reply
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), (*value).to_owned()))
            .collect()
    }

    /// Every answer of the original's library, words and key order included.
    #[tokio::test]
    async fn answers_as_the_library_does() {
        let network = NetworkConfig::default();
        for case in load(env!("CARGO_MANIFEST_DIR"), "exchanges") {
            let (head, body) = head(&case, "POST", "/mcp/project");
            let message = (head.method == "POST").then(|| parse_json(&body).unwrap());
            let reply = exchange(&head, message, test_tools::all(), &allowed_hosts(4000, &network)).await;
            let headers = headers(&reply);
            let body = match reply.body {
                ReplyBody::Nothing => Some(String::new()),
                ReplyBody::Text(text) => Some(text),
                ReplyBody::Stream => None,
            };
            case.assert_returns(&json!({ "status": reply.status, "headers": headers, "body": body }));
        }
    }

    /// Requests taken back in the same HTTP request, and requests that share an id.
    ///
    /// The clock is paused, so the wait for an answer that never comes ends once nothing runs.
    #[tokio::test(start_paused = true)]
    async fn answers_a_batch_as_the_library_does() {
        let (head, hosts) = (json_head(), ["localhost".to_owned()]);
        for case in load(env!("CARGO_MANIFEST_DIR"), "batches") {
            let reply = exchange(&head, Some(case.argument(0)), test_tools::all(), &hosts);
            let answer = tokio::time::timeout(Duration::from_secs(1), reply).await.ok();
            case.assert_returns(&answer.map(|reply| match reply.body {
                ReplyBody::Text(text) => text,
                other => format!("{other:?}"),
            }));
        }
    }

    /// What a client sends beside every POST.
    fn json_head() -> Head {
        let headers = [
            ("host", "localhost"),
            ("content-type", "application/json"),
            ("accept", "application/json, text/event-stream"),
        ];
        Head {
            method: "POST".to_owned(),
            headers: headers
                .map(|(name, value)| (name.to_owned(), value.to_owned()))
                .to_vec(),
            ..Head::default()
        }
    }

    /// The app's three servers: what they say about themselves, and all of their tools.
    #[tokio::test]
    async fn lists_every_tool_as_the_app_does() {
        let head = json_head();
        let ask = async |case: &Case, method: &str, params: Value| {
            let tools = recorded::app_server(&case.argument::<String>(1), &case.argument(2));
            let request = json!({ "jsonrpc": "2.0", "id": 7, "method": method, "params": params });
            let reply = exchange(&head, Some(request), tools, &["localhost".to_owned()]).await;
            let ReplyBody::Text(text) = reply.body else {
                return Value::Null;
            };
            serde_json::from_str::<Value>(&text).unwrap()["result"].take()
        };
        for case in load(env!("CARGO_MANIFEST_DIR"), "app-servers") {
            let hello = json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "a", "version": "1" } });
            let initialize = ask(&case, "initialize", hello).await;
            let list = ask(&case, "tools/list", json!({})).await;
            case.assert_returns(&json!({ "initialize": initialize, "list": list }));
        }
    }

    struct OneProject;

    impl ToolHost for OneProject {
        fn tools(&self, caller: &Caller) -> Option<Tools> {
            (caller.project_id == "project").then(test_tools::all)
        }
    }

    /// Every request the app turns away before its library sees it.
    #[tokio::test]
    async fn refuses_as_the_app_does() {
        let gate = Gate {
            token: "the-token".to_owned(),
            allowed_hosts: allowed_hosts(4000, &NetworkConfig::default()),
            host: Arc::new(OneProject),
        };
        for case in load(env!("CARGO_MANIFEST_DIR"), "refusals") {
            let (head, body) = head(&case, "POST", "/mcp/project");
            let reply = gate.answer(&head, async { Some(body) }).await;
            if reply.status == 500 {
                // The original throws here, and its server answers 500 with nothing in it.
                case.assert_result(&Err::<Value, _>("Invalid URL"));
                continue;
            }
            let mut answer = Map::new();
            answer.insert("status".to_owned(), Value::from(reply.status));
            if !reply.headers.is_empty() {
                answer.insert(
                    "headers".to_owned(),
                    json!({ "Content-Type": reply.headers[0].1 }),
                );
            }
            let body = if let ReplyBody::Text(text) = reply.body {
                text
            } else {
                String::new()
            };
            answer.insert("body".to_owned(), Value::from(body));
            case.assert_returns(&answer);
        }
    }

    /// The app's stream sends its first beat after 15 seconds, measured on the running server.
    #[tokio::test(start_paused = true)]
    async fn an_open_stream_beats_every_15_seconds() {
        let start = Instant::now();
        let mut body = Response::from(Reply::stream()).into_body();
        for beat in 1..=3 {
            let frame = body.frame().await.unwrap().unwrap();
            assert_eq!(frame.data_ref().unwrap().as_ref(), b": keepalive\n\n");
            assert_eq!(start.elapsed(), KEEPALIVE * beat);
        }
    }

    #[test]
    fn makes_another_token_each_time() {
        let (first, second) = (random_token().unwrap(), random_token().unwrap());
        assert_eq!(first.len(), 64);
        assert_ne!(first, second);
    }
}
