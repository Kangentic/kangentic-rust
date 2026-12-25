//! The worker's process: its messages over real databases in a folder of the test's own, and the process itself, which
//! is this test program started again.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::agents::World;
use common::{RecordedStamps, query};
use kangentic_activity_tracking::replay_tool_breakdowns;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_app_config::config::{AppPaths, LaunchEnvironment};
use kangentic_app_config::databases::{Databases, ProjectAccess};
use kangentic_app_config::disk::LocalDisk;
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_search_index::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerLauncher as _, StartedRetrievalWorker,
};
use kangentic_search_index::worker_messages::{FromWorkerMessage, ToWorkerMessage};
use kangentic_search_worker::launcher::SearchWorkerProgram;
use kangentic_search_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_search_worker::worker::process::{
    SystemEventLogs, WorkerSetup, WrongFolder, run_search_worker, serve,
};
use kangentic_shared_types::Number;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::task::{LocalSet, spawn_local};

struct NoProcesses;

impl Processes for NoProcesses {
    fn spawn(&self, command: &str, _args: &[String], _options: &SpawnOptions) -> Child {
        unreachable!("a test started {command}")
    }

    fn signal(&self, _target: SignalTarget, _signal: Option<Signal>) -> Result<(), SignalError> {
        unreachable!("a test signalled a process")
    }
}

struct NoPhones;

impl PhoneTranscripts for NoPhones {
    fn window(
        &self,
        _conversation: &ResolvedTaskTranscript,
        _before_index: Option<Number>,
        _limit: Option<Number>,
    ) -> Value {
        unreachable!("no phone is paired")
    }

    fn new_sync(&self) -> Box<dyn PhoneSync> {
        unreachable!("no phone is paired")
    }
}

fn paths(folder: &Path) -> AppPaths {
    let text = |path: &Path| path.to_string_lossy().into_owned();
    AppPaths::new(&LaunchEnvironment {
        arguments: Vec::new(),
        data_dir: Some(text(&folder.join("data"))),
        app_data: Some(text(&folder.join("settings"))),
        home: text(folder),
    })
    .unwrap()
}

fn setup(folder: &Path) -> WorkerSetup {
    WorkerSetup {
        paths: paths(folder),
        agents: World::default().agents(),
        phones: Arc::new(NoPhones),
        off_main: Arc::new(OffMain::new(Arc::new(NoProcesses), Platform::Windows, None)),
        platform: Platform::Windows,
        is_development: true,
    }
}

/// The app's own databases, which are made and brought up to date before the worker opens one.
fn owner(folder: &Path) -> Databases {
    Databases::new(
        paths(folder),
        Arc::new(LocalDisk),
        Arc::new(RecordedStamps),
        ProjectAccess::Owner,
    )
}

fn init(paths: &AppPaths) -> ToWorkerMessage {
    ToWorkerMessage::Init {
        projects_dir: paths.projects_dir().to_string_lossy().into_owned(),
        app_nap_held: false,
    }
}

fn request(id: u64, method: &str, params: Value) -> ToWorkerMessage {
    ToWorkerMessage::Request {
        id,
        method: method.to_owned(),
        params,
    }
}

/// The next message that is no log line, no slow step and nothing about macOS.
async fn next(messages: &mut UnboundedReceiver<FromWorkerMessage>) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), messages.recv());
        let message = message.await.unwrap().unwrap();
        if !matches!(
            message,
            FromWorkerMessage::Log { .. }
                | FromWorkerMessage::SlowSpan { .. }
                | FromWorkerMessage::AppNapState { .. }
        ) {
            return json!(message);
        }
    }
}

