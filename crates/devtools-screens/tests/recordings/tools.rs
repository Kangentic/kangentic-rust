//! The preview tools as an agent calls them: over HTTP to the MCP server, and from there over HTTP to a
//! preview that is made up here.

use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_analytics_push::analytics::caught::Caught;
use kangentic_analytics_push::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_browser_driver::DiskShotFiles;
use kangentic_devtools::preview::instances::{LocalPreviewServers, Previews, ProjectWorktrees};
use kangentic_devtools::preview::lockfile::Lockfiles;
use kangentic_devtools_screens::mcp::bridge::{
    Asked, BridgeServers, LocalBridgeServers, Method, NoReply, Reply,
};
use kangentic_devtools_screens::mcp::{PreviewToolParts, register_devtools_mcp_tools};
use kangentic_mcp_server::{Caller, McpServer, NetworkConfig, ToolHost, Tools};
use kangentic_remote_hosts::host_transfer::ProjectHosts;
use kangentic_tool_server::browser_capture_file::{CaptureCaller, CaptureParts, Captures};
use kangentic_tool_server::reports::ToolCaller;
use kangentic_tool_server::{ToolReports, Toolbox};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// The process of every preview here.
const ALIVE: u32 = 4711;

struct OnlyOneLives;

impl Processes for OnlyOneLives {
    fn spawn(&self, command: &str, _: &[String], _: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, target: SignalTarget, signal: Option<Signal>) -> Result<(), SignalError> {
        assert_eq!(signal, None);
        match target {
            SignalTarget::Process(ALIVE) => Ok(()),
            _ => Err(SignalError::NoSuchProcess),
        }
    }
}

struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _: &Caught, _: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

struct Host(PreviewToolParts);

impl ToolHost for Host {
    fn tools(&self, _: &Caller) -> Option<Tools> {
        let sink: Arc<dyn ErrorReports> = Arc::new(NoReports);
        let mut toolbox = Toolbox::new("", Arc::new(ToolReports::new(&sink)), ToolCaller::Task);
        register_devtools_mcp_tools(&mut toolbox, self.0.clone());
        Some(toolbox.finish().unwrap())
    }
}

type Requests = Arc<Mutex<Vec<String>>>;

/// Reads one request and answers it with whatever `answer` says to its first line.
async fn serve(listener: TcpListener, requests: Requests, answer: fn(&str) -> String) {
    loop {
        let (mut connection, _) = listener.accept().await.unwrap();
        let requests = Arc::clone(&requests);
        tokio::spawn(async move {
            let mut read = Vec::new();
            let mut part = [0; 4096];
            let request = loop {
                let length = connection.read(&mut part).await.unwrap_or_default();
                if length == 0 {
                    return;
                }
                read.extend_from_slice(&part[..length]);
                let text = String::from_utf8_lossy(&read).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let expected = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    (name.eq_ignore_ascii_case("content-length")).then(|| value.parse::<usize>().unwrap())
                });
                if body.len() >= expected.unwrap_or(0) {
                    break format!(
                        "{} {body}",
                        head.lines().next().unwrap().trim_end_matches(" HTTP/1.1")
                    );
                }
            };
            let reply = answer(&request);
            if !request.starts_with("GET /info") {
                requests.lock().unwrap().push(request.trim_end().to_owned());
            }
            if !reply.is_empty() {
                connection.write_all(reply.as_bytes()).await.unwrap();
            }
            if reply.is_empty() {
                // Silence, until the caller gives up.
                tokio::time::sleep(Duration::from_secs(60)).await;
            }
        });
    }
}

fn http(status: &str, body: &str) -> String {
    let length = body.len();
    format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}")
}

/// A folder of a project, the preview in it, and an agent with the tools.
struct Desk {
    folder: TempDir,
    server: McpServer,
    requests: Requests,
    port: u16,
}

