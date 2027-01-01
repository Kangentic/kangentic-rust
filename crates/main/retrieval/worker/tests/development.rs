//! The developer tools' own methods in the worker, as the program of a development build hands them in.
//!
//! It has a program of its own, because the worker sets hooks for every database of its process.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod common;

use std::rc::Rc;
use std::sync::Arc;

use async_trait::async_trait;
use common::process::{init, next, owner, request, setup};
use common::query;
use futures_util::future::LocalBoxFuture;
use kangentic_devtools_screens::worker::{
    self as dev, DevIndexError, DevIndexMethods, DevIndexParts, GraphPass, TurnLedger,
};
use kangentic_diagnostics::lag::event_loop_lag::LagMonitor;
use kangentic_retrieval_index::store::EmbeddingSignature;
use kangentic_retrieval_index::store::connection::IndexError;
use kangentic_retrieval_index::worker::worker_messages::ToWorkerMessage;
use kangentic_retrieval_worker::conversation::usage::{
    ConversationUsageStore, TurnUsageInput, TurnUsageOwner,
};
use kangentic_retrieval_worker::error::WorkerError;
use kangentic_retrieval_worker::graph::projection::PROJECTION_CACHE_KEY;
use kangentic_retrieval_worker::worker::development::{DevelopmentMethods, DevelopmentParts};
use kangentic_retrieval_worker::worker::process::{WorkerSetup, serve};
use kangentic_shared_types::KnowledgeGraphProjection;
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tokio::sync::mpsc::unbounded_channel;
use tokio::task::{LocalSet, spawn_local};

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

/// A map that is built in the background rests 50 ms before each document. With this many it takes longer than
/// `TOO_LONG_MS`, and one that never rests stays far below that on a slow computer too.
const DOCUMENTS: usize = 240;
const TOO_LONG_MS: f64 = 10_000.0;

