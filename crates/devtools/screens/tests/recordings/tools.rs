//! The preview tools as an agent calls them: over HTTP to the MCP server, and from there over HTTP to a
//! preview that is made up here.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use kangentic_agent_common::Platform;
use kangentic_agent_common::clock::SystemClock;
use kangentic_agent_common::files::SystemFiles;
use kangentic_agent_common::process::{
    Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions,
};
use kangentic_agent_mcp_http::reports::ToolCaller;
use kangentic_agent_mcp_http::tools::browser_capture_file::{
    CaptureCaller, CaptureParts, Captures,
};
use kangentic_agent_mcp_http::{ToolError, ToolReports, Toolbox};
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_browser_cdp::DiskShotFiles;
use kangentic_devtools::preview::instances::{LocalPreviewServers, Previews, ProjectWorktrees};
use kangentic_devtools::preview::lockfile::Lockfiles;
use kangentic_devtools_screens::mcp::bridge::{
    Asked, BridgeServers, LocalBridgeServers, Method, NoReply, Reply,
};
use kangentic_devtools_screens::mcp::{
    FindWorktrees, PreviewToolParts, register_devtools_mcp_tools,
};
use kangentic_mcp_server::{Caller, McpServer, NetworkConfig, ToolHost, Tools};
use kangentic_port_fixtures::load;
use kangentic_remote_hosts::files::host_transfer::ProjectHosts;
use kangentic_run_guard::RunGuard;
use kangentic_shared_types::WorktreeRecord;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::outputs;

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
type Answers = Arc<dyn Fn(&str) -> String + Send + Sync>;

