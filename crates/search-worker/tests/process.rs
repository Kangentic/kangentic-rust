//! The worker's process: its messages over real databases in a folder of the test's own, and the process itself, which
//! is this test program started again.
#![expect(clippy::unwrap_used, reason = "a helper of a test fails it by panicking")]

mod common;

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use common::agents::World;
use common::{RecordedStamps, query};
use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::replay_tool_breakdowns;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::{Child, Processes, Signal, SignalError, SignalTarget, SpawnOptions};
use kangentic_agent_common::utility_process::off_main_cli::OffMain;
use kangentic_agent_core::transcripts::ResolvedTaskTranscript;
use kangentic_app_config::config::{AppPaths, LaunchEnvironment};
use kangentic_app_config::databases::{Databases, ProjectAccess};
use kangentic_app_config::disk::LocalDisk;
use kangentic_devtools_screens::worker::{
    self as dev, DevIndexError, DevIndexMethods, DevIndexParts, GraphPass, TurnLedger,
};
use kangentic_diagnostics::event_loop_lag::LagMonitor;
use kangentic_search_index::connection::IndexError;
use kangentic_search_index::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerLauncher as _, StartedRetrievalWorker,
};
use kangentic_search_index::store::EmbeddingSignature;
use kangentic_search_index::worker_messages::{FromWorkerMessage, ToWorkerMessage};
use kangentic_search_worker::conversation::usage::{ConversationUsageStore, TurnUsageInput, TurnUsageOwner};
use kangentic_search_worker::error::WorkerError;
use kangentic_search_worker::graph::projection::PROJECTION_CACHE_KEY;
use kangentic_search_worker::launcher::SearchWorkerProgram;
use kangentic_search_worker::worker::development::{DevelopmentMethods, DevelopmentParts};
use kangentic_search_worker::worker::phones::{PhoneSync, PhoneTranscripts};
use kangentic_search_worker::worker::process::{
    SystemEventLogs, WorkerSetup, WrongFolder, run_search_worker, serve,
};
use kangentic_shared_types::{KnowledgeGraphProjection, Number};
use rusqlite::Connection;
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
        development: None,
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

/// The developer tools' methods over the worker's own parts, as the program of a development build connects them.
struct DeveloperTools(DevIndexMethods<DevelopmentParts>);

impl DevelopmentMethods for DeveloperTools {
    fn handle<'a>(
        &'a self,
        method: &'a str,
        params: Value,
    ) -> LocalBoxFuture<'a, Option<Result<Value, WorkerError>>> {
        Box::pin(async move {
            let answered = self.0.handle(method, params).await?;
            Some(answered.map_err(|error| match error {
                DevIndexError::Index(error) => error.into(),
                error => WorkerError::Read(error.to_string()),
            }))
        })
    }
}

struct Map(DevelopmentParts);

#[async_trait]
impl GraphPass for Map {
    async fn run(
        &self,
        project_id: &str,
        embedding: EmbeddingSignature,
    ) -> Result<Option<KnowledgeGraphProjection>, IndexError> {
        self.0.build_map(project_id, embedding).await
    }

    fn write_cache(
        &self,
        connection: &Connection,
        projection: &KnowledgeGraphProjection,
    ) -> Result<(), IndexError> {
        self.0.write_map(connection, projection)
    }
}

struct Ledger;

impl TurnLedger for Ledger {
    fn record_turns(
        &self,
        connection: &Connection,
        owner: &dev::TurnUsageOwner,
        turns: &[dev::TurnUsageInput],
        now: &str,
    ) -> Result<(), IndexError> {
        let owner = TurnUsageOwner {
            agent_session_id: owner.agent_session_id.clone(),
            session_id: owner.session_id.clone(),
            task_id: owner.task_id.clone(),
        };
        let turn = |turn: &dev::TurnUsageInput| TurnUsageInput {
            turn_uuid: turn.turn_uuid.clone(),
            ts: turn.ts,
            model: turn.model.clone(),
            usage: turn.usage,
            subagent_id: turn.subagent_id.clone(),
            agent_type: turn.agent_type.clone(),
            spawn_depth: turn.spawn_depth,
            parent_tool_use_id: turn.parent_tool_use_id.clone(),
        };
        let turns: Vec<TurnUsageInput> = turns.iter().map(turn).collect();
        ConversationUsageStore::new(connection).record_turns(&owner, &turns, now)
    }
}

