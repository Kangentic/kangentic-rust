//! What only a real connection shows. The app's own server gave the same answers, measured on it: a
//! tool ends whatever its agent does, and only a call that was taken back sees its signal.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

use std::sync::Arc;
use std::time::Duration;

use kangentic_mcp_server::schema::{SchemaExt, object, string};
use kangentic_mcp_server::{Caller, Definition, McpServer, NetworkConfig, ToolHost, ToolResult, Tools};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Notify, mpsc};
use tokio::time::timeout;

/// One slow tool, which says when it starts and when it ends, and waits for the test in between.
struct SlowTool {
    said: mpsc::UnboundedSender<String>,
    go_on: Arc<Notify>,
}

impl ToolHost for SlowTool {
    fn tools(&self, caller: &Caller) -> Option<Tools> {
        let (said, go_on) = (self.said.clone(), self.go_on.clone());
        let caller = caller.session_id.clone().unwrap_or_default();
        let slow = Definition::new("slow").run(move |call| {
            let (said, go_on) = (said.clone(), go_on.clone());
            async move {
                said.send("started".to_owned())?;
                go_on.notified().await;
                said.send(format!("ended, taken back: {}", call.cancelled.is_cancelled()))?;
                Ok(ToolResult::text("done"))
            }
        });
        let greet = Definition::new("greet")
            .arguments(object().field("name", string().default_to("you")))
            .run(|call| async move { Ok(ToolResult::text(format!("Hello {}", call.arguments["name"]))) })
            .wrap(move |mut call, tool| {
                call.arguments
                    .insert("name".to_owned(), Value::from(caller.as_str()));
                async move { tool.run(call).await }
            });
        let breaks = Definition::new("breaks").run(|_| async { panic!("a tool of a test panics") });
        let said = self.said.clone();
        let mut tools = Tools::default().on_message(move |message| {
            let _ = said.send(format!("message {}", message["id"]));
        });
        for tool in [slow, greet, breaks] {
            tools.add(tool).ok()?;
        }
        Some(tools)
    }
}

struct Session {
    server: McpServer,
    said: mpsc::UnboundedReceiver<String>,
    go_on: Arc<Notify>,
}

impl Session {
    async fn start(bind_address: &str) -> Self {
        let (sender, said) = mpsc::unbounded_channel();
        let go_on = Arc::new(Notify::new());
        let host = SlowTool {
            said: sender,
            go_on: go_on.clone(),
        };
        let network = NetworkConfig {
            bind_address: bind_address.to_owned(),
            callback_host: None,
        };
        let server = McpServer::start(Arc::new(host), &network).await.unwrap();
        Self { server, said, go_on }
    }

    /// Sends a request, and leaves the connection to the test.
    async fn send(&self, body: &Value) -> TcpStream {
        let address = self.server.url_for_project("project");
        let (host, _) = address.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut connection = TcpStream::connect(host).await.unwrap();
        let (token, body) = (self.server.token(), body.to_string());
        let request = format!(
            "POST /mcp/project/session-1 HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {token}\r\nContent-Type: application/json\r\n\
             Accept: application/json, text/event-stream\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        connection.write_all(request.as_bytes()).await.unwrap();
        connection
    }

    async fn hears(&mut self, words: &str) {
        let heard = timeout(Duration::from_secs(20), self.said.recv()).await.unwrap();
        assert_eq!(heard.as_deref(), Some(words));
    }
}

fn call(name: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": name } })
}

/// The JSON of the next answer, or `None` once the connection is closed.
async fn answer(connection: &mut TcpStream) -> Option<Value> {
    let mut received = String::new();
    let mut part = [0; 4096];
    loop {
        let length = connection.read(&mut part).await.unwrap_or(0);
        if length == 0 {
            return None;
        }
        received.push_str(&String::from_utf8_lossy(&part[..length]));
        if let Some((_, body)) = received.split_once("\r\n\r\n")
            && let Ok(answer) = serde_json::from_str(body)
        {
            return Some(answer);
        }
    }
}

#[tokio::test]
async fn a_tool_ends_after_its_client_hung_up() {
    let mut session = Session::start("127.0.0.1").await;
    let connection = session.send(&call("slow")).await;
    session.hears("message 1").await;
    session.hears("started").await;
    drop(connection);
    // Long enough for the server to see it. The tool must not.
    tokio::time::sleep(Duration::from_millis(200)).await;
    session.go_on.notify_one();
    session.hears("ended, taken back: false").await;
}

#[tokio::test]
async fn a_call_taken_back_sees_its_signal_and_gets_no_answer() {
    let mut session = Session::start("127.0.0.1").await;
    let cancel =
        json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } });
    let mut connection = session.send(&json!([call("slow"), cancel])).await;
    session.hears("message null").await;
    session.hears("started").await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    session.go_on.notify_one();
    session.hears("ended, taken back: true").await;
    let silence = timeout(Duration::from_millis(300), answer(&mut connection)).await;
    assert!(silence.is_err(), "answered with {silence:?}");
}

#[tokio::test]
async fn a_wrapped_tool_gets_what_the_wrapper_passes_on() {
    let session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("greet")).await;
    let answer = answer(&mut connection).await.unwrap();
    assert_eq!(answer["result"]["content"][0]["text"], "Hello \"session-1\"");
}

#[tokio::test]
async fn a_tool_that_panics_answers_with_an_error() {
    let session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("breaks")).await;
    let answer = answer(&mut connection).await.unwrap();
    assert_eq!(
        answer["result"],
        json!({ "content": [{ "type": "text", "text": "Internal error" }], "isError": true })
    );
}

#[tokio::test]
async fn close_drops_every_connection_and_stops_listening() {
    let mut session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("slow")).await;
    session.hears("message 1").await;
    session.hears("started").await;
    session.server.close();
    let answered = timeout(Duration::from_secs(20), answer(&mut connection))
        .await
        .unwrap();
    assert_eq!(answered, None);
    let address = session
        .server
        .base_url()
        .trim_start_matches("http://")
        .trim_end_matches("/mcp")
        .to_owned();
    assert!(TcpStream::connect(address).await.is_err());
}

/// An agent on this computer dials 127.0.0.1, also when the server listens on every IPv6 address.
#[tokio::test]
async fn listening_on_every_address_includes_loopback() {
    for bind_address in ["::", "0.0.0.0", ""] {
        let session = Session::start(bind_address).await;
        let mut connection = session.send(&call("greet")).await;
        assert!(answer(&mut connection).await.is_some(), "{bind_address:?}");
    }
}
