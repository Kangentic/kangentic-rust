//! What only a real connection shows. The app's own server gave the same answers, measured on it: a
//! tool ends whatever its agent does, and only a call that was taken back sees its signal.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use std::sync::Arc;
use std::time::Duration;

use kangentic_mcp_server::schema::{SchemaExt, object, string};
use kangentic_mcp_server::{
    Caller, Definition, EarlierServer, McpServer, NetworkConfig, StartError, ToolHost, ToolResult,
    Tools,
};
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
                said.send(format!(
                    "ended, taken back: {}",
                    call.cancelled.is_cancelled()
                ))?;
                Ok(ToolResult::text("done"))
            }
        });
        let greet = Definition::new("greet")
            .arguments(object().field("name", string().default_to("you")))
            .run(|call| async move {
                Ok(ToolResult::text(format!(
                    "Hello {}",
                    call.arguments["name"]
                )))
            })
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
        Self {
            server,
            said,
            go_on,
        }
    }

    /// The `127.0.0.1:<port>` it is reached at.
    fn host(&self) -> String {
        let address = self.server.base_url().strip_prefix("http://").unwrap();
        address.split_once('/').unwrap().0.to_owned()
    }

    /// Sends a request, and leaves the connection to the test.
    async fn send(&self, body: &Value) -> TcpStream {
        let head = format!(
            "Host: {}\r\nAccept: application/json, text/event-stream",
            self.host()
        );
        self.send_with(head.as_bytes(), body).await
    }

    /// Sends a request with these header lines beside those of its token and body.
    async fn send_with(&self, head: &[u8], body: &Value) -> TcpStream {
        self.send_bytes(&self.request(head, body)).await
    }

    /// Opens a connection and sends these bytes on it.
    async fn send_bytes(&self, bytes: &[u8]) -> TcpStream {
        let mut connection = TcpStream::connect(self.host()).await.unwrap();
        connection.write_all(bytes).await.unwrap();
        connection
    }

    fn request(&self, head: &[u8], body: &Value) -> Vec<u8> {
        let (token, body) = (self.server.token(), body.to_string());
        let start = format!(
            "POST /mcp/project/session-1 HTTP/1.1\r\nX-Kangentic-Token: {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n",
            body.len()
        );
        [start.as_bytes(), head, b"\r\n\r\n", body.as_bytes()].concat()
    }

    /// Asks for a greeting on a connection of its own, and fails when none comes.
    async fn is_served(&self) {
        let mut connection = self.send(&call("greet")).await;
        let greeting = timeout(Duration::from_secs(20), answer(&mut connection)).await;
        assert!(greeting.unwrap().is_some());
    }

    async fn hears(&mut self, words: &str) {
        let heard = timeout(Duration::from_secs(20), self.said.recv())
            .await
            .unwrap();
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

/// The first line of the next answer.
async fn status_line(connection: &mut TcpStream) -> String {
    let mut received = Vec::new();
    while !received.ends_with(b"\r\n") {
        received.push(connection.read_u8().await.unwrap());
    }
    String::from_utf8(received).unwrap().trim_end().to_owned()
}

/// Node refuses it before the app sees it.
#[tokio::test]
async fn a_request_without_a_host_is_refused() {
    let session = Session::start("127.0.0.1").await;
    let head = b"Accept: application/json, text/event-stream";
    let mut connection = session.send_with(head, &call("greet")).await;
    assert_eq!(
        status_line(&mut connection).await,
        "HTTP/1.1 400 Bad Request"
    );
}

/// Node joins the lines of one header, and reads each byte as one character.
#[tokio::test]
async fn header_lines_are_read_as_node_reads_them() {
    let session = Session::start("127.0.0.1").await;
    let mut head = format!(
        "Host: {}\r\nAccept: application/json\r\nAccept: text/event-stream",
        session.host()
    )
    .into_bytes();
    let mut connection = session.send_with(&head, &call("greet")).await;
    let greeting = answer(&mut connection).await.unwrap();
    assert_eq!(
        greeting["result"]["content"][0]["text"],
        "Hello \"session-1\""
    );

    head.extend(b"\r\nMcp-Protocol-Version: \xE9");
    let mut connection = session.send_with(&head, &call("greet")).await;
    let refusal = answer(&mut connection).await.unwrap();
    let words = refusal["error"]["message"].as_str().unwrap();
    assert!(
        words.starts_with("Bad Request: Unsupported protocol version: \u{E9} ("),
        "{words}"
    );
}

/// Hearing of it is up to the host. One that does not care answers as the app does all the same.
#[tokio::test]
async fn an_address_nobody_can_read_is_an_error_of_the_server() {
    let session = Session::start("127.0.0.1").await;
    let mut connection = TcpStream::connect(session.host()).await.unwrap();
    let request = format!(
        "POST //[bad HTTP/1.1\r\nHost: {}\r\nX-Kangentic-Token: {}\r\nContent-Length: 0\r\n\r\n",
        session.host(),
        session.server.token()
    );
    connection.write_all(request.as_bytes()).await.unwrap();
    assert_eq!(
        status_line(&mut connection).await,
        "HTTP/1.1 500 Internal Server Error"
    );
}

/// The app's usage count looks at a message before its library does.
#[tokio::test]
async fn a_refused_message_is_looked_at_all_the_same() {
    let mut session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&json!({ "id": 5, "hello": 1 })).await;
    session.hears("message 5").await;
    let refusal = answer(&mut connection).await.unwrap();
    assert_eq!(
        refusal["error"]["message"],
        "Parse error: Invalid JSON-RPC message"
    );
}

