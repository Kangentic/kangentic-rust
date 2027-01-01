//! What a development build adds to the search worker, against recordings of the original. The recorder has no
//! `sqlite-vec`, and here are its real tables: what is in them has to be the same.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_database::{Stamps, project_in_memory};
use kangentic_devtools::seed;
use kangentic_devtools_screens::worker::{
    DevIndexError, DevIndexMethods, DevIndexParts, GraphPass, MirrorIndex, SessionTurns,
    TurnLedger, TurnUsageInput, TurnUsageOwner, WriteDocuments, WrittenChunks,
};
use kangentic_port_fixtures::load;
use kangentic_retrieval_index::store::EmbeddingSignature;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::vec::load_vec_extension;
use kangentic_retrieval_index::types::ChunkInput;
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_run_guard::RunRefused;
use kangentic_shared_types::{KnowledgeGraphProjection, Number, TranscriptTurnUsage};
use rusqlite::Connection;
use rusqlite::types::ValueRef;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use tempfile::TempDir;

/// The time the recordings were made at.
struct RecordedStamps;

impl Stamps for RecordedStamps {
    fn now(&self) -> String {
        "2026-12-24T09:08:07.654Z".to_owned()
    }

    fn new_id(&self) -> String {
        static MADE: AtomicU32 = AtomicU32::new(0);
        format!("id-{}", MADE.fetch_add(1, Ordering::Relaxed))
    }
}

#[derive(Clone)]
struct Shared(Arc<Mutex<Connection>>);

impl Shared {
    fn new(has_vectors: bool) -> Self {
        let connection = project_in_memory(&RecordedStamps).unwrap();
        if has_vectors {
            load_vec_extension(&connection).unwrap();
        }
        Self(Arc::new(Mutex::new(connection)))
    }
}

impl IndexDatabase for Shared {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        work(&self.0.lock().unwrap())
    }
}

/// The one project there is.
impl ProjectDatabases for Shared {
    type Database = Self;

    fn open(&self, project_id: &str) -> Option<Self> {
        (project_id == "p1").then(|| self.clone())
    }
}

/// The graph and the turns, which only note what they are asked.
#[derive(Default)]
struct Noted {
    notes: Mutex<Vec<Value>>,
    graph: Option<KnowledgeGraphProjection>,
}

impl Noted {
    fn note(&self, note: Value) {
        self.notes.lock().unwrap().push(note);
    }
}

#[async_trait]
impl GraphPass for Noted {
    async fn run(
        &self,
        project_id: &str,
        embedding: EmbeddingSignature,
    ) -> Result<Option<KnowledgeGraphProjection>, IndexError> {
        assert_eq!(project_id, "p1");
        let dimensions = Number::new(embedding.dimensions);
        self.note(json!(["run", embedding.model_tag, dimensions, 1]));
        Ok(self.graph.clone())
    }

    fn write_cache(
        &self,
        _: &Connection,
        projection: &KnowledgeGraphProjection,
    ) -> Result<(), IndexError> {
        self.note(json!([
            "cache",
            projection.nodes.len(),
            projection.edges.len()
        ]));
        Ok(())
    }
}

impl TurnLedger for Noted {
    fn record_turns(
        &self,
        _: &Connection,
        owner: &TurnUsageOwner,
        turns: &[TurnUsageInput],
        now: &str,
    ) -> Result<(), IndexError> {
        self.note(json!(["turns", owner, turns, now]));
        Ok(())
    }
}

/// A graph with this many nodes and links.
fn graph(nodes: usize, edges: usize) -> KnowledgeGraphProjection {
    let node = json!({
        "docKey": "conversation::a", "x": 0, "y": 0, "z": 0, "chunkCount": 1, "title": null, "sessionId": null,
        "taskId": null, "displayId": null, "agent": null, "model": null, "effort": null, "durationMs": null,
        "costUsd": null, "tokens": null, "lastActivityMs": null, "outcome": null,
        "clusters": { "coarse": 0, "balanced": 0, "fine": 0 },
    });
    let edge = json!({ "source": 0, "target": 1, "similarity": 0.5 });
    serde_json::from_value(json!({
        "nodes": vec![node; nodes], "clusterings": [], "edges": vec![edge; edges], "nodeNeighbors": [],
        "signature": "", "modelTag": "m@2", "dimensions": 2, "storageBytes": 0, "builtAt": "",
    }))
    .unwrap()
}

