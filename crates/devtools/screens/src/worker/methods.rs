//! The worker's side of the requests of a development build (`devIndexHandlers`).

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use async_trait::async_trait;
use indexmap::IndexMap;
use kangentic_database::Stamps;
use kangentic_diagnostics::lag::event_loop_lag::SyncWorkStats;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::vec::{load_vec_extension, vec_layout};
use kangentic_retrieval_index::store::{
    EmbeddingSignature, EmbeddingWrite, RetrievalStore, VEC_DIMENSIONS_KEY, purge_corpora,
    reset_vec,
};
use kangentic_retrieval_index::types::{ChunkInput, CorpusDocumentRef, IndexStateRow};
use kangentic_retrieval_index::worker::calls::RetrievalRequest;
use kangentic_run_guard::{RunGuard, RunRefused};
use kangentic_shared_domain::js;
use kangentic_shared_types::{KnowledgeGraphProjection, Number};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::task::yield_now;

use super::messages::{
    BuildGraphNow, BuiltGraph, MirrorDocument, MirrorIndex, PurgeCorpora, RecordTurns,
    SeedDocument, SeedStatus, SyncWork, TurnUsageInput, WriteDocuments, WrittenChunks,
};

const CONVERSATION: &str = "conversation";

/// Why the worker did not do what a seed asked.
#[derive(Debug, thiserror::Error)]
pub enum DevIndexError {
    #[error("sqlite-vec is unavailable in this preview, so vectors cannot be seeded")]
    NoVectors,
    /// The worker has no database for this project.
    #[error("The database of this project cannot be opened")]
    NoDatabase,
    /// There is no file to copy from, in the words of `better-sqlite3`.
    #[error("unable to open database file")]
    NoSource,
    #[error("Cannot open database because the directory does not exist")]
    NoSourceFolder,
    /// More chunks were to wait than the conversation has, in the words of V8.
    #[error("Cannot read properties of undefined (reading 'seq')")]
    TooManyPending,
    /// The file to copy from belongs to the app the owner uses every day.
    #[error(transparent)]
    LiveData(#[from] RunRefused),
    #[error(transparent)]
    Index(#[from] IndexError),
    #[error(transparent)]
    Message(#[from] serde_json::Error),
}

impl From<rusqlite::Error> for DevIndexError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Index(error.into())
    }
}

/// Whose turns they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnUsageOwner {
    pub agent_session_id: Option<String>,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
}

/// `ConversationUsageStore`
pub trait TurnLedger: Send + Sync {
    /// # Errors
    /// When the database cannot be written.
    fn record_turns(
        &self,
        connection: &Connection,
        owner: &TurnUsageOwner,
        turns: &[TurnUsageInput],
        now: &str,
    ) -> Result<(), IndexError>;
}

/// The knowledge graph of a project (`projection-engine.ts`).
#[async_trait]
pub trait GraphPass: Send + Sync {
    /// `runProjectionPass` with a `dutyCycle` of 1: it does not rest in between.
    async fn run(
        &self,
        project_id: &str,
        embedding: EmbeddingSignature,
    ) -> Result<Option<KnowledgeGraphProjection>, IndexError>;

    /// `writeProjectionCache`
    ///
    /// # Errors
    /// When the database cannot be written.
    fn write_cache(
        &self,
        connection: &Connection,
        projection: &KnowledgeGraphProjection,
    ) -> Result<(), IndexError>;
}

/// What the methods work with: `WorkerContext`, and the parts the original imports.
pub struct DevIndexParts<Projects> {
    /// `getDb`. Its connections can read and write vectors.
    pub projects: Projects,
    pub graph: Arc<dyn GraphPass>,
    pub turns: Arc<dyn TurnLedger>,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    /// `getSyncWorkByLabel`
    pub sync_work: Arc<dyn Fn() -> IndexMap<String, SyncWorkStats> + Send + Sync>,
    /// `emit('graph-changed', projectId)`
    pub graph_changed: Arc<dyn Fn(&str) + Send + Sync>,
}

/// The methods. The worker asks [`DevIndexMethods::handle`] for a name none of its own has.
pub struct DevIndexMethods<Projects> {
    parts: DevIndexParts<Projects>,
}

impl<Projects: ProjectDatabases> DevIndexMethods<Projects> {
    #[must_use]
    pub const fn new(parts: DevIndexParts<Projects>) -> Self {
        Self { parts }
    }

