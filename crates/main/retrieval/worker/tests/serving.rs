//! The worker's loop, asked what only its real process has. A program of its own, because the observer of long
//! writes is one for the whole process, and the worker that started last has it.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod common;

use std::future::ready;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use common::process::{init, owner, paths, request, setup};
use futures_util::future::LocalBoxFuture;
use kangentic_config::databases::ConnectionClosed;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::worker::worker_messages::{FromWorkerMessage, ToWorkerMessage};
use kangentic_retrieval_worker::error::WorkerError;
use kangentic_retrieval_worker::worker::development::DevelopmentMethods;
use kangentic_retrieval_worker::worker::process::serve;
use serde_json::{Value, json};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};
use tokio::task::{LocalSet, spawn_local};
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// The messages this thread writes to the log.
#[derive(Clone, Default)]
struct Lines(Arc<Mutex<Vec<String>>>);

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, _: &Field, value: &dyn std::fmt::Debug) {
        self.0 = format!("{}{value:?}", self.0);
    }
}

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(String::new());
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// A method that was under way when its project was closed, and so finds the database shut.
struct FindsItShut;

impl DevelopmentMethods for FindsItShut {
    fn handle<'a>(
        &'a self,
        _: &'a str,
        _: Value,
    ) -> LocalBoxFuture<'a, Option<Result<Value, WorkerError>>> {
        let shut = IndexError::from(ConnectionClosed);
        Box::pin(ready(Some(Err(shut.into()))))
    }
}

async fn next(messages: &mut UnboundedReceiver<FromWorkerMessage>) -> Value {
    let message = tokio::time::timeout(Duration::from_secs(60), messages.recv());
    json!(message.await.unwrap().unwrap())
}

/// The answer to this request. What else the worker sent meanwhile goes into `heard`.
async fn reply(
    messages: &mut UnboundedReceiver<FromWorkerMessage>,
    id: u64,
    heard: &mut Vec<Value>,
) -> Value {
    loop {
        let message = next(messages).await;
        if message["type"] == "reply" && message["id"] == id {
            return message;
        }
        heard.push(message);
    }
}

