//! The one place that embeds (`embed-engine.ts`). Whatever adds passages to an index only says so, with
//! `mark_dirty`. This works them off in the background, a small batch at a time, one project after the other.
//!
//! The index is the queue: a passage without a vector is one that waits. So nothing is lost when a batch is.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt as _;
use indexmap::IndexSet;
use kangentic_retrieval_index::app::{KnownProjects, SearchSettings};
use kangentic_retrieval_index::retrieval_service::{
    EmbedEngine, EmbedEngineState, EmbeddingModels,
};
use kangentic_retrieval_index::search::corpora::CONVERSATION_CORPUS;
use kangentic_retrieval_index::store::EmbeddingWrite;
use kangentic_retrieval_index::types::Embedder;
use kangentic_shared_content::retrieval::embedding_models::{
    EmbeddingModelDef, resolve_embedding_model,
};
use kangentic_shared_types::{
    AppConfigKnowledgeGraph, KnowledgeGraphAcceleration, Number, OrUnknown,
};
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::{Instant, sleep, timeout};

use super::client::EmbedWorkerClient;
use super::config::{EMBED_DRAIN_BATCH, EMBED_DUTY_CYCLE};
use super::store_access::{EmbedNextBatch, EmbedStoreAccess, EmbedWrite};
use crate::lock;

/// How often a run that embeds task records says how far it is.
pub const RECORD_PROGRESS_INTERVAL: Duration = Duration::from_secs(30);
/// The batches before a run's speed counts as this computer's. The first one also warms the worker up.
pub const RATE_MIN_BATCHES: usize = 3;

/// How long to rest after a batch, so that the worker is busy for no more than this share of the time.
#[must_use]
pub fn compute_embed_sleep_ms(last_batch_ms: f64, duty_cycle: f64) -> f64 {
    if duty_cycle <= 0.0 {
        return 0.0;
    }
    (last_batch_ms * (1.0 / duty_cycle - 1.0)).max(0.0)
}

#[derive(Debug, Clone, Copy)]
pub struct EmbedPacing {
    pub duty_cycle: f64,
    pub drain_batch_size: usize,
    /// How long a batch waits for questions at most. Without an end, many questions would stop it for good.
    pub interactive_idle_wait_cap: Duration,
    /// The rest after a batch that failed and may work later.
    pub transient_backoff: Duration,
}

impl Default for EmbedPacing {
    fn default() -> Self {
        Self {
            duty_cycle: EMBED_DUTY_CYCLE,
            drain_batch_size: EMBED_DRAIN_BATCH,
            interactive_idle_wait_cap: Duration::from_millis(300),
            transient_backoff: Duration::from_secs(2),
        }
    }
}

pub type CreateEmbedClient = Box<
    dyn Fn(&'static EmbeddingModelDef, KnowledgeGraphAcceleration) -> Arc<dyn EmbedWorkerClient>
        + Send
        + Sync,
>;

pub struct EmbedEngineParts {
    pub settings: Arc<dyn SearchSettings>,
    pub projects: Arc<dyn KnownProjects>,
    pub models: Arc<dyn EmbeddingModels>,
    pub store: Arc<dyn EmbedStoreAccess>,
    /// `EmbedClients::client`
    pub create_client: CreateEmbedClient,
    pub pacing: EmbedPacing,
}

/// The app's one engine. Clones are the same one.
#[derive(Clone)]
pub struct CentralEmbedEngine(Arc<Inner>);

struct Inner {
    parts: EmbedEngineParts,
    runtime: Handle,
    /// Keeps one wake, so a project that is marked just before the loop waits is not missed.
    wake: Notify,
    state: Mutex<State>,
}

/// The client in use, and what it was made for.
struct ActiveClient {
    client: Arc<dyn EmbedWorkerClient>,
    model_id: &'static str,
    /// As it is in the settings. Another word is another client, one the app does not know as well.
    acceleration: OrUnknown<KnowledgeGraphAcceleration>,
}

type OnRecordsEmbedded = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct State {
    has_started: bool,
    is_disposed: bool,
    active: Option<ActiveClient>,
    /// In the order they get their turn.
    dirty: IndexSet<String>,
    runs: HashMap<String, DrainRun>,
    on_records_embedded: Option<OnRecordsEmbedded>,
    chunks_per_minute: Option<f64>,
}

/// The batches of a project since it last had none.
#[derive(Clone, Copy)]
struct DrainRun {
    started_at: Instant,
    chunks: usize,
    batches: usize,
    /// Those that are not of a conversation. Only for them is a listener told: it reads the index again, which is
    /// too much work after each turn of an agent.
    side_chunks: usize,
    reported_at: Instant,
}

enum DrainResult {
    Drained,
    MorePending,
    Crashed,
    /// It did not work now.
    Transient,
}

/// A failure that costs the project its turn.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct DrainFailure(String);

fn as_ms(duration: Duration) -> f64 {
    // Whole milliseconds, as `Date.now()` has them.
    Number::from(u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)).get()
}