#[tokio::test]
async fn it_answers_over_the_databases_of_the_app_and_lets_go_of_them() {
    let folder = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    let database = app.paths().project_database("p");
    app.project("p").unwrap();
    app.project("q").unwrap();
    let (to_worker, messages) = unbounded_channel();
    let (sent, mut received) = unbounded_channel();
    let post = Arc::new(move |message| drop(sent.send(message)));
    let work = async {
        let serving = spawn_local(serve(setup(folder.path()), messages, post));
        to_worker.send(init(app.paths())).unwrap();
        assert_eq!(next(&mut received).await, json!({ "type": "ready" }));
        let mut last_id = 0;
        let mut ask = async |method: &str, params: Value| {
            last_id += 1;
            to_worker.send(request(last_id, method, params)).unwrap();
            let mut reply = next(&mut received).await;
            let id = reply.as_object_mut().unwrap().remove("id").unwrap();
            assert_eq!((reply["type"].take(), id), (json!("reply"), json!(last_id)));
            reply
        };

        // Neither has a name of an error, as in the original.
        let unknown = json!({ "type": null, "ok": false, "error": "Unknown retrieval method: no.such" });
        assert_eq!(ask("no.such", json!({})).await, unknown);

        let nothing = |id: &str| json!({ "projectId": id, "conversations": 0, "taskRecords": 0, "lastIndexedAt": null });
        let summaries = ask("projects.summaries", json!({ "projectIds": ["p", "gone"] })).await;
        assert_eq!(summaries["result"][0], nothing("p"));
        // The worker makes no database.
        assert!(!app.paths().project_database("gone").exists());
        assert!(
            LagMonitor::global()
                .sync_work_by_label()
                .contains_key("method:projects.summaries")
        );

        // The extension for vectors is loaded, and the app's connection cannot see its table.
        let write = json!({ "projectId": "p", "modelTag": "m@8", "dimensions": 8, "limit": 3 });
        assert_eq!(ask("embed.nextBatch", write).await["ok"], json!(true));
        let made = "SELECT count(*) AS made FROM sqlite_master WHERE name = 'memory_vec_conversation'";
        assert_eq!(
            query(&app.project("p").unwrap(), made).unwrap(),
            json!([{ "made": 1 }])
        );

        let copied = ask("db.checkpoint", json!({ "projectIds": ["p", "gone"] })).await;
        let first = &copied["result"][0];
        assert_eq!(
            (&first["projectId"], &first["busy"]),
            (&json!("p"), &json!(false))
        );
        assert_eq!(first["walFrames"], first["checkpointed"]);
        assert_eq!(copied["result"][1], Value::Null);

        // A request that panics fails alone.
        let window = json!({ "projectId": "p", "remoteTargets": [], "request": {} });
        assert_eq!(ask("transcript.window", window).await["ok"], json!(false));

        assert_eq!(
            ask("project.close", json!({ "projectId": "p" })).await["ok"],
            json!(true)
        );
        let knowledge = json!({ "projectId": "p", "taskIds": [] });
        let closed = json!({
            "type": null, "ok": false, "error": "Project p was closed for deletion", "errorName": "Error",
        });
        assert_eq!(ask("task.knowledge", knowledge).await, closed);
        // Windows deletes no file that somebody has open.
        app.close_project("p");
        std::fs::remove_file(&database).unwrap();
        assert_eq!(
            ask("task.knowledge", json!({ "projectId": "q", "taskIds": [] })).await["ok"],
            json!(true)
        );
        assert!(!database.exists());

        to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        assert_eq!(serving.await.unwrap(), Ok(()));
    };
    LocalSet::new().run_until(work).await;
}

