//! What the artifact server answers, against recordings of the original, and the same over real connections.

use std::collections::BTreeMap;
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_artifacts::canvas::stacked_page::{StackedBoard, stacked_page};
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::{ArtifactFileHash, ArtifactReadHandle};
use kangentic_artifacts::server::request::{
    ArtifactRequest, RequestedRange, Served, VIEWER_CSP, artifact_file_csp, artifact_pdf_csp,
    content_type_of, entity_tag_of, is_allowed_host, parse_artifact_request_path, requested_range,
};
use kangentic_artifacts::server::site::{
    Answer, AnswerBody, ArtifactSite, Head, STREAM_THRESHOLD_BYTES, ServedArtifact, ViewerFolder,
};
use kangentic_artifacts::server::{ArtifactServer, ArtifactServers, artifact_server_key};
use kangentic_shared_types::Number;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio::time::timeout;

use super::support::{load, machine, plain_error};

const PORT: u16 = 5000;

/// The viewer page runs WebAssembly in the port, so its policy names scripts. The rest is the original's.
fn original_policy(policy: &str) -> String {
    policy.replace(" script-src 'self' 'wasm-unsafe-eval';", "")
}

#[derive(Default)]
struct Reports(Mutex<Vec<Value>>);

impl ErrorReports for Reports {
    fn report_handled_error(&self, _error: &Caught, details: ReportDetails) -> bool {
        let tags = ["stage", "viewer_file"]
            .into_iter()
            .filter_map(|tag| Some((tag.to_owned(), json!(details.tags.get(tag)?))));
        self.0.lock().unwrap().push(Value::Object(tags.collect()));
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

type Asked = Arc<Mutex<Vec<String>>>;

struct Shown {
    shown: Value,
    asked: Asked,
}

fn digits(length: u64) -> Vec<u8> {
    (0..length).map(|index| b'0' + (index % 10) as u8).collect()
}

fn bytes_of(held: &Value) -> Vec<u8> {
    match held {
        Value::String(text) => text.clone().into_bytes(),
        Value::Array(sizes) => digits(sizes[1].as_u64().unwrap()),
        number => digits(number.as_u64().unwrap()),
    }
}

impl Shown {
    fn ask(&self, asked: String) {
        self.asked.lock().unwrap().push(asked);
    }

    fn held(&self, call: &str, content: Served, file: &str) -> Option<&Value> {
        let name = match content {
            Served::Original => format!("original/{file}"),
            Served::Version(version) => format!("{version}/{file}"),
        };
        self.ask(format!("{call} {name}"));
        self.shown["files"].get(&name)
    }
}

struct Handle {
    size: u64,
    modified_ms: Option<f64>,
    bytes: Vec<u8>,
    asked: Asked,
}

#[async_trait]
impl ArtifactReadHandle for Handle {
    fn size(&self) -> u64 {
        self.size
    }

    fn modified_ms(&self) -> Option<f64> {
        self.modified_ms
    }

    async fn read(&self, start: u64, length: u64) -> Result<Vec<u8>> {
        self.asked
            .lock()
            .unwrap()
            .push(format!("span {start} {length}"));
        let place = |at: u64| usize::try_from(at).unwrap().min(self.bytes.len());
        Ok(self.bytes[place(start)..place(start + length)].to_vec())
    }
}

#[async_trait]
impl ServedArtifact for Shown {
    async fn read(&self, content: Served, file: &str) -> Result<Option<Vec<u8>>> {
        match self.held("read", content, file) {
            Some(held) if held == "broken" => Err(plain_error("the disk failed")),
            held => Ok(held.map(bytes_of)),
        }
    }

    fn opens_files(&self) -> bool {
        self.shown["opens"] == true
    }

    async fn open(
        &self,
        content: Served,
        file: &str,
    ) -> Result<Option<Arc<dyn ArtifactReadHandle>>> {
        let Some(held) = self.held("open", content, file) else {
            return Ok(None);
        };
        let bytes = bytes_of(held);
        Ok(Some(Arc::new(Handle {
            size: held
                .get(0)
                .map_or(bytes.len() as u64, |size| size.as_u64().unwrap()),
            modified_ms: self.shown["modified"].as_f64(),
            bytes,
            asked: self.asked.clone(),
        })))
    }

    async fn list(&self, version: u32) -> Result<Option<Vec<ArtifactFileHash>>> {
        let Some(lists) = self.shown.get("lists") else {
            return Ok(None);
        };
        self.ask(format!("list {version}"));
        let listed = lists.as_array().map(|files| {
            let files = files.iter().map(|file| ArtifactFileHash {
                path: file[0].as_str().unwrap().to_owned(),
                size: file[1].as_u64().unwrap(),
                hash: file[2].as_str().map(str::to_owned),
            });
            files.collect()
        });
        Ok(listed)
    }
}

fn hex(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// An answer in the words of the recording.
async fn written(answer: Answer) -> Value {
    let mut body = Vec::new();
    let mut is_broken = false;
    match answer.body {
        AnswerBody::Nothing => {}
        AnswerBody::Whole(bytes) => body = bytes.to_vec(),
        AnswerBody::Pieces(mut pieces) => loop {
            match pieces.next().await {
                Ok(Some(piece)) => body.extend_from_slice(&piece),
                Ok(None) => break,
                Err(_) => {
                    is_broken = true;
                    break;
                }
            }
        },
    }
    let headers: BTreeMap<&str, String> = answer
        .headers
        .iter()
        .map(|(name, value)| (*name, original_policy(value)))
        .collect();
    assert_eq!(
        headers.len(),
        answer.headers.len(),
        "a header is there twice"
    );
    let body = if body.len() < 400 {
        String::from_utf8_lossy(&body).into_owned()
    } else {
        format!("{} {}", body.len(), hex(&body))
    };
    json!({ "status": answer.status, "headers": headers, "body": body, "isBroken": is_broken })
}

fn head_of(target: String, asked: &Value) -> Head {
    let header = |name: &str| {
        asked
            .get(name)
            .map(|value| value.as_str().unwrap().to_owned())
    };
    Head {
        method: header("method").unwrap_or_else(|| "GET".to_owned()),
        target,
        host: header("host").or_else(|| Some(format!("127.0.0.1:{PORT}"))),
        range: header("range"),
        if_range: header("if-range"),
        if_none_match: header("if-none-match"),
    }
}

#[tokio::test]
async fn answers_requests_as_the_original_does() {
    for case in load("newer/serve-steps") {
        let folder = TempDir::new().unwrap();
        for (path, text) in case.files() {
            let file = folder.path().join(path.trim_start_matches("/"));
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        let reports = Arc::new(Reports::default());
        let viewer = ViewerFolder {
            root: Some(
                folder
                    .path()
                    .join("app/viewer")
                    .to_str()
                    .unwrap()
                    .to_owned(),
            ),
            platform: Platform::current(),
            files: Arc::new(SystemFiles),
        };
        let site = ArtifactSite::new(PORT, viewer, machine(), reports.clone());
        let (asked, mut tokens, mut answers) = (Asked::default(), Vec::new(), Vec::new());
        for step in case.argument::<Vec<Value>>(0) {
            let name = step[1].as_str().unwrap();
            asked.lock().unwrap().clear();
            let mut answer = Value::Null;
            match step[0].as_str().unwrap() {
                "show" => {
                    let artifact = Shown {
                        shown: step[2].clone(),
                        asked: asked.clone(),
                    };
                    let token = site.register(name, Arc::new(artifact)).unwrap();
                    if !tokens.contains(&token) {
                        tokens.push(token);
                    }
                }
                "hide" => site.unregister(name),
                "forget" => {
                    let version = step[2].as_u64().unwrap();
                    site.forget_version(name, u32::try_from(version).unwrap());
                }
                _ => {
                    let mut target = name.to_owned();
                    for (index, token) in tokens.iter().enumerate() {
                        target = target.replace(&format!("${index}"), token);
                    }
                    let head = head_of(target, step.get(2).unwrap_or(&Value::Null));
                    answer = written(site.answer(&head).await).await;
                }
            }
            answers.push(json!({ "answer": answer, "asked": *asked.lock().unwrap() }));
        }
        // The original throws to its listener, which reports it and sends an empty 500.
        let mut reports = std::mem::take(&mut *reports.0.lock().unwrap());
        let mut thrown = 0;
        for step in &mut answers {
            if step["answer"]["status"] == 500 {
                let answer = &mut step["answer"];
                assert_eq!(
                    (&answer["body"], &answer["isBroken"]),
                    (&json!(""), &json!(false))
                );
                *answer = json!({ "threw": true, "headers": answer["headers"] });
                thrown += 1;
            }
        }
        let all = reports.len();
        reports.retain(|report| report["stage"] != "request");
        assert_eq!(all - reports.len(), thrown);
        case.assert_returns(&json!({ "answers": answers, "tokens": tokens, "reports": reports }));
    }
}

#[test]
fn reads_requests_as_the_original_does() {
    for case in load("request-paths") {
        let request = parse_artifact_request_path(&case.argument::<String>(0));
        case.assert_returns(&request.map(|request| match request {
            ArtifactRequest::Artifact {
                token,
                content,
                file,
            } => {
                let version = match content {
                    Served::Original => json!("original"),
                    Served::Version(version) => json!(version),
                };
                json!({ "kind": "artifact", "token": token, "version": version, "file": file })
            }
            ArtifactRequest::Digest { token, version } => {
                json!({ "kind": "digest", "token": token, "version": version })
            }
            ArtifactRequest::Viewer { file } => json!({ "kind": "viewer", "file": file }),
        }));
    }
    for case in load("requested-range") {
        let header: Option<String> = case.argument(0);
        case.assert_returns(
            &match requested_range(header.as_deref(), case.argument(1)) {
                RequestedRange::Whole => Value::Null,
                RequestedRange::Span(span) => json!({ "start": span.start(), "end": span.end() }),
                RequestedRange::Unsatisfiable => json!("unsatisfiable"),
            },
        );
    }
    for case in load("allowed-host") {
        let host: Option<String> = case.argument(0);
        case.assert_returns(&is_allowed_host(host.as_deref(), case.argument(1)));
    }
}

#[test]
fn describes_files_as_the_original_does() {
    for case in load("content-types") {
        case.assert_returns(&content_type_of(&case.argument::<String>(0)));
    }
    for case in load("policies") {
        let origin: String = case.argument(0);
        assert_ne!(original_policy(VIEWER_CSP), VIEWER_CSP);
        case.assert_returns(&[
            artifact_file_csp(&origin),
            artifact_pdf_csp(&origin),
            original_policy(VIEWER_CSP),
        ]);
    }
    for case in load("entity-tags") {
        case.assert_returns(&entity_tag_of(case.argument(0), case.argument(1)));
    }
    for case in load("viewer-url") {
        let site = ArtifactSite::new(PORT, no_viewer(), machine(), Arc::new(Reports::default()));
        let query: Map<String, Value> = case.argument(0);
        let query: Vec<(&str, &str)> = query
            .iter()
            .map(|(name, value)| (name.as_str(), value.as_str().unwrap()))
            .collect();
        case.assert_returns(&site.viewer_url(&query));
    }
}

#[test]
fn stacks_boards_as_the_original_does() {
    for case in load("stacked-page") {
        let number = |value: &Value| serde_json::from_value::<Number>(value.clone()).unwrap();
        let boards: Vec<StackedBoard> = case
            .argument::<Vec<Value>>(1)
            .iter()
            .map(|board| StackedBoard {
                file: board["file"].as_str().unwrap().to_owned(),
                title: board["title"].as_str().unwrap().to_owned(),
                width: number(&board["width"]),
                height: number(&board["height"]),
            })
            .collect();
        case.assert_returns(&stacked_page(&case.argument::<String>(0), &boards));
    }
}

pub fn no_viewer() -> ViewerFolder {
    ViewerFolder {
        root: None,
        platform: Platform::Linux,
        files: Arc::new(SystemFiles),
    }
}

/// Everything the server sends until it ends the connection.
pub async fn sent(port: u16, request: &str) -> (String, Vec<u8>) {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut answer = Vec::new();
    // A connection that is cut may end in a reset, after what it did send.
    let _end = timeout(Duration::from_secs(20), stream.read_to_end(&mut answer))
        .await
        .unwrap();
    let head = answer
        .windows(4)
        .position(|end| end == b"\r\n\r\n")
        .unwrap();
    let body = answer.split_off(head + 4);
    (String::from_utf8(answer).unwrap().to_lowercase(), body)
}

fn request(server: &ArtifactServer, method: &str, target: &str) -> String {
    let port = server.port();
    format!("{method} {target} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n")
}

async fn started() -> ArtifactServer {
    ArtifactServer::start(no_viewer(), machine(), Arc::new(Reports::default()))
        .await
        .unwrap()
}

// runs-here: it listens on 127.0.0.1 and only this test connects.
#[tokio::test]
async fn sends_its_answers_over_http() {
    let server = started().await;
    let large = STREAM_THRESHOLD_BYTES + 1234;
    let artifact = Shown {
        shown: json!({
            "opens": true,
            "files": { "1/a.css": "p{}", "1/clip.mp4": large, "1/short.mp4": [large, 2_000_000] },
        }),
        asked: Asked::default(),
    };
    let key = artifact_server_key("project", "task", "artifact");
    let token = server.register(&key, Arc::new(artifact)).unwrap();
    let port = server.port();
    let ask = async |method: &str, file: &str| {
        let target = format!("/a/{token}/v1/{file}");
        sent(port, &request(&server, method, &target)).await
    };

    let (head, body) = ask("GET", "a.css").await;
    assert!(head.starts_with("http/1.1 200 "), "{head}");
    assert!(head.contains("\r\ncontent-type: text/css; charset=utf-8\r\n"));
    assert!(head.contains("\r\ncontent-length: 3\r\n"));
    assert_eq!(body, b"p{}");

    // HEAD says how long the file is, and sends none of it.
    for (file, length) in [("a.css", 3), ("clip.mp4", large)] {
        let (head, body) = ask("HEAD", file).await;
        assert!(
            head.contains(&format!("\r\ncontent-length: {length}\r\n")),
            "{head}"
        );
        assert!(body.is_empty());
    }

    let (head, body) = ask("GET", "clip.mp4").await;
    assert!(head.contains(&format!("\r\ncontent-length: {large}\r\n")));
    assert_eq!(Sha256::digest(&body), Sha256::digest(digits(large)));

    // A file that ends too soon cuts the connection, so nobody takes it for whole.
    let (head, body) = ask("GET", "short.mp4").await;
    assert!(head.contains(&format!("\r\ncontent-length: {large}\r\n")));
    assert!(body.len() <= 2_000_000);

    let other_host = format!(
        "GET /a/{token}/v1/a.css HTTP/1.1\r\nHost: evil.example\r\nConnection: close\r\n\r\n"
    );
    assert!(sent(port, &other_host).await.0.starts_with("http/1.1 403 "));
    let no_host = "GET / HTTP/1.1\r\nConnection: close\r\n\r\n";
    assert!(sent(port, no_host).await.0.starts_with("http/1.1 400 "));
    // Node lets HTTP/1.0 through without it, and then the app refuses.
    let old = sent(port, "GET / HTTP/1.0\r\n\r\n").await.0;
    assert_eq!(old.split(' ').nth(1), Some("403"), "{old}");

    // Two of one header are one list to Node, and the app takes no list of ranges.
    let ranges = |lines: &str| {
        let whole = request(&server, "GET", &format!("/a/{token}/v1/clip.mp4"));
        whole.replace(
            "Connection: close\r\n",
            &format!("Connection: close\r\n{lines}"),
        )
    };
    let (head, body) = sent(port, &ranges("Range: bytes=0-0\r\n")).await;
    assert!(head.starts_with("http/1.1 206 "), "{head}");
    assert_eq!(body, b"0");
    let (head, _) = sent(port, &ranges("Range: bytes=0-0\r\nRange: bytes=1-1\r\n")).await;
    assert!(head.starts_with("http/1.1 200 "), "{head}");
}

/// A version whose first read waits for the test.
struct Replaced {
    text: Mutex<&'static str>,
    hold: Mutex<Option<oneshot::Receiver<()>>>,
}

#[async_trait]
impl ServedArtifact for Replaced {
    async fn read(&self, _content: Served, _file: &str) -> Result<Option<Vec<u8>>> {
        let text = *self.text.lock().unwrap();
        let hold = self.hold.lock().unwrap().take();
        if let Some(hold) = hold {
            hold.await.unwrap();
        }
        Ok(Some(text.into()))
    }
}

#[tokio::test]
async fn a_read_from_before_its_version_was_replaced_is_not_kept() {
    let site = ArtifactSite::new(PORT, no_viewer(), machine(), Arc::new(Reports::default()));
    let (go_on, hold) = oneshot::channel();
    let artifact = Arc::new(Replaced {
        text: Mutex::new("old"),
        hold: Mutex::new(Some(hold)),
    });
    let token = site.register("key", artifact.clone()).unwrap();
    let head = head_of(format!("/a/{token}/v1/a.css"), &Value::Null);
    let replaced = async {
        *artifact.text.lock().unwrap() = "new";
        site.forget_version("key", 1);
        go_on.send(()).unwrap();
    };
    let (first, ()) = tokio::join!(site.answer(&head), replaced);
    assert_eq!(written(first).await["body"], "old");
    assert_eq!(written(site.answer(&head).await).await["body"], "new");
}

// runs-here: it listens on 127.0.0.1 and only this test connects.
#[tokio::test]
async fn a_closed_server_drops_its_connections() {
    let server = started().await;
    let mut open = TcpStream::connect(("127.0.0.1", server.port()))
        .await
        .unwrap();
    let keep_alive = request(&server, "GET", "/nothing").replace("Connection: close\r\n", "");
    open.write_all(keep_alive.as_bytes()).await.unwrap();
    let mut first = [0; 12];
    open.read_exact(&mut first).await.unwrap();
    assert_eq!(&first, b"HTTP/1.1 404");
    server.close();
    let mut rest = Vec::new();
    let _end = timeout(Duration::from_secs(20), open.read_to_end(&mut rest))
        .await
        .unwrap();
}

// runs-here: it listens on 127.0.0.1 and nobody connects.
#[tokio::test]
async fn the_app_has_one_server() {
    let servers = ArtifactServers::new(no_viewer(), machine(), Arc::new(Reports::default()));
    assert!(servers.running().is_none());
    let (first, second) = tokio::join!(servers.get(), servers.get());
    let first = first.unwrap();
    assert!(Arc::ptr_eq(&first, &second.unwrap()));
    assert!(Arc::ptr_eq(&first, &servers.running().unwrap()));

    servers.close();
    assert!(servers.running().is_none());
    assert!(!Arc::ptr_eq(&first, &servers.get().await.unwrap()));
    servers.close();
}

// runs-here: it listens on 127.0.0.1 and only this test connects.
#[tokio::test]
async fn a_closed_server_takes_no_new_connection() {
    let server = started().await;
    let port = server.port();
    assert_eq!(server.origin(), format!("http://127.0.0.1:{port}"));
    server.close();
    let refused = async {
        while TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            tokio::task::yield_now().await;
        }
    };
    timeout(Duration::from_secs(30), refused).await.unwrap();
}
