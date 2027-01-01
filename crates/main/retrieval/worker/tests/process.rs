//! The worker's process: its messages over real databases in a folder of the test's own, and the process itself, which
//! is this test program started again.

use crate::common;

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use common::process::{init, next, owner, paths, request, setup};
use common::query;
use kangentic_activity_tracking::replay_tool_breakdowns;
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_retrieval_index::worker::retrieval_client::{
    RetrievalWorkerEvent, RetrievalWorkerLauncher as _, StartedRetrievalWorker,
};
use kangentic_retrieval_index::worker::worker_messages::{FromWorkerMessage, ToWorkerMessage};
use kangentic_retrieval_worker::launcher::SearchWorkerProgram;
use kangentic_retrieval_worker::worker::process::{
    SystemEventLogs, WrongFolder, run_search_worker, serve,
};
use serde_json::{Value, json};
use tokio::sync::mpsc::unbounded_channel;
use tokio::task::{LocalSet, spawn_local};

const SESSION: &str = "
    INSERT INTO swimlanes (id, name, position, created_at) VALUES ('w', 'Work', 0, '2026-01-01T00:00:00.000Z');
    INSERT INTO tasks (id, title, description, swimlane_id, position, created_at, updated_at)
        VALUES ('t', 'T', 'd', 'w', 0, '2026-01-01T00:00:00.000Z', '2026-01-01T00:00:00.000Z');
    INSERT INTO sessions (id, task_id, session_type, agent_session_id, command, cwd, started_at)
        VALUES ('s', 't', 'claude_agent', 'c', 'c', '/w', '2026-01-01T00:00:00.000Z');";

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
        let unknown =
            json!({ "type": null, "ok": false, "error": "Unknown retrieval method: no.such" });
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
        let made =
            "SELECT count(*) AS made FROM sqlite_master WHERE name = 'memory_vec_conversation'";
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

        // A request that panics fails alone, and under the name of any exception. No phone is paired here.
        app.project("p").unwrap().execute_batch(SESSION).unwrap();
        let window = json!({ "projectId": "p", "sessionId": "s", "remoteTargets": [] });
        let panicked = json!({
            "type": null, "ok": false, "errorName": "Error",
            "error": "internal error: entered unreachable code: no phone is paired",
        });
        assert_eq!(ask("transcript.window", window).await, panicked);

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

    // What waits before the app says to stop still does its first step, and so its write. The process ends as soon as
    // `serve` does, like this.
    let (to_worker, messages) = unbounded_channel();
    let row = json!({
        "taskId": "t", "summary": "It is kept.", "inputHash": "h", "agent": "a", "model": null, "effort": null,
        "createdAt": "2026-01-01T00:00:00.000Z",
    });
    to_worker.send(init(app.paths())).unwrap();
    to_worker
        .send(request(
            1,
            "summary.save",
            json!({ "projectId": "q", "rows": [row] }),
        ))
        .unwrap();
    to_worker.send(ToWorkerMessage::Shutdown).unwrap();
    let served = LocalSet::new()
        .run_until(serve(setup(folder.path()), messages, Arc::new(drop)))
        .await;
    assert_eq!(served, Ok(()));
    let kept = "SELECT count(*) AS kept FROM memory_task_summaries";
    assert_eq!(
        query(&app.project("q").unwrap(), kept).unwrap(),
        json!([{ "kept": 1 }])
    );
}

