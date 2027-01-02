//! The HTTP server itself.

use std::convert::Infallible;
use std::fmt::{self, Write as _};
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::num::NonZeroU16;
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
use crate::refusal::{
    Accepted, Caller, Head, Refusal, accept, allowed_hosts, caller_of, is_same_token,
};
use crate::session;
use crate::tool::Tools;

/// How often an open stream says it is still there.
const KEEPALIVE: Duration = Duration::from_secs(15);

/// Gives each caller its tools.
pub trait ToolHost: Send + Sync + 'static {
    /// The tools of one request, or `None` for a project it does not know.
    ///
    /// It is asked once per request, so the tools always match the settings of the moment. It may block,
    /// because it runs on a thread that can wait.
    fn tools(&self, caller: &Caller) -> Option<Tools>;

    /// A caller with the right token sent an address that nobody can read. It gets a 500.
    fn address_unreadable(&self) {}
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

/// The port and the token of a server that ran before.
#[derive(Clone, PartialEq, Eq)]
pub struct EarlierServer {
    port: NonZeroU16,
    token: String,
}

impl EarlierServer {
    /// Reads them from what [`McpServer::base_url`] and [`McpServer::token`] said. `None` when that names no port,
    /// or when there is no token, which would let in everybody who sends none.
    #[must_use]
    pub fn read(base_url: &str, token: &str) -> Option<Self> {
        let address = base_url.strip_prefix("http://127.0.0.1:")?;
        let port = address.strip_suffix("/mcp")?.parse().ok()?;
        (!token.is_empty()).then(|| Self {
            port,
            token: token.to_owned(),
        })
    }
}

/// Without the token, so that it never ends up in a log.
impl fmt::Debug for EarlierServer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("EarlierServer")
            .field("port", &self.port)
            .finish_non_exhaustive()
    }
}

/// A running server. It ends when this is closed or dropped.
pub struct McpServer {
    base_url: String,
    token: String,
    closed: CancellationToken,
}

/// Without the token, so that it never ends up in a log.
impl fmt::Debug for McpServer {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("McpServer")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

impl McpServer {
    /// Listens on a free port.
    ///
    /// # Errors
    /// When the address cannot be listened on.
    pub async fn start(
        host: Arc<dyn ToolHost>,
        network: &NetworkConfig,
    ) -> Result<Self, StartError> {
        let token = random_token()?;
        Self::serve(host, network, 0, token).await
    }

    /// Listens where an earlier server did and takes the same token, so that an agent which has both goes on.
    /// The earlier one has to be closed.
    ///
    /// # Errors
    /// When the port is taken, or the address cannot be listened on.
    pub async fn start_again(
        host: Arc<dyn ToolHost>,
        network: &NetworkConfig,
        earlier: EarlierServer,
    ) -> Result<Self, StartError> {
        Self::serve(host, network, earlier.port.get(), earlier.token).await
    }