#[tokio::test]
async fn the_app_hears_what_only_the_workers_process_knows() {
    let log = Lines::default();
    kangentic_port_fixtures::keep_every_line();
    let _listening = tracing::subscriber::set_default(log.clone());
    let folder = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    app.project("p").unwrap();
    app.project("q").unwrap();

    let mut worker_setup = setup(folder.path());
    worker_setup.development = Some(Box::new(|_| Rc::new(FindsItShut)));
    let (to_worker, messages) = unbounded_channel();
    let (sent, mut received) = unbounded_channel();
    let post = Arc::new(move |message| drop(sent.send(message)));

    let work = async {
        let serving = spawn_local(serve(worker_setup, messages, post));
        // In three cases what this worker does is its own choice, and no recording holds it: a request before
        // the first word, a second first word, and a wrong parameter. The app sends none of the three.
        //
        // The first: what comes before the first word is not answered.
        to_worker
            .send(request(1, "db.checkpoint", json!({ "projectIds": [] })))
            .unwrap();
        to_worker
            .send(ToWorkerMessage::Init {
                projects_dir: app.paths().projects_dir().to_string_lossy().into_owned(),
                app_nap_held: true,
            })
            .unwrap();
        let mut states = Vec::new();
        loop {
            let message = next(&mut received).await;
            if message["type"] == "ready" {
                break;
            }
            assert_eq!(message["type"], "appNapState", "{message}");
            states.push(message["state"].as_str().unwrap().to_owned());
        }
        if cfg!(target_os = "macos") {
            assert_eq!(states, ["none", "held"]);
        } else {
            assert_eq!(states, ["unsupported"]);
        }
        // The second: another first word changes nothing, not even the folder.
        to_worker.send(init(&paths(other.path()))).unwrap();

        let mut heard = Vec::new();
        let mut last_id = 1;
        let mut send = |method: &str, params: Value| {
            last_id += 1;
            to_worker.send(request(last_id, method, params)).unwrap();
            last_id
        };

        let id = send("appNap.selfCheck", json!({}));
        let checked = reply(&mut received, id, &mut heard).await;
        let outcome = if cfg!(target_os = "macos") {
            "passed"
        } else {
            "unsupported"
        };
        assert_eq!(checked["result"]["outcome"], outcome);

        // The third: a wrong parameter is refused with the words of the parser.
        let id = send("db.checkpoint", json!({ "projectIds": 3 }));
        let refused = reply(&mut received, id, &mut heard).await;
        assert_eq!(refused["errorName"], "Error");
        let text = refused["error"].as_str().unwrap();
        assert!(text.contains("invalid type"), "{text}");

        let logs = folder.path().join("logs");
        std::fs::create_dir_all(logs.join("s")).unwrap();
        let start = json!({ "ts": 0, "type": "tool_start", "tool": "Read", "toolId": "r" });
        let end = json!({ "ts": 300, "type": "tool_end", "tool": "Read", "toolId": "r" });
        std::fs::write(logs.join("s/events.jsonl"), format!("{start}\n{end}\n")).unwrap();
        let params = json!({ "sessionsDir": logs.to_string_lossy(), "sessionIds": ["s"] });
        let id = send("sessions.replayToolBreakdowns", params);
        let replayed = reply(&mut received, id, &mut heard).await;
        assert_eq!(
            replayed["result"]["breakdowns"]["s"],
            json!([{ "toolName": "Read", "callCount": 1, "totalDurationMs": 300, "interruptedCount": 0 }])
        );

        // A copy that did the same as the one before is not logged again.
        for _ in 0..2 {
            let id = send("db.checkpoint", json!({ "projectIds": ["p"] }));
            reply(&mut received, id, &mut heard).await;
        }
        let copies: Vec<String> = log
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|line| line.contains("[retrieval] checkpoint p: WAL "))
            .cloned()
            .collect();
        assert_eq!(copies.len(), 1, "{copies:?}");

        // A write that holds the database for a second is told. Each one is twice the work of the last.
        let mut rows = 1_u64 << 20;
        let held = loop {
            assert!(rows < 1 << 32, "no write was long enough");
            app.project("q")
                .unwrap()
                .execute_batch(&format!(
                    "DROP TRIGGER IF EXISTS slow;
                     CREATE TRIGGER slow AFTER INSERT ON memory_task_summaries BEGIN
                       SELECT count(*) FROM (WITH RECURSIVE n(x) AS
                         (VALUES (1) UNION ALL SELECT x + 1 FROM n WHERE x < {rows}) SELECT x FROM n);
                     END"
                ))
                .unwrap();
            let row = json!({
                "taskId": format!("t{rows}"), "summary": "s", "inputHash": "h", "agent": "a",
                "model": null, "effort": null, "createdAt": "2026-01-01T00:00:00.000Z",
            });
            let mut meanwhile = Vec::new();
            let id = send("summary.save", json!({ "projectId": "q", "rows": [row] }));
            assert_eq!(reply(&mut received, id, &mut meanwhile).await["result"], 1);
            let told = meanwhile
                .into_iter()
                .find(|message| message["type"] == "write-hold");
            if let Some(told) = told {
                break told["heldMs"].as_f64().unwrap();
            }
            rows *= 2;
        };
        assert!(held >= 1_000.0, "{held}");

        // A conversation of a project that is not there, or of an agent nobody knows.
        let facts = json!({ "sessionType": "nobody", "agentSessionId": "a", "cwd": "/w" });
        let locate = json!({
            "projectId": "gone", "request": { "sessionId": "s", "turnUuid": "u" }, "remoteTargets": [],
        });
        let id = send("transcript.locate", locate);
        let located = reply(&mut received, id, &mut heard).await;
        let located: Value = serde_json::from_str(located["result"].as_str().unwrap()).unwrap();
        assert_eq!(located, json!({ "status": "not_found" }));
        let timeline = |project: &str| {
            json!({
                "projectId": project, "request": { "conversationId": "c" }, "remoteTargets": [],
            })
        };
        let id = send("transcript.timeline", timeline("gone"));
        let unavailable = reply(&mut received, id, &mut heard).await;
        assert_eq!(unavailable["result"]["status"], "unavailable");
        for (method, params) in [
            (
                "transcript.latestTurnMessages",
                json!({ "facts": facts, "remoteTargets": [] }),
            ),
            (
                "transcript.recapTail",
                json!({ "projectId": "gone", "agentSessionId": "c", "maxChars": 100 }),
            ),
        ] {
            let id = send(method, params);
            let nothing = reply(&mut received, id, &mut heard).await;
            assert_eq!(
                (&nothing["ok"], &nothing["result"]),
                (&json!(true), &Value::Null),
                "{method}"
            );
        }

        // An archive that cannot be read is said to the app, as the database says it.
        app.project("p")
            .unwrap()
            .execute_batch(
                "PRAGMA foreign_keys = OFF;
                 INSERT INTO sessions
                   (id, task_id, session_type, agent_session_id, command, cwd, started_at)
                   VALUES ('s', 't', 'claude_agent', 'c', 'c', '/w', '2026-01-01T00:00:00.000Z');
                 PRAGMA foreign_keys = ON;
                 ALTER TABLE transcript_archive_state RENAME COLUMN revision TO renamed",
            )
            .unwrap();
        let page = json!({
            "projectId": "p", "remoteTargets": [],
            "request": { "conversationId": "c", "direction": "around", "position": 0 },
        });
        let id = send("transcript.page", page);
        let failed = reply(&mut received, id, &mut heard).await;
        assert_eq!(failed["ok"], false, "{failed}");
        let text = failed["error"].as_str().unwrap();
        assert!(text.contains("revision"), "{text}");

        let id = send("project.close", json!({ "projectId": "p" }));
        reply(&mut received, id, &mut heard).await;
        let id = send("dev.anything", json!({ "projectId": "p" }));
        let shut = reply(&mut received, id, &mut heard).await;
        assert_eq!(shut["error"], "Project p was closed for deletion");

        to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        assert_eq!(serving.await.unwrap(), Ok(()));
    };
    LocalSet::new().run_until(work).await;
}

/// An app that goes, or says to stop, before its first word.
#[tokio::test]
async fn a_worker_that_was_never_told_where_to_look_just_ends() {
    for says_stop in [true, false] {
        let folder = tempfile::tempdir().unwrap();
        let (to_worker, messages) = unbounded_channel();
        if says_stop {
            to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        } else {
            drop(to_worker);
        }
        let post = Arc::new(|message| unreachable!("it sent {message:?}"));
        let served = serve(setup(folder.path()), messages, post).await;
        assert_eq!(served, Ok(()), "{says_stop}");
    }
}