impl Desk {
    async fn new(answer: fn(&str) -> String) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Requests::default();
        tokio::spawn(serve(listener, Arc::clone(&requests), answer));
        let project_path = folder.path().to_string_lossy().into_owned();
        let captured_in = project_path.clone();
        let captures = Captures::new(CaptureParts {
            caller: Arc::new(move || {
                Ok(CaptureCaller {
                    project_id: "project-1".to_owned(),
                    project_path: Some(captured_in.clone()),
                    ..CaptureCaller::default()
                })
            }),
            shots: Arc::new(DiskShotFiles),
            files: Arc::new(SystemFiles),
            clock: Arc::new(SystemClock),
            hosts: ProjectHosts {
                platform: Platform::current(),
                remote_of_project: Arc::new(|_| Ok(None)),
                access: Arc::new(|_| None),
            },
            temp_folder: project_path.clone(),
        });
        let parts = PreviewToolParts {
            previews: Previews {
                lockfiles: Lockfiles {
                    files: Arc::new(SystemFiles),
                    shots: Arc::new(DiskShotFiles),
                    processes: Arc::new(OnlyOneLives),
                    clock: Arc::new(SystemClock),
                    platform: Platform::current(),
                },
                servers: Arc::new(LocalPreviewServers::new().unwrap()),
            },
            servers: Arc::new(LocalBridgeServers::new().unwrap()),
            worktrees: Arc::new(|| {
                let projects = vec![ProjectWorktrees {
                    project_id: "project-1".to_owned(),
                    project_name: "Kangentic".to_owned(),
                    worktrees: Vec::new(),
                }];
                async { Ok(projects) }.boxed()
            }),
            project_path,
            captures,
        };
        let server = McpServer::start(Arc::new(Host(parts)), &NetworkConfig::default()).await;
        Self {
            server: server.unwrap(),
            folder,
            requests,
            port,
        }
    }

    fn path(&self, name: &str) -> String {
        self.folder.path().join(name).to_string_lossy().into_owned()
    }

    /// Writes the lockfile of a preview in the folder `name` of the project, or in the project itself.
    fn lock(&self, name: &str, pid: u32, port: u16) {
        let root = self.folder.path().join(name);
        fs::create_dir_all(root.join(".kangentic")).unwrap();
        let lockfile = json!({
            "pid": pid,
            "port": port,
            "worktreePath": root,
            "projectRoot": root,
            "projectId": "project-1",
            "startedAt": "2026-01-01T00:00:00.000Z",
            "kangenticVersion": "0.74.0",
        });
        fs::write(root.join(".kangentic/preview.lock"), lockfile.to_string()).unwrap();
    }

    async fn ask(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
        let host = self.server.base_url().strip_prefix("http://").unwrap();
        let host = host.split_once('/').map_or(host, |(host, _)| host);
        let head = format!(
            "POST /mcp/project HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.server.token(),
            body.len()
        );
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection.write_all((head + &body).as_bytes()).await.unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        let mut answer: Value = serde_json::from_str(body).unwrap();
        assert_eq!(answer.get("error"), None, "{method}");
        answer["result"].take()
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        let name = format!("kangentic_devtools_{tool}");
        self.ask("tools/call", json!({ "name": name, "arguments": arguments }))
            .await
    }

    /// Why a call failed.
    async fn failure(&self, tool: &str, arguments: Value) -> (String, String) {
        let answer = self.call(tool, arguments).await;
        assert_eq!(answer["isError"], true, "{answer}");
        let error = &answer["structuredContent"]["error"];
        let word = |name: &str| error[name].as_str().unwrap().to_owned();
        (word("kind"), word("detail"))
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut self.requests.lock().unwrap())
    }
}