fn methods(database: &Shared, noted: &Arc<Noted>) -> DevIndexMethods<Shared> {
    let changes = Arc::clone(noted);
    DevIndexMethods::new(DevIndexParts {
        projects: database.clone(),
        graph: Arc::clone(noted) as Arc<dyn GraphPass>,
        turns: Arc::clone(noted) as Arc<dyn TurnLedger>,
        stamps: Arc::new(RecordedStamps),
        sync_work: Arc::new(IndexMap::new),
        graph_changed: Arc::new(move |project_id| {
            changes.note(json!(["graph-changed", project_id]))
        }),
    })
}

/// The rows of a query, as better-sqlite3 returns them.
fn rows(connection: &Connection, sql: &str) -> Value {
    let mut statement = connection.prepare(sql).unwrap();
    let columns: Vec<String> = statement.column_names().map(str::to_owned).collect();
    let rows = statement.query_map([], |row| {
        let mut members = Map::new();
        for (index, column) in columns.iter().enumerate() {
            let value = match row.get_ref(index)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(number) => json!(number),
                ValueRef::Real(number) => json!(Number::new(number)),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(bytes) => json!(bytes),
            };
            members.insert(column.clone(), value);
        }
        Ok(Value::Object(members))
    });
    Value::Array(rows.unwrap().map(Result::unwrap).collect())
}

const TABLES: [&str; 3] = [
    "memory_vec_conversation",
    "memory_vec_task",
    "memory_vec_code",
];

fn contents(connection: &Connection) -> Value {
    let made = |table: &&str| {
        let sql = "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?";
        connection.prepare(sql).unwrap().exists([table]).unwrap()
    };
    let vectors: IndexMap<&str, Value> = TABLES
        .into_iter()
        .filter(made)
        .map(|table| {
            let sql = format!("SELECT rowid AS id, embedding FROM {table} ORDER BY rowid");
            (table, rows(connection, &sql))
        })
        .collect();
    json!({
        "chunks": rows(connection, "SELECT * FROM memory_chunks ORDER BY id"),
        "states": rows(connection, "SELECT * FROM memory_index_state ORDER BY corpus, doc_id"),
        "meta": rows(connection, "SELECT key, value FROM memory_meta WHERE key LIKE 'vec%' ORDER BY key"),
        "vectors": vectors,
    })
}

#[derive(Deserialize)]
struct Graph {
    nodes: Vec<Value>,
    edges: Vec<Value>,
}

#[derive(Deserialize)]
struct Source {
    documents: Value,
    sql: Option<String>,
}

#[derive(Deserialize)]
struct World {
    vectors: Option<bool>,
    source: Option<Source>,
    graph: Option<Graph>,
}

/// The index to copy from, as a file. The extension writes its vectors, and the file is a copy of the whole.
async fn source_file(source: Source, folder: &TempDir) -> String {
    let database = Shared::new(true);
    let write = json!({ "projectId": "p1", "dimensions": 2, "modelTag": "m@2", "documents": source.documents });
    let methods = methods(&database, &Arc::default());
    methods
        .handle(WriteDocuments::METHOD, write)
        .await
        .unwrap()
        .unwrap();
    let file = folder
        .path()
        .join("source.db")
        .to_string_lossy()
        .into_owned();
    let connection = database.0.lock().unwrap();
    connection
        .execute_batch(source.sql.as_deref().unwrap_or_default())
        .unwrap();
    connection.execute("VACUUM INTO ?", [&file]).unwrap();
    file
}

