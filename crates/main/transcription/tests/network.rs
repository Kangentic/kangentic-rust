//! The downloader and the cloud engine against a server on this computer.
//!
//! The error texts and codes were measured on the original downloader (Node 24.15) with the same
//! answers.

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_transcription::engines::{BoxFuture, CloudHttp, CloudRequest, HttpCloud};
use kangentic_transcription::models::{
    DownloadFile, DownloadHttp, DownloadProgress, DownloadableModel, Downloader, HttpAnswer,
    ModelDisk, NodeHttp, SystemDisk,
};
use kangentic_transcription::node_error::NodeError;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

const FIRST_HALF: &str = "first half, ";
const SECOND_HALF: &str = "second half";

/// A server that answers by path, and keeps what it was sent.
struct Server {
    base: String,
    requests: Arc<Mutex<Vec<Vec<u8>>>>,
    /// What the `/held` answers do halfway: nothing yet, go on, or drop the connection.
    held: watch::Sender<Held>,
}

#[derive(Clone, Copy, PartialEq)]
enum Held {
    Waiting,
    Finish,
    Drop,
}

impl Server {
    async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let (held, holding) = watch::channel(Held::Waiting);
        let seen = Arc::clone(&requests);
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                tokio::spawn(answer(stream, Arc::clone(&seen), holding.clone()));
            }
        });
        Self {
            base,
            requests,
            held,
        }
    }

    fn requests_for(&self, path: &str) -> usize {
        let start = format!("GET {path} ");
        let requests = self.requests.lock().unwrap();
        requests
            .iter()
            .filter(|request| request.starts_with(start.as_bytes()))
            .count()
    }
}

async fn read_request(stream: &mut TcpStream) -> Option<Vec<u8>> {
    let mut request = Vec::new();
    loop {
        if stream.read_buf(&mut request).await.ok()? == 0 {
            return None;
        }
        // The start of a TLS connection.
        if request[0] == 0x16 {
            stream
                .write_all(b"HTTP/1.1 400 Bad Request\r\n\r\n")
                .await
                .ok()?;
            return None;
        }
        let Some(head) = request.windows(4).position(|bytes| bytes == b"\r\n\r\n") else {
            continue;
        };
        let text = String::from_utf8_lossy(&request[..head]).to_lowercase();
        let length = text
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "));
        if request.len() >= head + 4 + length.map_or(0, |length| length.parse().unwrap()) {
            return Some(request);
        }
    }
}

