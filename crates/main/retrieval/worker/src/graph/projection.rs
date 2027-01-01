//! Builds the map (`projection-engine.ts`).
//!
//! The vectors of a conversation are summed once and the sum is kept, with a second one that stops short of the
//! newest pieces. A conversation that grew is then read from there on, and one that did not is not read at all.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};

use indexmap::IndexMap;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::Stamps;
use kangentic_retrieval_index::search::corpora::CONVERSATION_CORPUS;
use kangentic_retrieval_index::search::memory_search::AgentNames;
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::write_budget::{WorkClock, await_write_turn};
use kangentic_retrieval_index::store::{
    DocSumRow, DocSumWrite, DocumentMetadata, RetrievalStore, delete_doc_sums,
};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgressStage as Stage, KnowledgeGraphCluster, KnowledgeGraphClustering,
    KnowledgeGraphEdge, KnowledgeGraphGranularity, KnowledgeGraphIndexCorpus as IndexCorpus,
    KnowledgeGraphNode, KnowledgeGraphProjection, KnowledgeGraphProjectionNodeNeighborItem, Number,
};
use rusqlite::Connection;

use super::labels::{
    ClusterAssignment, ClusterCountSteps, assign_clusters, label_clusters, region_size_band,
};
use super::math::{
    LAYOUT_COMPONENTS, LayoutOptions, LayoutSteps, MeanPool, PooledDocuments, add_vector_into,
    fit_layout_to_percentile_box,
};
use super::neighbors::{NeighborList, compute_cosine_neighbors, similarity_edges_by_quantile};
use super::stepwise::run_in_slices;
use crate::error::WorkerError;

/// Where the map is kept in the table of the index's own notes. The number goes up with its shape.
pub const PROJECTION_CACHE_KEY: &str = "graph_projection_v11";
/// The share of the time a pass may work.
pub const DUTY_CYCLE: f64 = 0.2;
/// How many pieces a pass reads the state of at once.
pub const SCAN_BATCH: usize = 400;
/// The newest pieces of a conversation, which the indexer still writes anew.
pub const PREFIX_TAIL_MARGIN: usize = 2;

const VECTOR_PAGE: usize = 40;
const SUMS_PAGE: usize = 100;
const NEIGHBOR_CHUNK: usize = 32;
const SLICE_MS: f64 = 12.0;
const METADATA_PAGE_DOCUMENTS: usize = 50;
const NEIGHBOR_COUNT: usize = 10;
const EDGE_KEEP_FRACTION: f64 = 0.4;
const DETAIL_NEIGHBOR_COUNT: usize = 6;
const CORPUS: IndexCorpus = IndexCorpus::Conversation;

/// `KNOWLEDGE_GRAPH_GRANULARITIES`
pub const GRANULARITIES: [KnowledgeGraphGranularity; 3] = [
    KnowledgeGraphGranularity::Coarse,
    KnowledgeGraphGranularity::Balanced,
    KnowledgeGraphGranularity::Fine,
];

/// How much of the placing is done after each of its stages.
const NEIGHBORS_DONE: f64 = 0.5;
const LAYOUT_DONE: f64 = 0.75;
const METADATA_DONE: f64 = 0.85;

/// Names what a map was built from. Pieces that went change it as much as new ones.
#[must_use]
pub fn build_signature(model_tag: &str, chunk_count: Number, max_chunk_id: i64) -> String {
    format!("{model_tag}:{chunk_count}:{max_chunk_id}")
}

/// Whether the map shows what the index holds now.
#[must_use]
pub fn is_projection_fresh(
    projection: Option<&KnowledgeGraphProjection>,
    model_tag: &str,
    chunk_count: Number,
    max_chunk_id: i64,
) -> bool {
    projection.is_some_and(|projection| {
        projection.signature == build_signature(model_tag, chunk_count, max_chunk_id)
    })
}

/// How long to rest after this much work.
#[must_use]
pub fn projection_sleep_ms(worked_ms: f64, duty_cycle: f64) -> f64 {
    if duty_cycle <= 0.0 {
        return 0.0;
    }
    (worked_ms * (1.0 / duty_cycle - 1.0)).max(0.0)
}

