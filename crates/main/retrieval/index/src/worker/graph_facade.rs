//! The app's side of the Knowledge Graph's map, which the search worker builds (`graph-facade.ts`).
//!
//! The worker cannot read the settings, so each call says whether summaries may name the regions. It does not
//! know the scheduler of the summaries either: what that is doing is added to its answer here.

use std::sync::{Arc, PoisonError, RwLock};

use kangentic_shared_content::retrieval::index_summary::{
    NO_SUMMARY_ACTIVITY, SummaryActivity, waiting_corpora_of,
};
use kangentic_shared_types::{
    KnowledgeGraphBuildProgress, KnowledgeGraphIndexCorpus, KnowledgeGraphSnapshotWire, Number,
};
use serde::{Deserialize, Serialize};
use tokio::runtime::Handle;

use crate::worker::calls::{CallError, CallTimeout, RetrievalCalls, call, request};
use crate::worker::retrieval_client::{RetrievalEvent, RetrievalEvents};

/// `graph.requestRegionNames`: summaries were written, so the regions get names again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestRegionNames {
    pub project_id: String,
    /// The summaries have caught up: name them now.
    pub urgent: bool,
    pub summary_names_on: bool,
}
request!(RequestRegionNames, "graph.requestRegionNames" => ());

/// `graph.refresh`: builds the map in the background, unless it is being built. Answers how far a first build is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RefreshGraph {
    pub project_id: String,
    pub model_tag: String,
    pub dimensions: Number,
    pub summary_names_on: bool,
}
request!(RefreshGraph, "graph.refresh" => Option<KnowledgeGraphBuildProgress>);

/// `graph.snapshot`: the map as it is, without the points when the caller has them already.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadGraphSnapshot {
    pub project_id: String,
    pub model_tag: String,
    pub summary_names_on: bool,
    pub known_projection_key: Option<String>,
}
request!(ReadGraphSnapshot, "graph.snapshot" => KnowledgeGraphSnapshotWire);

type Shared<Function> = RwLock<Arc<Function>>;
type OnChanged = dyn Fn(&str) + Send + Sync;
type OnBuildProgress = dyn Fn(&str, &KnowledgeGraphBuildProgress) + Send + Sync;
type ReadSummaryActivity = dyn Fn(&str) -> SummaryActivity + Send + Sync;
type OnEmbeddingsWaiting = dyn Fn(&str, &[KnowledgeGraphIndexCorpus]) + Send + Sync;
type AreSummaryNamesOn = dyn Fn() -> bool + Send + Sync;
type ListProjectIds = dyn Fn() -> Vec<String> + Send + Sync;

/// What the app told the map. Each is set once at the start, and the last one counts.
struct Listeners {
    on_changed: Shared<OnChanged>,
    on_build_progress: Shared<OnBuildProgress>,
    summary_activity: Shared<ReadSummaryActivity>,
    on_embeddings_waiting: Shared<OnEmbeddingsWaiting>,
    summary_names_on: Shared<AreSummaryNamesOn>,
    project_ids: Shared<ListProjectIds>,
}

fn current<Function: ?Sized>(shared: &Shared<Function>) -> Arc<Function> {
    Arc::clone(&shared.read().unwrap_or_else(PoisonError::into_inner))
}

fn replace<Function: ?Sized>(shared: &Shared<Function>, function: Arc<Function>) {
    *shared.write().unwrap_or_else(PoisonError::into_inner) = function;
}

impl Default for Listeners {
    fn default() -> Self {
        Self {
            on_changed: RwLock::new(Arc::new(|_| {})),
            on_build_progress: RwLock::new(Arc::new(|_, _| {})),
            summary_activity: RwLock::new(Arc::new(|_| NO_SUMMARY_ACTIVITY)),
            on_embeddings_waiting: RwLock::new(Arc::new(|_, _| {})),
            summary_names_on: RwLock::new(Arc::new(|| false)),
            project_ids: RwLock::new(Arc::new(Vec::new)),
        }
    }
}

impl Listeners {
    fn hear(&self, event: &RetrievalEvent) {
        match event {
            RetrievalEvent::GraphChanged { project_id } => current(&self.on_changed)(project_id),
            RetrievalEvent::GraphProgress {
                project_id,
                progress,
            } => {
                current(&self.on_build_progress)(project_id, progress);
            }
            // The last worker may have gone in the middle of a build, so every map is read again.
            RetrievalEvent::Respawned => {
                let on_changed = current(&self.on_changed);
                for project_id in current(&self.project_ids)() {
                    on_changed(&project_id);
                }
            }
            RetrievalEvent::Ready | RetrievalEvent::Down => {}
        }
    }
}