#[tokio::test]
async fn it_opens_nothing_in_another_folder() {
    let (folder, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (to_worker, messages) = unbounded_channel();
    to_worker.send(init(&paths(other.path()))).unwrap();
    let post = Arc::new(|message| unreachable!("it sent {message:?}"));
    assert_eq!(
        serve(setup(folder.path()), messages, post).await,
        Err(WrongFolder)
    );
}

/// The cases of `replayToolBreakdowns` in `tool-breakdown-repair.test.ts`.
#[test]
fn the_tool_calls_of_old_sessions_are_counted_from_their_logs() {
    let folder = tempfile::tempdir().unwrap();
    let start = |ts, tool, id| json!({ "ts": ts, "type": "tool_start", "tool": tool, "toolId": id });
    let end = |ts, tool, id| json!({ "ts": ts, "type": "tool_end", "tool": tool, "toolId": id });
    let events = [
        start(0, "Bash", "denied"),
        start(10_000, "Bash", "b1"),
        end(10_100, "Bash", "b1"),
        start(20_000, "Bash", "b2"),
        end(20_100, "Bash", "b2"),
        start(30_000, "Bash", "b3"),
        end(30_100, "Bash", "b3"),
        start(31_000, "Read", "r1"),
        end(31_300, "Read", "r1"),
    ];
    for (session, line_end) in [("rec-lf", "\n"), ("rec-crlf", "\r\n")] {
        std::fs::create_dir(folder.path().join(session)).unwrap();
        let log: String = events.iter().map(|event| format!("{event}{line_end}")).collect();
        std::fs::write(folder.path().join(session).join("events.jsonl"), log).unwrap();
    }
    // A log that is there and cannot be read, and a session whose folder is a file.
    std::fs::create_dir_all(folder.path().join("rec-locked").join("events.jsonl")).unwrap();
    std::fs::write(folder.path().join("rec-is-a-file"), "not a directory").unwrap();

    let asked = [
        "rec-lf",
        "rec-crlf",
        "rec-locked",
        "rec-is-a-file",
        "rec-missing",
        "../escape",
    ];
    let replayed = replay_tool_breakdowns(&SystemEventLogs, folder.path(), &asked.map(str::to_owned));
    let corrected = json!([
        { "toolName": "Bash", "callCount": 3, "totalDurationMs": 300, "interruptedCount": 0 },
        { "toolName": "Read", "callCount": 1, "totalDurationMs": 300, "interruptedCount": 0 },
    ]);
    let expected = json!({
        "breakdowns": { "rec-lf": corrected, "rec-crlf": corrected },
        "unreadable": ["rec-locked"],
    });
    assert_eq!(json!(replayed), expected);
}

const WORKER: &str = "the_worker_itself";

fn launch_real_worker(folder: &Path) -> StartedRetrievalWorker {
    let arguments = ["--exact", WORKER, "--ignored", "--nocapture"].map(Into::into);
    let program = SearchWorkerProgram {
        program: std::env::current_exe().unwrap(),
        // The test program takes it for the name of one more test.
        arguments: arguments.into_iter().chain([folder.into()]).collect(),
    };
    program.launch().unwrap()
}

async fn next_event(worker: &mut StartedRetrievalWorker) -> RetrievalWorkerEvent {
    let event = tokio::time::timeout(Duration::from_secs(20), worker.events.recv());
    event.await.unwrap().unwrap()
}

/// What the program below runs as the worker. Among the other tests it does nothing.
#[test]
#[ignore = "needs the VM"]
fn the_worker_itself() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.iter().any(|argument| argument == WORKER) {
        let folder = arguments.last().unwrap().clone();
        run_search_worker(move || setup(Path::new(&folder)));
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_answers_and_ends() {
    let folder = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    app.project("p").unwrap();
    let mut worker = launch_real_worker(folder.path());
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    worker.process.post(init(app.paths()));
    worker
        .process
        .post(request(7, "projects.summaries", json!({ "projectIds": ["p"] })));
    loop {
        if let RetrievalWorkerEvent::Message(FromWorkerMessage::Reply(reply)) = next_event(&mut worker).await
        {
            assert_eq!((reply.id, reply.ok), (7, true));
            break;
        }
    }
    worker.process.post(ToWorkerMessage::Shutdown);
    assert_eq!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(0))
    );
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_refuses_another_folder_and_can_be_killed() {
    let (folder, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut worker = launch_real_worker(folder.path());
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    worker.process.post(init(&paths(other.path())));
    assert_eq!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(1))
    );

    let mut worker = launch_real_worker(folder.path());
    worker.process.kill();
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    assert!(matches!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(_))
    ));
}
