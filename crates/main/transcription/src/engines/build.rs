//! Makes the engine a selection names. Only the worker calls it.

use std::sync::Arc;

use kangentic_shared_types::{DictationModelEngineKind, DictationRemoteEndpoint};

use super::hybrid::OnModelLoadFailed;
use super::{
    ChunkedOfflineEngine, CloudEngine, CloudHttp, EngineError, HybridEngine, HybridSlot,
    OfflineEngine, OnlineEngine, TranscriptionEngine,
};
use crate::selection::EngineSelection;
use crate::speech::SpeechLibrary;

/// What the engines reach outside through.
#[derive(Clone)]
pub struct EngineParts {
    pub library: Arc<dyn SpeechLibrary>,
    pub cloud: Arc<dyn CloudHttp>,
}

/// Makes the engine for a selection. `on_model_load_failed` hears of a model whose files the
/// library refused, so the app can replace them.
pub fn build_engine(
    selection: &EngineSelection,
    remote: Option<&DictationRemoteEndpoint>,
    parts: &EngineParts,
    on_model_load_failed: OnModelLoadFailed,
) -> Result<Arc<dyn TranscriptionEngine>, EngineError> {
    let library = || Arc::clone(&parts.library);
    let live = selection
        .live_model_id
        .clone()
        .zip(selection.live_model_kind)
        .map(|(model_id, kind)| {
            let engine: Arc<dyn TranscriptionEngine> =
                if kind == DictationModelEngineKind::OnlineTransducer {
                    Arc::new(OnlineEngine::new(library(), &selection.language))
                } else {
                    Arc::new(ChunkedOfflineEngine::new(library(), &selection.language))
                };
            HybridSlot {
                engine,
                model_id: Some(model_id),
            }
        });
    let refine = if selection.is_remote {
        Some(HybridSlot {
            engine: Arc::new(CloudEngine::new(
                Arc::clone(&parts.cloud),
                remote.cloned().unwrap_or_default(),
            )),
            model_id: None,
        })
    } else {
        selection.final_model_id.clone().map(|model_id| HybridSlot {
            engine: Arc::new(OfflineEngine::new(library(), &selection.language)),
            model_id: Some(model_id),
        })
    };
    Ok(Arc::new(HybridEngine::new(
        live,
        refine,
        on_model_load_failed,
    )?))
}
