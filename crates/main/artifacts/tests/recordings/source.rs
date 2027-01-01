//! The files an agent hands over, from this computer and from a host.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_analytics::analytics::caught::Caught;
use kangentic_analytics::analytics::handled_report::{ErrorReports, ReportDetails};
use kangentic_app_traits::PartError;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::source_files::{
    LIST_SOURCE_SCRIPT, read_host_source, read_local_source,
};
use kangentic_artifacts::originals::conversions::FileConversions;
use kangentic_artifacts::store::{ArtifactFileInput, FileContent};
use kangentic_remote_hosts::disk::Disk;
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_transfer::HostCommandAccess;
use kangentic_remote_link::protocol::messages::{HostCommandRequest, HostCommandResult};
use serde_json::{Value, json};

use super::converted::{pictures, shown_files};
use super::local::link_folder;
use super::support::load;

pub struct NoReports;

impl ErrorReports for NoReports {
    fn report_handled_error(&self, _error: &Caught, _details: ReportDetails) -> bool {
        true
    }

    fn is_shutting_down(&self) -> bool {
        false
    }
}

pub fn conversions(platform: Platform) -> FileConversions {
    FileConversions::new(platform, Arc::new(pictures("good")), Arc::new(NoReports))
}

type Later<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// The host of `files.ts`: it lists `lines`, and holds a text or only a size for each file.
struct FakeHost {
    lines: Vec<String>,
    files: HashMap<String, Value>,
    code: Option<i64>,
    requests: Mutex<Vec<Vec<String>>>,
}

impl FakeHost {
    fn answer(&self, asked: &[String]) -> (Option<i64>, String) {
        if asked[0] == "kangentic-artifact-source" {
            let lines: Vec<String> = self
                .lines
                .iter()
                .map(|line| format!("KG:{line}\n"))
                .collect();
            return (self.code, lines.concat());
        }
        let stdout = match self.files.get(&asked[1]) {
            None => "KG:missing\nKG:ok\n".to_owned(),
            Some(Value::String(text)) => format!(
                "KG:size:{}\nKG:out:{}\nKG:ok\n",
                text.len(),
                STANDARD.encode(text)
            ),
            Some(size) if asked[3] == "0" => format!("KG:size:{size}\nKG:ok\n"),
            Some(size) => format!("KG:size:{size}\nKG:toobig\nKG:ok\n"),
        };
        (Some(0), stdout)
    }
}

impl HostCommandAccess for FakeHost {
    fn run_command(
        &self,
        request: HostCommandRequest,
    ) -> Later<std::result::Result<HostCommandResult, HostError>> {
        let asked = request.args[2..].to_vec();
        let (code, stdout) = self.answer(&asked);
        self.requests.lock().unwrap().push(asked);
        let result = json!({ "code": code, "stdout": stdout, "stderr": "", "timedOut": false });
        Box::pin(async move {
            tokio::task::yield_now().await;
            Ok(serde_json::from_value(result).unwrap())
        })
    }
}

#[tokio::test]
async fn a_host_folder_is_listed_and_read_as_in_the_original() {
    for case in load("host-source") {
        let host = FakeHost {
            lines: case.argument(1),
            files: case.argument(2),
            code: case.argument(3),
            requests: Mutex::default(),
        };
        let source: String = case.argument(0);
        let outcome = match read_host_source(&host, &conversions(Platform::Windows), &source).await
        {
            Ok(files) => json!({ "ok": shown_files(&files) }),
            Err(error) => json!({
                "error": error.to_string(),
                "refused": matches!(error, PartError::Refused(_)),
            }),
        };
        let requests = host.requests.lock().unwrap().clone();
        case.assert_returns(&json!({ "outcome": outcome, "requests": requests }));
    }
}

#[test]
fn the_listing_script_is_the_original_one() {
    for case in load("list-source-script") {
        case.assert_returns(&LIST_SOURCE_SCRIPT);
    }
}

// The rest are the cases of `artifact-source-files.test.ts` that need a real folder.