#[tokio::test]
async fn an_address_of_another_computer_cannot_be_listened_on() {
    let (sender, _said) = mpsc::unbounded_channel();
    let host = SlowTool {
        said: sender,
        go_on: Arc::new(Notify::new()),
    };
    // From the range kept for documentation, so no computer has it.
    let network = NetworkConfig {
        bind_address: "203.0.113.1".to_owned(),
        callback_host: None,
    };
    let started = McpServer::start(Arc::new(host), &network).await;
    assert!(
        matches!(&started, Err(StartError::Listen { address, .. }) if address == "203.0.113.1"),
        "{started:?}"
    );
}

#[tokio::test]
async fn a_server_that_is_dropped_closes() {
    let session = Session::start("127.0.0.1").await;
    let host = session.host();
    let mut connection = session.send(&call("slow")).await;
    drop(session);
    let answered = timeout(Duration::from_secs(20), answer(&mut connection))
        .await
        .unwrap();
    assert_eq!(answered, None);
    assert!(TcpStream::connect(host).await.is_err());
}

#[tokio::test]
async fn a_tool_ends_after_its_client_hung_up() {
    let mut session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("slow")).await;
    session.hears("message 1").await;
    session.hears("started").await;
    // The server lets go of the connection once it sees that. The tool must not.
    connection.shutdown().await.unwrap();
    let answered = timeout(Duration::from_secs(20), answer(&mut connection)).await;
    assert_eq!(answered.unwrap(), None);
    session.go_on.notify_one();
    session.hears("ended, taken back: false").await;
}

