//! The built hook program, started as a CLI starts it: arguments, stdin, stdout and an exit code. The relay talks
//! to a listener on this computer that stands in for Kangentic's server, with the cases of
//! `tests/unit/mcp-relay-bridge.test.ts`.

#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, ChildStdin, Command, Output, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

const TOKEN: &str = "relay-test-token-5c1e";
const PATIENCE: Duration = Duration::from_secs(20);

fn hook(script: &str) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_agent-hook"));
    command
        .arg(script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("KANGENTIC_MCP_URL")
        .env("KANGENTIC_MCP_TOKEN", TOKEN);
    command
}

fn run(script: &str, arguments: &[&str], input: &str) -> Output {
    let mut child = hook(script)
        .args(arguments)
        .spawn()
        .expect("the hook starts");
    // A hook that has read enough may close its stdin first.
    let _ = child
        .stdin
        .take()
        .expect("a stdin")
        .write_all(input.as_bytes());
    child.wait_with_output().expect("the hook ends")
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn an_event_lands_in_its_file_and_its_reply_on_stdout() {
    let folder = tempfile::tempdir().expect("a folder");
    let events = folder.path().join("events.jsonl");
    let reply = "replyJson:eyJyZXBseSI6eyJkZWNpc2lvbiI6ImFsbG93In19";
    let output = run(
        "event-bridge",
        &[&events.to_string_lossy(), "tool_end", reply],
        "{}",
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, br#"{"decision":"allow"}"#);
    let line: Value =
        serde_json::from_slice(&std::fs::read(&events).expect("the events")).expect("one line");
    assert_eq!(line["type"], "tool_end");
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn a_variable_names_an_events_file_with_any_letters() {
    let folder = tempfile::tempdir().expect("a folder");
    let events = folder.path().join("my \u{e9}v\u{e9}nts \u{6f22}.jsonl");
    let mut child = hook("event-bridge")
        .args(["env:TEST_EVENTS_FILE", "tool_end"])
        .env("TEST_EVENTS_FILE", &events)
        .spawn()
        .expect("the hook starts");
    let _ = child.stdin.take().expect("a stdin").write_all(b"{}");
    let output = child.wait_with_output().expect("the hook ends");
    assert_eq!(output.status.code(), Some(0));
    let line: Value =
        serde_json::from_slice(&std::fs::read(&events).expect("the events")).expect("one line");
    assert_eq!(line["type"], "tool_end");
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn events_of_the_same_moment_are_each_a_whole_line() {
    let folder = tempfile::tempdir().expect("a folder");
    let events = folder.path().join("events.jsonl");
    let path = events.to_string_lossy();
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                let output = run("event-bridge", &[&path, "tool_end"], "{}");
                assert_eq!(output.status.code(), Some(0));
            });
        }
    });
    let text = std::fs::read_to_string(&events).expect("the events");
    let kinds: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).expect("one event")["type"].clone())
        .collect();
    assert_eq!(kinds, vec![json!("tool_end"); 8]);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn a_status_lands_whole_and_prints_nothing() {
    let folder = tempfile::tempdir().expect("a folder");
    let status = folder.path().join("status.json");
    let output = run(
        "status-bridge",
        &[&status.to_string_lossy()],
        "{\"model\":\"\u{e9}\"}",
    );
    assert_eq!((output.status.code(), output.stdout.len()), (Some(0), 0));
    assert_eq!(
        std::fs::read(&status).expect("the status"),
        "{\"model\":\"\u{e9}\"}".as_bytes()
    );
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn a_design_edit_that_cannot_be_checked_is_refused() {
    let output = run("design-edit-bridge", &[], "{}");
    assert_eq!((output.status.code(), output.stderr.len()), (Some(0), 0));
    let refusal = r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"Kangentic could not check this edit, so it was refused. You only draw: write in your drawing folder."}}"#;
    assert_eq!(String::from_utf8_lossy(&output.stdout), refusal);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn an_unknown_hook_says_so() {
    let output = run("no-such-bridge", &[], "");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        output.stderr,
        b"agent-hook: unknown hook \"no-such-bridge\"\n"
    );
}

