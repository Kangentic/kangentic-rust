//! Keeps the map of each project: builds it in the background, names its regions and answers for it
//! (`graph-service.ts`).
//!
//! All of it runs on the one thread of the worker's requests, inside a `LocalSet`, so work of two requests mixes only
//! where one of them waits.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use indexmap::IndexMap;
use kangentic_config::outside::SyncWorkTimer;
use kangentic_database::Stamps;
use kangentic_retrieval_embedder::summary::store::SummaryStore;
use kangentic_retrieval_index::search::corpora::{CONVERSATION_CORPUS, INDEX_CORPORA};
use kangentic_retrieval_index::store::connection::{IndexDatabase, IndexError, ProjectDatabases};
use kangentic_retrieval_index::store::index_counts::{IndexCountsOptions, read_index_counts};
use kangentic_retrieval_index::store::timed_slices::time_sync_work;
use kangentic_retrieval_index::store::write_budget::WorkClock;
use kangentic_retrieval_index::store::{CorpusTotals, RetrievalStore};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphBuildProgressStage as Stage,
    KnowledgeGraphCoverageSummary, KnowledgeGraphIndexCorpus as IndexCorpus,
    KnowledgeGraphIndexSummary, KnowledgeGraphProjection, KnowledgeGraphSnapshotWire, Number,
};
use rusqlite::Connection;
use tokio::task::AbortHandle;

use super::coverage::aggregate_coverage;
use super::labels::LABELLER_VERSION;
use super::projection::{
    DUTY_CYCLE, ProjectionPass, SCAN_BATCH, is_projection_fresh, read_cached_projection,
    write_projection_cache,
};
use super::region_names::{
    REGION_NAMES_KEY, SUMMARIES_OFF, StoredRegionNames, lay_region_names, name_regions,
    parse_stored_region_names, region_names_current, usable_region_names,
};
use crate::error::{WorkerDatabases, WorkerError};
use crate::sha1_hex;

/// The share of the time the first build of a map may work. Somebody waits for that one.
const FIRST_BUILD_DUTY_CYCLE: f64 = 0.45;
const REGION_NAMES_INTERVAL_MS: f64 = 5.0 * 60_000.0;
const BUILD_PROGRESS_INTERVAL_MS: f64 = 250.0;
const FIRST_BUILD_RETRY_MS: f64 = 60_000.0;

/// One percentage for the whole build. It never says 100.
#[must_use]
pub fn build_percent(stage: Stage, share: f64) -> Number {
    let share = share.clamp(0.0, 1.0);
    Number::new(match stage {
        Stage::Reading => (share * 95.0).floor(),
        Stage::Placing => 95.0 + (share * 3.0).floor(),
        Stage::Naming => 99.0,
    })
}

type AgentNamesOf = dyn Fn(&str) -> Option<String> + Send + Sync;
type OnBuildProgress = dyn Fn(&str, KnowledgeGraphBuildProgress);

/// What the maps need from the rest of the worker.
pub struct GraphDeps<Databases> {
    pub databases: Arc<Databases>,
    pub clock: Arc<dyn WorkClock>,
    /// Milliseconds since 1970. A pass is numbered by it, so a worker that starts again uses no number twice.
    pub epoch_ms: Box<dyn Fn() -> f64>,
    pub timer: SyncWorkTimer,
    pub stamps: Arc<dyn Stamps + Send + Sync>,
    /// What an agent is called, by the kind a session has.
    pub agent_names: Arc<AgentNamesOf>,
    /// A project has another map, or other names on it.
    pub on_changed: Box<dyn Fn(&str)>,
    /// How far the first build of a map is.
    pub on_build_progress: Box<OnBuildProgress>,
}

struct RunningPass {
    aborted: Cell<bool>,
    progress: Cell<Option<KnowledgeGraphBuildProgress>>,
    /// Whether the app was told of `progress`.
    pushed: Cell<bool>,
    last_push_at: Cell<f64>,
    progress_timer: RefCell<Option<AbortHandle>>,
}

impl RunningPass {
    const fn new() -> Self {
        Self {
            aborted: Cell::new(false),
            progress: Cell::new(None),
            pushed: Cell::new(false),
            last_push_at: Cell::new(f64::NEG_INFINITY),
            progress_timer: RefCell::new(None),
        }
    }

