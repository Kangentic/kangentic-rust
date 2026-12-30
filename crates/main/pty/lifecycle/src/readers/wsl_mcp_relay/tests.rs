use std::cell::RefCell;

use futures_util::FutureExt;
use kangentic_port_fixtures::load;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::testing::log::StoryLog;
use crate::testing::reports::session_manager_reporter;

#[derive(Deserialize)]
struct Failure {
    name: Option<String>,
    message: String,
    cause: Option<Box<Failure>>,
}

impl From<Failure> for Caught {
    fn from(failure: Failure) -> Self {
        let error = CaughtError {
            name: failure.name,
            message: failure.message,
            ..CaughtError::default()
        };
        let facts = Facts {
            error,
            ..Facts::default()
        };
        Self::new(facts, failure.cause.map(|cause| (*cause).into()))
    }
}

/// What the server does. A thrown text is an error without a name.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Outcome {
    status: u16,
    content_type: String,
    body: String,
    throws: Option<Value>,
    body_throws: Option<Failure>,
}

impl Default for Outcome {
    fn default() -> Self {
        Self {
            status: 0,
            // What `Response` gives a text without a type.
            content_type: "text/plain;charset=UTF-8".to_owned(),
            body: String::new(),
            throws: None,
            body_throws: None,
        }
    }
}

struct FakeHttp {
    outcome: RefCell<Option<Outcome>>,
    posts: RefCell<Vec<Value>>,
    timeout: Duration,
}

impl RelayHttp for FakeHttp {
    fn post(&self, post: RelayPost) -> LocalBoxFuture<'static, Result<RelayAnswer, Caught>> {
        assert_eq!(post.timeout, self.timeout);
        self.posts
            .borrow_mut()
            .push(json!([post.url, post.token, post.body]));
        let outcome = self.outcome.borrow_mut().take().unwrap();
        let answer = match outcome.throws {
            Some(Value::String(message)) => Err(Failure {
                name: None,
                message,
                cause: None,
            }
            .into()),
            Some(failure) => Err(serde_json::from_value::<Failure>(failure).unwrap().into()),
            None => Ok(RelayAnswer {
                status: outcome.status,
                content_type: outcome.content_type,
                body: outcome.body_throws.map_or_else(
                    || Ok(outcome.body.into_bytes()),
                    |failure| Err(failure.into()),
                ),
            }),
        };
        Box::pin(std::future::ready(answer))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Server {
    base_url: String,
    token: String,
}

#[test]
fn a_message_is_relayed_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "mcp-relay") {
        let log = StoryLog::default();
        let timeout = case
            .argument::<Option<u64>>(4)
            .map_or(MCP_RELAY_TIMEOUT, Duration::from_millis);
        let http = Rc::new(FakeHttp {
            outcome: RefCell::new(Some(case.argument(3))),
            posts: RefCell::default(),
            timeout,
        });
        let server = case
            .argument::<Option<Server>>(2)
            .map(|server| McpRelayServer {
                base_url: server.base_url,
                token: server.token,
            });
        let relay = McpRelay {
            http: http.clone(),
            server: Rc::new(move || server.clone()),
            reporter: session_manager_reporter(&log),
            timeout,
        };
        let answer = relay
            .relay(&case.argument::<String>(0), case.argument(1))
            .now_or_never()
            .unwrap();
        case.assert_returns(&json!({
            "answer": answer,
            "posts": *http.posts.borrow(),
            "reports": log.take(),
        }));
    }
}

/// The original passes the escape on as it came. Rust text cannot hold half an emoji.
#[test]
fn half_an_emoji_becomes_the_replacement_character() {
    let answer = answer_lines(r#"{"jsonrpc":"2.0","result":"\ud83d"}"#, "");
    assert_eq!(answer, "{\"jsonrpc\":\"2.0\",\"result\":\"\u{fffd}\"}\n");
}

#[test]
fn an_answer_that_is_too_large_ends_as_in_the_original() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "mcp-oversize") {
        case.assert_returns(&oversize_answer(
            &case.argument::<String>(0),
            case.argument(1),
            case.argument(2),
        ));
    }
}

