//! What Settings shows of the index, and the download of the embedding model.

use std::sync::Arc;

use kangentic_analytics::analytics::caught::{Caught as ReportedError, Facts};
use kangentic_analytics::analytics::handled_report::ChokepointDetails;
use kangentic_shared_content::retrieval::answer_agent::CodeSweepPlan;
use kangentic_shared_content::retrieval::embedding_models::EmbeddingModelDef;
use kangentic_shared_content::retrieval::index_summary::{
    NO_SOURCE, source_status_of, sum_index_counts, summary_status_of, waiting_corpora_of,
};
use kangentic_shared_types::{
    KnowledgeGraphCodeStatus, KnowledgeGraphIndexCorpus, KnowledgeGraphIndexCounts,
    KnowledgeGraphModelState, KnowledgeGraphModelStatus, KnowledgeGraphSemanticState,
    KnowledgeGraphSourcesStatus, KnowledgeGraphStatus, KnowledgeGraphSummaryStatus, Number,
};

use super::{
    BranchReading, CodeStatusInput, DownloadProgress, IndexStatus, Inner, ProjectIndexRead,
    ReadIndexStatus,
};
use crate::store::connection::lock;
use crate::worker::calls::{CallTimeout, call};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum DownloadState {
    #[default]
    Idle,
    Downloading,
    Failed,
}

/// The last download of a model.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ModelDownload {
    state: DownloadState,
    /// From 0 to 1.
    progress: f64,
    model_id: Option<&'static str>,
    /// How many downloads have ended.
    ended: u64,
}

impl ModelDownload {
    fn is_of(self, model: &EmbeddingModelDef) -> bool {
        self.state == DownloadState::Downloading && self.model_id == Some(model.id)
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a size in bytes fits a JavaScript number"
)]
fn share_of(progress: DownloadProgress) -> f64 {
    if progress.total_bytes > 0 {
        progress.downloaded_bytes as f64 / progress.total_bytes as f64
    } else {
        0.0
    }
}

fn humanize_backend(device: String) -> String {
    match device.as_str() {
        "dml" => "DirectML (GPU)".to_owned(),
        "webgpu" => "WebGPU (GPU)".to_owned(),
        "cpu" => "CPU".to_owned(),
        _ => device,
    }
}

impl Inner {
    /// Downloads the model of Settings, unless it is there or on its way. `retries` says whether to try again
    /// after a download that failed.
    pub(super) fn ensure_model_download(self: &Arc<Self>, retries: bool) {
        if self.is_disposed() || !self.is_semantic_enabled() {
            return;
        }
        let model = self.selected_model();
        loop {
            let ended = lock(&self.state).download.ended;
            if self.parts.embedding_models.is_present(model) {
                return;
            }
            let mut state = lock(&self.state);
            let download = &mut state.download;
            if download.is_of(model) || (!retries && download.state == DownloadState::Failed) {
                return;
            }
            // One that ended since may have brought the model.
            if download.ended == ended {
                *download = ModelDownload {
                    state: DownloadState::Downloading,
                    progress: 0.0,
                    model_id: Some(model.id),
                    ended,
                };
                break;
            }
        }
        let service = Arc::downgrade(self);
        let on_progress = Arc::new(move |progress| {
            if let Some(service) = service.upgrade() {
                lock(&service.state).download.progress = share_of(progress);
            }
        });
        let download = self.parts.embedding_models.download(model, on_progress);
        let service = Arc::clone(self);
        self.runtime.spawn(async move {
            // As in the original, the end of a download counts for the last one that was started, even when
            // that is of another model.
            match download.await {
                Ok(()) => {
                    {
                        let mut state = lock(&service.state);
                        state.download.state = DownloadState::Idle;
                        state.download.progress = 1.0;
                        state.download.ended += 1;
                    }
                    if let Some(open) = service.open_project_id().filter(|open| !open.is_empty()) {
                        service.parts.embed_engine.mark_dirty(&open);
                    }
                }
                Err(error) => {
                    let message = error.message.clone();
                    let facts = Facts {
                        error: *error,
                        ..Facts::default()
                    };
                    let caught = ReportedError::new(facts, None);
                    let details = ChokepointDetails {
                        tags: [("stage".to_owned(), "model_download".to_owned())]
                            .into_iter()
                            .collect(),
                        ..ChokepointDetails::default()
                    };
                    service.reporter.report(&caught, details);
                    tracing::warn!("[retrieval] embedding model download failed: {message}");
                    let mut state = lock(&service.state);
                    state.download.state = DownloadState::Failed;
                    state.download.ended += 1;
                }
            }
        });
    }