fn write(folder: &Path, name: &str, text: &str) {
    let path = folder.join(name);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A file with that size and no bytes on the disk.
fn write_sized(folder: &Path, name: &str, size: u64) {
    let file = std::fs::File::create(folder.join(name)).unwrap();
    file.set_len(size).unwrap();
}

async fn read(source: &Path) -> Result<Vec<ArtifactFileInput>> {
    let disk: Arc<dyn Disk> = Arc::new(SystemFiles);
    let source = source.to_string_lossy();
    read_local_source(&disk, &conversions(Platform::current()), &source).await
}

async fn names(source: &Path) -> Vec<String> {
    let files = read(source).await.unwrap();
    let mut names: Vec<String> = files.into_iter().map(|file| file.path).collect();
    names.sort();
    names
}

async fn refusal(source: &Path) -> String {
    match read(source).await {
        Err(PartError::Refused(message)) => message,
        Err(error) => unreachable!("failed and was not refused: {error}"),
        Ok(files) => unreachable!("{} files and no refusal", files.len()),
    }
}

#[tokio::test]
async fn refuses_a_relative_path_and_one_with_nothing_at_it() {
    let message = refusal(Path::new("relative/folder")).await;
    assert_eq!(message, "relative/folder is not an absolute path.");
    let folder = tempfile::tempdir().unwrap();
    let gone = folder.path().join("gone");
    assert_eq!(
        refusal(&gone).await,
        format!("Nothing is at {}.", gone.display())
    );
}

#[tokio::test]
async fn skips_the_folders_a_save_never_takes_but_not_the_one_it_was_given() {
    let folder = tempfile::tempdir().unwrap();
    let draft = folder.path().join(".kangentic").join("draft");
    for skipped in [
        ".git",
        "node_modules",
        ".kangentic",
        "kit-markup",
        "boards/node_modules",
    ] {
        write(&draft, &format!("{skipped}/inside.txt"), "skip me");
    }
    write(&draft, "index.html", "<p>page</p>");
    write(&draft, "boards/a.html", "<p>a</p>");
    assert_eq!(names(&draft).await, ["boards/a.html", "index.html"]);
}

#[tokio::test]
async fn skips_a_link_in_the_folder_and_refuses_one_as_the_path_itself() {
    let folder = tempfile::tempdir().unwrap();
    let draft = folder.path().join("draft");
    write(&draft, "index.html", "<p>page</p>");
    write(folder.path(), "outside/secret.txt", "outside");
    link_folder(&folder.path().join("outside"), &draft.join("linked"));
    let link = folder.path().join("link");
    link_folder(&draft, &link);
    assert_eq!(names(&draft).await, ["index.html"]);
    assert!(refusal(&link).await.contains("is a link"));
}

const FILE_LIMIT: u64 = 25 * 1024 * 1024;

#[tokio::test]
async fn copies_a_file_over_the_limit_and_the_kit_and_holds_the_small_ones() {
    let folder = tempfile::tempdir().unwrap();
    write(folder.path(), "index.html", "<p>page</p>");
    write(folder.path(), "kit/assets/font.woff2", "font");
    write_sized(folder.path(), "big.bin", FILE_LIMIT + 1);
    let mut files = read(folder.path()).await.unwrap();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    let sizes: Vec<_> = files
        .iter()
        .map(|file| match &file.content {
            FileContent::Bytes(_) => (file.path.as_str(), None),
            FileContent::CopyFrom(source) => (file.path.as_str(), Some(source.size)),
        })
        .collect();
    assert_eq!(
        sizes,
        [
            ("big.bin", Some(FILE_LIMIT + 1)),
            ("index.html", None),
            ("kit/assets/font.woff2", Some(4)),
        ]
    );
}

#[tokio::test]
async fn refuses_a_folder_with_too_many_bytes_or_files() {
    let folder = tempfile::tempdir().unwrap();
    for part in 0..4 {
        write_sized(folder.path(), &format!("part{part}.bin"), FILE_LIMIT);
    }
    assert!(refusal(folder.path()).await.contains("bytes"));
    let folder = tempfile::tempdir().unwrap();
    for part in 0..=400 {
        write_sized(folder.path(), &format!("part{part}"), 0);
    }
    assert!(
        refusal(folder.path())
            .await
            .contains("holds more than 400 files")
    );
}

#[tokio::test]
async fn takes_a_single_file_of_any_size_as_a_copy() {
    let folder = tempfile::tempdir().unwrap();
    write_sized(folder.path(), "big.html", FILE_LIMIT + 1);
    write(folder.path(), "notes.txt", "hello");
    let page = read(&folder.path().join("big.html")).await.unwrap();
    assert_eq!(page[0].path, "index.html");
    assert!(page[0].as_bytes().is_none());
    let text = read(&folder.path().join("notes.txt")).await.unwrap();
    assert!(matches!(&text[0].content, FileContent::CopyFrom(source) if source.size == 5));
    let shown = String::from_utf8_lossy(text[1].as_bytes().unwrap()).into_owned();
    assert!(shown.contains("hello"));
}

// A socket is a file of the folder that is neither a file nor a folder. Windows has no such entry to make here.
#[cfg(unix)]
#[tokio::test]
async fn refuses_what_is_neither_a_file_nor_a_folder() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("agent.sock");
    let _socket = std::os::unix::net::UnixListener::bind(&path).unwrap();
    assert_eq!(
        refusal(&path).await,
        format!("{} is neither a file nor a folder.", path.display())
    );
}