    async fn serve(
        host: Arc<dyn ToolHost>,
        network: &NetworkConfig,
        port: u16,
        token: String,
    ) -> Result<Self, StartError> {
        let (listener, port) = listen(&network.bind_address, port).await?;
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
    Ok(bytes
        .iter()
        .fold(String::with_capacity(64), |mut token, byte| {
            let _ = write!(token, "{byte:02x}");
            token
        }))
}

/// Port 0 stands for a free one.
async fn listen(bind_address: &str, port: u16) -> Result<(TcpListener, u16), StartError> {
    let failed = |source| StartError::Listen {
        address: bind_address.to_owned(),
        source,
    };
    let socket = if bind_address.is_empty() {
        // Every address, in Node too, which also takes IPv4 alone where IPv6 is off.
        bind((Ipv6Addr::UNSPECIFIED, port).into())
            .or_else(|_| bind((Ipv4Addr::UNSPECIFIED, port).into()))
    } else {
        let mut addresses = lookup_host((bind_address, port)).await.map_err(failed)?;
        let address = addresses
            .next()
            .ok_or_else(|| StartError::UnknownAddress(bind_address.to_owned()))?;
        bind(address)
    };
    let listener = TcpListener::from_std(socket.map_err(failed)?).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    Ok((listener, port))
}

fn bind(address: SocketAddr) -> io::Result<std::net::TcpListener> {
    let domain = Domain::for_address(address);
    let socket = Socket::new(domain, Type::STREAM, Some(Protocol::TCP))?;
    if address.is_ipv6() {
        // `::` takes IPv4 as well, as it does in Node. Windows leaves that off by itself.
        socket.set_only_v6(false)?;
    }
    // The connections of a server hold its port for a minute after its end, unless it and the next one both say this. So
    // the first one says it too, as in Node. On Windows they hold nothing, and there the option would let two programs
    // listen on one port.
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.bind(&address.into())?;
    socket.listen(511)?;
    socket.set_nonblocking(true)?;
    Ok(socket.into())
}

/// Where connections come from.
trait Accept: Send + 'static {
    fn next(&mut self) -> impl Future<Output = io::Result<TcpStream>> + Send;
}

impl Accept for TcpListener {
    async fn next(&mut self) -> io::Result<TcpStream> {
        Ok(self.accept().await?.0)
    }
}

async fn accept_connections(mut listener: impl Accept, gate: Arc<Gate>, closed: CancellationToken) {
    loop {
        let accepted = tokio::select! {
            () = closed.cancelled() => return,
            accepted = listener.next() => accepted,
        };
        match accepted {
            Ok(stream) => {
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
    // Without it a short answer may wait for the next one. A connection that is gone already refuses it.
    let _ = stream.set_nodelay(true);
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
struct HttpReply {
    status: u16,
    headers: Vec<(HeaderName, &'static str)>,
    body: HttpBody,
}

#[derive(Debug)]
enum HttpBody {
    Nothing,
    Text(String),
    /// A stream that stays open and says nothing.
    Stream,
}

impl HttpReply {
    fn empty(status: u16) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: HttpBody::Nothing,
        }
    }

    fn json(status: u16, body: String) -> Self {
        Self {
            status,
            headers: vec![(CONTENT_TYPE, "application/json")],
            body: HttpBody::Text(body),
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
            body: HttpBody::Stream,
        }
    }
}

impl From<Refusal> for HttpReply {
    fn from(refusal: Refusal) -> Self {
        let mut reply = Self::json(refusal.status(), refusal.body());
        if refusal == Refusal::Method {
            reply.headers.push((ALLOW, "GET, POST, DELETE"));
        }
        reply
    }
}

impl From<HttpReply> for Response<BoxBody<Bytes, Infallible>> {
    fn from(reply: HttpReply) -> Self {
        let body = match reply.body {
            HttpBody::Nothing => Empty::new().boxed(),
            HttpBody::Text(text) => Full::new(Bytes::from(text)).boxed(),
            HttpBody::Stream => {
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
            return HttpReply::empty(400).into();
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
    async fn answer(&self, head: &Head, body: impl Future<Output = Option<Bytes>>) -> HttpReply {
        if !head
            .token()
            .is_some_and(|token| is_same_token(&token, &self.token))
        {
            return HttpReply::empty(401);
        }
        let caller = match caller_of(&head.target) {
            Ok(Some(caller)) => caller,
            Ok(None) => return HttpReply::empty(404),
            Err(_) => {
                tracing::error!("a request to the MCP server has an address nobody can read");
                self.host.address_unreadable();
                return HttpReply::empty(500);
            }
        };
        let host = self.host.clone();
        let tools = match tokio::task::spawn_blocking(move || host.tools(&caller)).await {
            Ok(Some(tools)) => tools,
            Ok(None) => return HttpReply::empty(404),
            Err(error) => {
                tracing::error!(%error, "the tools of a request could not be set up");
                return HttpReply::empty(500);
            }
        };
        let message = if head.method == "POST" {
            match body.await.as_deref().and_then(parse_json) {
                Some(message) => Some(message),
                None => return HttpReply::json(400, error_message(PARSE_ERROR, "Parse error")),
            }
        } else {
            None
        };
        exchange(head, message, tools, &self.allowed_hosts).await
    }
}

/// The part of the protocol, for a caller who may be here.
async fn exchange(
    head: &Head,
    message: Option<Value>,
    mut tools: Tools,
    allowed_hosts: &[String],
) -> HttpReply {
    if let (Some(look), Some(message)) = (tools.on_message.take(), &message) {
        look(message);
    }
    match accept(head, message.as_ref(), allowed_hosts) {
        Err(refusal) => refusal.into(),
        Ok(Accepted::Stream) => HttpReply::stream(),
        Ok(Accepted::Goodbye) => HttpReply::empty(200),
        Ok(Accepted::Nothing) => HttpReply::empty(202),
        Ok(Accepted::Requests(messages)) => {
            let answer = session::answer(Arc::new(tools), messages).await;
            HttpReply::json(200, answer.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{comparing, recorded, test_tools};
    use kangentic_port_fixtures::{Case, load};
    use proptest::collection::vec;
    use proptest::prelude::*;
    use proptest::sample::{Index, select};
    use serde_json::{Map, json};
    use std::collections::BTreeMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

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

    /// The status, headers and body as they go out. A stream never ends, so it has no body here.
    async fn written(reply: HttpReply) -> (u16, BTreeMap<String, String>, Option<String>) {
        let (parts, body) = Response::from(reply).into_parts();
        let headers: BTreeMap<String, String> = parts
            .headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_str().unwrap().to_owned()))
            .collect();
        let is_stream = headers
            .get("content-type")
            .is_some_and(|kind| kind == "text/event-stream");
        let body = if is_stream {
            None
        } else {
            let bytes = body.collect().await.unwrap().to_bytes();
            Some(String::from_utf8(bytes.to_vec()).unwrap())
        };
        (parts.status.as_u16(), headers, body)
    }

    /// Every answer of the original's library, words and key order included.
    #[tokio::test]
    async fn answers_as_the_library_does() {
        let network = NetworkConfig::default();
        for case in load(env!("CARGO_MANIFEST_DIR"), "exchanges") {
            let (head, body) = head(&case, "POST", "/mcp/project");
            let message = (head.method == "POST").then(|| parse_json(&body).unwrap());
            let reply = exchange(
                &head,
                message,
                test_tools::all(),
                &allowed_hosts(4000, &network),
            )
            .await;
            let (status, headers, body) = written(reply).await;
            case.assert_returns(&json!({ "status": status, "headers": headers, "body": body }));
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
            let answer = tokio::time::timeout(Duration::from_secs(1), reply)
                .await
                .ok();
            case.assert_returns(&answer.map(|reply| match reply.body {
                HttpBody::Text(text) => text,
                other => format!("{other:?}"),
            }));
        }
    }

    /// Messages from a fixed seed, with places in them changed. `null` is an answer that never comes, because
    /// the batch takes a request back.
    #[tokio::test(start_paused = true)]
    async fn answers_random_messages_as_the_library_does() {
        let (head, hosts) = (json_head(), ["localhost".to_owned()]);
        let mut answered = Vec::new();
        for case in comparing::cases("random-messages") {
            let reply = exchange(&head, Some(case.argument(0)), test_tools::all(), &hosts);
            let answer = match tokio::time::timeout(Duration::from_secs(1), reply).await {
                Ok(reply) => {
                    let (status, _, body) = written(reply).await;
                    json!({ "status": status, "body": body })
                }
                Err(_) => Value::Null,
            };
            answered.push((case, answer));
        }
        comparing::assert_all_return(&answered);
    }

    /// Content types and bearer tokens put together from parts of good ones.
    #[tokio::test]
    async fn takes_and_refuses_the_same_headers() {
        let gate = gate();
        let mut answered = Vec::new();
        for case in comparing::cases("random-headers") {
            let header = (case.argument::<String>(0), case.argument::<String>(1));
            let mut head = json_head();
            head.target = "/mcp/project".to_owned();
            // The recorder sends a body that is no JSON behind a token, so 400 means the token was taken.
            let mut body = "{";
            if header.0 != "authorization" {
                head.headers.retain(|(name, _)| *name != header.0);
                head.headers.push(token_header());
                body = r#"{"jsonrpc":"2.0","id":7,"method":"ping"}"#;
            }
            head.headers.push(header);
            let reply = gate.answer(&head, async { Some(Bytes::from(body)) }).await;
            answered.push((case, Value::from(reply.status)));
        }
        comparing::assert_all_return(&answered);
    }

    /// A stream, the end of a session, and the methods there is nothing for.
    #[tokio::test]
    async fn a_request_without_a_message_gets_the_answer_of_the_library() {
        let gate = gate();
        let mut compared = 0;
        for case in load(env!("CARGO_MANIFEST_DIR"), "exchanges") {
            let (mut head, _) = head(&case, "POST", "/mcp/project");
            if head.method == "POST" {
                continue;
            }
            head.headers.push(token_header());
            let body = async { panic!("only a POST has a body to wait for") };
            let (status, headers, body) = written(gate.answer(&head, body).await).await;
            case.assert_returns(&json!({ "status": status, "headers": headers, "body": body }));
            compared += 1;
        }
        assert!(compared > 10, "only {compared} cases");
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
            let HttpBody::Text(text) = reply.body else {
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

    /// Counts the addresses it was told of.
    #[derive(Default)]
    struct OneProject(AtomicUsize);

    impl ToolHost for OneProject {
        fn address_unreadable(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn tools(&self, caller: &Caller) -> Option<Tools> {
            assert_ne!(
                caller.project_id, "broken",
                "the tools of this project cannot be set up"
            );
            (caller.project_id == "project").then(test_tools::all)
        }
    }

    fn gate() -> Gate {
        gate_of(Arc::default())
    }

    fn gate_of(host: Arc<OneProject>) -> Gate {
        Gate {
            token: "the-token".to_owned(),
            allowed_hosts: allowed_hosts(4000, &NetworkConfig::default()),
            host,
        }
    }

    /// A listener whose first tries fail, as when the system has no file left to give.
    struct Failing(u32, TcpListener);

    impl Accept for Failing {
        async fn next(&mut self) -> io::Result<TcpStream> {
            if self.0 > 0 {
                self.0 -= 1;
                return Err(io::Error::other("too many open files"));
            }
            self.1.next().await
        }
    }

    #[tokio::test]
    async fn goes_on_after_a_connection_it_could_not_take() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let closed = CancellationToken::new();
        let begun = Instant::now();
        let running = tokio::spawn(accept_connections(
            Failing(2, listener),
            Arc::new(gate()),
            closed.clone(),
        ));
        let mut stream = TcpStream::connect(address).await.unwrap();
        let request = b"GET / HTTP/1.1\r\nhost: 127.0.0.1\r\nconnection: close\r\n\r\n";
        stream.write_all(request).await.unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).await.unwrap();
        assert!(answer.starts_with("HTTP/1.1 4"), "{answer}");
        assert!(
            begun.elapsed() >= Duration::from_millis(200),
            "it waits after each"
        );
        closed.cancel();
        running.await.unwrap();
    }

    fn token_header() -> (String, String) {
        ("x-kangentic-token".to_owned(), "the-token".to_owned())
    }

    /// The status and text a body gets from a caller who may be here. It fails when none comes.
    async fn posted(gate: &Gate, body: Vec<u8>) -> (u16, String) {
        let mut head = json_head();
        head.target = "/mcp/project".to_owned();
        head.headers.push(token_header());
        let reply = gate.answer(&head, async { Some(Bytes::from(body)) });
        let reply = tokio::time::timeout(Duration::from_secs(10), reply).await;
        let (status, _, body) = written(reply.unwrap()).await;
        (status, body.unwrap())
    }

    /// Bytes of any kind, and requests with some bytes replaced and the end cut off.
    fn any_body() -> impl Strategy<Value = Vec<u8>> {
        let good = select(vec![
            r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"echo","arguments":{"text":"a","count":2}}}"#,
            r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"jsonrpc":"2.0","id":"b","method":"tools/list"}]"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{"experimental":{"a":{}}},"clientInfo":{"name":"a","version":"1"}}}"#,
        ]);
        let edits = vec((any::<Index>(), any::<u8>()), 0..4);
        let broken =
            (good, edits, any::<Index>(), any::<bool>()).prop_map(|(good, edits, end, is_cut)| {
                let mut body = good.as_bytes().to_vec();
                for (place, byte) in edits {
                    let place = place.index(body.len());
                    body[place] = byte;
                }
                if is_cut {
                    body.truncate(end.index(body.len()));
                }
                body
            });
        prop_oneof![vec(any::<u8>(), 0..300), broken]
    }

    #[test]
    fn any_body_gets_a_short_answer() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let gate = gate();
        proptest!(|(body in any_body())| {
            let sent = body.len();
            let (status, text) = runtime.block_on(posted(&gate, body));
            prop_assert!([200, 202, 400].contains(&status), "{status}");
            prop_assert_eq!(text.is_empty(), status == 202);
            prop_assert!(status == 202 || serde_json::from_str::<Value>(&text).is_ok(), "{text}");
            // The list of tools is the longest answer, and one HTTP request can ask for it a few times.
            prop_assert!(text.len() < 50_000 + 100 * sent, "{} bytes for {sent}", text.len());
        });
    }

    /// Deep enough to use up the stack of a reader that calls itself for each level.
    #[tokio::test]
    async fn a_very_deep_body_is_refused() {
        for start in ["[", r#"{"a":"#] {
            let (status, text) = posted(&gate(), start.repeat(500_000).into_bytes()).await;
            assert_eq!(status, 400);
            assert_eq!(text, error_message(PARSE_ERROR, "Parse error"));
        }
    }

    #[tokio::test]
    async fn a_host_that_panics_is_an_error_of_the_server() {
        let mut head = json_head();
        head.target = "/mcp/broken".to_owned();
        head.headers.push(token_header());
        let reply = gate()
            .answer(&head, async { Some(Bytes::from("{}")) })
            .await;
        assert_eq!(
            written(reply).await,
            (500, BTreeMap::new(), Some(String::new()))
        );
    }

    #[test]
    fn only_this_computer_reaches_it_by_default() {
        let address: std::net::IpAddr = NetworkConfig::default().bind_address.parse().unwrap();
        assert!(address.is_loopback());
    }

    /// Every request the app turns away before its library sees it.
    #[tokio::test]
    async fn refuses_as_the_app_does() {
        let host = Arc::<OneProject>::default();
        let gate = gate_of(Arc::clone(&host));
        for case in load(env!("CARGO_MANIFEST_DIR"), "refusals") {
            let (head, body) = head(&case, "POST", "/mcp/project");
            let reply = gate.answer(&head, async { Some(body) }).await;
            let (status, headers, body) = written(reply).await;
            let unreadable = host.0.swap(0, Ordering::Relaxed);
            assert_eq!(unreadable, usize::from(status == 500), "{}", head.target);
            if status == 500 {
                // The original throws here, and its server answers 500 with nothing in it.
                case.assert_result(&Err::<Value, _>("Invalid URL"));
                continue;
            }
            let mut answer = Map::new();
            answer.insert("status".to_owned(), Value::from(status));
            if !headers.is_empty() {
                assert_eq!(headers.len(), 1, "{headers:?}");
                answer.insert(
                    "headers".to_owned(),
                    json!({ "Content-Type": headers["content-type"] }),
                );
            }
            answer.insert("body".to_owned(), Value::from(body));
            case.assert_returns(&answer);
        }
    }

    /// The app's stream sends its first beat after 15 seconds, measured on the running server.
    #[tokio::test(start_paused = true)]
    async fn an_open_stream_beats_every_15_seconds() {
        let start = Instant::now();
        let mut body = Response::from(HttpReply::stream()).into_body();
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