/// The map that was built last. None when there is none, or it cannot be read.
///
/// # Errors
/// When the database does not answer.
pub fn read_cached_projection(
    store: &RetrievalStore<'_>,
) -> Result<Option<KnowledgeGraphProjection>, IndexError> {
    let raw = store.meta(PROJECTION_CACHE_KEY)?;
    Ok(raw.and_then(|raw| serde_json::from_str(&raw).ok()))
}

/// # Errors
/// When the database cannot be written.
pub fn write_projection_cache(
    store: &RetrievalStore<'_>,
    projection: &KnowledgeGraphProjection,
    timer: &SyncWorkTimer,
) -> Result<(), IndexError> {
    time_sync_work(timer, "graph:write-projection", || {
        // A map holds only numbers and text, so it always has a JSON form.
        let json = serde_json::to_string(projection).unwrap_or_default();
        store.set_meta(PROJECTION_CACHE_KEY, &json)
    })
}

/// What a pass had to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectionReadCounts {
    pub documents: usize,
    pub documents_read: usize,
    pub vectors_read: usize,
}

struct DocumentSums {
    folded_count: i64,
    full_sum: Option<Vec<f64>>,
    text_bytes: i64,
}

struct LiveDocument {
    chunk_count: i64,
    embedded_count: i64,
}

struct ReadSums {
    sums: IndexMap<String, DocumentSums>,
    embedded_chunks: i64,
    counts: ProjectionReadCounts,
}

/// One pass over the conversations of a project.
pub struct ProjectionPass<'a, Database> {
    pub database: &'a Database,
    pub model_tag: &'a str,
    pub dimensions: usize,
    pub duty_cycle: f64,
    pub scan_batch: usize,
    /// Whether it waits for its turn before each write, as all work in the background does. A seed does not, because
    /// somebody waits for it.
    pub waits_to_write: bool,
    pub clock: &'a dyn WorkClock,
    pub timer: &'a SyncWorkTimer,
    pub stamps: &'a dyn Stamps,
    /// What an agent is called, by the kind a session has.
    pub agent_names: AgentNames<'a>,
    /// Asked after every wait. The pass ends when it says so.
    pub aborted: &'a dyn Fn() -> bool,
    /// How far the pass is: the stage, and the share of it that is done.
    pub on_progress: &'a dyn Fn(Stage, f64),
}