    /// Does what a message asks, and answers as the message's sender reads it. None for a method that is not
    /// one of these.
    pub async fn handle(
        &self,
        method: &str,
        params: Value,
    ) -> Option<Result<Value, DevIndexError>> {
        Some(match method {
            WriteDocuments::METHOD => match read(params) {
                Ok(write) => answer(self.write_documents(write).await),
                Err(error) => Err(error),
            },
            MirrorIndex::METHOD => match read(params) {
                Ok(mirror) => answer(self.mirror_index(mirror).await),
                Err(error) => Err(error),
            },
            BuildGraphNow::METHOD => match read::<BuildGraphNow>(params) {
                Ok(build) => answer(self.build_graph_now(&build.project_id).await),
                Err(error) => Err(error),
            },
            PurgeCorpora::METHOD => match read(params) {
                Ok(purge) => answer(self.purge_corpora(purge).await),
                Err(error) => Err(error),
            },
            SyncWork::METHOD => answer(Ok(self.sync_work())),
            RecordTurns::METHOD => match read(params) {
                Ok(record) => answer(self.record_turns(record).await),
                Err(error) => Err(error),
            },
            _ => return None,
        })
    }

    fn database(&self, project_id: &str) -> Result<Projects::Database, DevIndexError> {
        self.parts
            .projects
            .open(project_id)
            .ok_or(DevIndexError::NoDatabase)
    }

    /// Puts conversations in the index, with the vectors they came with.
    ///
    /// # Errors
    /// When the project has no tables for vectors, or its database cannot be written.
    pub async fn write_documents(
        &self,
        write: WriteDocuments,
    ) -> Result<WrittenChunks, DevIndexError> {
        let database = self.database(&write.project_id)?;
        vec_tables_at(&database, write.dimensions).await?;
        let now = self.parts.stamps.now();
        let mut written = WrittenChunks::default();
        for document in write.documents {
            yield_now().await;
            let more = database.with(|connection| {
                self.write_document(connection, &document, &write.model_tag, &now)
            })?;
            written.chunks += more.chunks;
            written.pending_chunks += more.pending_chunks;
        }
        Ok(written)
    }

    fn write_document(
        &self,
        connection: &Connection,
        document: &SeedDocument,
        model_tag: &str,
        now: &str,
    ) -> Result<WrittenChunks, IndexError> {
        let store = RetrievalStore::new(connection);
        let reference = &document.reference;
        store.upsert_document(reference, &document.chunks, 0, &*self.parts.stamps)?;
        let vectors = document.vectors.iter().map(Option::as_ref);
        let vector_by_seq: HashMap<i64, Option<&Vec<f32>>> = document
            .chunks
            .iter()
            .map(|chunk| chunk.seq)
            .zip(vectors.chain(std::iter::repeat(None)))
            .collect();
        let stored = store.chunks_for_doc(&reference.corpus, &reference.doc_id)?;
        let writes: Vec<EmbeddingWrite> = stored
            .iter()
            .filter_map(|chunk| {
                let vector = vector_by_seq.get(&chunk.seq).copied().flatten()?;
                Some(EmbeddingWrite {
                    chunk_id: chunk.id,
                    vector: vector.clone(),
                    content_hash: chunk.content_hash.clone(),
                })
            })
            .collect();
        store.write_embeddings(&writes, model_tag)?;
        store.set_index_state(&IndexStateRow {
            corpus: reference.corpus.clone(),
            doc_id: reference.doc_id.clone(),
            session_id: reference.session_id.clone(),
            source_path: None,
            source_mtime_ms: None,
            source_size: None,
            entry_count: document.entry_count,
            chunk_count: whole(stored.len()),
            status: document.status.as_str().to_owned(),
            indexed_at: now.to_owned(),
            resume_point: None,
        })?;
        Ok(WrittenChunks {
            chunks: stored.len(),
            pending_chunks: stored.len() - writes.len(),
        })
    }

    /// Copies conversations and their vectors from the index of another install, which is only read.
    ///
    /// The original first asks where the library of `sqlite-vec` is, and stops without one. Here it is part of
    /// the program.
    ///
    /// # Errors
    /// When the file is the daily app's or cannot be read, and as [`DevIndexMethods::write_documents`].
    pub async fn mirror_index(&self, mirror: MirrorIndex) -> Result<WrittenChunks, DevIndexError> {
        let source = open_source(Path::new(&mirror.source_db_path))?;
        load_vec_extension(&source)?;
        let database = self.database(&mirror.project_id)?;
        vec_tables_at(&database, mirror.dimensions).await?;
        let read_vector = format!(
            "SELECT embedding FROM {} WHERE rowid = ?",
            vec_layout(&source).conversation_table
        );
        for query in [READ_CHUNKS, &read_vector] {
            source.prepare_cached(query)?;
        }
        let now = self.parts.stamps.now();
        let mut written = WrittenChunks::default();
        for document in &mirror.documents {
            yield_now().await;
            let copied = SourceDocument::read(&source, &read_vector, document)?;
            if copied.chunks.is_empty() {
                continue;
            }
            let vectors = database
                .with(|connection| {
                    self.write_mirrored(connection, document, &copied, &mirror, &now)
                })?
                .ok_or(DevIndexError::TooManyPending)?;
            written.chunks += copied.chunks.len();
            written.pending_chunks += copied.chunks.len() - vectors;
        }
        Ok(written)
    }