    fn clear_timer(&self) {
        if let Some(timer) = self.progress_timer.take() {
            timer.abort();
        }
    }
}

struct Naming {
    last_run_at: Cell<f64>,
    timer: RefCell<Option<AbortHandle>>,
    running: Cell<bool>,
    again: Cell<bool>,
    again_urgent: Cell<bool>,
}

impl Naming {
    const fn new() -> Self {
        Self {
            last_run_at: Cell::new(f64::NEG_INFINITY),
            timer: RefCell::new(None),
            running: Cell::new(false),
            again: Cell::new(false),
            again_urgent: Cell::new(false),
        }
    }
}

struct CorpusCache {
    fingerprint: String,
    totals: Vec<CorpusTotals>,
    other_text_bytes: i64,
}

struct Inner<Databases> {
    deps: GraphDeps<Databases>,
    summary_names_on: Cell<bool>,
    running: RefCell<HashMap<String, Rc<RunningPass>>>,
    naming: RefCell<HashMap<String, Rc<Naming>>>,
    coverage: RefCell<HashMap<String, (String, KnowledgeGraphCoverageSummary)>>,
    corpora: RefCell<HashMap<String, Rc<CorpusCache>>>,
    /// The map as JSON, by the key that names it.
    projection_json: RefCell<HashMap<String, (String, String)>>,
    first_build_failed_at: RefCell<HashMap<String, f64>>,
    passes: Cell<u32>,
}

/// The vectors the index holds.
struct Embedding {
    dimensions: Number,
    model_tag: String,
}

impl Embedding {
    /// What is stored, or this when nothing is.
    fn resolve(
        store: &RetrievalStore<'_>,
        model_tag: &str,
        dimensions: Number,
    ) -> Result<Self, IndexError> {
        Ok(match store.stored_embedding_signature()? {
            Some(stored) => Self {
                dimensions: Number::new(stored.dimensions),
                model_tag: stored.model_tag,
            },
            None => Self {
                dimensions,
                model_tag: model_tag.to_owned(),
            },
        })
    }

    /// 0 when it is no width at all, which a pass refuses.
    fn width(&self) -> usize {
        let whole = self.dimensions.as_i64();
        whole
            .and_then(|width| usize::try_from(width).ok())
            .unwrap_or(0)
    }
}

/// The maps of the projects.
pub struct GraphService<Databases>(Rc<Inner<Databases>>);

