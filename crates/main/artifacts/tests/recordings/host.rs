//! A project's folder on a host: what is asked of the host, and what its answers mean.

use std::sync::{Arc, Mutex};

use kangentic_agent_common::files::SystemFiles;
use kangentic_app_access::PartError;
use kangentic_artifacts::error::Result;
use kangentic_artifacts::files::host::HostArtifactFs;
use kangentic_artifacts::files::{ArtifactCopySource, ArtifactFs, CopyStop};
use kangentic_remote_hosts::error::HostError;
use kangentic_remote_hosts::files::host_transfer::HostCommandAccess;
use kangentic_remote_link::protocol::messages::{HostCommandRequest, HostCommandResult};
use kangentic_shared_types::ValueLocation;
use serde_json::{Value, json};

use super::support::{load, plain_error};

type Later<T> = std::pin::Pin<Box<dyn Future<Output = T> + Send>>;

/// A host that gives the answers in order, and the last one from then on.
struct AnsweringHost {
    answers: Vec<Value>,
    asked: Mutex<Vec<Value>>,
}

impl AnsweringHost {
    fn new(answers: Vec<Value>) -> Arc<Self> {
        Arc::new(Self {
            answers,
            asked: Mutex::default(),
        })
    }

    fn says(lines: &[&str]) -> Value {
        let lines: Vec<_> = lines.iter().map(|line| format!("KG:{line}\n")).collect();
        json!({ "stdout": lines.concat() })
    }

    fn asked(&self) -> Vec<Value> {
        self.asked.lock().unwrap().clone()
    }
}

impl HostCommandAccess for AnsweringHost {
    fn run_command(
        &self,
        request: HostCommandRequest,
    ) -> Later<std::result::Result<HostCommandResult, HostError>> {
        let mut asked = self.asked.lock().unwrap();
        let answer = self.answers[asked.len().min(self.answers.len() - 1)].clone();
        asked.push(serde_json::to_value(request).unwrap());
        Box::pin(async move {
            if let Some(failure) = answer.as_str() {
                return Err(HostError::new(failure));
            }
            let mut result = json!({ "code": 0, "stdout": "", "stderr": "", "timedOut": false });
            for (key, value) in answer.as_object().unwrap() {
                result[key] = value.clone();
            }
            Ok(serde_json::from_value(result).unwrap())
        })
    }
}

fn on_host(host: &Arc<AnsweringHost>, folder: Option<&str>) -> HostArtifactFs {
    HostArtifactFs::new(
        host.clone(),
        Arc::new(SystemFiles),
        "/home/dev/project",
        folder,
    )
}

async fn call(files: &HostArtifactFs, name: &str, path: &str, second: &Value) -> Result<Value> {
    Ok(match name {
        "listDir" => json!(files.list_dir(path).await?),
        "renameFolder" => json!(files.rename_folder(path, second.as_str().unwrap()).await?),
        "removeTree" => json!(files.remove_tree(path).await?),
        "treeBytes" => json!(files.tree_bytes(path).await?),
        "hashTree" => json!(files.hash_tree(path).await?),
        "readFile" => json!(files.read_file(path, second.as_u64().unwrap()).await?),
        "openRead" => json!(files.open_read(path).await?.map(|handle| handle.size())),
        other => unreachable!("no call {other}"),
    })
}

fn name_of(error: &PartError) -> Value {
    match error {
        PartError::Refused(_) => json!("RefusalError"),
        PartError::Failed(caught) => json!(caught.error().name),
    }
}

#[tokio::test]
async fn a_host_is_asked_and_understood_as_the_original_does() {
    for case in load("host-files") {
        let host = AnsweringHost::new(vec![case.argument(1)]);
        let files = on_host(&host, case.argument::<Option<String>>(0).as_deref());
        let (name, path): (String, String) = (case.argument(2), case.argument(3));
        let second = case.raw_argument(4).cloned().unwrap_or_default();
        let outcome = match call(&files, &name, &path, &second).await {
            Ok(value) => json!({ "ok": value }),
            Err(error) => json!({ "error": error.to_string(), "name": name_of(&error) }),
        };
        let mut requests = host.asked();
        for argument in requests
            .iter_mut()
            .flat_map(|request| request["args"].as_array_mut().unwrap())
        {
            if argument.as_str().unwrap().contains('\n') {
                *argument = json!("<script>");
            }
        }
        case.assert_returns(&json!({ "outcome": outcome, "requests": requests }));
    }
}

const FILE: &str = "/home/dev/project/.kangentic/artifacts/task/abcdefghijkl/v1/index.html";

#[tokio::test]
async fn asks_once_for_the_size_and_fails_a_read_once_the_file_is_another_size_or_gone() {
    let host = AnsweringHost::new(vec![
        AnsweringHost::says(&["size:5", "data:", "ok"]),
        AnsweringHost::says(&["size:5", "data:", "aGVsbG8=", "ok"]),
        AnsweringHost::says(&["size:9", "data:", "aGVsbG8=", "ok"]),
        AnsweringHost::says(&["missing", "ok"]),
    ]);
    let handle = on_host(&host, None).open_read(FILE).await.unwrap().unwrap();
    assert_eq!((handle.size(), handle.modified_ms()), (5, None));
    assert_eq!(host.asked().len(), 1);
    let _ = handle.read(0, 5).await;
    for _ in 0..2 {
        let error = handle.read(0, 5).await.unwrap_err().to_string();
        assert_eq!(error, "index.html changed while it was being read.");
    }
}

#[tokio::test]
async fn a_copy_that_was_stopped_ends_with_the_reason_it_was_given() {
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("movie.mp4");
    std::fs::write(&path, vec![7; 4096]).unwrap();
    let path = path.to_string_lossy().into_owned();
    let mut source = ArtifactCopySource::new(ValueLocation::Local, path, 4096);
    let stop = CopyStop::default();
    stop.stop(plain_error("The upload was cancelled."));
    source.stop = Some(stop);
    let host = AnsweringHost::new(vec![AnsweringHost::says(&["ok"])]);
    let error = on_host(&host, None)
        .copy_in(FILE, &source)
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "The upload was cancelled.");
}

#[tokio::test]
async fn refuses_a_copy_to_outside_its_folder_before_asking_the_host() {
    let host = AnsweringHost::new(vec![json!({})]);
    let source = ArtifactCopySource::new(ValueLocation::Host, "/home/dev/a".to_owned(), 1);
    let copied = on_host(&host, None).copy_in("/home/dev/b", &source).await;
    assert_eq!(
        copied.unwrap_err().to_string(),
        "Refused a path outside the artifacts folder."
    );
    assert_eq!(host.asked().len(), 0);
}