impl<Database: IndexDatabase> ProjectionPass<'_, Database> {
    /// Builds the map. None when the pass was aborted.
    ///
    /// # Errors
    /// When the database does not answer, or the vectors have no width.
    pub async fn run(
        &self,
    ) -> Result<Option<(KnowledgeGraphProjection, ProjectionReadCounts)>, WorkerError> {
        let documents = self.read_document_sums().await?;
        // Whoever started the pass goes on before anything is placed, also when nothing had to be waited for.
        tokio::task::yield_now().await;
        let Some(documents) = documents else {
            return Ok(None);
        };
        if self.aborted() {
            return Ok(None);
        }
        let mut pool = MeanPool::new(self.dimensions)?;
        let mut text_bytes = 0;
        for (doc_id, document) in documents.sums {
            text_bytes += document.text_bytes;
            if let Some(sum) = document.full_sum {
                pool.set_document_sum(
                    doc_key(CORPUS.as_str(), &doc_id),
                    sum,
                    document.folded_count,
                );
            }
        }
        let pooled = pool.finalize();
        let row_count = pooled.doc_keys.len();

        self.report_placing(0.0);
        let Some(neighbors) = self.neighbors(&pooled).await else {
            return Ok(None);
        };
        let options = LayoutOptions {
            components: LAYOUT_COMPONENTS,
            ..LayoutOptions::default()
        };
        let Some(layout) = self
            .in_slices(LayoutSteps::new(&neighbors, row_count, options))
            .await
        else {
            return Ok(None);
        };
        let positions = fit_layout_to_percentile_box(&layout, LAYOUT_COMPONENTS);
        self.report_placing(LAYOUT_DONE);
        let Some(metadata) = self.document_metadata().await? else {
            return Ok(None);
        };
        self.report_placing(METADATA_DONE);
        let titles: Vec<&str> = pooled
            .doc_keys
            .iter()
            .map(|key| {
                metadata
                    .get(key)
                    .and_then(|row| row.title.as_deref())
                    .unwrap_or_default()
            })
            .collect();
        let Some(clusterings) = self.clusterings(&positions, &titles).await else {
            return Ok(None);
        };

        let nodes = pooled
            .doc_keys
            .iter()
            .enumerate()
            .map(|(row, key)| {
                self.node(
                    row,
                    key,
                    &pooled,
                    &positions,
                    metadata.get(key),
                    &clusterings,
                )
            })
            .collect();
        let embedded_chunks = Number::from(documents.embedded_chunks);
        let max_chunk_id = self.with_store(|store| store.max_chunk_id(CORPUS))?;
        let dimensions = Number::from(self.dimensions);
        let projection = KnowledgeGraphProjection {
            nodes,
            clusterings: clusterings
                .into_iter()
                .map(|(granularity, _, regions)| KnowledgeGraphClustering {
                    granularity,
                    regions,
                })
                .collect(),
            edges: similarity_edges_by_quantile(&neighbors, EDGE_KEEP_FRACTION)
                .into_iter()
                .map(|edge| KnowledgeGraphEdge {
                    source: edge.source.into(),
                    target: edge.target.into(),
                    similarity: edge.similarity.into(),
                })
                .collect(),
            node_neighbors: node_neighbor_lists(&neighbors, row_count, DETAIL_NEIGHBOR_COUNT),
            signature: build_signature(self.model_tag, embedded_chunks, max_chunk_id),
            model_tag: self.model_tag.to_owned(),
            dimensions,
            storage_bytes: Number::from(text_bytes)
                + embedded_chunks * dimensions * Number::from(4),
            built_at: self.stamps.now(),
        };
        Ok(Some((projection, documents.counts)))
    }

    fn aborted(&self) -> bool {
        (self.aborted)()
    }

    fn report_placing(&self, share: f64) {
        (self.on_progress)(Stage::Placing, share);
    }

    /// Rests for as long as the work since then calls for.
    async fn rest_since(&self, started_at: f64) {
        self.rest(self.clock.now() - started_at).await;
    }

    async fn write_turn(&self) {
        if self.waits_to_write {
            await_write_turn(self.database, self.clock).await;
        }
    }

    async fn rest(&self, worked_ms: f64) {
        self.clock
            .sleep(projection_sleep_ms(worked_ms, self.duty_cycle))
            .await;
    }

    async fn in_slices<Steps: super::stepwise::Stepwise>(
        &self,
        steps: Steps,
    ) -> Option<Steps::Answer> {
        run_in_slices(
            steps,
            SLICE_MS,
            self.clock,
            async |worked_ms| self.rest(worked_ms).await,
            || self.aborted(),
        )
        .await
    }

    fn with_store<T>(
        &self,
        work: impl FnOnce(&RetrievalStore<'_>) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        self.database
            .with(|connection: &Connection| work(&RetrievalStore::new(connection)))
    }

    /// The same, timed under a name.
    fn read<T>(
        &self,
        label: &'static str,
        work: impl FnOnce(&RetrievalStore<'_>) -> Result<T, IndexError>,
    ) -> Result<T, IndexError> {
        time_sync_work(self.timer, label, || self.with_store(work))
    }

    /// The sum of every conversation: the kept one where it still holds, and one made now for the others.
    async fn read_document_sums(&self) -> Result<Option<ReadSums>, IndexError> {
        let totals = self.with_store(|store| store.document_chunk_totals(CONVERSATION_CORPUS))?;
        let embedded_chunks: i64 = totals.iter().map(|row| row.embedded_count).sum();
        let live: IndexMap<String, LiveDocument> = totals
            .into_iter()
            .map(|row| {
                let document = LiveDocument {
                    chunk_count: row.chunk_count,
                    embedded_count: row.embedded_count,
                };
                (row.doc_id, document)
            })
            .collect();
        let index_times = self.with_store(|store| store.document_index_times(CORPUS))?;

        let mut sums: IndexMap<String, DocumentSums> = IndexMap::new();
        let mut gone = Vec::new();
        let mut after_doc_id = String::new();
        loop {
            if self.aborted() {
                return Ok(None);
            }
            let started_at = self.clock.now();
            let page = self.read("graph:read-sums", |store| {
                store.doc_sums_page(CORPUS, &after_doc_id, SUMS_PAGE)
            })?;
            let Some(last) = page.last() else {
                break;
            };
            after_doc_id.clone_from(&last.doc_id);
            for row in page {
                let indexed_at = index_times.get(&row.doc_id);
                match live.get(&row.doc_id) {
                    None => gone.push(row.doc_id),
                    Some(document) if self.stored_row_holds(&row, document, indexed_at) => {
                        let stored = DocumentSums {
                            folded_count: row.folded_count,
                            full_sum: row.full_sum,
                            text_bytes: row.text_bytes,
                        };
                        sums.insert(row.doc_id, stored);
                    }
                    Some(_) => {}
                }
            }
            self.rest_since(started_at).await;
        }

        let in_hand = |doc_id: &String| {
            live.get(doc_id)
                .map_or(0, |document| document.embedded_count)
        };
        let vectors_in_hand: Cell<i64> = Cell::new(sums.keys().map(in_hand).sum());
        let report = || {
            #[expect(clippy::cast_precision_loss, reason = "a count of pieces")]
            let share = if embedded_chunks == 0 {
                1.0
            } else {
                vectors_in_hand.get() as f64 / embedded_chunks as f64
            };
            (self.on_progress)(Stage::Reading, share);
        };
        report();
        let mut counts = ProjectionReadCounts {
            documents: live.len(),
            ..ProjectionReadCounts::default()
        };
        for (doc_id, document) in &live {
            if sums.contains_key(doc_id) {
                continue;
            }
            let Some((read, write, vectors_read)) = self.read_document(doc_id).await? else {
                return Ok(None);
            };
            sums.insert(doc_id.clone(), read);
            counts.documents_read += 1;
            counts.vectors_read += vectors_read;
            self.write_turn().await;
            if self.aborted() {
                return Ok(None);
            }
            self.read("graph:write-sums", |store| {
                store.write_doc_sums(CORPUS, &[write])
            })?;
            vectors_in_hand.set(vectors_in_hand.get() + document.embedded_count);
            report();
        }
        if !gone.is_empty() {
            let turn = || self.write_turn();
            delete_doc_sums(self.database, CORPUS, &gone, turn, || !self.aborted()).await?;
        }
        Ok(Some(ReadSums {
            sums,
            embedded_chunks,
            counts,
        }))
    }

    fn stored_row_holds(
        &self,
        row: &DocSumRow,
        live: &LiveDocument,
        indexed_at: Option<&String>,
    ) -> bool {
        row.model_tag == self.model_tag
            && usize::try_from(row.dimensions) == Ok(self.dimensions)
            && row.chunk_count == live.chunk_count
            && row.embedded_count == live.embedded_count
            && (indexed_at.is_none() || row.indexed_at.as_ref() == indexed_at)
            && (row.folded_count == 0
                || row.full_sum.as_ref().map(Vec::len) == Some(self.dimensions))
    }

    /// Sums the vectors of one conversation, from the end of the kept sum on. Also gives what to keep of it, and how
    /// many vectors were read.
    async fn read_document(
        &self,
        doc_id: &str,
    ) -> Result<Option<(DocumentSums, DocSumWrite, usize)>, IndexError> {
        let indexed_at = self
            .with_store(|store| store.index_state(CORPUS.as_str(), doc_id))?
            .map(|state| state.indexed_at);
        let stored = self.with_store(|store| store.doc_sum_prefix(CORPUS, doc_id))?;
        let expected_version = stored.as_ref().map(|stored| stored.version);
        let mut kept = stored
            .filter(|stored| {
                stored.model_tag == self.model_tag
                    && usize::try_from(stored.dimensions) == Ok(self.dimensions)
                    && stored.prefix_through_seq >= 0
            })
            .and_then(|stored| {
                let sum = stored
                    .prefix_sum
                    .filter(|sum| sum.len() == self.dimensions)?;
                Some(Prefix {
                    sum,
                    through_seq: stored.prefix_through_seq,
                    count: stored.prefix_count,
                    text_bytes: stored.prefix_text_bytes,
                })
            })
            .unwrap_or_else(|| Prefix {
                sum: vec![0.0; self.dimensions],
                through_seq: -1,
                count: 0,
                text_bytes: 0,
            });
        let mut full_sum = kept.sum.clone();
        let mut chunk_count = kept.count;
        let mut embedded_count = kept.count;
        let mut folded_count = kept.count;
        let mut text_bytes = kept.text_bytes;
        let mut newest_seq = kept.through_seq;
        let mut waiting: VecDeque<WaitingChunk> = VecDeque::new();
        // Until the first piece without a vector.
        let mut run_open = true;
        let mut vectors_read = 0;

        loop {
            if self.aborted() {
                return Ok(None);
            }
            let started_at = self.clock.now();
            let states = self.read("graph:read-chunks", |store| {
                store.chunk_states_after(CORPUS, doc_id, newest_seq, self.scan_batch)
            })?;
            self.rest_since(started_at).await;
            if states.is_empty() {
                break;
            }
            let embedded_ids: Vec<i64> = states
                .iter()
                .filter(|state| state.embedded)
                .map(|state| state.id)
                .collect();
            vectors_read += embedded_ids.len();
            let mut vectors: HashMap<i64, Vec<f32>> = HashMap::new();
            for ids in embedded_ids.chunks(VECTOR_PAGE) {
                if self.aborted() {
                    return Ok(None);
                }
                let started_at = self.clock.now();
                vectors.extend(self.read("graph:read-vectors", |store| {
                    store.read_vectors(ids, CORPUS)
                })?);
                self.rest_since(started_at).await;
            }
            for state in states {
                chunk_count += 1;
                text_bytes += state.text_bytes;
                newest_seq = state.seq;
                embedded_count += i64::from(state.embedded);
                let vector = vectors
                    .remove(&state.id)
                    .filter(|vector| add_vector_into(&mut full_sum, vector));
                folded_count += i64::from(vector.is_some());
                run_open = run_open && vector.is_some();
                if let (true, Some(vector)) = (run_open, vector) {
                    waiting.push_back(WaitingChunk {
                        seq: state.seq,
                        vector,
                        text_bytes: state.text_bytes,
                    });
                    if waiting.len() > PREFIX_TAIL_MARGIN {
                        kept.extend(waiting.pop_front());
                    }
                }
            }
        }
        // Those that waited only behind pieces without a vector.
        kept.extend(
            waiting
                .into_iter()
                .take_while(|chunk| chunk.seq <= newest_seq - PREFIX_TAIL_MARGIN as i64),
        );

        let full_sum = (folded_count > 0).then_some(full_sum);
        let write = DocSumWrite {
            doc_id: doc_id.to_owned(),
            expected_version,
            model_tag: self.model_tag.to_owned(),
            dimensions: i64::try_from(self.dimensions).unwrap_or(i64::MAX),
            chunk_count,
            embedded_count,
            indexed_at,
            text_bytes,
            folded_count,
            full_sum: full_sum.clone(),
            prefix_through_seq: kept.through_seq,
            prefix_count: kept.count,
            prefix_text_bytes: kept.text_bytes,
            prefix_sum: (kept.count > 0).then_some(kept.sum),
        };
        let sums = DocumentSums {
            folded_count,
            full_sum,
            text_bytes,
        };
        Ok(Some((sums, write, vectors_read)))
    }

    /// The neighbors of every row, a few rows at a time.
    async fn neighbors(&self, pooled: &PooledDocuments) -> Option<Vec<NeighborList>> {
        let row_count = pooled.doc_keys.len();
        let mut lists = Vec::with_capacity(row_count);
        for start in (0..row_count).step_by(NEIGHBOR_CHUNK) {
            if self.aborted() {
                return None;
            }
            let started_at = self.clock.now();
            let end = row_count.min(start + NEIGHBOR_CHUNK);
            lists.extend(compute_cosine_neighbors(
                &pooled.matrix,
                row_count,
                self.dimensions,
                NEIGHBOR_COUNT,
                start..end,
            ));
            #[expect(clippy::cast_precision_loss, reason = "a count of conversations")]
            self.report_placing(NEIGHBORS_DONE * (end as f64 / row_count as f64));
            self.rest_since(started_at).await;
        }
        Some(lists)
    }

    async fn document_metadata(
        &self,
    ) -> Result<Option<HashMap<String, DocumentMetadata>>, IndexError> {
        let mut metadata = HashMap::new();
        let mut after_doc_id = String::new();
        loop {
            if self.aborted() {
                return Ok(None);
            }
            let started_at = self.clock.now();
            let page = self.read("graph:document-metadata", |store| {
                store.document_metadata(&after_doc_id, Some(METADATA_PAGE_DOCUMENTS))
            })?;
            let Some(last) = page.last() else {
                return Ok(Some(metadata));
            };
            after_doc_id.clone_from(&last.doc_id);
            metadata.extend(
                page.into_iter()
                    .map(|row| (doc_key(&row.corpus, &row.doc_id), row)),
            );
            self.rest_since(started_at).await;
        }
    }

    async fn clusterings(&self, positions: &[f32], titles: &[&str]) -> Option<Vec<Clustering>> {
        let mut clusterings = Vec::with_capacity(GRANULARITIES.len());
        for (done, granularity) in (1_u8..).zip(GRANULARITIES) {
            let band = region_size_band(granularity);
            let count = self
                .in_slices(ClusterCountSteps::new(positions, LAYOUT_COMPONENTS, band))
                .await?;
            let started_at = self.clock.now();
            let assignment = assign_clusters(positions, count, LAYOUT_COMPONENTS);
            let regions = label_clusters(&assignment, titles, positions, LAYOUT_COMPONENTS, None);
            clusterings.push((granularity, assignment, regions));
            let regions_done = f64::from(done) / 3.0;
            self.report_placing(METADATA_DONE + (1.0 - METADATA_DONE) * regions_done);
            self.rest_since(started_at).await;
        }
        Some(clusterings)
    }

    fn node(
        &self,
        row: usize,
        key: &str,
        pooled: &PooledDocuments,
        positions: &[f32],
        metadata: Option<&DocumentMetadata>,
        clusterings: &[Clustering],
    ) -> KnowledgeGraphNode {
        let place = |axis: usize| positions[row * LAYOUT_COMPONENTS + axis].into();
        let text = |field: fn(&DocumentMetadata) -> &Option<String>| {
            metadata.and_then(|row| field(row).clone())
        };
        KnowledgeGraphNode {
            doc_key: key.to_owned(),
            x: place(0),
            y: place(1),
            z: place(2),
            chunk_count: pooled.chunk_counts[row].into(),
            title: text(|row| &row.title),
            session_id: text(|row| &row.session_id),
            task_id: text(|row| &row.task_id),
            display_id: metadata.and_then(|row| row.display_id),
            agent: text(|row| &row.agent)
                .filter(|agent| !agent.is_empty())
                .map(|agent| (self.agent_names)(&agent).unwrap_or(agent)),
            model: text(|row| &row.model),
            effort: text(|row| &row.effort),
            duration_ms: metadata.and_then(|row| row.duration_ms),
            cost_usd: metadata.and_then(|row| row.cost_usd),
            tokens: metadata
                .and_then(|row| row.tokens)
                .filter(|tokens| *tokens != Number::ZERO),
            last_activity_ms: metadata.and_then(|row| row.last_activity_ms),
            outcome: metadata.and_then(|row| row.outcome),
            clusters: clusterings
                .iter()
                .map(|(granularity, assignment, _)| {
                    (*granularity, assignment.cluster_of[row].into())
                })
                .collect(),
        }
    }
}

type Clustering = (
    KnowledgeGraphGranularity,
    ClusterAssignment,
    Vec<KnowledgeGraphCluster>,
);

/// The sum of a conversation up to one piece, which no later pass has to read again.
struct Prefix {
    sum: Vec<f64>,
    through_seq: i64,
    count: i64,
    text_bytes: i64,
}

struct WaitingChunk {
    seq: i64,
    vector: Vec<f32>,
    text_bytes: i64,
}

impl Extend<WaitingChunk> for Prefix {
    fn extend<Chunks: IntoIterator<Item = WaitingChunk>>(&mut self, chunks: Chunks) {
        for chunk in chunks {
            add_vector_into(&mut self.sum, &chunk.vector);
            self.through_seq = chunk.seq;
            self.count += 1;
            self.text_bytes += chunk.text_bytes;
        }
    }
}

fn doc_key(corpus: &str, doc_id: &str) -> String {
    format!("{corpus}::{doc_id}")
}

/// The closest rows of each row, for the panel that shows one conversation.
#[must_use]
pub fn node_neighbor_lists(
    neighbors: &[NeighborList],
    row_count: usize,
    per_node: usize,
) -> Vec<Vec<KnowledgeGraphProjectionNodeNeighborItem>> {
    let mut lists = vec![Vec::new(); row_count];
    for list in neighbors {
        if let Some(own) = lists.get_mut(list.row) {
            let closest = list.neighbors.iter().take(per_node);
            *own = closest
                .map(|entry| KnowledgeGraphProjectionNodeNeighborItem {
                    index: entry.row.into(),
                    similarity: entry.similarity.into(),
                })
                .collect();
        }
    }
    lists
}
