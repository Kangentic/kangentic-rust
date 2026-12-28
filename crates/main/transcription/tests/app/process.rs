//! The real worker process: this test program, started again as the worker.

use std::sync::Arc;
use std::time::Duration;

use kangentic_transcription::client::{StartedWorker, WorkerEvent, WorkerLauncher, WorkerProgram};
use kangentic_transcription::engines::{EngineParts, HttpCloud};
use kangentic_transcription::messages::{WorkerReply, WorkerRequest};
use kangentic_transcription::speech::SherpaOnnx;
use kangentic_transcription::worker::run_worker;

const WORKER: &str = "app::process::the_worker_itself";

async fn next(worker: &mut StartedWorker) -> WorkerEvent {
    let event = tokio::time::timeout(Duration::from_secs(20), worker.events.recv());
    event.await.unwrap().unwrap()
}

fn launch_real_worker(kills: bool) -> StartedWorker {
    let program = WorkerProgram {
        program: std::env::current_exe().unwrap(),
        arguments: ["--exact", WORKER, "--ignored", "--nocapture"]
            .map(Into::into)
            .into(),
        kills,
    };
    program.launch().unwrap()
}

/// What the program below runs as the worker. Among the other tests it does nothing.
#[tokio::test]
#[ignore = "needs the VM"]
async fn the_worker_itself() {
    if std::env::args().any(|argument| argument == WORKER) {
        run_worker(EngineParts {
            library: Arc::new(SherpaOnnx::new("no such folder")),
            cloud: Arc::new(HttpCloud),
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_answers_and_ends() {
    let mut worker = launch_real_worker(false);
    assert!(worker.process.id().is_some());

    worker.process.send(WorkerRequest::Finalize {
        id: 7,
        dictation_session_id: "nobody's".to_owned(),
    });
    let answer = next(&mut worker).await;
    assert!(
        matches!(
            &answer,
            WorkerEvent::Reply(WorkerReply::Error { id: 7, .. })
        ),
        "{answer:?}"
    );

    worker.process.send(WorkerRequest::Shutdown);
    assert_eq!(next(&mut worker).await, WorkerEvent::Exited(Some(0)));
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_can_be_killed() {
    let mut worker = launch_real_worker(true);
    worker.process.kill();
    assert!(matches!(
        next(&mut worker).await,
        WorkerEvent::Exited(Some(_))
    ));
}

/// Where no agent may start, nothing is killed. That is so outside the test container and a preview.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_ends_itself_once_its_input_closes() {
    let mut worker = launch_real_worker(false);
    worker.process.kill();
    assert_eq!(next(&mut worker).await, WorkerEvent::Exited(Some(0)));
}