    /// Answers how many vectors went in. `None` when more chunks were to wait than there are: the original finds
    /// out after it wrote the chunks, and they stay.
    fn write_mirrored(
        &self,
        connection: &Connection,
        document: &MirrorDocument,
        copied: &SourceDocument,
        mirror: &MirrorIndex,
        now: &str,
    ) -> Result<Option<usize>, IndexError> {
        let store = RetrievalStore::new(connection);
        let meta =
            json!({ "devSeed": "knowledge-graph-real", "sourceProject": mirror.source_name });
        let reference = CorpusDocumentRef {
            corpus: CONVERSATION.to_owned(),
            doc_id: document.doc_id.clone(),
            session_id: Some(document.preview_session_id.clone()),
            task_id: Some(document.preview_task_id.clone()),
            agent_session_id: Some(document.doc_id.clone()),
            meta_json: Some(js::stringify(&meta)),
        };
        store.upsert_document(&reference, &copied.chunks, 0, &*self.parts.stamps)?;
        let Some(embedded) = copied.embedded else {
            return Ok(None);
        };
        let first_pending_seq = copied.chunks.get(embedded).map(|chunk| chunk.seq);
        let writes: Vec<EmbeddingWrite> = store
            .chunks_for_doc(CONVERSATION, &document.doc_id)?
            .into_iter()
            .filter(|chunk| first_pending_seq.is_none_or(|first| chunk.seq < first))
            .filter_map(|chunk| {
                let vector = copied.vector_by_hash.get(&chunk.content_hash)?.clone();
                Some(EmbeddingWrite {
                    chunk_id: chunk.id,
                    vector,
                    content_hash: chunk.content_hash,
                })
            })
            .collect();
        store.write_embeddings(&writes, &mirror.model_tag)?;
        let count = whole(copied.chunks.len());
        store.set_index_state(&IndexStateRow {
            corpus: CONVERSATION.to_owned(),
            doc_id: document.doc_id.clone(),
            session_id: Some(document.preview_session_id.clone()),
            source_path: None,
            source_mtime_ms: None,
            source_size: None,
            entry_count: count,
            chunk_count: count,
            status: SeedStatus::MissingSource.as_str().to_owned(),
            indexed_at: now.to_owned(),
            resume_point: None,
        })?;
        Ok(Some(writes.len()))
    }

    /// Builds the knowledge graph without a rest. None when nothing is embedded yet.
    ///
    /// # Errors
    /// When the database cannot be read or written.
    pub async fn build_graph_now(
        &self,
        project_id: &str,
    ) -> Result<Option<BuiltGraph>, DevIndexError> {
        let database = self.database(project_id)?;
        let embedding = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            if store.has_vec() {
                store.stored_embedding_signature()
            } else {
                Ok(None)
            }
        })?;
        let Some(embedding) = embedding else {
            return Ok(None);
        };
        let started_at = Instant::now();
        let Some(projection) = self.parts.graph.run(project_id, embedding).await? else {
            return Ok(None);
        };
        database.with(|connection| self.parts.graph.write_cache(connection, &projection))?;
        (self.parts.graph_changed)(project_id);
        Ok(Some(BuiltGraph {
            nodes: projection.nodes.len(),
            edges: projection.edges.len(),
            elapsed_ms: u64::try_from(started_at.elapsed().as_millis()).unwrap_or(u64::MAX),
        }))
    }

    #[must_use]
    pub fn sync_work(&self) -> IndexMap<String, SyncWorkStats> {
        (self.parts.sync_work)()
    }

    /// Takes everything of these kinds out of the index.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub async fn purge_corpora(&self, purge: PurgeCorpora) -> Result<(), DevIndexError> {
        let database = self.database(&purge.project_id)?;
        purge_corpora(&database, &purge.corpora, yield_now, || true).await?;
        Ok(())
    }

    /// Writes what turns cost, for the usage screens.
    ///
    /// # Errors
    /// When the database cannot be written.
    pub async fn record_turns(&self, record: RecordTurns) -> Result<(), DevIndexError> {
        let database = self.database(&record.project_id)?;
        for session in record.sessions {
            yield_now().await;
            let owner = TurnUsageOwner {
                agent_session_id: None,
                session_id: Some(session.session_id),
                task_id: None,
            };
            database.with(|connection| {
                self.parts.turns.record_turns(
                    connection,
                    &owner,
                    &session.turns,
                    &session.indexed_at,
                )
            })?;
        }
        Ok(())
    }
}