#[tokio::test]
async fn the_methods_write_what_the_original_writes() {
    for case in load(env!("CARGO_MANIFEST_DIR"), "worker-methods") {
        let world: World = case.argument(0);
        let folder = tempfile::tempdir().unwrap();
        let source = match world.source {
            Some(source) => Some(source_file(source, &folder).await),
            None => None,
        };
        let database = Shared::new(world.vectors.unwrap_or(true));
        let noted = Arc::new(Noted {
            graph: world
                .graph
                .map(|found| graph(found.nodes.len(), found.edges.len())),
            ..Noted::default()
        });
        let methods = methods(&database, &noted);
        let mut answers = Vec::new();
        for (method, mut params) in case.argument::<Vec<(String, Value)>>(1) {
            if let Some(file) = &source {
                params["sourceDbPath"] = json!(file);
            }
            let mut answer = match methods.handle(&method, params).await.unwrap() {
                Ok(answer) => answer,
                Err(error) => json!({ "error": error.to_string() }),
            };
            if let Some(elapsed) = answer.get_mut("elapsedMs") {
                *elapsed = json!(0);
            }
            answers.push(answer);
        }
        let mut written = json!({ "answers": answers, "notes": *noted.notes.lock().unwrap() });
        let contents = contents(&database.0.lock().unwrap());
        let members = written.as_object_mut().unwrap();
        members.extend(contents.as_object().unwrap().clone());
        case.assert_returns(&written);
    }
}

fn mirror_from(source_db_path: String) -> MirrorIndex {
    MirrorIndex {
        project_id: "p1".to_owned(),
        source_db_path,
        source_name: "Real".to_owned(),
        dimensions: Number::new(2.0),
        model_tag: "m@2".to_owned(),
        documents: Vec::new(),
    }
}

/// The original copies from there. The file is not one the app has, so nothing of it is touched either way.
#[tokio::test]
async fn an_index_of_the_daily_app_is_never_opened() {
    let (variable, below) = if cfg!(windows) {
        ("APPDATA", vec![])
    } else if cfg!(target_os = "macos") {
        ("HOME", vec!["Library", "Application Support"])
    } else {
        ("HOME", vec![".config"])
    };
    let Some(settings) = std::env::var_os(variable) else {
        return;
    };
    let mut file = std::path::PathBuf::from(settings);
    file.extend(below);
    file.extend(["kangentic", "projects", "never-made-by-a-test.db"]);
    let methods = methods(&Shared::new(true), &Arc::default());
    let refused = methods
        .mirror_index(mirror_from(file.to_string_lossy().into_owned()))
        .await;
    assert!(
        matches!(
            refused,
            Err(DevIndexError::LiveData(RunRefused::LiveDataDir { .. }))
        ),
        "{refused:?}"
    );
}

#[tokio::test]
async fn a_missing_file_and_a_project_the_worker_does_not_know_are_errors() {
    let folder = tempfile::tempdir().unwrap();
    let methods = methods(&Shared::new(true), &Arc::default());
    let missing = folder
        .path()
        .join("missing.db")
        .to_string_lossy()
        .into_owned();
    let error = methods
        .mirror_index(mirror_from(missing))
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "unable to open database file");
    // better-sqlite3 looks for the folder itself, which the recorder has no way to miss.
    let missing = folder.path().join("nowhere").join("missing.db");
    let missing = mirror_from(missing.to_string_lossy().into_owned());
    let error = methods.mirror_index(missing).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Cannot open database because the directory does not exist"
    );
    let error = methods.build_graph_now("p2").await.unwrap_err();
    assert!(matches!(error, DevIndexError::NoDatabase), "{error:?}");
    assert!(methods.handle("index.sweep", json!({})).await.is_none());
}