/// Answers one connection with `answer`, and gives the request it got.
async fn serve(listener: TcpListener, answer: &str) -> String {
    let (mut connection, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    while !request.ends_with(b"the message") {
        let mut chunk = [0; 1024];
        let length = connection.read(&mut chunk).await.unwrap();
        assert_ne!(length, 0, "the request ended early");
        request.extend_from_slice(&chunk[..length]);
    }
    connection.write_all(answer.as_bytes()).await.unwrap();
    String::from_utf8(request).unwrap()
}

fn post_to(listener: &TcpListener, timeout: Duration) -> RelayPost {
    RelayPost {
        url: format!(
            "http://{}/mcp/project?caller=a",
            listener.local_addr().unwrap()
        ),
        token: "secret".to_owned(),
        body: "the message".to_owned(),
        timeout,
    }
}

const LONG: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_real_post_has_the_headers_of_the_original() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let post = post_to(&listener, LONG);
    let http = SystemRelayHttp::new().unwrap();
    let response = "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n{}";
    let (answer, request) = tokio::join!(http.post(post), serve(listener, response));
    let answer = answer.unwrap();
    assert_eq!(
        (answer.status, answer.content_type.as_str()),
        (401, "application/json")
    );
    assert_eq!(answer.body.unwrap(), b"{}");
    assert!(request.starts_with("POST /mcp/project?caller=a HTTP/1.1\r\n"));
    let headers = request.to_lowercase();
    for header in [
        "content-type: application/json",
        "accept: application/json, text/event-stream",
        "x-kangentic-token: secret",
        "user-agent: node",
    ] {
        assert_eq!(
            headers.matches(&format!("\r\n{header}\r\n")).count(),
            1,
            "{header}"
        );
    }
}

/// Node's text for such a URL, which it never sends.
#[tokio::test]
async fn a_url_with_credentials_is_refused_as_by_node() {
    let http = SystemRelayHttp::new().unwrap();
    for credentials in ["name:word", "name", ":word"] {
        let url = format!("http://{credentials}@127.0.0.1:9/mcp/project");
        let post = RelayPost {
            url: url.clone(),
            token: String::new(),
            body: String::new(),
            timeout: LONG,
        };
        let refused = http.post(post).await.err().unwrap();
        assert_eq!(refused.error().name.as_deref(), Some("TypeError"));
        let expected =
            format!("Request cannot be constructed from a URL that includes credentials: {url}");
        assert_eq!(describe_failure(&refused), expected);
    }
}

#[tokio::test]
async fn a_real_failure_reads_as_the_one_of_node() {
    let http = SystemRelayHttp::new().unwrap();

    // The answer ends in the middle.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let post = post_to(&listener, LONG);
    let response = "HTTP/1.1 200 OK\r\nContent-Length: 50\r\n\r\n{}";
    let (answer, _) = tokio::join!(http.post(post), serve(listener, response));
    let cut_off = answer.unwrap().body.unwrap_err();
    assert_eq!(describe_failure(&cut_off), "terminated: other side closed");

    // It never comes.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let slow = http
        .post(post_to(&listener, Duration::from_millis(50)))
        .await;
    assert!(is_timeout(&slow.err().unwrap()));

    // Nobody listens.
    let post = post_to(&listener, LONG);
    let address = listener.local_addr().unwrap();
    drop(listener);
    let refused = http.post(post).await.err().unwrap();
    let expected = format!("fetch failed: connect ECONNREFUSED {address}");
    assert_eq!(describe_failure(&refused), expected);
}

#[test]
fn a_broken_connection_has_the_code_of_node() {
    for (kind, code) in [
        (io::ErrorKind::ConnectionRefused, Some("ECONNREFUSED")),
        (io::ErrorKind::ConnectionReset, Some("ECONNRESET")),
        (io::ErrorKind::ConnectionAborted, Some("ECONNABORTED")),
        (io::ErrorKind::TimedOut, Some("ETIMEDOUT")),
        (io::ErrorKind::UnexpectedEof, None),
    ] {
        assert_eq!(node_code(kind), code, "{kind:?}");
    }
}

#[tokio::test]
async fn a_connection_that_is_reset_reads_as_the_one_of_node() {
    let http = SystemRelayHttp::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let post = post_to(&listener, LONG);
    // The request is read, and the connection is dropped with a reset and no answer.
    let reset = async {
        let (mut connection, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"the message") {
            let mut chunk = [0; 1024];
            let length = connection.read(&mut chunk).await.unwrap();
            assert_ne!(length, 0, "the request ended early");
            request.extend_from_slice(&chunk[..length]);
        }
        connection.set_zero_linger().unwrap();
    };
    let (answer, ()) = tokio::join!(http.post(post), reset);
    let failure = answer.err().unwrap();
    assert_eq!(describe_failure(&failure), "fetch failed: read ECONNRESET");
}
