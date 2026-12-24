//! A streaming model: the Zipformer, or a NeMo model such as Nemotron. Its text revises itself as
//! the sound arrives.

use std::sync::{Arc, Mutex};

use kangentic_shared_domain::js;
use kangentic_shared_types::{DictationEngineId, DictationEngineInfo, DictationModelEngineKind};

use super::{
    BoxFuture, EngineError, EngineSession, ResolvedModel, SessionOptions, TranscriptionEngine, lock,
};
use crate::pcm::int16_to_float32;
use crate::selection::engine_info;
use crate::speech::{
    FEATURES, OnlineConfig, OnlineModelConfig, OnlineRecognizer, OnlineStream, SpeechLibrary, TransducerFiles,
};

/// 0.6 s of silence before the sound. Without it Nemotron 3.5 loses a clip's first word.
static LEAD_PADDING: [f32; 9600] = [0.0; 9600];

/// 0.5 s of silence after it, which brings out the last words.
static TAIL_PADDING: [f32; 8000] = [0.0; 8000];

pub struct OnlineEngine {
    library: Arc<dyn SpeechLibrary>,
    language: String,
    recognizer: Arc<Mutex<Option<Box<dyn OnlineRecognizer>>>>,
}

impl OnlineEngine {
    /// `language` is set on every stream. Only a model of many languages reads it.
    pub fn new(library: Arc<dyn SpeechLibrary>, language: impl Into<String>) -> Self {
        Self {
            library,
            language: language.into(),
            recognizer: Arc::default(),
        }
    }
}

fn config(model: &ResolvedModel) -> OnlineConfig {
    OnlineConfig {
        feat_config: FEATURES,
        model_config: OnlineModelConfig {
            transducer: TransducerFiles {
                encoder: model.path("encoder"),
                decoder: model.path("decoder"),
                joiner: model.path("joiner"),
            },
            tokens: model.path("tokens"),
            num_threads: 2,
            provider: "cpu",
            debug: 0,
        },
        decoding_method: "greedy_search",
        enable_endpoint: false,
    }
}

impl TranscriptionEngine for OnlineEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::SherpaOnnx)
    }

    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        let library = Arc::clone(&self.library);
        let slot = Arc::clone(&self.recognizer);
        Box::pin(async move {
            let model = models
                .iter()
                .find(|model| model.kind == DictationModelEngineKind::OnlineTransducer)
                .or_else(|| models.first())
                .ok_or(EngineError::NoModel("sherpa-onnx streaming engine"))?;
            let config = config(model);
            let recognizer = tokio::task::spawn_blocking(move || library.online_recognizer(&config))
                .await
                .map_err(|error| EngineError::Library(error.to_string()))?
                .map_err(|error| EngineError::from_load(&model.id, &error))?;
            *lock(&slot) = Some(recognizer);
            Ok(())
        })
    }

    fn create_session(&self, options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        let stream = lock(&self.recognizer)
            .as_ref()
            .ok_or(EngineError::NotLoaded("sherpa-onnx streaming engine"))?
            .stream();
        stream.set_option("language", &self.language);
        // Decoded now, at the press, so the first push carries no extra work.
        stream.accept_waveform(&LEAD_PADDING);
        stream.decode_ready();
        Ok(Arc::new(OnlineSession {
            options,
            state: Mutex::new(State {
                stream,
                last_text: String::new(),
            }),
        }))
    }

    fn dispose(&self) -> BoxFuture<()> {
        *lock(&self.recognizer) = None;
        Box::pin(async {})
    }
}

struct State {
    stream: Box<dyn OnlineStream>,
    last_text: String,
}

struct OnlineSession {
    options: SessionOptions,
    state: Mutex<State>,
}

/// Nemotron 3.5 can leave two spaces after a sentence, so a run of spaces becomes one.
fn hypothesis(stream: &dyn OnlineStream) -> String {
    let mut text = stream.text();
    let mut after_space = false;
    text.retain(|character| {
        let is_space = character == ' ';
        let keep = !(is_space && after_space);
        after_space = is_space;
        keep
    });
    text
}

impl EngineSession for OnlineSession {
    fn push(&self, pcm: &[i16]) {
        let text = {
            let mut state = lock(&self.state);
            state.stream.accept_waveform(&int16_to_float32(pcm));
            state.stream.decode_ready();
            let text = hypothesis(&*state.stream);
            if text.is_empty() || text == state.last_text {
                return;
            }
            state.last_text.clone_from(&text);
            text
        };
        (self.options.on_partial)(text);
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        let state = lock(&self.state);
        state.stream.accept_waveform(&TAIL_PADDING);
        state.stream.input_finished();
        state.stream.decode_ready();
        let text = js::trim(&hypothesis(&*state.stream)).to_owned();
        Box::pin(async move { Ok(text) })
    }

    fn cancel(&self) {
        // A push decodes before it returns, so a session never ends with work running.
    }
}
