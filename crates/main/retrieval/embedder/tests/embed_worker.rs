//! The model files, and the real worker process: this test program, started again as the worker.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_retrieval_embedder::embedder::messages::{EmbedInit, EmbedReply, EmbedRequest};
use kangentic_retrieval_embedder::embedder::worker::{open_onnx_model, run_embed_worker};
use kangentic_retrieval_embedder::embedder::{
    EmbedWorkerEvent, EmbedWorkerLauncher as _, EmbedWorkerProgram, ModelsOnDisk,
    StartedEmbedWorker,
};
use kangentic_retrieval_index::retrieval_service::EmbeddingModels as _;
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingDtype, EmbeddingPooling, embedding_model_files, resolve_embedding_model,
};
use kangentic_transcription::engines::BoxFuture;
use kangentic_transcription::models::{
    DownloadHttp, Downloader, HttpAnswer, HttpBody, NextBytes, SystemDisk,
};
use kangentic_transcription::node_error::NodeError;

/// The files a host has, by address.
struct Host(HashMap<String, Vec<u8>>);

struct Body(Option<Vec<u8>>);

impl HttpBody for Body {
    fn chunk(&mut self) -> NextBytes<'_> {
        Box::pin(std::future::ready(Ok(self.0.take())))
    }
}

impl DownloadHttp for Host {
    fn get(&self, url: &str) -> BoxFuture<Result<HttpAnswer, NodeError>> {
        let file = self.0.get(url).cloned();
        let answer = HttpAnswer {
            status: if file.is_some() { 200 } else { 404 },
            location: None,
            body: Box::new(Body(file)),
        };
        Box::pin(std::future::ready(Ok(answer)))
    }
}

#[tokio::test]
async fn a_model_is_here_once_all_its_files_are() {
    let folder = tempfile::tempdir().unwrap();
    let model = resolve_embedding_model(None);
    let files = embedding_model_files(model);
    let (last, first) = files.split_last().unwrap();
    let content = |file: &str| file.as_bytes().to_vec();
    let mut served: HashMap<_, _> = first
        .iter()
        .map(|file| (file.url.clone(), content(&file.file)))
        .collect();
    let models = |served: &HashMap<String, Vec<u8>>| {
        let disk = Arc::new(SystemDisk);
        let downloader = Downloader::new(disk.clone(), Arc::new(Host(served.clone())));
        ModelsOnDisk::new(disk, downloader, folder.path().to_owned(), "win32", "x64")
    };

    assert!(models(&served).is_supported() && !models(&served).is_present(model));
    let failed = models(&served)
        .download(model, Arc::new(|_| {}))
        .await
        .unwrap_err();
    assert_eq!(
        failed.message,
        format!("Download failed (404) for {}", last.url)
    );
    assert!(!models(&served).is_present(model));

    served.insert(last.url.clone(), content(&last.file));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let told = Arc::clone(&seen);
    let on_progress = Arc::new(move |progress| told.lock().unwrap().push(progress));
    models(&served).download(model, on_progress).await.unwrap();
    assert!(models(&served).is_present(model));
    for file in &files {
        let on_disk = std::fs::read(folder.path().join(&file.file)).unwrap();
        assert_eq!(on_disk, content(&file.file));
    }
    let last = *seen.lock().unwrap().last().unwrap();
    assert_eq!(last.total_bytes, 153 * 1024 * 1024);
    assert_eq!(last.downloaded_bytes, last.total_bytes);
}

const WORKER: &str = "embed_worker::the_worker_itself";

async fn next(worker: &mut StartedEmbedWorker) -> EmbedWorkerEvent {
    let event = tokio::time::timeout(Duration::from_secs(20), worker.events.recv());
    event.await.unwrap().unwrap()
}

fn launch_real_worker(kills: bool) -> StartedEmbedWorker {
    let program = EmbedWorkerProgram {
        program: std::env::current_exe().unwrap(),
        arguments: ["--exact", WORKER, "--ignored", "--nocapture"]
            .map(Into::into)
            .into(),
        kills,
    };
    program.launch().unwrap()
}

/// What the program below runs as the worker. Among the other tests it does nothing.
#[test]
#[ignore = "needs the VM"]
fn the_worker_itself() {
    if std::env::args().any(|argument| argument == WORKER) {
        run_embed_worker(open_onnx_model());
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_answers_and_ends() {
    let mut worker = launch_real_worker(true);
    assert!(worker.process.id().is_some());
    worker.process.send(EmbedRequest::Embed {
        id: 7,
        texts: vec!["x".to_owned()],
        is_query: false,
    });
    let message = "embed before init".to_owned();
    let answer = EmbedReply::Error {
        id: Some(7),
        message,
    };
    assert_eq!(next(&mut worker).await, EmbedWorkerEvent::Reply(answer));
    worker.process.send(EmbedRequest::Shutdown);
    assert_eq!(next(&mut worker).await, EmbedWorkerEvent::Exited(Some(0)));
    // Its input is gone with it. What is sent now goes nowhere, and nothing more is heard.
    worker.process.send(EmbedRequest::Shutdown);
    let after = tokio::time::timeout(Duration::from_secs(20), worker.events.recv());
    assert_eq!(after.await.unwrap(), None);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_without_the_library_ends_with_an_error() {
    let mut worker = launch_real_worker(true);
    worker.process.send(EmbedRequest::Init(EmbedInit {
        model_id: "test-model".to_owned(),
        model_dir: "no such folder".into(),
        library_dir: "no such folder".into(),
        dtype: EmbeddingDtype::Q8,
        pooling: EmbeddingPooling::Cls,
        query_prefix: String::new(),
        devices: vec!["cpu".to_owned()],
    }));
    assert_eq!(next(&mut worker).await, EmbedWorkerEvent::Exited(Some(1)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_can_be_killed() {
    let mut worker = launch_real_worker(true);
    worker.process.kill();
    assert!(matches!(
        next(&mut worker).await,
        EmbedWorkerEvent::Exited(Some(_))
    ));
    // Where nothing may be killed, a closed input ends it.
    let mut worker = launch_real_worker(false);
    worker.process.kill();
    assert_eq!(next(&mut worker).await, EmbedWorkerEvent::Exited(Some(0)));
}

/// A line it cannot read has nobody to answer, and the next one is answered all the same.
#[test]
#[ignore = "needs the VM"]
fn a_real_worker_passes_over_a_line_that_is_no_request() {
    use std::io::{BufRead as _, Write as _};
    use std::process::{Command, Stdio};

    let mut worker = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", WORKER, "--ignored", "--nocapture"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let request = EmbedRequest::Embed {
        id: 7,
        texts: vec!["x".to_owned()],
        is_query: false,
    };
    let mut input = worker.stdin.take().unwrap();
    writeln!(input, "not a request").unwrap();
    writeln!(input, "{}", serde_json::to_string(&request).unwrap()).unwrap();
    // The harness writes the name of the test on the line the first reply ends up on.
    let output = std::io::BufReader::new(worker.stdout.take().unwrap());
    let reply = output.lines().find_map(|line| {
        let line = line.unwrap();
        let start = line.find(r#"{"type""#)?;
        serde_json::from_str::<EmbedReply>(&line[start..]).ok()
    });
    let message = "embed before init".to_owned();
    assert_eq!(
        reply,
        Some(EmbedReply::Error {
            id: Some(7),
            message
        })
    );
    // Input that is no text ends the worker, though it is still open.
    input.write_all(b"\xFF\n").unwrap();
    assert!(worker.wait().unwrap().success());
    drop(input);
}