async fn answer(
    mut stream: TcpStream,
    seen: Arc<Mutex<Vec<Vec<u8>>>>,
    mut held: watch::Receiver<Held>,
) {
    let Some(request) = read_request(&mut stream).await else {
        return;
    };
    let path = String::from_utf8_lossy(&request)
        .split(' ')
        .nth(1)
        .unwrap()
        .to_owned();
    seen.lock().unwrap().push(request);
    let whole = |status: &str, body: &str| {
        format!(
            "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    let redirect =
        |to: &str| format!("HTTP/1.1 302 X\r\nlocation: {to}\r\ncontent-length: 0\r\n\r\n");
    let half = "HTTP/1.1 200 X\r\ncontent-length: 100\r\n\r\nsome";
    let text = match path.as_str() {
        "/drop-before" => return,
        "/reset-before" => return stream.set_zero_linger().unwrap(),
        "/silent" => return std::future::pending().await,
        "/garbage" => "not http at all\r\n\r\n".to_owned(),
        "/loop" => redirect("/loop"),
        "/bad-location" => redirect("http://[bad"),
        "/ftp-location" => redirect("ftp://example.invalid/x"),
        "/drop-mid" => half.to_owned(),
        "/drop-mid-401" => half.replace("200", "401"),
        "/moved" => redirect("/transcribe").replace("302", "307"),
        "/chunked-drop" => {
            "HTTP/1.1 200 X\r\ntransfer-encoding: chunked\r\n\r\n4\r\nsome\r\n".to_owned()
        }
        "/reset-mid" | "/silent-mid" => {
            stream.write_all(half.as_bytes()).await.unwrap();
            tokio::time::sleep(Duration::from_millis(50)).await;
            if path == "/silent-mid" {
                return std::future::pending().await;
            }
            return stream.set_zero_linger().unwrap();
        }
        "/held" => {
            let length = FIRST_HALF.len() + SECOND_HALF.len();
            let start = format!("HTTP/1.1 200 X\r\ncontent-length: {length}\r\n\r\n{FIRST_HALF}");
            stream.write_all(start.as_bytes()).await.unwrap();
            if *held.wait_for(|held| *held != Held::Waiting).await.unwrap() == Held::Drop {
                return;
            }
            SECOND_HALF.to_owned()
        }
        "/transcribe" => whole("200", r#"{"text":" hello "}"#),
        _ => match path.rsplit_once('/').unwrap() {
            ("/status", status) => whole(status, "body"),
            ("/hops", left) if left != "0" => {
                redirect(&(left.parse::<u32>().unwrap() - 1).to_string())
            }
            _ => whole("200", "data"),
        },
    };
    stream.write_all(text.as_bytes()).await.unwrap();
    stream.shutdown().await.ok();
}

fn downloader() -> Downloader {
    downloader_on(Arc::new(SystemDisk))
}

/// The limit is short for an answer that never comes. Windows alone takes 2 s to refuse a connection.
fn silence_limit(url: &str) -> Duration {
    Duration::from_millis(if url.contains("/silent") { 400 } else { 20_000 })
}

fn downloader_on(disk: Arc<dyn ModelDisk>) -> Downloader {
    Downloader::new(disk, Arc::new(NodeHttp::default()))
}

fn one_file(url: &str) -> DownloadableModel {
    DownloadableModel {
        files: vec![DownloadFile {
            url: url.to_owned(),
            file: "model.bin".to_owned(),
        }],
        approx_size_mb: 1.0,
    }
}

async fn failure_of(url: &str) -> NodeError {
    let folder = tempfile::tempdir().unwrap();
    let http = NodeHttp::with_silence_limit(silence_limit(url));
    let downloader = Downloader::new(Arc::new(SystemDisk), Arc::new(http));
    let failure = downloader
        .download(&one_file(url), folder.path(), &|_| {})
        .await
        .unwrap_err();
    assert_eq!(
        names_in(folder.path()),
        Vec::<String>::new(),
        "{url} left a file"
    );
    failure
}

fn names_in(folder: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect()
}

fn error(name: &'static str, code: Option<&'static str>, message: impl Into<String>) -> NodeError {
    NodeError {
        name,
        code,
        syscall: None,
        message: message.into(),
    }
}

/// An error of the system, with the call that met it.
fn system_error(
    code: &'static str,
    syscall: &'static str,
    message: impl Into<String>,
) -> NodeError {
    NodeError {
        syscall: Some(syscall),
        ..error("Error", Some(code), message)
    }
}

#[tokio::test]
async fn each_failure_reads_as_in_the_original() {
    const UNAVAILABLE: &str = "ModelDownloadUnavailableError";
    let server = Server::start().await;
    let base = &server.base;
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_address = closed.local_addr().unwrap();
    drop(closed);
    let ftp = "Protocol \"ftp:\" not supported. Expected \"https:\"";
    let parse = "Parse Error: Expected HTTP/, RTSP/ or ICE/";

    let mut cases = vec![
        (
            "not a url".to_owned(),
            error("TypeError", Some("ERR_INVALID_URL"), "Invalid URL"),
        ),
        (
            "ftp://127.0.0.1/x".to_owned(),
            error("TypeError", Some("ERR_INVALID_PROTOCOL"), ftp),
        ),
        (
            format!("{base}/ftp-location"),
            error("TypeError", Some("ERR_INVALID_PROTOCOL"), ftp),
        ),
        (
            format!("{base}/bad-location"),
            error("TypeError", Some("ERR_INVALID_URL"), "Invalid URL"),
        ),
        (
            format!("http://{closed_address}/"),
            system_error(
                "ECONNREFUSED",
                "connect",
                format!("connect ECONNREFUSED {closed_address}"),
            ),
        ),
        (
            format!("{base}/garbage"),
            error("Error", Some("HPE_INVALID_CONSTANT"), parse),
        ),
        (
            format!("{base}/drop-before"),
            error("Error", Some("ECONNRESET"), "socket hang up"),
        ),
        (
            format!("{base}/reset-before"),
            system_error("ECONNRESET", "read", "read ECONNRESET"),
        ),
        (
            format!("{base}/drop-mid"),
            error("Error", Some("ECONNRESET"), "aborted"),
        ),
        (
            format!("{base}/chunked-drop"),
            error("Error", Some("ECONNRESET"), "aborted"),
        ),
        (
            format!("{base}/reset-mid"),
            system_error("ECONNRESET", "read", "read ECONNRESET"),
        ),
        (
            format!("{base}/loop"),
            error(
                "Error",
                None,
                format!("Too many redirects downloading {base}/loop"),
            ),
        ),
        (
            format!("{base}/hops/6"),
            error(
                "Error",
                None,
                format!("Too many redirects downloading {base}/hops/1"),
            ),
        ),
    ];
    for path in ["silent", "silent-mid"] {
        let url = format!("{base}/{path}");
        let message = format!("Timed out downloading {url}");
        cases.push((url, error(UNAVAILABLE, None, message)));
    }
    for status in [408, 429, 500, 502, 503, 302, 304, 403, 404, 410] {
        let url = format!("{base}/status/{status}");
        let message = format!("Download failed ({status}) for {url}");
        let name = if status == 408 || status == 429 || status >= 500 {
            UNAVAILABLE
        } else {
            "Error"
        };
        cases.push((url, error(name, None, message)));
    }
    let mut running = tokio::task::JoinSet::new();
    for (url, expected) in cases {
        running.spawn(async move { (failure_of(&url).await, expected, url) });
    }
    for (failure, expected, url) in running.join_all().await {
        assert_eq!(failure, expected, "{url}");
    }

    // Linux without a network cannot ask a name server, and Node then says to try again.
    let failure = failure_of("http://nowhere.invalid/x").await;
    let code = match failure.code {
        Some("EAI_AGAIN") if cfg!(target_os = "linux") => "EAI_AGAIN",
        _ => "ENOTFOUND",
    };
    let message = format!("getaddrinfo {code} nowhere.invalid");
    assert_eq!(failure, system_error(code, "getaddrinfo", message));

    // The TLS library's own words follow the code.
    let failure = failure_of(&base.replace("http:", "https:")).await;
    assert_eq!(
        (failure.code, failure.syscall),
        (Some("EPROTO"), Some("write"))
    );
    assert!(failure.message.starts_with("write EPROTO "), "{failure}");
}

#[tokio::test]
async fn five_redirects_lead_to_the_file() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let model = one_file(&format!("{}/hops/5", server.base));
    downloader()
        .download(&model, folder.path(), &|_| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.path().join("model.bin")).unwrap(),
        "data"
    );
}

#[tokio::test]
async fn a_file_on_the_disk_is_not_fetched_again() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("here.bin"), "mine").unwrap();
    let file = |name: &str| DownloadFile {
        url: format!("{}/{name}", server.base),
        file: name.to_owned(),
    };
    let model = DownloadableModel {
        files: vec![file("here.bin"), file("below/new.bin")],
        approx_size_mb: 0.5,
    };
    let reports = Mutex::new(Vec::new());
    let on_progress =
        |progress: DownloadProgress| reports.lock().unwrap().push(progress.downloaded_bytes);
    downloader()
        .download(&model, folder.path(), &on_progress)
        .await
        .unwrap();

    assert_eq!(server.requests_for("/here.bin"), 0);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("here.bin")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(folder.path().join("below/new.bin")).unwrap(),
        "data"
    );
    assert_eq!(*reports.lock().unwrap(), [4, 512 * 1024]);
}