    /// The worker's counts, with what the scheduler of the summaries is doing.
    fn index_counts(&self, read: &ProjectIndexRead) -> KnowledgeGraphIndexCounts {
        let activity = self.summary_activity(&read.project_id);
        let mut summaries = read.summaries.clone();
        summaries.skipped = activity.skipped;
        summaries.state = activity.state;
        summaries.retry_in_ms = activity.retry_in_ms;
        summaries.choice = activity.choice;
        KnowledgeGraphIndexCounts {
            corpora: read.corpora.clone(),
            summaries,
        }
    }

    fn summary_status(
        self: &Arc<Self>,
        summed: &KnowledgeGraphIndexCounts,
    ) -> KnowledgeGraphSummaryStatus {
        self.ensure_summary_choice();
        summary_status_of(
            &summed.summaries,
            self.summary_scheduler.written_per_minute(),
        )
    }

    fn sources_status(
        &self,
        summed: &KnowledgeGraphIndexCounts,
        semantic_available: bool,
    ) -> KnowledgeGraphSourcesStatus {
        let per_minute = self.parts.embed_engine.state().chunks_per_minute;
        let source = |corpus| {
            source_status_of(summed, corpus, semantic_available, per_minute).unwrap_or(NO_SOURCE)
        };
        KnowledgeGraphSourcesStatus {
            conversations: source(KnowledgeGraphIndexCorpus::Conversation),
            tasks: source(KnowledgeGraphIndexCorpus::Task),
            commits: source(KnowledgeGraphIndexCorpus::Commit),
        }
    }

    fn code_status(&self, summed: &KnowledgeGraphIndexCounts) -> Option<KnowledgeGraphCodeStatus> {
        let on = self.code_plan() == CodeSweepPlan::Index;
        let code = summed
            .corpora
            .iter()
            .find(|entry| on && entry.corpus == KnowledgeGraphIndexCorpus::Code);
        let (documents, chunks, embedded) = code
            .map_or((Number::ZERO, Number::ZERO, Number::ZERO), |code| {
                (code.documents, code.chunks, code.embedded_chunks)
            });
        // While nothing of any project is indexed, the open one says how much there would be.
        let branch_size = if documents == 0.0 {
            let open = self.open_project_id().filter(|open| !open.is_empty())?;
            let path = self.project_path(&open).filter(|path| !path.is_empty())?;
            self.code_branch_size(&open, &path)
        } else {
            BranchReading::Unread
        };
        self.parts.code_status.status(&CodeStatusInput {
            on,
            documents,
            chunks,
            embedded,
            branch_size,
            chunks_per_minute: self.parts.embed_engine.state().chunks_per_minute,
        })
    }

    async fn read_index_status(
        &self,
        model: &EmbeddingModelDef,
        semantic_on: bool,
    ) -> Option<IndexStatus> {
        let project_ids = self.registered_project_ids();
        if project_ids.is_empty() {
            return None;
        }
        let request = ReadIndexStatus {
            project_ids,
            model_tag: model.model_tag.to_owned(),
            semantic: semantic_on,
            summaries: semantic_on,
        };
        call(&*self.parts.calls, &request, CallTimeout::Interactive)
            .await
            .ok()
    }