fn warn_unavailable(what: &str, error: &CallError) {
    tracing::warn!("[knowledge-graph] {what} not sent to the retrieval worker: {error}");
}

/// `graphService`. The app has one.
pub struct GraphService {
    calls: Arc<dyn RetrievalCalls>,
    runtime: Handle,
    listeners: Arc<Listeners>,
}

impl GraphService {
    #[must_use]
    pub fn new(
        calls: Arc<dyn RetrievalCalls>,
        events: &dyn RetrievalEvents,
        runtime: Handle,
    ) -> Self {
        let listeners = Arc::new(Listeners::default());
        let told = Arc::clone(&listeners);
        events.listen(Arc::new(move |event| told.hear(event)));
        Self {
            calls,
            runtime,
            listeners,
        }
    }

    /// A map changed: read it again.
    pub fn set_on_changed(&self, listener: Arc<OnChanged>) {
        replace(&self.listeners.on_changed, listener);
    }

    pub fn set_on_build_progress(&self, listener: Arc<OnBuildProgress>) {
        replace(&self.listeners.on_build_progress, listener);
    }

    pub fn notify_changed(&self, project_id: &str) {
        current(&self.listeners.on_changed)(project_id);
    }

    /// What the scheduler of the summaries is doing for a project.
    pub fn set_summary_activity(&self, provider: Arc<ReadSummaryActivity>) {
        replace(&self.listeners.summary_activity, provider);
    }

    /// Passages of these corpora wait for a vector.
    pub fn set_on_embeddings_waiting(&self, listener: Arc<OnEmbeddingsWaiting>) {
        replace(&self.listeners.on_embeddings_waiting, listener);
    }

    pub fn set_summary_names_on(&self, provider: Arc<AreSummaryNamesOn>) {
        replace(&self.listeners.summary_names_on, provider);
    }

    /// Every project the app knows.
    pub fn set_project_ids(&self, provider: Arc<ListProjectIds>) {
        replace(&self.listeners.project_ids, provider);
    }

    fn summary_names_on(&self) -> bool {
        current(&self.listeners.summary_names_on)()
    }

    /// Does not wait.
    pub fn request_region_names(&self, project_id: &str, urgent: bool) {
        let request = RequestRegionNames {
            project_id: project_id.to_owned(),
            urgent,
            summary_names_on: self.summary_names_on(),
        };
        let named = call(&*self.calls, &request, CallTimeout::Interactive);
        self.runtime.spawn(async move {
            if let Err(error) = named.await {
                warn_unavailable("a region naming request", &error);
            }
        });
    }

    /// Builds the map again. Answers how far a first build is, when one runs. The request is sent before this
    /// returns.
    pub fn mark_dirty(
        &self,
        project_id: &str,
        model_tag: &str,
        dimensions: Number,
    ) -> impl Future<Output = Option<KnowledgeGraphBuildProgress>> + use<> {
        let request = RefreshGraph {
            project_id: project_id.to_owned(),
            model_tag: model_tag.to_owned(),
            dimensions,
            summary_names_on: self.summary_names_on(),
        };
        let refreshed = call(&*self.calls, &request, CallTimeout::Interactive);
        async move {
            refreshed.await.unwrap_or_else(|error| {
                warn_unavailable("a map refresh", &error);
                None
            })
        }
    }

    /// The map as it is. The request is sent before this returns.
    ///
    /// # Errors
    /// When the worker cannot answer. The screen keeps the map it has.
    pub fn snapshot_wire(
        &self,
        project_id: &str,
        model_tag: &str,
        known_projection_key: Option<&str>,
    ) -> impl Future<Output = Result<KnowledgeGraphSnapshotWire, CallError>> + use<> {
        let request = ReadGraphSnapshot {
            project_id: project_id.to_owned(),
            model_tag: model_tag.to_owned(),
            summary_names_on: self.summary_names_on(),
            known_projection_key: known_projection_key.map(str::to_owned),
        };
        let read = call(&*self.calls, &request, CallTimeout::Interactive);
        let listeners = Arc::clone(&self.listeners);
        async move {
            let mut wire = read.await?;
            let waiting = waiting_corpora_of(&wire.index.corpora);
            if wire.semantic_available && !waiting.is_empty() {
                current(&listeners.on_embeddings_waiting)(&request.project_id, &waiting);
            }
            let SummaryActivity {
                skipped,
                state,
                retry_in_ms,
                choice,
            } = current(&listeners.summary_activity)(&request.project_id);
            let summaries = &mut wire.index.summaries;
            summaries.skipped = skipped;
            summaries.state = state;
            summaries.retry_in_ms = retry_in_ms;
            summaries.choice = choice;
            Ok(wire)
        }
    }
}
