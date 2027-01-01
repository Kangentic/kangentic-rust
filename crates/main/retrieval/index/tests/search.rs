//! Searches over an index with vectors in the real `sqlite-vec`, against recordings of the original, and the
//! ranking of what they find.

use crate::common;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Deref;
use std::sync::Arc;

use common::{Model, RecordedStamps, Shared, Timeline, as_f32, no_timer};
use indexmap::IndexMap;
use kangentic_port_fixtures::{Case, load};
use kangentic_retrieval_index::search::memory_search::{
    ConversationSearch, ProjectRef, mark_range, search_conversation_memory,
};
use kangentic_retrieval_index::search::related_work::{
    CodePassage, ConversationOwners, ProjectNodes, Ranked, RelatedQuestion, RelatedWorkNode,
    RelatedWorkRecordTask, RelatedWorkTools, RollUp, board_record_tasks, code_floor_for,
    related_keyword_query, roll_up_related_work, search_related_work, search_related_work_across,
    select_code_passages, select_handed_tasks,
};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::vec::load_vec_extension;
use kangentic_retrieval_index::store::{EmbeddingWrite, RetrievalStore};
use kangentic_retrieval_index::types::{ChunkInput, ChunkPlacement, CorpusDocumentRef, Embedder};
use kangentic_shared_types::Number;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

fn cases(name: &str) -> Vec<Case> {
    load(env!("CARGO_MANIFEST_DIR"), name)
}

#[derive(Deserialize)]
struct Piece {
    text: String,
    vector: Option<Vec<f64>>,
    at: Option<Number>,
    uuid: Option<String>,
    role: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    corpus: String,
    doc_id: String,
    session_id: Option<String>,
    task_id: Option<String>,
    pieces: Vec<Piece>,
}

/// A project of a recording.
#[derive(Deserialize)]
struct World {
    id: String,
    sql: String,
    model: String,
    docs: Vec<Doc>,
}

fn write(connection: &Connection, doc: &Doc, model: &str) {
    let store = RetrievalStore::new(connection);
    let hash = |seq: usize| format!("{} {seq}", doc.doc_id);
    let document = CorpusDocumentRef {
        corpus: doc.corpus.clone(),
        doc_id: doc.doc_id.clone(),
        session_id: doc.session_id.clone(),
        task_id: doc.task_id.clone(),
        agent_session_id: None,
        meta_json: None,
    };
    let chunk = |(seq, piece): (usize, &Piece)| ChunkInput {
        seq: i64::try_from(seq).unwrap(),
        text: piece.text.clone(),
        content_hash: hash(seq),
        token_estimate: 1,
        role: piece.role.clone().unwrap_or_else(|| "user".to_owned()),
        ts_start: piece.at,
        ts_end: None,
        turn_uuid_start: piece.uuid.clone(),
        turn_uuid_end: None,
    };
    let chunks: Vec<ChunkInput> = doc.pieces.iter().enumerate().map(chunk).collect();
    let written = store
        .upsert_document(&document, &chunks, 0, &RecordedStamps)
        .unwrap();
    let mut rows = Vec::new();
    for (seq, piece) in doc.pieces.iter().enumerate() {
        if let Some(vector) = &piece.vector {
            rows.push(EmbeddingWrite {
                chunk_id: written.inserted_ids[seq],
                vector: as_f32(vec![vector.clone()]).remove(0),
                content_hash: hash(seq),
            });
        }
    }
    store.write_embeddings(&rows, model).unwrap();
}

#[derive(Clone)]
struct Project(Arc<Shared>);

impl Deref for Project {
    type Target = Shared;

    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl IndexDatabase for Project {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        self.0.with(work)
    }
}

/// The projects of a case. One it does not have cannot be opened.
struct Worlds(HashMap<String, Project>);

impl Worlds {
    fn new(worlds: Vec<World>) -> Self {
        let open = |world: World| {
            let project = Project(Arc::new(Shared::project()));
            project.on(|connection| {
                load_vec_extension(connection).unwrap();
                connection.execute_batch(&world.sql).unwrap();
                RetrievalStore::new(connection).ensure_vec_table(4);
                for doc in &world.docs {
                    write(connection, doc, &world.model);
                }
            });
            (world.id, project)
        };
        Self(worlds.into_iter().map(open).collect())
    }
}

impl ProjectDatabases for Worlds {
    type Database = Project;