    pub(super) async fn status(self: &Arc<Self>) -> KnowledgeGraphStatus {
        let indexing_enabled = self.is_indexing_enabled();
        let semantic_on = self.is_semantic_enabled();
        let is_searched_by_meaning = indexing_enabled && semantic_on;
        let model = self.selected_model();
        let models = &self.parts.embedding_models;
        let engine = &self.parts.embed_engine;

        // Settings asks this every few seconds, so work that was missed starts here.
        if is_searched_by_meaning {
            if models.is_present(model) {
                if !engine.state().worker_crashed
                    && let Some(open) = self.open_project_id().filter(|open| !open.is_empty())
                {
                    engine.mark_dirty(&open);
                }
            } else {
                self.ensure_model_download(false);
            }
        }
        let model_present = models.is_present(model);
        let downloading_this = lock(&self.state).download.is_of(model);

        let index = if indexing_enabled {
            self.read_index_status(model, semantic_on).await
        } else {
            None
        };
        if let Some(index) = &index
            && is_searched_by_meaning
            && model_present
            && !engine.state().worker_crashed
        {
            for read in &index.projects {
                if self.is_worth_draining(&waiting_corpora_of(&read.corpora)) {
                    engine.mark_dirty(&read.project_id);
                }
            }
        }
        let summed = index.as_ref().map(|index| {
            let counts: Vec<_> = index
                .projects
                .iter()
                .map(|read| self.index_counts(read))
                .collect();
            sum_index_counts(&counts)
        });
        let has_vec = index.as_ref().is_some_and(|index| index.has_vec);

        let embedding = engine.state();
        let download = lock(&self.state).download;
        let download_failed = download.state == DownloadState::Failed;
        let mut worker_error = None;
        let mut worker_load_failed = None;
        let semantic = if !is_searched_by_meaning {
            KnowledgeGraphSemanticState::Disabled
        } else if download_failed {
            KnowledgeGraphSemanticState::Error
        } else if downloading_this || !model_present {
            KnowledgeGraphSemanticState::Downloading
        } else if embedding.worker_crashed {
            worker_error = embedding.worker_crash_reason;
            worker_load_failed = embedding.worker_load_failed.then_some(true);
            KnowledgeGraphSemanticState::Error
        } else if has_vec {
            KnowledgeGraphSemanticState::Hybrid
        } else {
            KnowledgeGraphSemanticState::Lexical
        };
        let model_state = if download_failed {
            KnowledgeGraphModelState::Error
        } else if model_present {
            KnowledgeGraphModelState::Ready
        } else if downloading_this || semantic_on {
            KnowledgeGraphModelState::Downloading
        } else {
            KnowledgeGraphModelState::Absent
        };
        let progress = downloading_this.then(|| Number::new(download.progress));
        let vec_error = match &index {
            _ if semantic != KnowledgeGraphSemanticState::Lexical => None,
            Some(index) => index.vec_error.clone(),
            None => self.parts.calls.unavailable_reason(),
        };
        let shown = summed.as_ref().filter(|_| semantic_on);
        KnowledgeGraphStatus {
            indexing_enabled,
            semantic,
            active_backend: embedding.active_device.map(humanize_backend),
            model_progress: progress,
            vec_error,
            worker_error,
            worker_load_failed,
            model: Some(KnowledgeGraphModelStatus {
                id: model.id.to_owned(),
                display_name: model.display_name.to_owned(),
                tier: model.tier,
                approx_size_mb: model.approx_size_mb.into(),
                dimensions: u32::try_from(model.dimensions).unwrap_or(u32::MAX).into(),
                state: model_state,
                progress,
            }),
            summaries: shown.map(|summed| self.summary_status(summed)),
            code: shown
                .filter(|_| indexing_enabled)
                .and_then(|summed| self.code_status(summed)),
            sources: summed
                .as_ref()
                .map(|summed| self.sources_status(summed, semantic_on && has_vec)),
        }
    }
}
