//! A model that reads the whole clip once the key comes up: Parakeet, Whisper, Moonshine or Cohere
//! Transcribe. Its text has punctuation, and there are no partial texts.
//!
//! Its engine id is still `whisper-cpp`, the name saved settings use.

use std::sync::{Arc, Mutex};

use kangentic_shared_types::{DictationEngineId, DictationEngineInfo, DictationModelEngineKind};

use super::{
    BoxFuture, EngineError, EngineSession, ResolvedModel, RunningDecode, SessionOptions, TranscriptionEngine,
    lock,
};
use crate::models::registry::is_offline_kind;
use crate::pcm::concat_int16_to_float32;
use crate::selection::engine_info;
use crate::speech::{
    FEATURES, OfflineConfig, OfflineModel, OfflineModelConfig, OfflineRecognizer, SpeechLibrary,
    TransducerFiles,
};

/// A loaded offline model, or none before the load.
pub(super) type LoadedOffline = Arc<Mutex<Option<Arc<dyn OfflineRecognizer>>>>;

pub struct OfflineEngine {
    library: Arc<dyn SpeechLibrary>,
    language: String,
    recognizer: LoadedOffline,
}

impl OfflineEngine {
    /// `language` is what the user speaks. Whisper takes it at load, Cohere with each clip.
    pub fn new(library: Arc<dyn SpeechLibrary>, language: impl Into<String>) -> Self {
        Self {
            library,
            language: language.into(),
            recognizer: Arc::default(),
        }
    }
}

/// Loads the first offline model of `models` into `slot`.
pub(super) fn load_offline(
    library: Arc<dyn SpeechLibrary>,
    slot: LoadedOffline,
    models: Vec<ResolvedModel>,
    language: String,
    missing: EngineError,
) -> BoxFuture<Result<(), EngineError>> {
    Box::pin(async move {
        let model = models
            .iter()
            .find(|model| is_offline_kind(model.kind))
            .or_else(|| models.first())
            .ok_or(missing)?;
        let config = build_offline_config(model, &language);
        let recognizer = tokio::task::spawn_blocking(move || library.offline_recognizer(&config))
            .await
            .map_err(|error| EngineError::Library(error.to_string()))?
            .map_err(|error| EngineError::from_load(&model.id, &error))?;
        *lock(&slot) = Some(Arc::from(recognizer));
        Ok(())
    })
}

/// The library's settings for a model of this kind. Any kind that is not named here is a Whisper.
pub fn build_offline_config(model: &ResolvedModel, language: &str) -> OfflineConfig {
    let files = match model.kind {
        DictationModelEngineKind::OfflineNemoTransducer => OfflineModel::Transducer(TransducerFiles {
            encoder: model.path("encoder"),
            decoder: model.path("decoder"),
            joiner: model.path("joiner"),
        }),
        // The last two write punctuation, and "5" for "five". The language goes with each clip.
        DictationModelEngineKind::OfflineCohereTranscribe => OfflineModel::CohereTranscribe {
            encoder: model.path("encoder"),
            decoder: model.path("decoder"),
            use_punct: 1,
            use_itn: 1,
        },
        DictationModelEngineKind::OfflineMoonshine => OfflineModel::Moonshine {
            preprocessor: model.path("preprocessor"),
            encoder: model.path("encoder"),
            uncached_decoder: model.path("uncachedDecoder"),
            cached_decoder: model.path("cachedDecoder"),
        },
        DictationModelEngineKind::OfflineWhisper | DictationModelEngineKind::OnlineTransducer => {
            OfflineModel::Whisper {
                encoder: model.path("encoder"),
                decoder: model.path("decoder"),
                language: language.to_owned(),
                task: "transcribe",
            }
        }
    };
    let is_nemo = model.kind == DictationModelEngineKind::OfflineNemoTransducer;
    OfflineConfig {
        feat_config: FEATURES,
        model_config: OfflineModelConfig {
            model: files,
            tokens: model.path("tokens"),
            num_threads: 4,
            provider: "cpu",
            debug: 0,
            model_type: is_nemo.then_some("nemo_transducer"),
        },
        decoding_method: is_nemo.then_some("greedy_search"),
    }
}

impl TranscriptionEngine for OfflineEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::WhisperCpp)
    }

    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        load_offline(
            Arc::clone(&self.library),
            Arc::clone(&self.recognizer),
            models,
            self.language.clone(),
            EngineError::NoModel("Offline engine"),
        )
    }

    fn create_session(&self, _options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        let recognizer = lock(&self.recognizer)
            .clone()
            .ok_or(EngineError::NotLoaded("Offline engine"))?;
        Ok(Arc::new(OfflineSession {
            recognizer,
            language: self.language.clone(),
            frames: Mutex::default(),
            decode: RunningDecode::default(),
        }))
    }

    fn dispose(&self) -> BoxFuture<()> {
        *lock(&self.recognizer) = None;
        Box::pin(async {})
    }
}

struct OfflineSession {
    recognizer: Arc<dyn OfflineRecognizer>,
    language: String,
    frames: Mutex<Vec<Vec<i16>>>,
    decode: RunningDecode,
}

impl EngineSession for OfflineSession {
    fn push(&self, pcm: &[i16]) {
        lock(&self.frames).push(pcm.to_vec());
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        let frames = std::mem::take(&mut *lock(&self.frames));
        self.decode.start(
            Arc::clone(&self.recognizer),
            Some(self.language.clone()),
            concat_int16_to_float32(&frames),
        )
    }

    fn cancel(&self) {
        lock(&self.frames).clear();
    }

    fn drain(&self) -> BoxFuture<()> {
        self.decode.wait()
    }
}