type Running = tokio::task::JoinHandle<Result<(), NodeError>>;

/// Starts a download of the held file, and waits until it has reported bytes.
async fn start_held(
    downloader: &Downloader,
    server: &Server,
    folder: &Path,
) -> (Running, watch::Receiver<Vec<u64>>) {
    let (reports, mut reported) = watch::channel(Vec::new());
    let (downloader, folder) = (downloader.clone(), folder.to_owned());
    let model = one_file(&format!("{}/held", server.base));
    let running = tokio::spawn(async move {
        let on_progress = |progress: DownloadProgress| {
            reports.send_modify(|reports| reports.push(progress.downloaded_bytes));
        };
        downloader.download(&model, &folder, &on_progress).await
    });
    reported
        .wait_for(|reports| !reports.is_empty())
        .await
        .unwrap();
    (running, reported)
}

#[tokio::test]
async fn two_downloads_of_one_file_make_one_request() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let downloader = downloader_on(Arc::new(SystemDisk));
    let (first, first_reports) = start_held(&downloader, &server, folder.path()).await;
    let (second, second_reports) = start_held(&downloader, &server, folder.path()).await;
    assert_eq!(second_reports.borrow()[0], FIRST_HALF.len() as u64);
    server.held.send(Held::Finish).unwrap();
    first.await.unwrap().unwrap();
    second.await.unwrap().unwrap();

    assert_eq!(server.requests_for("/held"), 1);
    let body = format!("{FIRST_HALF}{SECOND_HALF}");
    assert_eq!(
        std::fs::read_to_string(folder.path().join("model.bin")).unwrap(),
        body
    );
    assert_eq!(names_in(folder.path()), ["model.bin"]);
    // The last report is the estimate, so the one before it is the last count of real bytes.
    for reports in [first_reports, second_reports] {
        assert_eq!(
            reports.borrow().iter().rev().nth(1),
            Some(&(body.len() as u64))
        );
    }
}