    fn open(&self, project_id: &str) -> Option<Project> {
        self.0.get(project_id).cloned()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordedModel {
    model_tag: String,
    noise_floor: f64,
    vectors: Value,
}

impl RecordedModel {
    fn open(self) -> Model {
        Model::new(&self.model_tag, 4, self.noise_floor, self.vectors)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConversationInput {
    query: String,
    projects: Vec<String>,
    model: Option<RecordedModel>,
    embed_wait_ms: Option<u64>,
    task_id: Option<String>,
    k: Option<usize>,
}

fn agent_name(session_type: &str) -> Option<String> {
    match session_type {
        "claude_agent" => Some("Claude Code".to_owned()),
        "codex_agent" => Some("Codex CLI".to_owned()),
        _ => None,
    }
}

#[tokio::test]
async fn finds_the_conversations_the_original_finds() {
    for case in cases("search-conversations") {
        let worlds = Worlds::new(case.argument(0));
        let input: ConversationInput = case.argument(1);
        let named = |id: &String| ProjectRef {
            id: id.clone(),
            name: format!("Project {id}"),
        };
        let projects: Vec<ProjectRef> = input.projects.iter().map(named).collect();
        let model = input.model.map(RecordedModel::open);
        let search = ConversationSearch {
            query: &input.query,
            projects: &projects,
            limit: input.k,
            embed_wait_ms: input.embed_wait_ms,
            embedder: model.as_ref().map(|model| model as &dyn Embedder),
            task_id: input.task_id.as_deref(),
        };
        let hits = search_conversation_memory(&search, &worlds, &agent_name, &no_timer())
            .await
            .unwrap();
        let asked = model.as_ref().map(Model::asked).unwrap_or_default();
        case.assert_returns(&json!({ "asked": asked, "hits": hits }));
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RelatedInput {
    question: String,
    projects: Vec<String>,
    model: Option<RecordedModel>,
    across: bool,
    with_tasks: bool,
    #[serde(default)]
    anchor_questions: Vec<String>,
    embed_wait_ms: Option<u64>,
    #[serde(default)]
    code: bool,
    keyword_text: Option<String>,
    #[serde(default)]
    pinned: HashSet<String>,
    vectors: Option<Vec<Vec<f64>>>,
}

fn nodes_of(worlds: &Worlds, project_id: &str, with_tasks: bool) -> ProjectNodes {
    let nodes = ConversationOwners::default().nodes(worlds, project_id, &no_timer());
    ProjectNodes {
        project_id: project_id.to_owned(),
        nodes: nodes.into_iter().map(|node| node.node).collect(),
        record_only_tasks: if with_tasks {
            board_record_tasks(worlds, project_id)
        } else {
            Vec::new()
        },
    }
}

#[tokio::test]
async fn relates_the_work_the_original_relates() {
    let clock = Timeline::default();
    let timer = no_timer();
    let tools = RelatedWorkTools {
        names_code: &|question| question.contains("dialRelay"),
        clock: &clock,
        timer: &timer,
    };
    for case in cases("related-work") {
        let worlds = Worlds::new(case.argument(0));
        let input: RelatedInput = case.argument(1);
        let model = input.model.map(RecordedModel::open);
        let vectors = input.vectors.map(as_f32);
        let question = RelatedQuestion {
            question: &input.question,
            anchor_questions: &input.anchor_questions,
            embedder: model.as_ref().map(|model| model as &dyn Embedder),
            embed_wait_ms: input.embed_wait_ms,
            query_vectors: vectors.as_deref(),
            pinned_keys: &input.pinned,
            code: input.code,
            keyword_text: input.keyword_text.as_deref(),
        };
        let mut projects = Vec::new();
        for project_id in &input.projects {
            projects.push(nodes_of(&worlds, project_id, input.with_tasks));
        }
        let work = if input.across {
            json!(search_related_work_across(&question, &projects, &worlds, tools).await)
        } else {
            let ProjectNodes {
                project_id,
                nodes,
                record_only_tasks,
            } = &projects[0];
            let work = search_related_work(
                &question,
                project_id,
                nodes,
                record_only_tasks,
                &worlds,
                tools,
            )
            .await;
            let mut value = json!(work);
            // An object of JavaScript has its number keys in order.
            value["passages"] = json!(work.passages.into_iter().collect::<BTreeMap<_, _>>());
            value
        };
        let asked = model.as_ref().map(Model::asked).unwrap_or_default();
        case.assert_returns(&json!({ "asked": asked, "work": work }));
    }
}

#[test]
fn rolls_the_pieces_up_to_the_tasks_of_the_original() {
    for case in cases("roll-up") {
        let (semantic, lexical): (Vec<_>, Vec<_>) = (case.argument(0), case.argument(1));
        let placements: Vec<ChunkPlacement> = case.argument(2);
        let nodes: Vec<RelatedWorkNode> = case.argument(3);
        let tasks: Option<Vec<RelatedWorkRecordTask>> = case.argument(4);
        let placements: HashMap<i64, ChunkPlacement> = placements
            .into_iter()
            .map(|placement| (placement.id, placement))
            .collect();
        let nodes: IndexMap<String, RelatedWorkNode> = nodes
            .into_iter()
            .map(|node| (node.doc_key.clone(), node))
            .collect();
        let tasks: HashMap<String, RelatedWorkRecordTask> = tasks
            .unwrap_or_default()
            .into_iter()
            .map(|task| (task.task_id.clone(), task))
            .collect();
        case.assert_returns(&roll_up_related_work(&RollUp {
            semantic: &semantic,
            lexical: &lexical,
            placements: &placements,
            nodes_by_doc_key: &nodes,
            record_only_tasks: &tasks,
        }));
    }
}

#[derive(Clone)]
struct Falling {
    key: String,
    score: f64,
}

impl Ranked for Falling {
    fn key(&self) -> &str {
        &self.key
    }

    fn score(&self) -> f64 {
        self.score
    }
}

#[test]
fn hands_over_the_tasks_the_original_does() {
    for case in cases("hand-over") {
        let (count, step): (u32, f64) = (case.argument(0), case.argument(1));
        let falling = |index: u32| Falling {
            key: format!("k{index}"),
            score: 1.0 - f64::from(index) * step,
        };
        let ranked: Vec<Falling> = (0..count).map(falling).collect();
        let handed = select_handed_tasks(&ranked, &case.argument(2));
        case.assert_returns(&handed.into_iter().map(|task| task.key).collect::<Vec<_>>());
    }
}

#[test]
fn chooses_the_code_the_original_does() {
    for case in cases("code-passages") {
        let candidates: Vec<CodePassage> = case.argument(0);
        case.assert_returns(&select_code_passages(
            &candidates,
            case.argument(1),
            |passage| passage.path.clone(),
        ));
    }
    for case in cases("code-floor") {
        case.assert_returns(&code_floor_for(&case.argument::<String>(0), |question| {
            question.contains("dialRelay")
        }));
    }
}

#[test]
fn marks_and_words_a_search_as_the_original() {
    for case in cases("mark-range") {
        case.assert_returns(&mark_range(
            &case.argument::<String>(0),
            &case.argument::<String>(1),
        ));
    }
    for case in cases("keyword-query") {
        case.assert_returns(&related_keyword_query(&case.argument::<String>(0)));
    }
}

/// `tests/unit/indexed-conversation-nodes.test.ts`: whose a conversation is, is read again only when the index
/// changed or the project was forgotten. A task's title is read every time.
#[test]
fn owners_are_read_again_only_when_the_index_changed() {
    let worlds = Worlds::new(vec![World {
        id: "home".to_owned(),
        sql: String::new(),
        model: "m@4".to_owned(),
        docs: Vec::new(),
    }]);
    let reads = Arc::new(std::sync::Mutex::new(0));
    let counted = Arc::clone(&reads);
    let timer: kangentic_config::outside::SyncWorkTimer =
        Arc::new(move |_, _| *counted.lock().unwrap() += 1);
    let owners = ConversationOwners::default();
    let project = worlds.open("home").unwrap();
    let write_doc = |doc_id: &str| {
        let doc = Doc {
            corpus: "conversation".to_owned(),
            doc_id: doc_id.to_owned(),
            session_id: Some("s1".to_owned()),
            task_id: Some("t1".to_owned()),
            pieces: vec![Piece {
                text: "text".to_owned(),
                vector: None,
                at: None,
                uuid: None,
                role: None,
            }],
        };
        project.on(|connection| write(connection, &doc, "m@4"));
    };
    let names = |expected_reads: i32| {
        let nodes = owners.nodes(&worlds, "home", &timer);
        assert_eq!(*reads.lock().unwrap(), expected_reads);
        nodes
            .into_iter()
            .map(|node| (node.node.doc_key, node.session_id, node.node.title))
            .collect::<Vec<_>>()
    };
    let node = |doc_id: &str, title: Option<&str>| {
        let key = format!("conversation::{doc_id}");
        (key, Some("s1".to_owned()), title.map(str::to_owned))
    };
    write_doc("d1");
    assert_eq!(names(1), [node("d1", None)]);
    let task = "INSERT INTO tasks (id, display_id, title, description, swimlane_id, position, created_at, updated_at)
        SELECT 't1', 1, 'Renamed', '', id, 0, '', '' FROM swimlanes LIMIT 1";
    project.on(|connection| connection.execute_batch(task).unwrap());
    assert_eq!(names(1), [node("d1", Some("Renamed"))]);
    write_doc("d2");
    assert_eq!(
        names(2),
        [node("d1", Some("Renamed")), node("d2", Some("Renamed"))]
    );
    owners.forget("home");
    assert_eq!(names(3).len(), 2);
}

fn conversation(doc_id: &str) -> Doc {
    Doc {
        corpus: "conversation".to_owned(),
        doc_id: doc_id.to_owned(),
        session_id: Some(format!("session-{doc_id}")),
        task_id: None,
        pieces: vec![Piece {
            text: "relay".to_owned(),
            vector: Some(vec![1.0, 0.0, 0.0, 0.0]),
            at: None,
            uuid: None,
            role: None,
        }],
    }
}

/// One project, `p`, with two conversations that say the same.
fn two_conversations() -> Worlds {
    Worlds::new(vec![World {
        id: "p".to_owned(),
        sql: String::new(),
        model: "m".to_owned(),
        docs: vec![conversation("a"), conversation("b")],
    }])
}

async fn search_relay(worlds: &Worlds) -> Result<Vec<String>, IndexError> {
    let projects = [ProjectRef {
        id: "p".to_owned(),
        name: "P".to_owned(),
    }];
    let model = Model::new("m", 4, 0.0, json!([[1.0, 0.0, 0.0, 0.0]]));
    let search = ConversationSearch {
        query: "relay",
        projects: &projects,
        limit: None,
        embed_wait_ms: None,
        embedder: Some(&model),
        task_id: None,
    };
    let hits = search_conversation_memory(&search, worlds, &agent_name, &no_timer()).await?;
    let mut sessions: Vec<String> = hits.into_iter().map(|hit| hit.session_id).collect();
    sessions.sort();
    Ok(sessions)
}

#[tokio::test]
async fn gives_no_hit_for_what_is_gone_and_says_when_a_project_does_not_answer() {
    let worlds = two_conversations();
    assert_eq!(
        search_relay(&worlds).await.unwrap(),
        ["session-a", "session-b"]
    );

    // The vector of a piece that was removed is still there.
    worlds.0["p"].on(|connection| {
        connection
            .execute_batch("DELETE FROM memory_chunks WHERE doc_id = 'b'")
            .unwrap();
    });
    assert_eq!(search_relay(&worlds).await.unwrap(), ["session-a"]);

    for (table, column) in [("tasks", "title"), ("sessions", "session_type")] {
        let worlds = two_conversations();
        worlds.0["p"].on(|connection| {
            let sql = format!("ALTER TABLE {table} RENAME COLUMN {column} TO renamed");
            connection.execute_batch(&sql).unwrap();
        });
        let failed = search_relay(&worlds).await;
        assert!(
            matches!(failed, Err(IndexError::Sqlite(_))),
            "{table}: {failed:?}"
        );
    }

    // A project that was closed meanwhile is left out.
    let worlds = two_conversations();
    worlds.0["p"].close();
    assert!(search_relay(&worlds).await.unwrap().is_empty());
}

#[tokio::test]
async fn relates_nothing_where_the_index_cannot_answer() {
    let clock = Timeline::default();
    let timer = no_timer();
    let tools = RelatedWorkTools {
        names_code: &|_| false,
        clock: &clock,
        timer: &timer,
    };
    let nodes = [RelatedWorkNode {
        doc_key: "conversation::a".to_owned(),
        task_id: None,
        display_id: None,
        title: None,
    }];
    let pinned = HashSet::new();
    let model = Model::new("m", 4, 0.0, Value::Null);
    let vectors = [vec![1.0_f32, 0.0, 0.0, 0.0]];
    let question = RelatedQuestion {
        question: "relay",
        anchor_questions: &[],
        embedder: Some(&model),
        embed_wait_ms: None,
        query_vectors: Some(&vectors),
        pinned_keys: &pinned,
        code: false,
        keyword_text: None,
    };
    let related = async |worlds: &Worlds, project: &str| {
        search_related_work(&question, project, &nodes, &[], worlds, tools).await
    };

    let worlds = two_conversations();
    let found = related(&worlds, "p").await;
    assert_eq!((found.ranked.len(), found.semantic), (1, true));

    // It cannot be opened, and then it was closed.
    let found = related(&worlds, "gone").await;
    assert!(found.ranked.is_empty() && !found.semantic);
    worlds.0["p"].close();
    let found = related(&worlds, "p").await;
    assert!(found.ranked.is_empty() && !found.semantic);

    // It no longer says where the pieces belong.
    let worlds = two_conversations();
    worlds.0["p"].on(|connection| {
        connection
            .execute_batch("ALTER TABLE memory_chunks RENAME COLUMN ts_start TO renamed")
            .unwrap();
    });
    let found = related(&worlds, "p").await;
    assert!(found.ranked.is_empty() && found.handed.is_empty() && !found.semantic);

    // A question of spaces alone has nothing to ask the model.
    let worlds = two_conversations();
    let question = RelatedQuestion {
        question: "  ",
        query_vectors: None,
        ..question
    };
    let found = search_related_work(&question, "p", &nodes, &[], &worlds, tools).await;
    assert!(model.asked().is_empty() && !found.semantic);
}