fn developer_tools(parts: DevelopmentParts) -> Rc<dyn DevelopmentMethods> {
    let changes = parts.clone();
    Rc::new(DeveloperTools(DevIndexMethods::new(DevIndexParts {
        graph: Arc::new(Map(parts.clone())),
        turns: Arc::new(Ledger),
        stamps: Arc::clone(&parts.stamps),
        sync_work: Arc::new(|| LagMonitor::global().sync_work_by_label()),
        graph_changed: Arc::new(move |project_id| changes.graph_changed(project_id)),
        projects: parts,
    })))
}

#[tokio::test]
async fn a_development_build_seeds_the_index_and_builds_its_map() {
    let folder = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    app.project("p").unwrap();
    let (to_worker, messages) = unbounded_channel();
    let (sent, mut received) = unbounded_channel();
    let post = Arc::new(move |message| drop(sent.send(message)));
    let setup = WorkerSetup {
        development: Some(Box::new(developer_tools)),
        ..setup(folder.path())
    };
    let document = |id: &str, vector: [f32; 2]| {
        json!({
            "ref": {
                "corpus": "conversation", "docId": id, "sessionId": null, "taskId": null, "agentSessionId": id,
                "metaJson": null,
            },
            "chunks": [{
                "seq": 0, "text": id, "contentHash": id, "tokenEstimate": 1, "role": "user", "tsStart": 1,
                "tsEnd": 2, "turnUuidStart": null, "turnUuidEnd": null,
            }],
            "vectors": [vector], "status": "ok", "entryCount": 1,
        })
    };
    let turn = json!({
        "turnUuid": "t", "ts": 1, "model": "m",
        "usage": { "inputTokens": 1, "outputTokens": 2, "cacheCreationInputTokens": 0, "cacheReadInputTokens": 0 },
    });
    let asked = [
        ("dev.buildGraphNow", json!({ "projectId": "p" })),
        (
            "dev.writeDocuments",
            json!({
                "projectId": "p", "dimensions": 2, "modelTag": "m@2",
                "documents": [document("a", [1.0, 0.0]), document("b", [0.0, 1.0])],
            }),
        ),
        ("dev.buildGraphNow", json!({ "projectId": "p" })),
        (
            "dev.recordTurns",
            json!({
                "projectId": "p",
                "sessions": [{ "sessionId": "s", "turns": [turn], "indexedAt": "2026-01-01T00:00:00.000Z" }],
            }),
        ),
        ("dev.syncWork", json!({})),
        ("dev.no-such", json!({})),
        ("projects.summaries", json!({ "projectIds": ["p"] })),
    ];
    let work = async {
        let serving = spawn_local(serve(setup, messages, post));
        to_worker.send(init(app.paths())).unwrap();
        assert_eq!(next(&mut received).await["type"], "ready");
        let mut answers = Vec::new();
        for (id, (method, params)) in (1..).zip(asked) {
            to_worker.send(request(id, method, params)).unwrap();
            loop {
                let message = next(&mut received).await;
                let is_reply = message["type"] == "reply";
                answers.push(message);
                if is_reply {
                    break;
                }
            }
        }
        to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        assert_eq!(serving.await.unwrap(), Ok(()));
        answers
    };
    let answers = LocalSet::new().run_until(work).await;
    let [early, written, changed, built, recorded, work, unknown, summaries] = &*answers else {
        unreachable!("{answers:#?}")
    };
    assert_eq!((&early["ok"], &early["result"]), (&json!(true), &Value::Null));
    assert_eq!(written["result"], json!({ "chunks": 2, "pendingChunks": 0 }));
    assert_eq!(
        (&changed["event"], &changed["projectId"]),
        (&json!("graph-changed"), &json!("p"))
    );
    assert_eq!(built["result"]["nodes"], 2);
    assert_eq!(recorded["ok"], true);
    assert!(work["result"]["method:dev.writeDocuments"].is_object());
    assert_eq!(unknown["error"], "Unknown retrieval method: dev.no-such");
    assert_eq!(summaries["result"][0]["conversations"], 2);

    let project = app.project("p").unwrap();
    let turns = "SELECT session_id, turn_uuid FROM conversation_turn_usage";
    assert_eq!(
        query(&project, turns).unwrap(),
        json!([{ "session_id": "s", "turn_uuid": "t" }])
    );
    let kept = format!("SELECT count(*) AS kept FROM memory_meta WHERE key = '{PROJECTION_CACHE_KEY}'");
    assert_eq!(query(&project, &kept).unwrap(), json!([{ "kept": 1 }]));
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