/// The seeds are made in `kangentic-devtools`, which has types of its own for them.
#[test]
fn a_seed_is_sent_as_the_original_sends_it() {
    let chunk = ChunkInput {
        seq: 0,
        text: "text".to_owned(),
        content_hash: "hash".to_owned(),
        token_estimate: 1,
        role: "user".to_owned(),
        ts_start: None,
        ts_end: None,
        turn_uuid_start: None,
        turn_uuid_end: None,
    };
    let write = WriteDocuments::from(seed::WriteDocuments {
        project_id: "p1".to_owned(),
        dimensions: 2,
        model_tag: "m@2".to_owned(),
        documents: vec![seed::SeedDocument {
            corpus: "conversation",
            agent_session_id: "agent".to_owned(),
            session_id: "session".to_owned(),
            task_id: "task".to_owned(),
            meta_json: "{}".to_owned(),
            chunks: vec![chunk.clone()],
            vectors: vec![Some(vec![0.5, 1.0])],
        }],
    });
    assert_eq!(
        serde_json::to_value(write).unwrap(),
        json!({
            "projectId": "p1", "dimensions": 2, "modelTag": "m@2",
            "documents": [{
                "ref": {
                    "corpus": "conversation", "docId": "agent", "sessionId": "session", "taskId": "task",
                    "agentSessionId": "agent", "metaJson": "{}",
                },
                "chunks": [chunk], "vectors": [[0.5, 1.0]], "status": "ok", "entryCount": 1,
            }],
        })
    );
    let usage = TranscriptTurnUsage {
        input_tokens: Number::new(1.0),
        output_tokens: Number::new(2.0),
        cache_creation_input_tokens: Number::new(3.0),
        cache_read_input_tokens: Number::new(4.0),
    };
    let turns = SessionTurns::from(seed::SeededTurns {
        session_id: "s1".to_owned(),
        turns: vec![seed::SeededTurn {
            turn_uuid: "u1".to_owned(),
            ts: 5,
            model: None,
            usage,
        }],
        indexed_at: "now".to_owned(),
    });
    assert_eq!(
        serde_json::to_value(turns).unwrap(),
        json!({
            "sessionId": "s1", "turns": [{ "turnUuid": "u1", "ts": 5, "model": null, "usage": usage }],
            "indexedAt": "now",
        })
    );
}

#[test]
fn a_copied_index_is_asked_for_by_the_names_of_the_original() {
    let mirror = MirrorIndex::from(seed::MirrorIndex {
        project_id: "p1".to_owned(),
        source_database: "/source.db".to_owned(),
        source_name: "source".to_owned(),
        dimensions: Number::new(2.0),
        model_tag: "m@2".to_owned(),
        documents: vec![seed::MirrorDocument {
            doc_id: "doc".to_owned(),
            preview_session_id: "session".to_owned(),
            preview_task_id: "task".to_owned(),
            pending: 3,
        }],
    });
    assert_eq!(
        serde_json::to_value(mirror).unwrap(),
        json!({
            "projectId": "p1", "sourceDbPath": "/source.db", "sourceName": "source",
            "dimensions": 2, "modelTag": "m@2",
            "documents": [{
                "docId": "doc", "previewSessionId": "session", "previewTaskId": "task", "pending": 3,
            }],
        })
    );
    let written = seed::WrittenChunks::from(WrittenChunks {
        chunks: 5,
        pending_chunks: 2,
    });
    assert_eq!((written.chunks, written.pending_chunks), (5, 2));
}

/// A message with parameters that are not the ones of its method is refused and changes nothing.
#[tokio::test]
async fn refuses_a_message_it_cannot_read() {
    let database = Shared::new(true);
    let methods = methods(&database, &Arc::default());
    let before = contents(&database.0.lock().unwrap());
    for method in [
        "dev.writeDocuments",
        "dev.mirrorIndex",
        "dev.buildGraphNow",
        "dev.purgeCorpora",
        "dev.recordTurns",
    ] {
        let answered = methods.handle(method, Value::Null).await;
        assert!(matches!(answered, Some(Err(_))), "{method}: {answered:?}");
    }
    assert_eq!(contents(&database.0.lock().unwrap()), before);
}