/// Gone, or there with something that keeps it shut. Without this the two look the same to the app.
#[tokio::test]
async fn it_says_whether_a_database_that_would_not_open_was_there() {
    let folder = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    app.project("p").unwrap();
    // A folder in the place of the file is there, and is no file to open.
    std::fs::create_dir(app.paths().project_database("shut")).unwrap();
    std::fs::write(app.paths().project_database("torn"), "torn".repeat(1_000)).unwrap();
    let (to_worker, messages) = unbounded_channel();
    let (sent, mut received) = unbounded_channel();
    let post = Arc::new(move |message| drop(sent.send(message)));
    let work = async {
        let serving = spawn_local(serve(setup(folder.path()), messages, post));
        to_worker.send(init(app.paths())).unwrap();
        assert_eq!(next(&mut received).await, json!({ "type": "ready" }));
        for (at, (project, code, exists)) in [
            ("gone", "SQLITE_CANTOPEN", json!(false)),
            ("shut", "SQLITE_CANTOPEN", json!(true)),
            // Any other failure says nothing of the file.
            ("torn", "SQLITE_NOTADB", Value::Null),
        ]
        .into_iter()
        .enumerate()
        {
            let read = json!({ "projectId": project, "read": "getEarliestTurnMs", "args": [] });
            let id = at as u64;
            to_worker.send(request(id, "usage.read", read)).unwrap();
            let reply = next(&mut received).await;
            assert_eq!(reply["id"], id, "{reply}");
            // Windows adds to the code that it is a folder.
            let told = reply["errorCode"].as_str().unwrap_or_default();
            assert!(told.starts_with(code), "{reply}");
            assert_eq!(reply["dbFileExists"], exists, "{reply}");
        }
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
    let start =
        |ts, tool, id| json!({ "ts": ts, "type": "tool_start", "tool": tool, "toolId": id });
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
        let log: String = events
            .iter()
            .map(|event| format!("{event}{line_end}"))
            .collect();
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
    let replayed =
        replay_tool_breakdowns(&SystemEventLogs, folder.path(), &asked.map(str::to_owned));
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

const WORKER: &str = "process::the_worker_itself";

fn launch_real_worker(folder: &Path, kills: bool) -> StartedRetrievalWorker {
    let arguments = ["--exact", WORKER, "--ignored", "--nocapture"].map(Into::into);
    let program = SearchWorkerProgram {
        program: std::env::current_exe().unwrap(),
        // The test program takes it for the name of one more test.
        arguments: arguments.into_iter().chain([folder.into()]).collect(),
        runtime: tokio::runtime::Handle::current(),
        kills,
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
    let mut worker = launch_real_worker(folder.path(), true);
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    worker.process.post(init(app.paths()));
    worker.process.post(request(
        7,
        "projects.summaries",
        json!({ "projectIds": ["p"] }),
    ));
    loop {
        if let RetrievalWorkerEvent::Message(FromWorkerMessage::Reply(reply)) =
            next_event(&mut worker).await
        {
            assert_eq!((reply.id, reply.ok), (7, true));
            break;
        }
    }
    // What it answered last still comes.
    worker.process.post(request(8, "no.such", json!({})));
    worker.process.post(ToWorkerMessage::Shutdown);
    let mut replies = Vec::new();
    loop {
        match next_event(&mut worker).await {
            RetrievalWorkerEvent::Message(FromWorkerMessage::Reply(reply)) => {
                replies.push(reply.id)
            }
            RetrievalWorkerEvent::Exited(code) => {
                assert_eq!((replies, code), (vec![8], Some(0)));
                break;
            }
            _ => {}
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the VM"]
async fn a_real_worker_refuses_another_folder_and_can_be_killed() {
    let (folder, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let mut worker = launch_real_worker(folder.path(), true);
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    worker.process.post(init(&paths(other.path())));
    assert_eq!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(1))
    );

    let mut worker = launch_real_worker(folder.path(), true);
    worker.process.kill();
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    assert!(matches!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(_))
    ));

    // Where nothing may be killed, a closed input ends it.
    let mut worker = launch_real_worker(folder.path(), false);
    worker.process.kill();
    assert_eq!(next_event(&mut worker).await, RetrievalWorkerEvent::Spawned);
    assert_eq!(
        next_event(&mut worker).await,
        RetrievalWorkerEvent::Exited(Some(0))
    );
}
