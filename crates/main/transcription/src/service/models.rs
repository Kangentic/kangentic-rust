//! Gets the models of an engine onto the disk, and shows how far that is.
//!
//! There is one bar for all of it, on the `ModelProgress` events. It belongs to the engine that was asked
//! for last. A download the user left behind goes on without showing.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::Duration;

use kangentic_shared_types::{
    DictationConfig, DictationModelProgress, DictationModelProgressStatus, Number,
};
use tokio::sync::watch;
use tokio::time::Instant;

use super::{PrepareFailure, State, TranscriptionService};
use crate::client::DictationError;
use crate::engines::ResolvedModel;
use crate::locks::lock;
use crate::models::registry::{ModelDef, get_model};
use crate::models::{DownloadProgress, mebibytes};
use crate::node_error::NodeError;
use crate::selection::{EngineSelection, select_engine};

/// The least time between two progress events. A big file arrives in thousands of pieces.
const PROGRESS_INTERVAL: Duration = Duration::from_millis(150);

/// A model that could not be downloaded. Its text is the cause's.
///
/// The original counts this error as an expected one, so whoever catches it has nothing to report.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{cause}")]
pub struct ModelDownloadError {
    pub model_id: &'static str,
    #[source]
    pub cause: NodeError,
}

#[derive(Debug, Clone)]
pub(super) struct PreparedModels {
    pub(super) resolved: Vec<ResolvedModel>,
    pub(super) needs_download: bool,
}

/// The end of something that several callers wait for.
type Outcome<Value> = watch::Receiver<Option<Value>>;

/// `None` when the app's runtime ended first.
async fn outcome_of<Value: Clone>(mut outcome: Outcome<Value>) -> Option<Value> {
    outcome.wait_for(Option::is_some).await.ok()?.clone()
}

#[derive(Default)]
pub(super) struct ModelWork {
    /// The engine whose progress shows.
    shown_engine_key: Option<String>,
    /// The bar a preparation has up, for the next one to end when that downloads nothing. `None` once
    /// another download draws on it.
    unfinished: Option<DictationModelProgress>,
    /// By engine key. A warm and the first press share one.
    preparing: HashMap<String, Outcome<Result<PreparedModels, ModelDownloadError>>>,
    /// The models that were replaced in this run. The files have no checksum, so a load that failed for
    /// want of memory looks the same as a broken file. This keeps it to one download each.
    replaced: HashSet<&'static str>,
    /// A press waits for these, so it never reads a model around its delete.
    replacing: HashMap<&'static str, Outcome<()>>,
}

impl ModelWork {
    fn shows(&self, engine_key: &str) -> bool {
        self.shown_engine_key.as_deref() == Some(engine_key)
    }
}

impl State {
    fn show_progress(&mut self, progress: DictationModelProgress, is_preparation: bool) {
        let is_unfinished =
            is_preparation && progress.status == DictationModelProgressStatus::Downloading;
        self.models.unfinished = is_unfinished.then(|| progress.clone());
        self.events
            .push_back(super::ServiceEvent::ModelProgress(progress));
    }
}