impl CentralEmbedEngine {
    /// Call it inside the app's runtime.
    #[must_use]
    pub fn new(parts: EmbedEngineParts) -> Self {
        Self(Arc::new(Inner {
            parts,
            runtime: Handle::current(),
            wake: Notify::new(),
            state: Mutex::default(),
        }))
    }
}

impl Inner {
    fn knowledge_graph(&self) -> AppConfigKnowledgeGraph {
        self.parts
            .settings
            .app()
            .knowledge_graph
            .unwrap_or_default()
    }

    /// Off on a computer the model does not run on, whatever the settings say.
    fn is_semantic_enabled(&self, settings: &AppConfigKnowledgeGraph) -> bool {
        self.parts.models.is_supported() && settings.enabled == Some(true)
    }

    /// The client for these settings. One for other settings is let go of. None when the engine is done, or search
    /// by meaning is off by now.
    fn client_for(
        &self,
        model: &'static EmbeddingModelDef,
        settings: &AppConfigKnowledgeGraph,
    ) -> Option<Arc<dyn EmbedWorkerClient>> {
        let auto = OrUnknown::Known(KnowledgeGraphAcceleration::Auto);
        let acceleration = settings.acceleration.clone().unwrap_or(auto);
        let mut state = lock(&self.state);
        if state.is_disposed {
            return None;
        }
        if let Some(active) = &state.active {
            if active.model_id == model.id && active.acceleration == acceleration {
                return Some(Arc::clone(&active.client));
            }
            active.client.dispose();
        }
        // A client takes the runtime it is made in, and this can run on a thread outside of it.
        let _runtime = self.runtime.enter();
        // The original looks for cpu alone, so a word it does not know is as good as auto.
        let known = match &acceleration {
            OrUnknown::Known(acceleration) => *acceleration,
            OrUnknown::Unknown(_) => KnowledgeGraphAcceleration::Auto,
        };
        let client = (self.parts.create_client)(model, known);
        state.active = Some(ActiveClient {
            client: Arc::clone(&client),
            model_id: model.id,
            acceleration,
        });
        drop(state);
        // Switched off on another thread just before, when there was no client yet to let go of.
        if !self.is_semantic_enabled(&self.knowledge_graph()) {
            self.let_go();
            return None;
        }
        Some(client)
    }

    fn let_go(&self) {
        let active = lock(&self.state).active.take();
        if let Some(active) = active {
            active.client.dispose();
        }
    }

    /// The client for a question, or None when the search has to go by words alone.
    fn resolve_client(&self) -> Option<Arc<dyn EmbedWorkerClient>> {
        let settings = self.knowledge_graph();
        if lock(&self.state).is_disposed || !self.is_semantic_enabled(&settings) {
            return None;
        }
        let model = resolve_embedding_model(settings.local_model.as_deref());
        if !self.parts.models.is_present(model) {
            return None;
        }
        self.client_for(model, &settings)
            .filter(|client| !client.is_crashed())
    }

    fn mark_dirty(&self, project_id: &str) {
        {
            let mut state = lock(&self.state);
            if state.is_disposed {
                return;
            }
            state.dirty.insert(project_id.to_owned());
        }
        self.wake.notify_one();
    }

    fn active_client(&self) -> Option<Arc<dyn EmbedWorkerClient>> {
        lock(&self.state)
            .active
            .as_ref()
            .map(|active| Arc::clone(&active.client))
    }

    fn tell_records_embedded(&self, project_id: &str) {
        let listener = lock(&self.state).on_records_embedded.clone();
        if let Some(listener) = listener {
            listener(project_id);
        }
    }

