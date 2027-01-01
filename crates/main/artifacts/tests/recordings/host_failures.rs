//! A project's folder on a host that stops answering, or answers about another file.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::files::SystemFiles;
use kangentic_artifacts::files::host::HostArtifactFs;
use kangentic_artifacts::files::source_files::read_host_source;
use kangentic_artifacts::files::{ArtifactCopySource, ArtifactFs};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_transfer::HostCommandAccess;
use kangentic_remote_link::protocol::messages::{HostCommandRequest, HostCommandResult};
use kangentic_shared_types::ValueLocation;
use serde_json::json;

use super::source::conversions;

type Later<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

const FILE: &str = "/home/dev/project/.kangentic/artifacts/task/abcdefghijkl/v1/index.html";

/// Says these lines, one list for each request and the last from then on. No list is a link that is down.
struct Scripted(Vec<Option<&'static [&'static str]>>, Mutex<usize>);

impl HostCommandAccess for Scripted {
    fn run_command(&self, _: HostCommandRequest) -> Later<Result<HostCommandResult, HostError>> {
        let mut asked = self.1.lock().unwrap();
        let answer = self.0[(*asked).min(self.0.len() - 1)];
        *asked += 1;
        Box::pin(async move {
            let Some(lines) = answer else {
                return Err(HostError::new("The link is down."));
            };
            let lines: String = lines.iter().map(|line| format!("KG:{line}\n")).collect();
            let result = json!({ "code": 0, "stdout": lines, "stderr": "", "timedOut": false });
            Ok(serde_json::from_value(result).unwrap())
        })
    }
}

fn on_host(answers: Vec<Option<&'static [&'static str]>>) -> HostArtifactFs {
    let host = Arc::new(Scripted(answers, Mutex::new(0)));
    HostArtifactFs::new(host, Arc::new(SystemFiles), "/home/dev/project", None)
}

#[tokio::test]
async fn a_read_gives_the_bytes_and_none_of_a_file_that_is_another_size_by_then() {
    let files = on_host(vec![
        Some(&["size:5", "ok"]),
        Some(&["size:5", "out:aGVsbG8=", "ok"]),
        Some(&["size:9", "out:aGVsbG8=", "ok"]),
    ]);
    assert_eq!(files.location(), ValueLocation::Host);
    assert!(files.hashes_trees());
    let handle = files.open_read(FILE).await.unwrap().unwrap();
    assert_eq!(handle.read(0, 5).await.unwrap(), b"hello");
    let error = handle.read(0, 5).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "index.html changed while it was being read."
    );
}

#[tokio::test]
async fn a_link_that_is_down_is_told_for_each_read_write_and_copy() {
    let files = on_host(vec![None]);
    let source = ArtifactCopySource::new(ValueLocation::Host, "/home/dev/a".to_owned(), 1);
    let failures = [
        files.read_file(FILE, 10).await.err(),
        files.open_read(FILE).await.err(),
        files.write_file(FILE, b"new").await.err(),
        files.copy_in(FILE, &source).await.err(),
    ];
    for failure in failures {
        let said = failure.expect("a failure").to_string();
        assert!(said.contains("The link is down."), "{said}");
    }
}

#[tokio::test]
async fn a_file_of_this_computer_that_is_sent_tells_how_far_it_is() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("movie.mp4");
    std::fs::write(&path, vec![7; 4096]).unwrap();
    let path = path.to_string_lossy().into_owned();
    let mut source = ArtifactCopySource::new(ValueLocation::Local, path, 4096);
    let told = Arc::new(Mutex::new(Vec::new()));
    let kept = told.clone();
    source.on_progress = Some(Arc::new(move |sent, total| {
        kept.lock().unwrap().push((sent, total));
    }));
    let files = on_host(vec![Some(&["ok"])]);
    assert_eq!(files.copy_in(FILE, &source).await.unwrap(), 4096);
    assert_eq!(told.lock().unwrap().last(), Some(&(4096, 4096)));
}

/// Lists these names, and holds 25 MB of zeros under each.
struct Heavy(&'static [&'static str]);

impl HostCommandAccess for Heavy {
    fn run_command(
        &self,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult, HostError>> {
        let asked = &request.args[2..];
        let lines: String = if asked[0] == "kangentic-artifact-source" {
            let files: String = self
                .0
                .iter()
                .map(|name| format!("KG:file:{name}\n"))
                .collect();
            files + "KG:ok\n"
        } else {
            let size = 25 * 1024 * 1024;
            let offset: u64 = asked[2].parse().unwrap();
            let length: u64 = asked[3].parse().unwrap();
            // Whole groups of three bytes, so that each is four letters.
            let sent = length.min(size - offset);
            let mut out = "A".repeat(usize::try_from(sent / 3 * 4).unwrap());
            out.push_str(["", "AA==", "AAA="][usize::try_from(sent % 3).unwrap()]);
            format!("KG:size:{size}\nKG:out:{out}\nKG:ok\n")
        };
        let result = json!({ "code": 0, "stdout": lines, "stderr": "", "timedOut": false });
        Box::pin(async move { Ok(serde_json::from_value(result).unwrap()) })
    }
}

#[tokio::test]
async fn a_host_folder_that_holds_more_than_a_version_may_is_refused() {
    let host = Heavy(&["a.bin", "b.bin", "c.bin", "d.bin"]);
    let read = read_host_source(&host, &conversions(Platform::Linux), "/home/dev/draft").await;
    let said = read.err().expect("a refusal").to_string();
    assert!(said.contains("bytes"), "{said}");
}