fn total_bytes(models: &[&'static ModelDef]) -> u64 {
    let size_mb: u32 = models.iter().map(|model| model.approx_size_mb).sum();
    mebibytes(size_mb.into()).max(1)
}

fn finished(model: &ModelDef, total_bytes: u64) -> DictationModelProgress {
    DictationModelProgress {
        model_id: model.id.to_owned(),
        status: DictationModelProgressStatus::Done,
        downloaded_bytes: total_bytes.into(),
        total_bytes: total_bytes.into(),
        model_downloaded_bytes: None,
        model_total_bytes: None,
        error: None,
    }
}

impl TranscriptionService {
    /// Downloads what the engine misses and says where its files are. The worker is not asked.
    pub(super) async fn prepare(
        &self,
        selected: &EngineSelection,
        engine_key: &str,
    ) -> Result<PreparedModels, PrepareFailure> {
        let started = {
            let mut state = self.0.lock();
            state.models.shown_engine_key = Some(engine_key.to_owned());
            let models = selected.models.iter();
            let replacements: Vec<_> = models
                .filter_map(|model| state.models.replacing.get(model.id).cloned())
                .collect();
            // Under the same lock, so a replacement that starts now finds the preparation to wait for.
            if replacements.is_empty() {
                Ok(self.join_or_start(&mut state, selected, engine_key))
            } else {
                Err(replacements)
            }
        };
        let preparation = match started {
            Ok(preparation) => preparation,
            Err(replacements) => {
                for replacement in replacements {
                    outcome_of(replacement).await;
                }
                // Kept from the original: a replacement that started during this wait is not waited for.
                self.join_or_start(&mut self.0.lock(), selected, engine_key)
            }
        };
        match outcome_of(preparation).await {
            Some(prepared) => Ok(prepared?),
            None => Err(DictationError::ShutDown.into()),
        }
    }

    fn join_or_start(
        &self,
        state: &mut State,
        selected: &EngineSelection,
        engine_key: &str,
    ) -> Outcome<Result<PreparedModels, ModelDownloadError>> {
        if let Some(preparation) = state.models.preparing.get(engine_key) {
            return preparation.clone();
        }
        let (finish, preparation) = watch::channel(None);
        state
            .models
            .preparing
            .insert(engine_key.to_owned(), preparation.clone());
        let (service, selected, engine_key) =
            (self.clone(), selected.clone(), engine_key.to_owned());
        self.0.runtime.spawn(async move {
            let outcome = service.download_and_resolve(&selected, &engine_key).await;
            service.0.lock().models.preparing.remove(&engine_key);
            finish.send_replace(Some(outcome));
        });
        preparation
    }

    async fn download_and_resolve(
        &self,
        selected: &EngineSelection,
        engine_key: &str,
    ) -> Result<PreparedModels, ModelDownloadError> {
        let mut needs_download = false;
        for model in &selected.models {
            // One that cannot be looked up fails in its download, which names it.
            needs_download |= !self.0.models.is_installed(model).await.unwrap_or(false);
        }
        let resolved = self
            .ensure_models(&selected.models, selected.id.as_str(), Some(engine_key))
            .await?;
        {
            let mut state = self.0.lock();
            if state.models.shows(engine_key) {
                if let Some(first) = selected.models.first().filter(|_| needs_download) {
                    state.show_progress(finished(first, total_bytes(&selected.models)), false);
                } else if let Some(unfinished) = state.models.unfinished.take() {
                    let ended = DictationModelProgress {
                        status: DictationModelProgressStatus::Done,
                        ..unfinished
                    };
                    state.show_progress(ended, false);
                }
            }
        }
        self.0.deliver();
        Ok(PreparedModels {
            resolved,
            needs_download,
        })
    }

    /// Downloads the models that are missing, with one bar for the whole set. A preparation gives its
    /// engine key, and nothing shows while the bar belongs to another.
    async fn ensure_models(
        &self,
        models: &[&'static ModelDef],
        engine_id: &str,
        preparing: Option<&str>,
    ) -> Result<Vec<ResolvedModel>, ModelDownloadError> {
        let total_bytes = total_bytes(models);
        let last_shown: Mutex<Option<Instant>> = Mutex::default();
        let mut prior_bytes = 0;
        let mut resolved = Vec::with_capacity(models.len());
        for model in models {
            let on_progress = |progress: DownloadProgress| {
                let downloaded_bytes = prior_bytes + progress.downloaded_bytes;
                {
                    let mut state = self.0.lock();
                    if preparing.is_some_and(|engine_key| !state.models.shows(engine_key)) {
                        return;
                    }
                    let mut last_shown = lock(&last_shown);
                    // The last byte always shows, so the bar gets to its end.
                    if last_shown.is_some_and(|shown| shown.elapsed() < PROGRESS_INTERVAL)
                        && downloaded_bytes < total_bytes
                    {
                        return;
                    }
                    *last_shown = Some(Instant::now());
                    let progress = DictationModelProgress {
                        model_id: model.id.to_owned(),
                        status: DictationModelProgressStatus::Downloading,
                        downloaded_bytes: downloaded_bytes.into(),
                        total_bytes: total_bytes.into(),
                        model_downloaded_bytes: Some(progress.downloaded_bytes.into()),
                        model_total_bytes: Some(progress.total_bytes.into()),
                        error: None,
                    };
                    state.show_progress(progress, preparing.is_some());
                }
                self.0.deliver();
            };
            let files = self.0.models.ensure(model, engine_id, &on_progress).await;
            resolved.push(files.map_err(|cause| ModelDownloadError {
                model_id: model.id,
                cause,
            })?);
            // The estimate, not what arrived: the total is made of estimates.
            prior_bytes += mebibytes(model.approx_size_mb.into());
        }
        Ok(resolved)
    }

    /// Puts a failed download on the bar, against its model.
    pub(super) fn show_download_failure(&self, failure: &ModelDownloadError) {
        let progress = DictationModelProgress {
            model_id: failure.model_id.to_owned(),
            status: DictationModelProgressStatus::Error,
            downloaded_bytes: Number::ZERO,
            total_bytes: Number::ZERO,
            model_downloaded_bytes: None,
            model_total_bytes: None,
            error: Some(failure.to_string()),
        };
        self.0.lock().show_progress(progress, false);
        self.0.deliver();
    }

    /// Downloads the models these settings need: the Download button.
    pub async fn download_model(&self, config: &DictationConfig) -> Result<(), ModelDownloadError> {
        let selected = select_engine(&self.0.hardware.detect().await, config);
        let Some(first) = selected.models.first() else {
            return Ok(());
        };
        match self
            .ensure_models(&selected.models, selected.id.as_str(), None)
            .await
        {
            Ok(_) => {
                let progress = finished(first, total_bytes(&selected.models));
                self.0.lock().show_progress(progress, false);
                self.0.deliver();
                Ok(())
            }
            Err(failure) => {
                self.show_download_failure(&failure);
                Err(failure)
            }
        }
    }

    /// Deletes a model the speech library refused and downloads it again, so a broken file mends itself.
    /// The press that found it has failed already. The next one finds the new files.
    pub(super) fn replace_model(&self, model_id: &str) {
        let Some(model) = get_model(model_id) else {
            return;
        };
        let (finish, replacement) = watch::channel(None);
        // A preparation that runs may be downloading this model, and the delete would take its part file.
        let running: Vec<_> = {
            let mut state = self.0.lock();
            if !state.models.replaced.insert(model.id) {
                return;
            }
            state.models.replacing.insert(model.id, replacement);
            state.models.preparing.values().cloned().collect()
        };
        tracing::warn!("[transcription] {model_id} failed to load; downloading it again");
        let service = self.clone();
        self.0.runtime.spawn(async move {
            for preparation in running {
                outcome_of(preparation).await;
            }
            let is_replaced = service.download_replacement(model).await;
            let warm = {
                let mut state = service.0.lock();
                state.models.replacing.remove(model.id);
                if is_replaced {
                    state.warm_again()
                } else {
                    None
                }
            };
            finish.send_replace(Some(()));
            if let Some((config, generation)) = warm {
                service.warm(config, generation, true).await;
            }
        });
    }

    async fn download_replacement(&self, model: &'static ModelDef) -> bool {
        if let Err(error) = self.0.models.delete(model.id).await {
            // Windows refuses while the file is open elsewhere. Nothing was downloaded, so the next
            // failed load may try again.
            tracing::warn!("[transcription] could not delete {}: {error}", model.id);
            self.0.lock().models.replaced.remove(model.id);
            return false;
        }
        match self.ensure_models(&[model], model.id, None).await {
            Ok(_) => {
                let progress = finished(model, total_bytes(&[model]));
                self.0.lock().show_progress(progress, false);
                self.0.deliver();
                true
            }
            Err(failure) => {
                tracing::warn!(
                    "[transcription] could not download {} again: {failure}",
                    model.id
                );
                self.prepare_failed(&failure.into(), false);
                false
            }
        }
    }
}