impl<Databases> Clone for GraphService<Databases> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Databases> GraphService<Databases>
where
    Databases: WorkerDatabases + 'static,
    <Databases as ProjectDatabases>::Database: 'static,
{
    #[must_use]
    pub fn new(deps: GraphDeps<Databases>) -> Self {
        Self(Rc::new(Inner {
            deps,
            summary_names_on: Cell::new(false),
            running: RefCell::default(),
            naming: RefCell::default(),
            coverage: RefCell::default(),
            corpora: RefCell::default(),
            projection_json: RefCell::default(),
            first_build_failed_at: RefCell::default(),
            passes: Cell::new(0),
        }))
    }

    /// Whether the summaries of the tasks may name the regions.
    pub fn set_summary_names_on(&self, on: bool) {
        self.0.summary_names_on.set(on);
    }

    /// Names the regions again: now when it is urgent, and else at most every five minutes.
    pub fn request_region_names(&self, project_id: &str, urgent: bool) {
        self.schedule_region_names(project_id, urgent);
    }

    /// The map as it was built last, with its names.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn projection(
        &self,
        project_id: &str,
    ) -> Result<Option<KnowledgeGraphProjection>, WorkerError> {
        let database = self.0.deps.databases.open_or_fail(project_id)?;
        let named = database.with(|connection| self.named_projection(project_id, connection))?;
        Ok(named.map(|(projection, _)| projection))
    }

    /// The map and what the index holds. Without the map when `known_projection_key` still names it.
    ///
    /// # Errors
    /// When the database does not answer.
    pub fn snapshot(
        &self,
        project_id: &str,
        model_tag: &str,
        known_projection_key: Option<&str>,
    ) -> Result<KnowledgeGraphSnapshotWire, WorkerError> {
        let database = self.0.deps.databases.open_or_fail(project_id)?;
        let (named, mut wire) =
            database.with(|connection| self.read_snapshot(project_id, model_tag, connection))?;
        let Some((projection, key)) = named else {
            self.0.projection_json.borrow_mut().remove(project_id);
            wire.projection = Some(None);
            wire.projection_key = Some(None);
            return Ok(wire);
        };
        wire.projection_key = Some(Some(key.clone()));
        if known_projection_key == Some(key.as_str()) {
            wire.projection_unchanged = Some(true);
            return Ok(wire);
        }
        let mut kept = self.0.projection_json.borrow_mut();
        if let Some((_, json)) = kept
            .get(project_id)
            .filter(|(kept_key, _)| *kept_key == key)
        {
            wire.projection_json = Some(json.clone());
            return Ok(wire);
        }
        // A map holds only numbers and text, so it always has a JSON form.
        let json = time_sync_work(&self.0.deps.timer, "graph:projection-json", || {
            serde_json::to_string(&projection).unwrap_or_default()
        });
        kept.insert(project_id.to_owned(), (key, json.clone()));
        wire.projection_json = Some(json);
        Ok(wire)
    }

    /// Builds the map in the background, unless it is being built. Answers how far a first build is.
    pub fn mark_dirty(
        &self,
        project_id: &str,
        model_tag: &str,
        dimensions: Number,
    ) -> Option<KnowledgeGraphBuildProgress> {
        if let Some(current) = self.0.running.borrow().get(project_id) {
            return current.progress.get();
        }
        let start = match self.read_start(project_id, model_tag, dimensions) {
            Ok(start) => start?,
            Err(error) => {
                tracing::error!("[knowledge-graph] projection pass failed: {error}");
                return None;
            }
        };
        if start.is_first_build {
            let failed_at = self
                .0
                .first_build_failed_at
                .borrow()
                .get(project_id)
                .copied();
            if failed_at.is_some_and(|failed_at| self.now() - failed_at < FIRST_BUILD_RETRY_MS) {
                return None;
            }
        }
        let count = self.0.passes.get();
        self.0.passes.set((count + 1) % 1000);
        let pass = Number::new((self.0.deps.epoch_ms)().floor() * 1000.0 + f64::from(count));
        let entry = Rc::new(RunningPass::new());
        let reporter = ProgressReporter {
            service: self.clone(),
            project_id: project_id.to_owned(),
            entry: Rc::clone(&entry),
            // A refresh says nothing: the old map stays on the screen.
            pass: start.is_first_build.then_some(pass),
        };
        reporter.report(Stage::Reading, 0.0);

        let service = self.clone();
        let project = project_id.to_owned();
        let mut work = Box::pin(async move {
            service.run_pass(&project, start, &reporter).await;
            reporter.entry.clear_timer();
        });
        // As far as it gets without a wait, so the answer says what that found.
        let mut context = Context::from_waker(Waker::noop());
        if let Poll::Ready(()) = work.as_mut().poll(&mut context) {
            return entry.progress.get();
        }
        self.0
            .running
            .borrow_mut()
            .insert(project_id.to_owned(), Rc::clone(&entry));
        let service = self.clone();
        let project = project_id.to_owned();
        let own = Rc::clone(&entry);
        tokio::task::spawn_local(async move {
            work.await;
            let mut running = service.0.running.borrow_mut();
            // A project that was forgotten can have a later pass by now.
            if running
                .get(&project)
                .is_some_and(|current| Rc::ptr_eq(current, &own))
            {
                running.remove(&project);
            }
        });
        entry.progress.get()
    }

    /// Stops all work for a project, and drops what is remembered of it.
    pub fn forget(&self, project_id: &str) {
        let pass = self.0.running.borrow_mut().remove(project_id);
        if let Some(pass) = pass {
            pass.aborted.set(true);
            pass.clear_timer();
        }
        self.0.first_build_failed_at.borrow_mut().remove(project_id);
        let naming = self.0.naming.borrow_mut().remove(project_id);
        if let Some(timer) = naming.and_then(|state| state.timer.take()) {
            timer.abort();
        }
        self.0.projection_json.borrow_mut().remove(project_id);
        self.0.coverage.borrow_mut().remove(project_id);
        self.0.corpora.borrow_mut().remove(project_id);
    }

    fn now(&self) -> f64 {
        self.0.deps.clock.now()
    }

    fn summary_key(&self, connection: &Connection) -> String {
        if !self.0.summary_names_on.get() {
            return SUMMARIES_OFF.to_owned();
        }
        SummaryStore::new(connection)
            .fingerprint()
            .unwrap_or_else(|_| SUMMARIES_OFF.to_owned())
    }

    /// The map with its names, and what names both. Asks for new names when these are not the latest.
    fn named_projection(
        &self,
        project_id: &str,
        connection: &Connection,
    ) -> Result<Option<(KnowledgeGraphProjection, String)>, IndexError> {
        let store = RetrievalStore::new(connection);
        let projection = time_sync_work(&self.0.deps.timer, "graph:projection", || {
            read_cached_projection(&store)
        })?;
        let Some(mut projection) = projection else {
            return Ok(None);
        };
        let summaries = self.summary_key(connection);
        let raw_names = store.meta(REGION_NAMES_KEY)?;
        let stored = parse_stored_region_names(raw_names.as_deref());
        let stored = stored.as_ref();
        let usable = usable_region_names(stored, &projection.signature, &summaries).is_some();
        if !region_names_current(stored, &projection.signature, &summaries) {
            self.schedule_region_names(project_id, !usable);
        }
        let shown_names = raw_names.as_deref().filter(|_| usable).unwrap_or_default();
        let key = sha1_hex([projection.signature.as_str(), "\0", shown_names]);
        lay_region_names(&mut projection, stored, &summaries);
        Ok(Some((projection, key)))
    }

    /// All of a snapshot but the map, which is beside it.
    fn read_snapshot(
        &self,
        project_id: &str,
        model_tag: &str,
        connection: &Connection,
    ) -> Result<
        (
            Option<(KnowledgeGraphProjection, String)>,
            KnowledgeGraphSnapshotWire,
        ),
        IndexError,
    > {
        let store = RetrievalStore::new(connection);
        let coverage = self.coverage(project_id, &store)?;
        let named = self.named_projection(project_id, connection)?;
        let projection = named.as_ref().map(|(projection, _)| projection);
        let embedding = Embedding::resolve(&store, model_tag, Number::ZERO)?;
        let index = self.index_summary(
            project_id,
            connection,
            projection,
            model_tag,
            embedding.dimensions,
        )?;
        let running = self.0.running.borrow();
        let running = running.get(project_id);
        let fresh = is_projection_fresh(
            projection,
            &embedding.model_tag,
            coverage.total_embedded_chunks,
            store.max_chunk_id(IndexCorpus::Conversation)?,
        );
        let wire = KnowledgeGraphSnapshotWire {
            project_id: project_id.to_owned(),
            coverage,
            index,
            building: running.is_some(),
            build_progress: running.and_then(|pass| pass.progress.get()),
            stale: !fresh,
            semantic_available: store.has_vec(),
            projection: None,
            projection_key: None,
            projection_json: None,
            projection_unchanged: None,
        };
        Ok((named, wire))
    }

    fn coverage(
        &self,
        project_id: &str,
        store: &RetrievalStore<'_>,
    ) -> Result<KnowledgeGraphCoverageSummary, IndexError> {
        let fingerprint = store.coverage_fingerprint()?;
        if let Some((_, coverage)) = self
            .0
            .coverage
            .borrow()
            .get(project_id)
            .filter(|(kept, _)| *kept == fingerprint)
        {
            return Ok(coverage.clone());
        }
        let coverage = time_sync_work(&self.0.deps.timer, "graph:coverage", || {
            let known = store.known_conversation_doc_ids()?;
            Ok::<_, IndexError>(aggregate_coverage(
                &store.list_index_state(IndexCorpus::Conversation)?,
                &store.document_chunk_totals(CONVERSATION_CORPUS)?,
                &known,
            ))
        })?;
        self.0
            .coverage
            .borrow_mut()
            .insert(project_id.to_owned(), (fingerprint, coverage.clone()));
        Ok(coverage)
    }

    fn index_summary(
        &self,
        project_id: &str,
        connection: &Connection,
        projection: Option<&KnowledgeGraphProjection>,
        model_tag: &str,
        dimensions: Number,
    ) -> Result<KnowledgeGraphIndexSummary, IndexError> {
        let store = RetrievalStore::new(connection);
        let fingerprint = store.corpus_fingerprint()?;
        let kept = self.0.corpora.borrow().get(project_id).cloned();
        let cached = match kept.filter(|kept| kept.fingerprint == fingerprint) {
            Some(cached) => cached,
            None => {
                let read = time_sync_work(&self.0.deps.timer, "graph:index-totals", || {
                    let others: Vec<IndexCorpus> = INDEX_CORPORA
                        .into_iter()
                        .filter(|corpus| *corpus != IndexCorpus::Conversation)
                        .collect();
                    Ok::<_, IndexError>(Rc::new(CorpusCache {
                        fingerprint,
                        totals: store.corpus_totals()?,
                        other_text_bytes: store.corpus_text_bytes(&others)?,
                    }))
                })?;
                self.0
                    .corpora
                    .borrow_mut()
                    .insert(project_id.to_owned(), Rc::clone(&read));
                read
            }
        };
        let options = IndexCountsOptions {
            model_tag,
            semantic: true,
            summaries: true,
        };
        let counts = read_index_counts(
            &store,
            &SummaryStore::new(connection),
            &cached.totals,
            options,
        );
        let other_embedded: i64 = cached
            .totals
            .iter()
            .filter(|entry| entry.corpus != IndexCorpus::Conversation.as_str())
            .map(|entry| entry.embedded_chunks)
            .sum();
        let map_bytes = projection.map_or(Number::ZERO, |projection| projection.storage_bytes);
        Ok(KnowledgeGraphIndexSummary {
            corpora: counts.corpora,
            summaries: counts.summaries,
            storage_bytes: map_bytes
                + Number::from(cached.other_text_bytes)
                + Number::from(other_embedded) * dimensions * Number::from(4),
        })
    }

    /// What a pass starts from. None when the index can hold no vectors.
    fn read_start(
        &self,
        project_id: &str,
        model_tag: &str,
        dimensions: Number,
    ) -> Result<Option<PassStart<<Databases as ProjectDatabases>::Database>>, WorkerError> {
        let database = self.0.deps.databases.open_or_fail(project_id)?;
        let read = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            if !store.has_vec() {
                return Ok(None);
            }
            let is_first_build = read_cached_projection(&store)?.is_none();
            Ok(Some((
                is_first_build,
                Embedding::resolve(&store, model_tag, dimensions)?,
            )))
        })?;
        Ok(read.map(|(is_first_build, embedding)| PassStart {
            database,
            is_first_build,
            embedding,
        }))
    }

    async fn run_pass(
        &self,
        project_id: &str,
        start: PassStart<<Databases as ProjectDatabases>::Database>,
        reporter: &ProgressReporter<Databases>,
    ) {
        let entry = &reporter.entry;
        match self.build(project_id, &start, reporter).await {
            Ok(true) => (self.0.deps.on_changed)(project_id),
            Ok(false) => {}
            Err(error) => {
                tracing::error!("[knowledge-graph] projection pass failed: {error}");
                if start.is_first_build && !entry.aborted.get() {
                    self.0
                        .first_build_failed_at
                        .borrow_mut()
                        .insert(project_id.to_owned(), self.now());
                    (self.0.deps.on_changed)(project_id);
                }
            }
        }
    }

    /// Builds the map, keeps it and names its regions. False when the project was forgotten meanwhile.
    async fn build(
        &self,
        project_id: &str,
        start: &PassStart<<Databases as ProjectDatabases>::Database>,
        reporter: &ProgressReporter<Databases>,
    ) -> Result<bool, WorkerError> {
        let deps = &self.0.deps;
        let entry = &reporter.entry;
        let started_at = self.now();
        let placing_at = Cell::new(None);
        let pass = ProjectionPass {
            database: &start.database,
            model_tag: &start.embedding.model_tag,
            dimensions: start.embedding.width(),
            duty_cycle: if start.is_first_build {
                FIRST_BUILD_DUTY_CYCLE
            } else {
                DUTY_CYCLE
            },
            scan_batch: SCAN_BATCH,
            waits_to_write: true,
            clock: &*deps.clock,
            timer: &deps.timer,
            stamps: &*deps.stamps,
            agent_names: &*deps.agent_names,
            aborted: &|| entry.aborted.get(),
            on_progress: &|stage, share| {
                if stage == Stage::Placing && placing_at.get().is_none() {
                    placing_at.set(Some(self.now()));
                }
                reporter.report(stage, share);
            },
        };
        let Some((projection, counts)) = pass.run().await? else {
            return Ok(false);
        };
        if entry.aborted.get() {
            return Ok(false);
        }
        start.database.with(|connection| {
            write_projection_cache(&RetrievalStore::new(connection), &projection, &deps.timer)
        })?;
        self.0.first_build_failed_at.borrow_mut().remove(project_id);
        let naming_at = self.now();
        reporter.report(Stage::Naming, 1.0);
        match self.make_region_names(project_id).await {
            Ok(_) => {
                if let Some(state) = self.0.naming.borrow().get(project_id) {
                    state.last_run_at.set(self.now());
                }
            }
            Err(error) => tracing::error!("[knowledge-graph] region names failed: {error}"),
        }
        let reading_ms = placing_at.get().unwrap_or(naming_at) - started_at;
        let placing_ms = placing_at
            .get()
            .map_or(0.0, |placing_at| naming_at - placing_at);
        tracing::info!(
            "[knowledge-graph] map rebuilt: {} conversations, {} read again ({} vectors) in {:.0} ms \
             (reading {reading_ms:.0} ms, placing {placing_ms:.0} ms, naming {:.0} ms)",
            counts.documents,
            counts.documents_read,
            counts.vectors_read,
            self.now() - started_at,
            self.now() - naming_at,
        );
        Ok(!entry.aborted.get())
    }

    /// Makes the names of the map's regions. False when the names there are still the latest, or the map was
    /// built anew meanwhile.
    async fn make_region_names(&self, project_id: &str) -> Result<bool, WorkerError> {
        let deps = &self.0.deps;
        let database = deps.databases.open_or_fail(project_id)?;
        let read = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            let Some(projection) = read_cached_projection(&store)? else {
                return Ok(None);
            };
            let summaries = self.summary_key(connection);
            let stored = parse_stored_region_names(store.meta(REGION_NAMES_KEY)?.as_deref());
            if region_names_current(stored.as_ref(), &projection.signature, &summaries) {
                return Ok(None);
            }
            let summary_by_task: Option<IndexMap<String, String>> = if summaries == SUMMARIES_OFF {
                None
            } else {
                let all = SummaryStore::new(connection).all()?;
                Some(
                    all.into_iter()
                        .map(|(task_id, entry)| (task_id, entry.text))
                        .collect(),
                )
            };
            Ok(Some((projection, summaries, summary_by_task)))
        })?;
        let Some((projection, summaries, summary_by_task)) = read else {
            return Ok(false);
        };
        let mut names = IndexMap::new();
        for clustering in &projection.clusterings {
            let named = time_sync_work(&deps.timer, "graph:region-names", || {
                name_regions(
                    &projection,
                    clustering.granularity,
                    summary_by_task.as_ref(),
                )
            });
            names.insert(clustering.granularity, named);
            deps.clock.yield_turn().await;
        }
        let stored = StoredRegionNames {
            signature: projection.signature,
            labeller_version: LABELLER_VERSION.into(),
            summaries,
            names,
        };
        let changed = database.with(|connection| {
            let store = RetrievalStore::new(connection);
            let latest = read_cached_projection(&store)?;
            if latest.is_none_or(|latest| latest.signature != stored.signature) {
                return Ok(false);
            }
            let json = serde_json::to_string(&stored).unwrap_or_default();
            store.set_meta(REGION_NAMES_KEY, &json)?;
            Ok(true)
        })?;
        Ok(changed)
    }

    fn is_naming(&self, project_id: &str, state: &Rc<Naming>) -> bool {
        let naming = self.0.naming.borrow();
        naming
            .get(project_id)
            .is_some_and(|current| Rc::ptr_eq(current, state))
    }

    fn schedule_region_names(&self, project_id: &str, urgent: bool) {
        let state = Rc::clone(
            self.0
                .naming
                .borrow_mut()
                .entry(project_id.to_owned())
                .or_insert_with(|| Rc::new(Naming::new())),
        );
        if state.running.get() {
            state.again.set(true);
            state.again_urgent.set(state.again_urgent.get() || urgent);
            return;
        }
        if let Some(timer) = &*state.timer.borrow() {
            if !urgent {
                return;
            }
            timer.abort();
        }
        let wait_ms = if urgent {
            0.0
        } else {
            (state.last_run_at.get() + REGION_NAMES_INTERVAL_MS - self.now()).max(0.0)
        };
        let service = self.clone();
        let owner = Rc::clone(&state);
        let project = project_id.to_owned();
        // The wait starts now, not when the task gets its first turn.
        let wait = self.0.deps.clock.sleep(wait_ms);
        let timer = tokio::task::spawn_local(async move {
            wait.await;
            owner.timer.take();
            service.run_region_names(&project, &owner).await;
        });
        state.timer.replace(Some(timer.abort_handle()));
    }

    async fn run_region_names(&self, project_id: &str, state: &Rc<Naming>) {
        state.running.set(true);
        match self.make_region_names(project_id).await {
            Ok(changed) => {
                if changed && self.is_naming(project_id, state) {
                    (self.0.deps.on_changed)(project_id);
                }
            }
            Err(error) => tracing::error!("[knowledge-graph] region names failed: {error}"),
        }
        state.running.set(false);
        state.last_run_at.set(self.now());
        let urgent = state.again_urgent.replace(false);
        if state.again.replace(false) && self.is_naming(project_id, state) {
            self.schedule_region_names(project_id, urgent);
        }
    }
}