#[tokio::test]
async fn a_shared_failure_reaches_both_and_the_next_call_starts_again() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let downloader = downloader();
    let (first, _reports) = start_held(&downloader, &server, folder.path()).await;
    let (second, _reports) = start_held(&downloader, &server, folder.path()).await;
    server.held.send(Held::Drop).unwrap();
    assert_eq!(first.await.unwrap().unwrap_err().message, "aborted");
    assert_eq!(second.await.unwrap().unwrap_err().message, "aborted");
    assert_eq!(server.requests_for("/held"), 1);
    assert_eq!(names_in(folder.path()), Vec::<String>::new());

    server.held.send(Held::Finish).unwrap();
    let (third, _reports) = start_held(&downloader, &server, folder.path()).await;
    third.await.unwrap().unwrap();
    assert_eq!(server.requests_for("/held"), 2);
}

#[tokio::test]
async fn a_download_goes_on_when_its_caller_stops_waiting() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let downloader = downloader();
    let (first, _reports) = start_held(&downloader, &server, folder.path()).await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    let (second, _reports) = start_held(&downloader, &server, folder.path()).await;
    server.held.send(Held::Finish).unwrap();
    second.await.unwrap().unwrap();
    assert_eq!(server.requests_for("/held"), 1);
}

/// The real disk, but a virus scanner holds each new file for a moment.
struct LockedDisk(AtomicBool);

impl ModelDisk for LockedDisk {
    fn exists(&self, path: &Path) -> bool {
        SystemDisk.exists(path)
    }
    fn create_folders(&self, path: &Path) -> io::Result<()> {
        SystemDisk.create_folders(path)
    }
    fn create_file(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        SystemDisk.create_file(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.0.swap(false, Ordering::Relaxed) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        SystemDisk.rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        SystemDisk.remove_file(path)
    }
    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        SystemDisk.remove_tree(path)
    }
}