fn read<Message: DeserializeOwned>(params: Value) -> Result<Message, DevIndexError> {
    Ok(serde_json::from_value(params)?)
}

fn answer<Answer: Serialize>(
    answered: Result<Answer, DevIndexError>,
) -> Result<Value, DevIndexError> {
    Ok(serde_json::to_value(answered?)?)
}

fn whole(count: usize) -> i64 {
    i64::try_from(count).unwrap_or(i64::MAX)
}

/// Makes the tables for vectors of this size. Those of another size go first, with the vectors in them.
async fn vec_tables_at(
    database: &impl IndexDatabase,
    dimensions: Number,
) -> Result<(), DevIndexError> {
    let size = dimensions
        .as_i64()
        .and_then(|size| usize::try_from(size).ok());
    let size = size.ok_or(DevIndexError::NoVectors)?;
    let text = dimensions.to_string();
    let known =
        database.with(|connection| RetrievalStore::new(connection).meta(VEC_DIMENSIONS_KEY))?;
    if known.as_deref() != Some(&*text) {
        reset_vec(database, size, yield_now).await?;
    }
    let made = database.with(|connection| {
        let store = RetrievalStore::new(connection);
        store.ensure_vec_table(size);
        if store.has_vec() {
            store.set_meta(VEC_DIMENSIONS_KEY, &text)?;
        }
        Ok(store.has_vec())
    })?;
    if made {
        Ok(())
    } else {
        Err(DevIndexError::NoVectors)
    }
}

/// Opens an index to copy from, and only to read it.
///
/// The original opens the one of the app its owner uses every day. The port must not, so a file in that app's
/// data folder is refused before anything looks at it, and once more when a link leads there.
fn open_source(path: &Path) -> Result<Connection, DevIndexError> {
    let folder = path.parent().ok_or(DevIndexError::NoSource)?;
    RunGuard::new(folder)?;
    if !folder.exists() {
        return Err(DevIndexError::NoSourceFolder);
    }
    let file = path.canonicalize().map_err(|_| DevIndexError::NoSource)?;
    RunGuard::new(file.parent().ok_or(DevIndexError::NoSource)?)?;
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Ok(Connection::open_with_flags(file, flags)?)
}

const READ_CHUNKS: &str =
    "SELECT id, seq, role, text, content_hash AS contentHash, token_estimate AS tokenEstimate,
        ts_start AS tsStart, ts_end AS tsEnd, turn_uuid_start AS turnUuidStart, turn_uuid_end AS turnUuidEnd
 FROM memory_chunks
 WHERE corpus = 'conversation' AND doc_id = ? AND embedded_model IS NOT NULL
 ORDER BY seq ASC";

/// One conversation of the index to copy from.
struct SourceDocument {
    chunks: Vec<ChunkInput>,
    /// How many go in with their vector. The newest do not. `None` when more were to wait than there are.
    embedded: Option<usize>,
    vector_by_hash: HashMap<String, Vec<f32>>,
}

impl SourceDocument {
    fn read(
        source: &Connection,
        read_vector: &str,
        document: &MirrorDocument,
    ) -> Result<Self, DevIndexError> {
        let mut read_chunks = source.prepare_cached(READ_CHUNKS)?;
        let rows = read_chunks.query_map([&document.doc_id], |row| {
            let number = |name: &str| {
                Ok::<_, rusqlite::Error>(row.get::<_, Option<f64>>(name)?.map(Number::new))
            };
            let chunk = ChunkInput {
                seq: row.get("seq")?,
                text: row.get("text")?,
                content_hash: row.get("contentHash")?,
                token_estimate: row.get("tokenEstimate")?,
                role: row.get("role")?,
                ts_start: number("tsStart")?,
                ts_end: number("tsEnd")?,
                turn_uuid_start: row.get("turnUuidStart")?,
                turn_uuid_end: row.get("turnUuidEnd")?,
            };
            Ok((row.get::<_, i64>("id")?, chunk))
        })?;
        let (ids, chunks): (Vec<i64>, Vec<ChunkInput>) =
            rows.collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
        let embedded = chunks.len().checked_sub(document.pending);
        let mut read_vector = source.prepare_cached(read_vector)?;
        let mut vector_by_hash = HashMap::new();
        for (id, chunk) in ids.iter().zip(&chunks).take(embedded.unwrap_or_default()) {
            let bytes: Option<Vec<u8>> =
                read_vector.query_row([id], |row| row.get(0)).optional()?;
            if let Some(bytes) = bytes {
                vector_by_hash.insert(chunk.content_hash.clone(), vector_of(&bytes));
            }
        }
        Ok(Self {
            chunks,
            embedded,
            vector_by_hash,
        })
    }
}

fn vector_of(bytes: &[u8]) -> Vec<f32> {
    let (values, _) = bytes.as_chunks::<4>();
    values
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect()
}