struct PassStart<Database> {
    database: Database,
    is_first_build: bool,
    embedding: Embedding,
}

/// Tells the app how far a first build is: a new stage at once, and within one at most every 250 ms.
struct ProgressReporter<Databases> {
    service: GraphService<Databases>,
    project_id: String,
    entry: Rc<RunningPass>,
    /// The number of the pass. None when nothing is told of it.
    pass: Option<Number>,
}

impl<Databases: 'static> ProgressReporter<Databases> {
    fn report(&self, stage: Stage, share: f64) {
        let Some(pass) = self.pass else {
            return;
        };
        let percent = build_percent(stage, share);
        let progress = KnowledgeGraphBuildProgress {
            pass,
            stage,
            percent,
        };
        let previous = self.entry.progress.get();
        if previous.as_ref() == Some(&progress) {
            return;
        }
        self.entry.progress.set(Some(progress));
        self.entry.pushed.set(false);
        if previous.is_none_or(|previous| previous.stage != stage) {
            self.entry.clear_timer();
            push_latest(&self.service, &self.project_id, &self.entry);
            return;
        }
        if self.entry.progress_timer.borrow().is_some() {
            return;
        }
        let clock = &self.service.0.deps.clock;
        let wait_ms =
            (self.entry.last_push_at.get() + BUILD_PROGRESS_INTERVAL_MS - clock.now()).max(0.0);
        if wait_ms == 0.0 {
            push_latest(&self.service, &self.project_id, &self.entry);
            return;
        }
        let service = self.service.clone();
        let project_id = self.project_id.clone();
        let entry = Rc::clone(&self.entry);
        let wait = clock.sleep(wait_ms);
        let timer = tokio::task::spawn_local(async move {
            wait.await;
            push_latest(&service, &project_id, &entry);
        });
        self.entry
            .progress_timer
            .replace(Some(timer.abort_handle()));
    }
}

fn push_latest<Databases>(
    service: &GraphService<Databases>,
    project_id: &str,
    entry: &RunningPass,
) {
    entry.progress_timer.take();
    if entry.aborted.get() || entry.pushed.get() {
        return;
    }
    let Some(progress) = entry.progress.get() else {
        return;
    };
    entry.pushed.set(true);
    entry.last_push_at.set(service.0.deps.clock.now());
    (service.0.deps.on_build_progress)(project_id, progress);
}