    async fn run_loop(&self) {
        loop {
            // What woke the loop until here is in what it reads next. Kept, it would end the next wait at once.
            let _ = self.wake.notified().now_or_never();
            let is_idle = {
                let state = lock(&self.state);
                if state.is_disposed {
                    return;
                }
                state.dirty.is_empty()
            };
            if is_idle {
                // The one place that lets go, so that a turn that failed does so too.
                if let Some(client) = self.active_client() {
                    client.set_warm_hold(false);
                }
            }
            let settings = self.knowledge_graph();
            if is_idle || !self.is_semantic_enabled(&settings) {
                self.wake.notified().await;
                continue;
            }
            let model = resolve_embedding_model(settings.local_model.as_deref());
            let models = Arc::clone(&self.parts.models);
            let look = tokio::task::spawn_blocking(move || models.is_present(model));
            let is_present = look.await.unwrap_or(false);
            // The original looks and goes on in one step. Here a setting can change meanwhile, and a client for the
            // old ones would take the place of the right one.
            let now = self.knowledge_graph();
            if (now.enabled, &now.local_model, &now.acceleration)
                != (
                    settings.enabled,
                    &settings.local_model,
                    &settings.acceleration,
                )
            {
                continue;
            }
            let Some(project_id) = lock(&self.state).dirty.shift_remove_index(0) else {
                continue;
            };
            if !is_present {
                continue;
            }
            let result = self.drain_once(&project_id, model, &settings).await;
            if lock(&self.state).is_disposed {
                return;
            }
            match result {
                Ok(DrainResult::Drained) => {}
                Ok(DrainResult::MorePending | DrainResult::Transient) => {
                    // At the end: the others go first.
                    lock(&self.state).dirty.insert(project_id);
                }
                Ok(DrainResult::Crashed) => {
                    // The projects share the client, so none of them can go on.
                    lock(&self.state).dirty.insert(project_id);
                    self.wake.notified().await;
                }
                Err(error) => tracing::warn!("[embed-engine] drain iteration failed: {error}"),
            }
        }
    }

    /// Embeds one batch of a project at most.
    async fn drain_once(
        &self,
        project_id: &str,
        model: &'static EmbeddingModelDef,
        settings: &AppConfigKnowledgeGraph,
    ) -> Result<DrainResult, DrainFailure> {
        // It is off or done. The project still waits.
        let Some(client) = self.client_for(model, settings) else {
            return Ok(DrainResult::MorePending);
        };
        if client.is_crashed() {
            return Ok(DrainResult::Crashed);
        }

        let pacing = &self.parts.pacing;
        let batch = self.parts.store.next_batch(EmbedNextBatch {
            project_id: project_id.to_owned(),
            dimensions: model.dimensions,
            model_tag: model.model_tag.to_owned(),
            limit: pacing.drain_batch_size,
        });
        let batch = match batch.await {
            Ok(Some(batch)) => batch,
            Ok(None) => return Ok(DrainResult::Drained),
            // The search worker starts again.
            Err(error) if error.is_unavailable() => return Ok(self.back_off().await),
            Err(error) => {
                tracing::warn!(
                    "[embed-engine] nextBatch failed for {project_id}; leaving the project: {error}"
                );
                return Ok(DrainResult::Drained);
            }
        };
        if batch.is_empty() {
            self.end_run(project_id, model);
            return Ok(DrainResult::Drained);
        }

        // Only now that there is a batch. The status marks the project every 1.5 seconds, and a hold each time
        // would never let an idle worker end.
        client.set_warm_hold(true);
        // After the limit the batch runs although somebody still asks.
        let _ = timeout(
            pacing.interactive_idle_wait_cap,
            client.wait_for_interactive_idle(),
        )
        .await;
        let started_at = Instant::now();
        lock(&self.state)
            .runs
            .entry(project_id.to_owned())
            .or_insert(DrainRun {
                started_at,
                chunks: 0,
                batches: 0,
                side_chunks: 0,
                reported_at: started_at,
            });

        let texts = batch.iter().map(|chunk| chunk.text.clone()).collect();
        let vectors = client.embed_in_background(texts).await;
        let batch_ms = as_ms(started_at.elapsed());
        let Some(vectors) = vectors.map_err(|error| DrainFailure(error.to_string()))? else {
            return Ok(self.back_off().await);
        };
        let batch_size = batch.len();
        // The original fails on the first text without one while it writes.
        if vectors.len() < batch_size {
            let count = vectors.len();
            return Err(DrainFailure(format!(
                "{count} vectors for {batch_size} texts"
            )));
        }
        let side_chunks = batch
            .iter()
            .filter(|chunk| {
                !CONVERSATION_CORPUS
                    .iter()
                    .any(|corpus| corpus.as_str() == chunk.corpus)
            })
            .count();
        let rows = batch
            .into_iter()
            .zip(vectors)
            .map(|(chunk, vector)| EmbeddingWrite {
                chunk_id: chunk.id,
                vector,
                content_hash: chunk.content_hash,
            });
        let written = self.parts.store.write(EmbedWrite {
            project_id: project_id.to_owned(),
            rows: rows.collect(),
            model_tag: model.model_tag.to_owned(),
        });
        match written.await {
            Ok(()) => {}
            // The passages still wait in the index, and are embedded again.
            Err(error) if error.is_unavailable() => return Ok(self.back_off().await),
            Err(error) => return Err(DrainFailure(error.to_string())),
        }

        let sleep_ms = compute_embed_sleep_ms(batch_ms, pacing.duty_cycle);
        let run = self.count_batch(project_id, batch_size, side_chunks);
        tracing::debug!(
            project_id,
            model_id = model.id,
            batch_size,
            batch_ms,
            sleep_ms,
            duty_cycle = pacing.duty_cycle,
            "[embed-engine] batch"
        );
        sleep(Duration::from_secs_f64(sleep_ms / 1_000.0)).await;
        // After the rest, which is part of how long a batch takes.
        if let Some(run) = run.filter(|run| run.batches >= RATE_MIN_BATCHES) {
            let elapsed_ms = as_ms(run.started_at.elapsed()).max(1.0);
            lock(&self.state).chunks_per_minute =
                Some(Number::from(run.chunks).get() / elapsed_ms * 60_000.0);
        }
        Ok(DrainResult::MorePending)
    }