#[derive(Clone)]
struct Received {
    path: String,
    token: Option<String>,
    body: String,
}

struct Server {
    origin: String,
    received: Arc<Mutex<Vec<Received>>>,
}

fn read_request(stream: &TcpStream) -> Option<Received> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).ok()?;
    let path = line.split(' ').nth(1)?.to_owned();
    let (mut length, mut token) = (0, None);
    loop {
        let mut header = String::new();
        reader.read_line(&mut header).ok()?;
        let Some((name, value)) = header.trim_end().split_once(':') else {
            break;
        };
        match name.to_ascii_lowercase().as_str() {
            "content-length" => length = value.trim().parse().ok()?,
            "x-kangentic-token" => token = Some(value.trim().to_owned()),
            _ => {}
        }
    }
    let mut body = vec![0; length];
    reader.read_exact(&mut body).ok()?;
    let body = String::from_utf8(body).ok()?;
    Some(Received { path, token, body })
}

fn respond(mut stream: &TcpStream, status: u16, body: &str) {
    let answer = format!(
        "HTTP/1.1 {status} X\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(answer.as_bytes());
}

/// A server on this computer that gives each request, each on a thread of its own, to `answer`.
fn start_server(answer: impl Fn(&Received, &TcpStream) + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("a port");
    let origin = format!("http://{}", listener.local_addr().expect("an address"));
    let received = Arc::new(Mutex::new(Vec::new()));
    let (kept, answer) = (Arc::clone(&received), Arc::new(answer));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (kept, answer) = (Arc::clone(&kept), Arc::clone(&answer));
            std::thread::spawn(move || {
                if let Some(request) = read_request(&stream) {
                    // First, because a test reads the list as soon as it has the answer.
                    kept.lock().expect("the list").push(request.clone());
                    answer(&request, &stream);
                }
            });
        }
    });
    Server { origin, received }
}

fn id_of(received: &Received) -> Value {
    let message: Value = serde_json::from_str(&received.body).expect("a message");
    message["id"].clone()
}

/// Answers a call with the path it came to.
fn echo(received: &Received, stream: &TcpStream) {
    let answer =
        json!({ "jsonrpc": "2.0", "id": id_of(received), "result": { "url": received.path } });
    respond(stream, 200, &answer.to_string());
}

struct Relay {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
}

impl Relay {
    fn start(url: Option<&str>) -> Self {
        let mut command = hook("mcp-relay-bridge");
        if let Some(url) = url {
            command.env("KANGENTIC_MCP_URL", url);
        }
        let mut child = command.spawn().expect("the relay starts");
        let output = child.stdout.take().expect("a stdout");
        let (sender, lines): (Sender<String>, _) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let _ = sender.send(line);
            }
        });
        let input = child.stdin.take();
        Self {
            child,
            input,
            lines,
        }
    }

    fn send_text(&mut self, text: &str) {
        let input = self.input.as_mut().expect("an open stdin");
        input.write_all(text.as_bytes()).expect("the relay reads");
        input.flush().expect("the relay reads");
    }

    fn send(&mut self, message: &Value) {
        self.send_text(&format!("{message}\n"));
    }

    fn line(&self) -> String {
        self.lines
            .recv_timeout(PATIENCE)
            .expect("an answer in time")
    }

    fn answer(&self) -> Value {
        serde_json::from_str(&self.line()).expect("a line of JSON")
    }

    /// Closes stdin and gives the exit code and what was still printed.
    fn end(mut self) -> (Option<i32>, Vec<String>) {
        drop(self.input.take());
        let mut rest = Vec::new();
        loop {
            match self.lines.recv_timeout(PATIENCE) {
                Ok(line) => rest.push(line),
                Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => panic!("the relay outlived its stdin"),
            }
        }
        (self.child.wait().expect("an exit code").code(), rest)
    }
}