fn answer(request: &str) -> String {
    let route = request.split([' ', '?']).nth(1).unwrap();
    match route {
        "/info" => http("200 OK", "{}"),
        "/screenshot" => {
            let shot =
                json!({ "mode": "inline", "format": "jpeg", "base64": "cGljdHVyZQ==", "byteLength": 7 });
            http("200 OK", &shot.to_string())
        }
        "/eval" => http(
            "403 Forbidden",
            r#"{"error":{"kind":"eval-disabled","detail":"Off."}}"#,
        ),
        "/wait" => String::new(),
        "/console" => "HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n{".to_owned(),
        _ => http("200 OK", r#"{"answer":1}"#),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn an_agent_reads_the_tools_of_the_original() {
    let desk = Desk::new(answer).await;
    let listed = desk.ask("tools/list", json!({})).await["tools"].take();
    let listed = listed.as_array().unwrap();
    let recorded = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/preview-tools-list.json");
    let recorded: Value = serde_json::from_str(&fs::read_to_string(recorded).unwrap()).unwrap();
    for case in recorded["cases"].as_array().unwrap() {
        let mut original = case["output"].as_array().unwrap().clone();
        // What Dioxus tells nobody: which component drew an element.
        original.retain(|tool| tool["name"] != "kangentic_devtools_react_query");
        for (tool, original) in listed.iter().zip(&mut original) {
            let name = original["name"].as_str().unwrap().to_owned();
            if name == "kangentic_devtools_react_tree" {
                let fields = original["inputSchema"]["properties"].as_object_mut().unwrap();
                fields.shift_remove("rootSelector").unwrap();
            }
            if name.contains("_react_") {
                assert!(!tool["description"].as_str().unwrap().contains("React"), "{name}");
                original["description"] = tool["description"].clone();
            }
            // As text, so the order of the arguments counts too.
            assert_eq!(tool.to_string(), original.to_string(), "{name}");
        }
        assert_eq!(listed.len(), original.len());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_reaches_the_only_preview_of_the_project() {
    let desk = Desk::new(answer).await;
    desk.lock("", ALIVE, desk.port);
    let answered = desk
        .call(
            "store_state",
            json!({ "store": "board", "path": "tasks[0].title" }),
        )
        .await;
    assert_eq!(answered["content"][0]["text"], "{\n  \"answer\": 1\n}");
    assert_eq!(answered["structuredContent"]["answer"], 1);
    let timing = &answered["structuredContent"]["_timing"];
    let time = |name: &str| timing[name].as_f64().unwrap();
    assert!(time("bridgeRoundTripMs") > 0.0, "{timing}");
    assert!(
        time("totalMs") >= time("resolveMs") + time("bridgeRoundTripMs"),
        "{timing}"
    );
    desk.call("click", json!({ "selector": "#é" })).await;
    let asked = desk.asked();
    assert_eq!(
        asked,
        [
            "GET /store-state?store=board&path=tasks%5B0%5D.title",
            "POST /click {\"selector\":\"#é\"}"
        ]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_says_why_it_has_no_preview() {
    let desk = Desk::new(answer).await;
    let project = desk.path("");
    let project = project.trim_end_matches(['\\', '/']);
    let (kind, detail) = desk.failure("renderer_state", json!({})).await;
    assert_eq!(kind, "no-instance");
    assert!(
        detail.starts_with(&format!("No responding preview instance in {project}. Make sure")),
        "{detail}"
    );

    let other = desk.path("other");
    let named = json!({ "instanceId": other });
    assert_eq!(
        desk.failure("renderer_state", named.clone()).await,
        (
            "no-lockfile".to_owned(),
            format!("No preview lockfile found at {other}/.kangentic/preview.lock.")
        )
    );
    desk.lock("other", 99, desk.port);
    assert_eq!(
        desk.failure("renderer_state", named.clone()).await,
        (
            "stale-lockfile".to_owned(),
            format!("Lockfile at {other} references PID 99 which is no longer running.")
        )
    );
    desk.lock("other", ALIVE, desk.port);
    assert_eq!(
        desk.call("renderer_state", named).await["structuredContent"]["answer"],
        1
    );

    desk.lock("", ALIVE, desk.port);
    desk.lock(".kangentic/worktrees/7", ALIVE, desk.port);
    let (kind, detail) = desk.failure("renderer_state", json!({})).await;
    assert_eq!(kind, "multiple-instances");
    assert!(
        detail.starts_with("2 responding instances found. Pass instanceId (worktreePath)"),
        "{detail}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_says_why_the_preview_gave_no_answer() {
    let desk = Desk::new(answer).await;
    desk.lock("", ALIVE, desk.port);
    let off = ("eval-disabled".to_owned(), "Off.".to_owned());
    assert_eq!(desk.failure("eval", json!({ "expression": "1" })).await, off);
    // A second more than the server was given.
    let silent = ("timeout".to_owned(), "No response within 1001ms.".to_owned());
    assert_eq!(
        desk.failure("wait", json!({ "selector": "a", "timeoutMs": 1 }))
            .await,
        silent
    );
    let broken = ("response-error".to_owned(), "aborted".to_owned());
    assert_eq!(desk.failure("console", json!({})).await, broken);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_is_gone_is_told_in_the_words_of_node() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    drop(listener);
    let asked = Asked {
        port: port.to_string(),
        method: Method::Get,
        path: "/info".to_owned(),
        body: None,
        timeout: Duration::from_secs(10),
    };
    let reply: Result<Reply, NoReply> = LocalBridgeServers::new().unwrap().ask(asked).await;
    assert_eq!(
        reply,
        Err(NoReply::Request(format!("connect ECONNREFUSED 127.0.0.1:{port}")))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screenshot_is_also_in_a_file_the_caller_may_open() {
    let desk = Desk::new(answer).await;
    desk.lock("", ALIVE, desk.port);
    let answered = desk
        .call("screenshot", json!({ "fullPage": true, "maxKb": 64 }))
        .await;
    assert_eq!(desk.asked(), ["GET /screenshot?fullPage=true&maxKb=64"]);
    assert_eq!(answered["content"][0]["data"], "cGljdHVyZQ==");
    let facts = &answered["structuredContent"];
    assert_eq!(facts["location"], "local");
    let file = facts["filePath"].as_str().unwrap();
    assert!(file.starts_with(&desk.path(".kangentic")), "{file}");
    assert_eq!(fs::read(file).unwrap(), b"picture");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_previews_of_every_project() {
    let desk = Desk::new(answer).await;
    let answered = desk.call("list_instances", json!({})).await;
    assert_eq!(answered, json!({ "content": [{ "type": "text", "text": "[]" }] }));
}