/// Reads one request and answers it with whatever `answer` says to its first line.
async fn serve(listener: TcpListener, requests: Requests, answer: Answers) {
    loop {
        let (mut connection, _) = listener.accept().await.unwrap();
        let (requests, answer) = (Arc::clone(&requests), Arc::clone(&answer));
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
                    (name.eq_ignore_ascii_case("content-length"))
                        .then(|| value.parse::<usize>().unwrap())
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

/// A project of the port, the preview in it, and an agent with the tools.
struct Desk {
    folder: TempDir,
    project: String,
    server: McpServer,
    requests: Requests,
    port: u16,
}

impl Desk {
    async fn new(answer: impl Fn(&str) -> String + Send + Sync + 'static) -> Self {
        Self::with(answer, Arc::new(|| async { Ok(Vec::new()) }.boxed())).await
    }

    async fn with(
        answer: impl Fn(&str) -> String + Send + Sync + 'static,
        worktrees: FindWorktrees,
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let guard = RunGuard::new(folder.path()).unwrap();
        let project = folder.path().join("test-projects").join("app");
        fs::create_dir_all(&project).unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Requests::default();
        tokio::spawn(serve(listener, Arc::clone(&requests), Arc::new(answer)));
        let project = project.to_string_lossy().into_owned();
        let project_path = project.clone();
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
            worktrees,
            guard,
            project_path,
            captures,
        };
        let server = McpServer::start(Arc::new(Host(parts)), &NetworkConfig::default()).await;
        Self {
            server: server.unwrap(),
            folder,
            project,
            requests,
            port,
        }
    }

    /// Writes the lockfile of a preview in the project.
    fn lock(&self) {
        self.lock_at(&self.project, ALIVE);
    }

    /// Writes the lockfile of a preview in this folder.
    fn lock_at(&self, root: &str, pid: u32) {
        let folder = Path::new(root).join(".kangentic");
        fs::create_dir_all(&folder).unwrap();
        let lockfile = json!({
            "pid": pid,
            "port": self.port,
            "worktreePath": root,
            "projectRoot": root,
            "projectId": "project-1",
            "startedAt": "2026-01-01T00:00:00.000Z",
            "kangenticVersion": "0.74.0",
        });
        fs::write(folder.join("preview.lock"), lockfile.to_string()).unwrap();
    }

    async fn ask(&self, method: &str, params: Value) -> Value {
        let body =
            json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params }).to_string();
        let host = self.server.base_url().strip_prefix("http://").unwrap();
        let host = host.split_once('/').map_or(host, |(host, _)| host);
        let head = format!(
            "POST /mcp/project HTTP/1.1\r\nHost: {host}\r\nX-Kangentic-Token: {}\r\nConnection: close\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            self.server.token(),
            body.len()
        );
        let mut connection = TcpStream::connect(host).await.unwrap();
        connection
            .write_all((head + &body).as_bytes())
            .await
            .unwrap();
        let mut answer = String::new();
        connection.read_to_string(&mut answer).await.unwrap();
        let (_, body) = answer.split_once("\r\n\r\n").unwrap();
        let mut answer: Value = serde_json::from_str(body).unwrap();
        assert_eq!(answer.get("error"), None, "{method}");
        answer["result"].take()
    }

    async fn call(&self, tool: &str, arguments: Value) -> Value {
        let name = format!("kangentic_devtools_{tool}");
        self.ask(
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )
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
            let shot = json!({ "mode": "inline", "format": "jpeg", "base64": "cGljdHVyZQ==", "byteLength": 7 });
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
    for case in outputs("preview-tools-list") {
        let mut original = case.as_array().unwrap().clone();
        // What Dioxus tells nobody: which component drew an element.
        original.retain(|tool| tool["name"] != "kangentic_devtools_react_query");
        for (tool, original) in listed.iter().zip(&mut original) {
            let name = original["name"].as_str().unwrap().to_owned();
            if name == "kangentic_devtools_react_tree" {
                let fields = original["inputSchema"]["properties"]
                    .as_object_mut()
                    .unwrap();
                fields.shift_remove("rootSelector").unwrap();
            }
            // These two say what Dioxus tells, not what React does.
            let own = match name.trim_start_matches("kangentic_devtools_") {
                "react_tree" => {
                    "Return a names-only tree of the Dioxus components on the page, from the root of the app. \
                    Siblings can stand in another order than on the page. Useful for spotting \"which component is \
                    mounted where\". Dev-only."
                }
                "react_recent_renders" => {
                    "Return the most recent component renders. Each entry has timestamp, component name, source \
                    file (always null, because Dioxus does not keep it), and render duration. Useful for \"what \
                    re-rendered when I did X?\". Dev-only."
                }
                _ => "",
            };
            if !own.is_empty() {
                original["description"] = own.into();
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
    desk.lock();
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
async fn a_call_finds_a_preview_or_says_why_not_as_the_original_does() {
    let cases = load(env!("CARGO_MANIFEST_DIR"), "preview-of-a-call");
    for (case, expected) in cases.iter().zip(outputs("preview-of-a-call")) {
        let desk = Desk::new(answer).await;
        let here = |recorded: &str| recorded.replace("/work/app", &desk.project);
        let instance = case
            .argument::<Option<String>>(0)
            .map(|instance| here(&instance));
        let found: Value = case.argument(1);
        if let Some(pid) = found["previewLockfile"]["pid"].as_u64() {
            desk.lock_at(instance.as_deref().unwrap(), pid.try_into().unwrap());
        }
        for responding in found["previewsResponding"].as_array().into_iter().flatten() {
            desk.lock_at(&here(responding["projectRoot"].as_str().unwrap()), ALIVE);
        }
        let mut arguments = json!({});
        if let Some(instance) = instance {
            arguments["instanceId"] = instance.into();
        }
        if expected.get("port").is_some() {
            let answered = desk.call("renderer_state", arguments).await;
            assert_eq!(answered["structuredContent"]["answer"], 1, "{found}");
        } else {
            let (kind, detail) = desk.failure("renderer_state", arguments).await;
            assert_eq!(kind, expected["error"]["kind"]);
            assert_eq!(detail, here(expected["error"]["detail"].as_str().unwrap()));
        }
    }
}

/// The original reaches it. It could be the app its owner works in.
#[tokio::test(flavor = "multi_thread")]
async fn a_preview_outside_the_test_projects_is_not_asked() {
    let desk = Desk::new(answer).await;
    let elsewhere = desk
        .folder
        .path()
        .join("elsewhere")
        .to_string_lossy()
        .into_owned();
    desk.lock_at(&elsewhere, ALIVE);
    let named = json!({ "instanceId": elsewhere, "expression": "1" });
    let (kind, detail) = desk.failure("eval", named).await;
    assert_eq!(kind, "instance-refused");
    assert!(detail.contains("is not a project inside"), "{detail}");
    assert!(desk.asked().is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_says_why_the_preview_gave_no_answer() {
    let desk = Desk::new(answer).await;
    desk.lock();
    let off = ("eval-disabled".to_owned(), "Off.".to_owned());
    assert_eq!(
        desk.failure("eval", json!({ "expression": "1" })).await,
        off
    );
    // A second more than the server was given.
    let silent = (
        "timeout".to_owned(),
        "No response within 1001ms.".to_owned(),
    );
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
        Err(NoReply::Request(format!(
            "connect ECONNREFUSED 127.0.0.1:{port}"
        )))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_screenshot_is_also_in_a_file_the_caller_may_open() {
    let desk = Desk::new(answer).await;
    desk.lock();
    let answered = desk
        .call("screenshot", json!({ "fullPage": true, "maxKb": 64 }))
        .await;
    assert_eq!(desk.asked(), ["GET /screenshot?fullPage=true&maxKb=64"]);
    assert_eq!(answered["content"][0]["data"], "cGljdHVyZQ==");
    let facts = &answered["structuredContent"];
    assert_eq!(facts["location"], "local");
    let file = facts["filePath"].as_str().unwrap();
    assert!(file.starts_with(&desk.project), "{file}");
    assert_eq!(fs::read(file).unwrap(), b"picture");
}

/// The words of V8 for `shot.mode` of `null`, which the original reads as it looks for the copy.
#[tokio::test(flavor = "multi_thread")]
async fn a_screenshot_that_is_nothing_is_an_error() {
    let desk = Desk::new(|request| match request {
        _ if request.starts_with("GET /screenshot") => http("200 OK", "null"),
        other => answer(other),
    })
    .await;
    desk.lock();
    let answered = desk.call("screenshot", json!({})).await;
    assert_eq!(answered["isError"], true, "{answered}");
    let text = answered["content"][0]["text"].as_str().unwrap();
    assert_eq!(text, "Cannot read properties of null (reading 'mode')");
}

/// The file of the preview can be in another checkout than the caller's, so its copy is the one that is named.
#[tokio::test(flavor = "multi_thread")]
async fn a_large_screenshot_is_named_by_its_copy() {
    let shots = tempfile::tempdir().unwrap();
    let file_of = |folder: &str| {
        let folder = shots.path().join(folder);
        fs::create_dir(&folder).unwrap();
        let file = folder.join("shot.png");
        fs::write(&file, "large picture").unwrap();
        file.to_string_lossy().into_owned()
    };
    let (shot, other) = (file_of("devtools-shots"), file_of("elsewhere"));
    let (whole, element) = (shot.clone(), other.clone());
    let desk = Desk::new(move |request| {
        let file = if request.starts_with("GET /screenshot-element") {
            &element
        } else if request.starts_with("GET /screenshot") {
            &whole
        } else {
            return answer(request);
        };
        let shot =
            json!({ "mode": "file", "format": "png", "filePath": file, "fileUri": "file:///shot.png" });
        http("200 OK", &shot.to_string())
    })
    .await;
    desk.lock();

    let answered = desk.call("screenshot", json!({})).await;
    let copy = answered["structuredContent"]["filePath"].as_str().unwrap();
    assert!(copy.starts_with(&desk.project), "{copy}");
    assert_eq!(fs::read(copy).unwrap(), b"large picture");
    let link = &answered["content"][0];
    assert_eq!(link["type"], "resource_link");
    assert!(
        link["uri"].as_str().unwrap().contains("test-projects/app"),
        "{link}"
    );

    // One that no preview saved keeps its own name.
    let answered = desk
        .call("screenshot_element", json!({ "selector": "a" }))
        .await;
    assert_eq!(answered["structuredContent"]["filePath"], other);
    assert_eq!(answered["content"][0]["uri"], "file:///shot.png");
}

#[tokio::test(flavor = "multi_thread")]
async fn lists_the_previews_of_every_project() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "preview-instances") {
        let found: Value = case.argument(0);
        let worktrees: FindWorktrees = Arc::new(move || {
            let found = match &found {
                Value::String(error) => Err(ToolError::new(error)),
                found => Ok(found.as_array().unwrap().iter().map(project_of).collect()),
            };
            async { found }.boxed()
        });
        let desk = Desk::with(answer, worktrees).await;
        case.assert_returns(&desk.call("list_instances", json!({})).await);
    }
}

/// The project of a recorded entry, with the one worktree the entry is about.
fn project_of(entry: &Value) -> ProjectWorktrees {
    let word = |name: &str| entry[name].as_str().unwrap().to_owned();
    ProjectWorktrees {
        project_id: word("projectId"),
        project_name: word("projectName"),
        worktrees: vec![serde_json::from_value::<WorktreeRecord>(entry.clone()).unwrap()],
    }
}

/// What the request says of a server that reads this much and closes the connection.
async fn told_of_a_server_that_closes(reads_all: bool) -> Result<Reply, NoReply> {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let (mut connection, _) = listener.accept().await.unwrap();
        let mut read = Vec::new();
        let mut part = [0; 4096];
        while !read.windows(4).any(|end| end == b"\r\n\r\n") {
            // With the rest of the request unread, closing resets the connection.
            let wanted = if reads_all { part.len() } else { 1 };
            let length = connection.read(&mut part[..wanted]).await.unwrap();
            assert!(length > 0);
            read.extend_from_slice(&part[..length]);
            if !reads_all {
                break;
            }
        }
    });
    let asked = Asked {
        port: port.to_string(),
        method: Method::Get,
        path: "/info".to_owned(),
        body: None,
        timeout: Duration::from_secs(30),
    };
    LocalBridgeServers::new().unwrap().ask(asked).await
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_drops_the_request_is_told_in_the_words_of_node() {
    assert_eq!(
        told_of_a_server_that_closes(true).await,
        Err(NoReply::Request("socket hang up".to_owned()))
    );
    assert_eq!(
        told_of_a_server_that_closes(false).await,
        Err(NoReply::Request("read ECONNRESET".to_owned()))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_tells_of_a_request_that_failed_and_a_screenshot_that_was_refused() {
    let desk = Desk::new(|request| match request {
        _ if request.starts_with("GET /console") => "nonsense\r\n\r\n".to_owned(),
        _ if request.starts_with("GET /screenshot") => http(
            "500 Internal Server Error",
            r#"{"error":{"kind":"screenshot-failed","detail":"No frame."}}"#,
        ),
        other => answer(other),
    })
    .await;
    desk.lock();
    let (kind, _) = desk.failure("console", json!({})).await;
    assert_eq!(kind, "request-error");
    // No copy is looked for, and the reason of the preview reaches the caller.
    let answered = desk.call("screenshot", json!({})).await;
    assert_eq!(answered["isError"], true, "{answered}");
    assert!(answered.to_string().contains("No frame."), "{answered}");
}