#[tokio::test]
async fn a_failed_rename_leaves_no_part_behind() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let downloader = downloader_on(Arc::new(LockedDisk(AtomicBool::new(true))));
    let model = one_file(&format!("{}/file/x", server.base));
    let failure = downloader
        .download(&model, folder.path(), &|_| {})
        .await
        .unwrap_err();
    let target = folder.path().join("model.bin");
    let expected = format!(
        "EBUSY: resource busy or locked, rename '{0}.part' -> '{0}'",
        target.display()
    );
    assert_eq!(failure, system_error("EBUSY", "rename", expected));
    assert_eq!(names_in(folder.path()), Vec::<String>::new());

    downloader
        .download(&model, folder.path(), &|_| {})
        .await
        .unwrap();
    assert_eq!(names_in(folder.path()), ["model.bin"]);
}

#[tokio::test]
async fn a_folder_that_cannot_be_made_reads_as_in_the_original() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("file");
    std::fs::write(&file, "").unwrap();
    let failure = downloader()
        .download(&one_file("http://127.0.0.1/"), &file, &|_| {})
        .await
        .unwrap_err();
    let expected = format!("EEXIST: file already exists, mkdir '{}'", file.display());
    assert_eq!(failure, system_error("EEXIST", "mkdir", expected));
}

#[tokio::test]
async fn an_old_part_goes_only_when_the_request_itself_fails() {
    let server = Server::start().await;
    for (url, stays) in [
        (format!("{}/drop-before", server.base), false),
        ("http://nowhere.invalid/x".to_owned(), false),
        (format!("{}/status/404", server.base), true),
        (format!("{}/loop", server.base), true),
        ("ftp://127.0.0.1/x".to_owned(), true),
    ] {
        let folder = tempfile::tempdir().unwrap();
        std::fs::write(folder.path().join("model.bin.part"), "old").unwrap();
        let failed = downloader()
            .download(&one_file(&url), folder.path(), &|_| {})
            .await;
        assert!(failed.is_err());
        assert_eq!(!names_in(folder.path()).is_empty(), stays, "{url}");
    }
}

fn cloud_request(url: String) -> CloudRequest {
    CloudRequest {
        url,
        api_key: Some("sk-test".to_owned()),
        model: "whisper-1".to_owned(),
        wav: b"RIFFwave".to_vec(),
    }
}