/// A worker sets hooks for its whole process, and the one that started last takes them down when it ends. So one runs
/// at a time, or the end of one stops what another counts.
static ONE_WORKER: Mutex<()> = Mutex::const_new(());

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
    let _one = ONE_WORKER.lock().await;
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
    let document = |number: usize| {
        let id = format!("document {number}");
        let vector = if number.is_multiple_of(2) {
            [1.0, 0.0]
        } else {
            [0.0, 1.0]
        };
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
    let documents: Vec<Value> = (0..DOCUMENTS).map(document).collect();
    let asked = [
        ("dev.buildGraphNow", json!({ "projectId": "p" })),
        (
            "dev.writeDocuments",
            json!({
                "projectId": "p", "dimensions": 2, "modelTag": "m@2",
                "documents": documents,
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
            // The app writes the same file meanwhile, and what works in the background then rests longer.
            let write = "CREATE TABLE IF NOT EXISTS board (at); INSERT INTO board VALUES (1)";
            app.project("p").unwrap().execute_batch(write).unwrap();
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
        // A map that cannot be built says why to whoever asked for it.
        app.project("p")
            .unwrap()
            .execute_batch("ALTER TABLE memory_doc_sums RENAME TO renamed")
            .unwrap();
        let again = request(100, "dev.buildGraphNow", json!({ "projectId": "p" }));
        to_worker.send(again).unwrap();
        let refused = loop {
            let message = next(&mut received).await;
            if message["type"] == "reply" {
                break message;
            }
        };
        assert_eq!(refused["ok"], false, "{refused}");
        let why = refused["error"].as_str().unwrap();
        assert!(why.contains("memory_doc_sums"), "{why}");
        to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        assert_eq!(serving.await.unwrap(), Ok(()));
        answers
    };
    let answers = LocalSet::new().run_until(work).await;
    let [
        early,
        written,
        changed,
        built,
        recorded,
        work,
        unknown,
        summaries,
    ] = &*answers
    else {
        unreachable!("{answers:#?}")
    };
    assert_eq!(
        (&early["ok"], &early["result"]),
        (&json!(true), &Value::Null)
    );
    assert_eq!(
        written["result"],
        json!({ "chunks": DOCUMENTS, "pendingChunks": 0 })
    );
    assert_eq!(
        (&changed["event"], &changed["projectId"]),
        (&json!("graph-changed"), &json!("p"))
    );
    assert_eq!(built["result"]["nodes"], DOCUMENTS);
    // Whoever pressed the button looks at an empty graph until then.
    let elapsed = built["result"]["elapsedMs"].as_f64().unwrap();
    assert!(elapsed < TOO_LONG_MS, "{elapsed} ms");
    assert_eq!(recorded["ok"], true);
    assert!(work["result"]["method:dev.writeDocuments"].is_object());
    assert_eq!(unknown["error"], "Unknown retrieval method: dev.no-such");
    assert_eq!(summaries["result"][0]["conversations"], DOCUMENTS);

    let project = app.project("p").unwrap();
    let turns = "SELECT session_id, turn_uuid FROM conversation_turn_usage";
    assert_eq!(
        query(&project, turns).unwrap(),
        json!([{ "session_id": "s", "turn_uuid": "t" }])
    );
    let kept =
        format!("SELECT count(*) AS kept FROM memory_meta WHERE key = '{PROJECTION_CACHE_KEY}'");
    assert_eq!(query(&project, &kept).unwrap(), json!([{ "kept": 1 }]));
}

/// Asks the worker's parts for a map of a named project and width.
struct Asks(DevelopmentParts);

impl DevelopmentMethods for Asks {
    fn handle<'a>(
        &'a self,
        _: &'a str,
        params: Value,
    ) -> LocalBoxFuture<'a, Option<Result<Value, WorkerError>>> {
        Box::pin(async move {
            let embedding = EmbeddingSignature {
                dimensions: params["dimensions"].as_f64().unwrap(),
                model_tag: "m@0".to_owned(),
            };
            let project = params["projectId"].as_str().unwrap();
            let built = self.0.build_map(project, embedding).await;
            Some(
                built
                    .map(|map| json!(map.is_some()))
                    .map_err(WorkerError::from),
            )
        })
    }
}

#[tokio::test]
async fn a_map_of_no_width_says_so_and_a_closed_project_gets_none() {
    let _one = ONE_WORKER.lock().await;
    let folder = tempfile::tempdir().unwrap();
    let app = owner(folder.path());
    app.project("p").unwrap();
    let (to_worker, messages) = unbounded_channel();
    let (sent, mut received) = unbounded_channel();
    let post = Arc::new(move |message| drop(sent.send(message)));
    let setup = WorkerSetup {
        development: Some(Box::new(|parts| {
            Rc::new(Asks(parts)) as Rc<dyn DevelopmentMethods>
        })),
        ..setup(folder.path())
    };
    let asked = [
        ("dev.map", json!({ "projectId": "p", "dimensions": 0 })),
        ("project.close", json!({ "projectId": "p" })),
        ("dev.map", json!({ "projectId": "p", "dimensions": 0 })),
    ];
    let work = async {
        let serving = spawn_local(serve(setup, messages, post));
        to_worker.send(init(app.paths())).unwrap();
        assert_eq!(next(&mut received).await["type"], "ready");
        let mut replies = Vec::new();
        for (id, (method, params)) in (1..).zip(asked) {
            to_worker.send(request(id, method, params)).unwrap();
            replies.push(loop {
                let message = next(&mut received).await;
                if message["type"] == "reply" {
                    break message;
                }
            });
        }
        to_worker.send(ToWorkerMessage::Shutdown).unwrap();
        assert_eq!(serving.await.unwrap(), Ok(()));
        replies
    };
    let replies = LocalSet::new().run_until(work).await;

    assert_eq!(replies[0]["ok"], false, "{replies:?}");
    let why = replies[0]["error"].as_str().unwrap();
    assert!(why.contains("dimension"), "{why}");
    // A database that does not open is no failure of the build.
    assert_eq!(replies[2]["ok"], true, "{replies:?}");
    assert_eq!(replies[2]["result"], false, "{replies:?}");
}
