//! The port's half of `node scripts/port-speed.mjs search-index`.
#![expect(clippy::unwrap_used, reason = "a measuring program")]

#[path = "../../../db/database/examples/board/mod.rs"]
mod board;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use board::Data;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::{SystemStamps, open_project};
use kangentic_retrieval_index::search::corpora::CONVERSATION_CORPUS;
use kangentic_retrieval_index::search::memory_search::{
    ConversationSearch, ProjectRef, TranscriptSearchHit, search_conversation_memory,
};
use kangentic_retrieval_index::search::query_text::escape_fts_match_query;
use kangentic_retrieval_index::store::RetrievalStore;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::vec::load_vec_extension;
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef, LexicalHit};
use kangentic_speed_kit::{Counted, Speed};
use rusqlite::Connection;
use serde::Deserialize;

#[global_allocator]
static COUNTED: Counted = Counted;

/// The width of the vectors of the app's usual model.
const DIMENSIONS: usize = 384;

#[derive(Deserialize)]
struct Document {
    document: CorpusDocumentRef,
    chunks: Vec<ChunkInput>,
}

/// The one project there is.
#[derive(Clone)]
struct Project(Arc<Mutex<Connection>>);

impl IndexDatabase for Project {
    fn with<T>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        work(&self.0.lock().unwrap())
    }
}

impl ProjectDatabases for Project {
    type Database = Self;

    fn open(&self, _project_id: &str) -> Option<Self> {
        Some(self.clone())
    }
}

fn opened(data: &Data, id: &str) -> Connection {
    let connection = open_project(&data.guard, id, None, &SystemStamps).unwrap();
    // As `config` opens it.
    connection.set_prepared_statement_cache_capacity(64);
    load_vec_extension(&connection).unwrap();
    RetrievalStore::new(&connection).ensure_vec_table(DIMENSIONS);
    connection
}

fn fill(connection: &Connection, documents: &[Document]) -> usize {
    let store = RetrievalStore::new(connection);
    let upsert =
        |piece: &Document| store.upsert_document(&piece.document, &piece.chunks, 0, &SystemStamps);
    let inserted = documents
        .iter()
        .map(|piece| upsert(piece).unwrap().inserted_ids.len());
    inserted.sum()
}

fn found(hits: &[LexicalHit]) -> String {
    let hit = |hit: &LexicalHit| format!("{} {:.6} {}", hit.chunk_id, hit.bm25, hit.snippet);
    format!(
        "{} {}",
        hits.len(),
        hits.iter().map(hit).collect::<Vec<_>>().join("|")
    )
}

fn recalled(hits: &[TranscriptSearchHit]) -> String {
    let hit = |hit: &TranscriptSearchHit| {
        format!(
            "{} {} {} {} {} {}-{} {} {:.9} {}",
            hit.session_id,
            hit.task_title,
            hit.agent_name,
            hit.role,
            hit.turn_ts.unwrap(),
            hit.match_start,
            hit.match_end,
            hit.match_count,
            hit.score,
            hit.snippet
        )
    };
    format!(
        "{} {}",
        hits.len(),
        hits.iter().map(hit).collect::<Vec<_>>().join("|")
    )
}

fn main() {
    let speed = Speed::start();
    let documents: Vec<Document> = serde_json::from_str(&speed.read("documents.json")).unwrap();
    let data = Data::new();
    data.place_board(&speed);

    let made = Cell::new(0);
    // The original keeps each open too, so no close is in the time.
    let kept = RefCell::new(Vec::new());
    speed.case_from(
        "index 2,000 documents",
        || {
            made.set(made.get() + 1);
            let connection = Rc::new(opened(&data, &format!("new-{}", made.get())));
            kept.borrow_mut().push(Rc::clone(&connection));
            connection
        },
        |connection| fill(&connection, &documents),
        usize::to_string,
    );
    kept.borrow_mut().clear();

    let connection = opened(&data, "board");
    fill(&connection, &documents);
    speed.case(
        "look at 100 documents that did not change",
        || fill(&connection, &documents[..100]),
        usize::to_string,
    );

    let store = RetrievalStore::new(&connection);
    let search = |matching: &str| {
        store
            .search_lexical(matching, 32, CONVERSATION_CORPUS, None)
            .unwrap()
    };
    let ask = |words: &str| search(&escape_fts_match_query(words).unwrap());
    speed.case(
        "ask a word that most pieces have",
        || ask("terminal"),
        |hits| found(hits),
    );
    speed.case(
        "ask a word that 4 pieces have",
        || ask("zanzibar"),
        |hits| found(hits),
    );
    speed.case(
        "ask three words",
        || ask("terminal output reads"),
        |hits| found(hits),
    );
    speed.case(
        "ask a phrase",
        || search("\"terminal output reads\""),
        |hits| found(hits),
    );

    let project = Project(Arc::new(Mutex::new(connection)));
    let projects = [ProjectRef {
        id: "board".to_owned(),
        name: "Board".to_owned(),
    }];
    let names = |kind: &str| (kind == "claude_agent").then(|| "Claude Code".to_owned());
    let timer: SyncWorkTimer = Arc::new(|_, _| {});
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let recall = |query: &str| {
        let search = ConversationSearch {
            query,
            projects: &projects,
            limit: None,
            embed_wait_ms: None,
            embedder: None,
            task_id: None,
        };
        let hits = search_conversation_memory(&search, &project, &names, &timer);
        runtime.block_on(hits).unwrap()
    };
    speed.case(
        "search_conversation_memory, a common word",
        || recall("terminal"),
        |hits| recalled(hits),
    );
    speed.case(
        "search_conversation_memory, a rare word",
        || recall("zanzibar"),
        |hits| recalled(hits),
    );
}