    async fn back_off(&self) -> DrainResult {
        sleep(self.parts.pacing.transient_backoff).await;
        DrainResult::Transient
    }

    /// Adds a batch to the project's run, and says how far the records are when it is time to.
    fn count_batch(&self, project_id: &str, chunks: usize, side_chunks: usize) -> Option<DrainRun> {
        let (run, reports) = {
            let mut state = lock(&self.state);
            let run = state.runs.get_mut(project_id)?;
            run.chunks += chunks;
            run.batches += 1;
            run.side_chunks += side_chunks;
            let reports =
                run.side_chunks > 0 && run.reported_at.elapsed() >= RECORD_PROGRESS_INTERVAL;
            if reports {
                run.reported_at = Instant::now();
            }
            (*run, reports)
        };
        if reports {
            self.tell_records_embedded(project_id);
        }
        Some(run)
    }

    fn end_run(&self, project_id: &str, model: &EmbeddingModelDef) {
        let Some(run) = lock(&self.state).runs.remove(project_id) else {
            return;
        };
        let elapsed_ms = as_ms(run.started_at.elapsed());
        let per_minute = (elapsed_ms > 0.0)
            .then(|| (Number::from(run.chunks).get() / elapsed_ms * 60_000.0).round());
        tracing::info!(
            project_id,
            model_id = model.id,
            model_tag = model.model_tag,
            chunks_embedded = run.chunks,
            batches = run.batches,
            elapsed_ms,
            chunks_per_minute = per_minute,
            "[embed-engine] drain complete"
        );
        if run.side_chunks > 0 {
            self.tell_records_embedded(project_id);
        }
    }
}

impl EmbedEngine for CentralEmbedEngine {
    fn attach(&self) {
        {
            let mut state = lock(&self.0.state);
            if state.has_started || state.is_disposed {
                return;
            }
            state.has_started = true;
        }
        let inner = Arc::clone(&self.0);
        self.0.runtime.spawn(async move { inner.run_loop().await });
    }

    fn set_on_records_embedded(&self, listener: OnRecordsEmbedded) {
        lock(&self.0.state).on_records_embedded = Some(listener);
    }

    fn mark_dirty(&self, project_id: &str) {
        self.0.mark_dirty(project_id);
    }

    fn embedder(&self) -> Option<Arc<dyn Embedder>> {
        self.0
            .resolve_client()
            .map(|client| -> Arc<dyn Embedder> { client })
    }

    /// Lets go of a client that may no longer be, and has the open project looked at: search by meaning may have
    /// been turned on with the model already here.
    fn reconcile(&self) {
        let settings = self.0.knowledge_graph();
        let is_enabled = self.0.is_semantic_enabled(&settings);
        let open_project = self.0.parts.projects.open_project_id();
        if !is_enabled || open_project.is_none() {
            self.0.let_go();
        }
        let model = resolve_embedding_model(settings.local_model.as_deref());
        // The original takes an empty id for no project here.
        if let Some(project_id) = open_project.filter(|id| !id.is_empty())
            && is_enabled
            && self.0.parts.models.is_present(model)
        {
            self.0.mark_dirty(&project_id);
        }
    }

    fn prewarm(&self) {
        if let Some(client) = self.0.resolve_client() {
            self.0.runtime.spawn(client.prewarm());
        }
    }

    fn state(&self) -> EmbedEngineState {
        let chunks_per_minute = lock(&self.0.state).chunks_per_minute.map(Number::new);
        let Some(client) = self.0.active_client() else {
            return EmbedEngineState {
                chunks_per_minute,
                ..EmbedEngineState::default()
            };
        };
        EmbedEngineState {
            active_device: client.active_device(),
            chunks_per_minute,
            worker_crashed: client.is_crashed(),
            worker_crash_reason: client.crash_reason(),
            worker_load_failed: client.has_load_failed(),
        }
    }

    fn dispose(&self) {
        let active = {
            let mut state = lock(&self.0.state);
            state.is_disposed = true;
            state.runs.clear();
            state.active.take()
        };
        self.0.wake.notify_one();
        if let Some(active) = active {
            active.client.dispose();
        }
    }
}