fn call(id: impl Into<Value>, method: &str) -> Value {
    json!({ "jsonrpc": "2.0", "id": id.into(), "method": method })
}

fn error_message(answer: &Value, id: impl Into<Value>) -> String {
    assert_eq!(answer["id"], id.into(), "{answer}");
    assert_eq!(answer["error"]["code"], -32603, "{answer}");
    answer["error"]["message"]
        .as_str()
        .expect("a message")
        .to_owned()
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_posts_a_line_as_it_came_with_the_token_in_a_header() {
    let server = start_server(echo);
    let mut relay = Relay::start(Some(&format!("{}/mcp/project/session", server.origin)));
    let line = r#"{"method":"tools/call","params":{"text":"cost $HOME \\\\ café \"quoted\""},"jsonrpc":"2.0","id":1}"#;
    relay.send_text(&format!("{line}\n"));
    assert_eq!(
        relay.line(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"url":"/mcp/project/session"}}"#
    );
    let (code, rest) = relay.end();
    assert_eq!((code, rest.len()), (Some(0), 0));
    let received = server.received.lock().expect("the list");
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].token.as_deref(), Some(TOKEN));
    assert_eq!(received[0].body, line);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_reads_a_line_in_pieces_and_prints_nothing_for_a_notification() {
    let server = start_server(|received, stream| {
        if id_of(received).is_null() {
            respond(stream, 202, "");
        } else {
            echo(received, stream);
        }
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    relay.send_text("{\"jsonrpc\":\"2.0\",\"id\":");
    std::thread::sleep(Duration::from_millis(50));
    relay.send_text("2,\"method\":\"ping\"}\r\n\r\n");
    assert_eq!(relay.answer()["id"], 2);
    assert_eq!(relay.end(), (Some(0), Vec::new()));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_answers_a_fast_call_while_a_slow_one_runs() {
    let (finish, wait) = channel::<()>();
    let wait = Mutex::new(wait);
    let server = start_server(move |received, stream| {
        if id_of(received) == 1 {
            let _ = wait.lock().expect("the gate").recv_timeout(PATIENCE);
        }
        echo(received, stream);
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/call"));
    relay.send(&call(2, "tools/list"));
    assert_eq!(relay.answer()["id"], 2);
    finish.send(()).expect("the server waits");
    assert_eq!(relay.answer()["id"], 1);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_answers_a_failed_call_with_an_error_and_goes_on() {
    let statuses = Mutex::new(vec![500, 404, 403, 401]);
    let server =
        start_server(
            move |received, stream| match statuses.lock().expect("the list").pop() {
                Some(status) => respond(stream, status, &format!("refused {TOKEN}")),
                None => echo(received, stream),
            },
        );
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    let mut printed = String::new();
    for (id, text) in [
        (
            1,
            "HTTP 401. Kangentic refused this session's token. Restart this session so it starts with the current one.",
        ),
        (2, "HTTP 403 from Kangentic's MCP server."),
        (
            3,
            "HTTP 404. Kangentic's MCP server is turned off, or this project is not open in it. Turn it on under Settings, MCP Server, then call the tool again.",
        ),
        (
            4,
            "HTTP 500. Kangentic's MCP server failed on this call. Retry once. If it repeats, tell the user.",
        ),
    ] {
        relay.send(&call(id, "tools/list"));
        let answer = relay.answer();
        assert_eq!(error_message(&answer, id), text);
        printed.push_str(&answer.to_string());
    }
    relay.send(&call(5, "tools/list"));
    assert_eq!(relay.answer()["id"], 5);
    for secret in [TOKEN, "127.0.0.1", "/mcp/"] {
        assert!(!printed.contains(secret), "{printed}");
    }
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_answers_a_call_to_a_server_that_is_gone() {
    // Not a port that was just given back: the relay's own end can get that one, and then it talks to itself.
    let mut relay = Relay::start(Some("http://127.0.0.1:1/mcp/project"));
    relay.send(&call("five", "tools/list"));
    let answer = relay.answer();
    assert_eq!(
        error_message(&answer, "five"),
        "Kangentic's MCP server could not be reached (ECONNREFUSED). Retry in a moment. If it keeps failing, the Kangentic app may be restarting."
    );
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_prints_an_error_of_the_server_and_no_answer_of_another_kind() {
    let refused = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32000,"message":"Bad Request"}}"#;
    let server = start_server(move |received, stream| match id_of(received).as_i64() {
        Some(1) => respond(stream, 400, refused),
        _ => respond(stream, 200, r#"{"ok":true}"#),
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project?probe=1", server.origin)));
    relay.send(&call(1, "tools/list"));
    assert_eq!(relay.line(), refused);
    relay.send(&call(2, "tools/list"));
    assert_eq!(
        error_message(&relay.answer(), 2),
        "Kangentic's answer did not arrive whole. The call may have run there, so check what it changed before calling it again."
    );
    assert_eq!(
        server.received.lock().expect("the list")[0].path,
        "/mcp/project?probe=1"
    );
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_leaves_out_a_line_without_its_end() {
    let server = start_server(echo);
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/list"));
    assert_eq!(relay.answer()["id"], 1);
    relay.send_text(&call(2, "tools/list").to_string());
    assert_eq!(relay.end(), (Some(0), Vec::new()));
    assert_eq!(server.received.lock().expect("the list").len(), 1);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_leaves_a_call_unanswered_whose_token_no_header_can_carry() {
    let server = start_server(echo);
    let mut child = hook("mcp-relay-bridge")
        .env(
            "KANGENTIC_MCP_URL",
            format!("{}/mcp/project", server.origin),
        )
        .env("KANGENTIC_MCP_TOKEN", "\u{20ac}")
        .spawn()
        .expect("the relay starts");
    let mut input = child.stdin.take().expect("a stdin");
    writeln!(input, "{}", call(1, "tools/list")).expect("the relay reads");
    std::thread::sleep(Duration::from_millis(300));
    drop(input);
    let output = child.wait_with_output().expect("the relay ends");
    assert_eq!((output.status.code(), output.stdout.len()), (Some(0), 0));
    assert!(server.received.lock().expect("the list").is_empty());
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_sends_the_token_only_to_kangentic() {
    let server = start_server(echo);
    let port = server.origin.rsplit(':').next().expect("a port").to_owned();
    for url in [
        format!("{}/other", server.origin),
        format!("http://localhost:{port}/mcp/project"),
        format!("https://127.0.0.1:{port}/mcp/project"),
        format!("http://127.0.0.1.example.com:{port}/mcp/project"),
        "not a url".to_owned(),
    ] {
        let mut relay = Relay::start(Some(&url));
        relay.send(&call(1, "tools/list"));
        error_message(&relay.answer(), 1);
    }
    assert!(server.received.lock().expect("the list").is_empty());
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_without_an_address_lists_no_tools() {
    let mut relay = Relay::start(None);
    relay.send(&call(0, "server/discover"));
    let mut initialize = call(1, "initialize");
    initialize["params"] = json!({ "protocolVersion": "2025-11-25" });
    relay.send(&initialize);
    relay.send(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    relay.send(&call("two", "tools/list"));
    relay.send(&call(3, "ping"));
    relay.send(&call(4, "initialize"));

    assert_eq!(relay.answer()["error"]["code"], -32601);
    let server_info = json!({ "name": "kangentic", "version": "0.0.0" });
    let connected = |version: &str| json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "serverInfo": server_info });
    assert_eq!(relay.answer()["result"], connected("2025-11-25"));
    assert_eq!(
        relay.answer(),
        json!({ "jsonrpc": "2.0", "id": "two", "result": { "tools": [] } })
    );
    assert_eq!(
        relay.answer(),
        json!({ "jsonrpc": "2.0", "id": 3, "result": {} })
    );
    assert_eq!(relay.answer()["result"], connected("2025-06-18"));
    assert_eq!(relay.end(), (Some(0), Vec::new()));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_reports_an_empty_answer_to_a_call_and_not_to_a_notification() {
    let server = start_server(|received, stream| {
        if id_of(received) == 2 {
            echo(received, stream);
        } else {
            respond(stream, 200, "");
        }
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/call"));
    error_message(&relay.answer(), 1);
    relay.send(&json!({ "jsonrpc": "2.0", "method": "notifications/empty" }));
    relay.send(&call(2, "tools/list"));
    assert_eq!(relay.answer()["id"], 2);
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_prints_a_response_as_one_line_and_answers_a_batch_call_by_call() {
    let server = start_server(|received, stream| {
        if received.body.starts_with('[') {
            respond(stream, 500, "");
        } else {
            respond(
                stream,
                200,
                "{\n  \"jsonrpc\": \"2.0\",\n  \"id\": 1,\n  \"result\": {}\n}\n",
            );
        }
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/list"));
    assert_eq!(relay.line(), r#"{"jsonrpc":"2.0","id":1,"result":{}}"#);
    let notification = json!({ "jsonrpc": "2.0", "method": "notifications/x" });
    relay.send(&json!([call(1, "a"), notification, call("b", "a")]));
    let answers = relay.answer();
    assert_eq!(answers.as_array().map(Vec::len), Some(2), "{answers}");
    assert!(error_message(&answers[0], 1).contains("HTTP 500"));
    assert!(error_message(&answers[1], "b").contains("HTTP 500"));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_says_when_an_answer_did_not_arrive_whole() {
    let server = start_server(|_, mut stream| {
        let _ = stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Length: 500\r\n\r\n{\"jsonrpc\":\"2.0\",\"id\":1,",
        );
        let _ = stream.shutdown(std::net::Shutdown::Both);
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/call"));
    assert!(error_message(&relay.answer(), 1).contains("did not arrive whole"));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_ends_with_its_stdin_while_a_call_runs() {
    let (arrived, seen) = channel::<()>();
    let server = start_server(move |_, _| {
        let _ = arrived.send(());
        std::thread::sleep(PATIENCE * 2);
    });
    let mut relay = Relay::start(Some(&format!("{}/mcp/project", server.origin)));
    relay.send(&call(1, "tools/call"));
    seen.recv_timeout(PATIENCE).expect("the call arrives");
    assert_eq!(relay.end(), (Some(0), Vec::new()));
}

/// `{"field":"a","otherField":"b"}`
const DROP_WHEN_A_AND_B_DIFFER: &str =
    "dropWhenFieldsDiffer:eyJmaWVsZCI6ImEiLCJvdGhlckZpZWxkIjoiYiJ9";

/// A refusal of the tools of another browser, with a settings file that is not there.
const REFUSES_PLAYWRIGHT: &str = "eyJyZXBseSI6eyJzYWlkIjoibm8ifSwidG9vbEZpZWxkIjoidG9vbF9uYW1lIiwidG9vbFByZWZpeCI6Im1jcF9fIiwic2VydmVyU2VwYXJhdG9yIjoiX18iLCJzZXJ2ZXJzIjpbInBsYXl3cmlnaHQiXSwiY29uZmlnUGF0aCI6Im5vLXN1Y2gtZm9sZGVyL2NvbmZpZy5qc29uIiwiZW5hYmxlZERlZmF1bHQiOnRydWV9";

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn an_error_of_an_events_file_with_another_name_lands_in_that_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("seen.log");
    let path = file.to_str().expect("a path");
    let output = run("event-bridge", &[path, "idle", "nonsense"], "{}");
    assert_eq!(output.status.code(), Some(0));
    let text = std::fs::read_to_string(&file).expect("the file");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 2, "{text}");
    assert!(
        lines[0].ends_with(" idle malformed directive: nonsense"),
        "{text}"
    );
    assert!(lines[1].starts_with('{'), "{text}");
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn a_dropped_event_and_a_plan_with_no_spec_leave_no_file() {
    let folder = tempfile::tempdir().expect("a folder");
    let file = folder.path().join("events.jsonl");
    let path = file.to_str().expect("a path");
    let differs = r#"{"a":"x","b":"y"}"#;
    let dropped = run(
        "event-bridge",
        &[path, "idle", DROP_WHEN_A_AND_B_DIFFER],
        differs,
    );
    let unasked = run("plan-approval-bridge", &[path], "{}");
    for output in [dropped, unasked] {
        assert_eq!(output.status.code(), Some(0));
        assert_eq!((output.stdout.len(), output.stderr.len()), (0, 0));
    }
    let left = std::fs::read_dir(folder.path()).expect("the folder");
    assert_eq!(left.count(), 0);
}

/// Runs a hook whose answer nobody reads any more.
fn run_unread(script: &str, arguments: &[&str], input: &str) -> Output {
    let mut child = hook(script)
        .args(arguments)
        .spawn()
        .expect("the hook starts");
    drop(child.stdout.take());
    // A hook that has read enough may close its stdin first.
    let _ = child
        .stdin
        .take()
        .expect("a stdin")
        .write_all(input.as_bytes());
    child.wait_with_output().expect("the hook ends")
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn a_refusal_nobody_reads_still_blocks_a_drawing_and_is_an_error_elsewhere() {
    let drawing = run_unread("design-edit-bridge", &[], "{}");
    assert_eq!(drawing.status.code(), Some(2));
    assert!(!drawing.stderr.is_empty());
    let other = run_unread(
        "browser-policy-bridge",
        &[REFUSES_PLAYWRIGHT],
        r#"{"tool_name":"mcp__playwright__click"}"#,
    );
    assert_eq!(other.status.code(), Some(1));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_ends_when_nobody_reads_its_answers() {
    let mut child = hook("mcp-relay-bridge").spawn().expect("the relay starts");
    drop(child.stdout.take());
    let mut input = child.stdin.take().expect("a stdin");
    let line = format!("{}\n", call(1, "tools/list"));
    input.write_all(line.as_bytes()).expect("the relay reads");
    // Its stdin stays open, so only the answer that nobody takes can end it.
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the relay") {
            break status;
        }
        assert!(started.elapsed() < PATIENCE, "the relay went on");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
}

// runs-here: it starts only this crate's own hook program, which ends with its stdin.
#[test]
fn the_relay_calls_a_connection_that_closes_with_no_answer_a_hang_up() {
    // One server reads the whole call and closes. The other closes with all of it unread, which resets.
    let closes = start_server(|_, _| {});
    let resets = TcpListener::bind("127.0.0.1:0").expect("a port");
    let reset_origin = format!("http://{}", resets.local_addr().expect("an address"));
    std::thread::spawn(move || {
        for stream in resets.incoming().flatten() {
            // It looks until the whole call is here, so the relay is done sending, and takes none of it.
            let mut seen = [0; 4096];
            while let Ok(length @ 1..) = stream.peek(&mut seen) {
                if seen[..length].ends_with(b"}") {
                    break;
                }
                std::thread::yield_now();
            }
        }
    });
    for origin in [closes.origin.clone(), reset_origin] {
        let mut relay = Relay::start(Some(&format!("{origin}/mcp/project")));
        relay.send(&call(1, "tools/list"));
        assert_eq!(
            error_message(&relay.answer(), 1),
            "Kangentic's MCP server could not be reached (ECONNRESET). Retry in a moment. If it keeps failing, the Kangentic app may be restarting."
        );
    }
}