#[tokio::test]
async fn a_call_taken_back_sees_its_signal_and_gets_no_answer() {
    let mut session = Session::start("127.0.0.1").await;
    let cancel = json!({ "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 } });
    let mut connection = session.send(&json!([call("slow"), cancel])).await;
    session.hears("message null").await;
    session.hears("started").await;
    session.go_on.notify_one();
    session.hears("ended, taken back: true").await;
    // An answer would be on its way before that of a later request, and before the end of the connection.
    session.is_served().await;
    session.server.close();
    // Not even the head of one. How the connection ends does not matter.
    let mut received = Vec::new();
    let end = timeout(
        Duration::from_secs(20),
        connection.read_to_end(&mut received),
    );
    let _ = end.await.unwrap();
    assert_eq!(String::from_utf8_lossy(&received), "");
}

/// An agent keeps one connection for all of its calls.
#[tokio::test]
async fn one_connection_carries_several_calls() {
    let session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("greet")).await;
    let first = answer(&mut connection).await.unwrap();
    let head = format!(
        "Host: {}\r\nAccept: application/json, text/event-stream",
        session.host()
    );
    let mut second = call("greet");
    second["id"] = json!(2);
    let request = session.request(head.as_bytes(), &second);
    connection.write_all(&request).await.unwrap();
    let second = answer(&mut connection).await.unwrap();
    assert_eq!((&first["id"], &second["id"]), (&json!(1), &json!(2)));
    assert_eq!(first["result"], second["result"]);
    // Then the agent ends, and the server lets go as well.
    connection.shutdown().await.unwrap();
    let answered = timeout(Duration::from_secs(20), answer(&mut connection)).await;
    assert_eq!(answered.unwrap(), None);
    session.is_served().await;
}

/// The library sends the head at once, long before the first beat.
#[tokio::test]
async fn a_client_can_open_a_stream() {
    let session = Session::start("127.0.0.1").await;
    let request = format!(
        "GET /mcp/project HTTP/1.1\r\nHost: {}\r\nAuthorization: Bearer {}\r\nAccept: text/event-stream\r\n\r\n",
        session.host(),
        session.server.token()
    );
    let mut connection = session.send_bytes(request.as_bytes()).await;
    let status = timeout(Duration::from_secs(20), status_line(&mut connection)).await;
    assert_eq!(status.unwrap(), "HTTP/1.1 200 OK");
}

#[tokio::test]
async fn a_broken_request_stops_nobody_else() {
    let session = Session::start("127.0.0.1").await;
    let head = format!("Host: {}", session.host());
    let whole = session.request(head.as_bytes(), &call("greet"));
    let broken: [&[u8]; 4] = [
        b"",
        b"\0\x01\xFF no request\r\n\r\n",
        b"POST /mcp/project HTTP/1.1\r\nHost",
        // Its body is shorter than it says.
        &whole[..whole.len() - 5],
    ];
    for bytes in broken {
        let mut connection = session.send_bytes(bytes).await;
        // The server may have hung up already.
        let _ = connection.shutdown().await;
        let mut received = Vec::new();
        let ended = connection.read_to_end(&mut received);
        // Whether it says why or only hangs up, it does not keep the connection.
        let _ = timeout(Duration::from_secs(20), ended).await.unwrap();
        session.is_served().await;
    }
}

/// An agent gets the address, and a log never gets the token.
#[tokio::test]
async fn a_server_says_where_it_is_and_keeps_its_token() {
    let session = Session::start("127.0.0.1").await;
    let url = session.server.url_for_project("project-1");
    assert_eq!(url, format!("http://{}/mcp/project-1", session.host()));
    let printed = format!("{:?}", session.server);
    assert!(printed.contains(session.server.base_url()), "{printed}");
    assert!(!printed.contains(session.server.token()), "{printed}");
}

/// A text with a zero in it is refused before anything asks the network for it.
#[tokio::test]
async fn a_name_that_cannot_be_looked_up_is_no_address_to_listen_on() {
    let (sender, _said) = mpsc::unbounded_channel();
    let host = SlowTool {
        said: sender,
        go_on: Arc::new(Notify::new()),
    };
    let network = NetworkConfig {
        bind_address: "no\0name".to_owned(),
        callback_host: None,
    };
    let started = McpServer::start(Arc::new(host), &network).await;
    assert!(
        matches!(&started, Err(StartError::Listen { address, .. }) if address == "no\0name"),
        "{started:?}"
    );
}

#[tokio::test]
async fn a_wrapped_tool_gets_what_the_wrapper_passes_on() {
    let session = Session::start("127.0.0.1").await;
    let mut connection = session.send(&call("greet")).await;
    let answer = answer(&mut connection).await.unwrap();
    assert_eq!(
        answer["result"]["content"][0]["text"],
        "Hello \"session-1\""
    );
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
    assert!(TcpStream::connect(session.host()).await.is_err());
}

/// An agent that goes on while the app is replaced keeps the address and the token it was started with.
#[tokio::test]
async fn a_server_that_starts_again_answers_a_client_of_the_earlier_one() {
    let mut session = Session::start("127.0.0.1").await;
    let head = format!(
        "Host: {}\r\nAccept: application/json, text/event-stream",
        session.host()
    );
    let request = session.request(head.as_bytes(), &call("greet"));
    let mut connection = session.send_bytes(&request).await;
    let before = answer(&mut connection).await.unwrap();
    let (base_url, token) = (
        session.server.base_url().to_owned(),
        session.server.token().to_owned(),
    );
    let earlier = EarlierServer::read(&base_url, &token).unwrap();
    assert!(!format!("{earlier:?}").contains(&token));

    // The connection of the earlier server is still open when that one goes.
    session.server.close();
    let ended = timeout(Duration::from_secs(20), answer(&mut connection)).await;
    assert_eq!(ended.unwrap(), None);
    let (sender, _said) = mpsc::unbounded_channel();
    let host = Arc::new(SlowTool {
        said: sender,
        go_on: Arc::new(Notify::new()),
    });
    let started = timeout(Duration::from_secs(20), async {
        loop {
            // The earlier one lets go of its port a moment after it was closed.
            let network = NetworkConfig::default();
            let again = McpServer::start_again(host.clone(), &network, earlier.clone());
            if let Ok(server) = again.await {
                return server;
            }
            tokio::task::yield_now().await;
        }
    });
    session.server = started.await.unwrap();

    assert_eq!(session.server.base_url(), base_url);
    assert_eq!(session.server.token(), token);
    let mut connection = session.send_bytes(&request).await;
    let after = timeout(Duration::from_secs(20), answer(&mut connection)).await;
    assert_eq!(after.unwrap(), Some(before));
}

/// Then the agents that know it cannot be taken over, and the app has to hear of that.
#[tokio::test]
async fn a_server_does_not_start_again_on_a_port_that_is_taken() {
    let session = Session::start("127.0.0.1").await;
    let earlier = EarlierServer::read(session.server.base_url(), session.server.token()).unwrap();
    let (sender, _said) = mpsc::unbounded_channel();
    let host = SlowTool {
        said: sender,
        go_on: Arc::new(Notify::new()),
    };
    let again = McpServer::start_again(Arc::new(host), &NetworkConfig::default(), earlier).await;
    assert!(matches!(again, Err(StartError::Listen { .. })), "{again:?}");
    session.is_served().await;
}

#[test]
fn an_earlier_server_has_a_port_and_a_token() {
    assert!(EarlierServer::read("http://127.0.0.1:4000/mcp", "token").is_some());
    for (base_url, token) in [
        ("http://127.0.0.1:4000/mcp", ""),
        ("http://127.0.0.1:0/mcp", "token"),
        ("http://127.0.0.1/mcp", "token"),
        ("http://192.0.2.1:4000/mcp", "token"),
        ("", "token"),
    ] {
        assert_eq!(EarlierServer::read(base_url, token), None, "{base_url:?}");
    }
}

/// An agent on this computer dials 127.0.0.1, also when the server listens on every IPv6 address.
#[tokio::test]
#[ignore = "needs the VM: Windows opens a firewall prompt for a program that listens on every address"]
async fn listening_on_every_address_includes_loopback() {
    for bind_address in ["::", "0.0.0.0", ""] {
        let session = Session::start(bind_address).await;
        let mut connection = session.send(&call("greet")).await;
        assert!(answer(&mut connection).await.is_some(), "{bind_address:?}");
    }
}