#[tokio::test]
async fn the_cloud_gets_a_form_with_the_sound_and_the_key() {
    let server = Server::start().await;
    let answer = HttpCloud
        .post(cloud_request(format!("{}/transcribe", server.base)))
        .await
        .unwrap();
    assert_eq!(
        (answer.status, answer.body.as_str()),
        (200, r#"{"text":" hello "}"#)
    );

    let request = String::from_utf8(server.requests.lock().unwrap()[0].clone()).unwrap();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /transcribe "), "{head}");
    assert!(head.contains("authorization: Bearer sk-test"), "{head}");
    assert!(
        head.contains("content-type: multipart/form-data; boundary="),
        "{head}"
    );
    let file = "Content-Disposition: form-data; name=\"file\"; filename=\"audio.wav\"\r\nContent-Type: audio/wav\r\n\r\nRIFFwave\r\n";
    let model = "Content-Disposition: form-data; name=\"model\"\r\n\r\nwhisper-1\r\n";
    assert!(body.contains(file) && body.contains(model), "{body}");
    assert!(body.find(file) < body.find(model));
}

#[tokio::test]
async fn a_cloud_that_does_not_answer_reads_as_nodes_fetch() {
    let server = Server::start().await;
    for (url, expected) in [
        (format!("{}/drop-before", server.base), "fetch failed"),
        ("http://nowhere.invalid/".to_owned(), "fetch failed"),
        ("nonsense".to_owned(), "Failed to parse URL from nonsense"),
        (
            "http://user:pass@127.0.0.1/".to_owned(),
            "Request cannot be constructed from a URL that includes credentials: http://user:pass@127.0.0.1/",
        ),
        (format!("{}/drop-mid", server.base), "terminated"),
    ] {
        assert_eq!(
            HttpCloud.post(cloud_request(url)).await.unwrap_err(),
            expected
        );
    }
    // The body of a failure is not read, so one that breaks off changes nothing.
    for (path, status) in [("status/401", 401), ("drop-mid-401", 401), ("moved", 307)] {
        let url = format!("{}/{path}", server.base);
        let answer = HttpCloud.post(cloud_request(url)).await.unwrap();
        assert_eq!(
            (answer.status, answer.body.as_str()),
            (status, ""),
            "{path}"
        );
    }
}

#[tokio::test]
async fn a_cloud_key_is_sent_as_nodes_fetch_sends_it() {
    let server = Server::start().await;
    let post = async |key: &str| {
        let mut request = cloud_request(format!("{}/transcribe", server.base));
        request.api_key = Some(key.to_owned());
        HttpCloud.post(request).await?;
        let sent = server.requests.lock().unwrap().pop().unwrap();
        let sent = String::from_utf8(sent).unwrap();
        let key = sent
            .lines()
            .find_map(|line| line.strip_prefix("authorization: "));
        Ok::<_, String>(key.unwrap().trim_end().to_owned())
    };
    assert_eq!(post("sk-x\r\n").await.unwrap(), "Bearer sk-x");
    assert_eq!(post("  ").await.unwrap(), "Bearer");
    for (key, expected) in [
        (
            "sk\nx",
            "Headers.append: \"Bearer sk\nx\" is an invalid header value.",
        ),
        (
            "sk\u{2026}x",
            "Cannot convert argument to a ByteString because the character at index 9 has a value of 8230 which is greater than 255.",
        ),
        ("sk\u{1}x", "fetch failed"),
    ] {
        assert_eq!(post(key).await.unwrap_err(), expected);
    }
}

#[tokio::test]
async fn a_host_is_found_by_its_name() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let by_name = server.base.replace("127.0.0.1", "localhost");
    let model = one_file(&format!("{by_name}/file/x"));
    downloader()
        .download(&model, folder.path(), &|_| {})
        .await
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(folder.path().join("model.bin")).unwrap(),
        "data"
    );
}

/// The real disk, but a file turns up between the first look for it and the second.
struct AppearsLate(AtomicBool);

impl ModelDisk for AppearsLate {
    fn exists(&self, _: &Path) -> bool {
        self.0.swap(true, Ordering::SeqCst)
    }
    fn create_folders(&self, path: &Path) -> io::Result<()> {
        SystemDisk.create_folders(path)
    }
    fn create_file(&self, path: &Path) -> io::Result<Box<dyn Write + Send>> {
        SystemDisk.create_file(path)
    }
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        SystemDisk.rename(from, to)
    }
    fn remove_file(&self, path: &Path) -> io::Result<()> {
        SystemDisk.remove_file(path)
    }
    fn remove_tree(&self, path: &Path) -> io::Result<()> {
        SystemDisk.remove_tree(path)
    }
}

#[tokio::test]
async fn a_file_that_another_download_just_finished_is_not_fetched() {
    let server = Server::start().await;
    let folder = tempfile::tempdir().unwrap();
    let downloader = downloader_on(Arc::new(AppearsLate(AtomicBool::new(false))));
    let model = one_file(&format!("{}/file/x", server.base));
    downloader
        .download(&model, folder.path(), &|_| {})
        .await
        .unwrap();
    assert_eq!(server.requests_for("/file/x"), 0);
}

/// A program fault inside a request.
struct FaultyHttp;

impl DownloadHttp for FaultyHttp {
    fn get(&self, _: &str) -> BoxFuture<Result<HttpAnswer, NodeError>> {
        panic!("a fault in the request")
    }
}

#[tokio::test]
async fn a_download_that_breaks_down_is_an_error_and_not_a_wait_for_ever() {
    let folder = tempfile::tempdir().unwrap();
    let downloader = Downloader::new(Arc::new(SystemDisk), Arc::new(FaultyHttp));
    let failure = downloader
        .download(&one_file("http://127.0.0.1/x"), folder.path(), &|_| {})
        .await
        .unwrap_err();
    assert_eq!(
        failure.message,
        "The download of http://127.0.0.1/x stopped"
    );
}
