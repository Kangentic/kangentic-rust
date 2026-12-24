//! The engines that turn sound into text. They run in the dictation worker only.
//!
//! The worker runs one message at a time, as the original's did, and a streaming engine decodes
//! inside `push`. So a call that decodes blocks its caller, and a finalize never overtakes a push.

mod build;
mod chunked;
mod cloud;
mod hybrid;
mod offline;
mod online;
mod stub;

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kangentic_shared_types::{DictationEngineInfo, DictationModelEngineKind};
use serde::{Deserialize, Serialize};
use tokio::sync::watch;

pub use build::{EngineParts, build_engine};
pub use chunked::ChunkedOfflineEngine;
pub use cloud::{CloudAnswer, CloudEngine, CloudHttp, CloudRequest, HttpCloud};
pub use hybrid::{HybridEngine, HybridSlot};
pub use offline::{OfflineEngine, build_offline_config};
pub use online::OnlineEngine;
pub use stub::StubEngine;

use crate::speech::{OfflineRecognizer, RecognizerError};

pub type BoxFuture<Output> = Pin<Box<dyn Future<Output = Output> + Send>>;

/// A model whose files are on the disk.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedModel {
    pub id: String,
    pub engine_id: String,
    pub kind: DictationModelEngineKind,
    /// The full path of each file, by what the engine uses it as.
    pub paths: HashMap<String, String>,
}

impl ResolvedModel {
    fn path(&self, role: &str) -> String {
        self.paths.get(role).cloned().unwrap_or_default()
    }
}

/// The step a finalize is on, for the report of one that took too long.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FinalizeStep {
    Decode,
    FinalLoadWait,
    FinalDecode,
    LiveFallback,
}

impl FinalizeStep {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Decode => "decode",
            Self::FinalLoadWait => "final_load_wait",
            Self::FinalDecode => "final_decode",
            Self::LiveFallback => "live_fallback",
        }
    }
}

/// Why an engine failed. The text is the original's.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum EngineError {
    /// The speech library refused this model's files, and will refuse them every time. Only this
    /// error may lead to the files being replaced.
    #[error("{message}")]
    ModelLoad { model_id: String, message: String },
    #[error("{0} requires a model")]
    NoModel(&'static str),
    #[error("Chunked-offline live engine requires an offline model")]
    NoOfflineModel,
    #[error("{0} not loaded")]
    NotLoaded(&'static str),
    #[error("Hybrid engine requires at least a live or a final engine")]
    NoSlots,
    #[error("The accurate model has not started loading")]
    FinalNotStarted,
    #[error("No cloud endpoint configured. Set it under Settings > Dictation > Cloud.")]
    NoCloudEndpoint,
    #[error("Cloud transcription failed ({0}).")]
    CloudStatus(u16),
    /// The request itself failed, or the answer was not the JSON it should be.
    #[error("{0}")]
    Cloud(String),
    /// The speech library could not be opened, or a decode ended early. No model is to blame.
    #[error("{0}")]
    Library(String),
}

impl EngineError {
    fn from_load(model_id: &str, error: &RecognizerError) -> Self {
        match error {
            RecognizerError::Refused(message) => Self::ModelLoad {
                model_id: model_id.to_owned(),
                message: message.clone(),
            },
            RecognizerError::Library(error) => Self::Library(error.to_string()),
        }
    }
}

/// What a session tells its owner.
#[derive(Clone)]
pub struct SessionOptions {
    /// Called with the text so far, which a later call may revise.
    pub on_partial: Arc<dyn Fn(String) + Send + Sync>,
    /// Called as a finalize moves between its steps.
    pub on_finalize_step: Arc<dyn Fn(FinalizeStep) + Send + Sync>,
}

impl SessionOptions {
    /// Options for a caller that only wants the partial texts.
    pub fn partials(on_partial: impl Fn(String) + Send + Sync + 'static) -> Self {
        Self {
            on_partial: Arc::new(on_partial),
            on_finalize_step: Arc::new(|_| {}),
        }
    }
}

/// One utterance.
pub trait EngineSession: Send + Sync {
    /// Takes one frame of 16 kHz mono sound.
    fn push(&self, pcm: &[i16]);
    /// Ends the utterance and returns its text. The call itself stops the live work and takes the
    /// frames; awaiting the answer runs the last decode.
    fn finalize(&self) -> BoxFuture<Result<String, EngineError>>;
    /// Ends the utterance with no text.
    fn cancel(&self);
    /// Waits for a decode that `cancel` left running.
    fn drain(&self) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

/// An engine. It loads its models once and then serves any number of sessions.
pub trait TranscriptionEngine: Send + Sync {
    fn info(&self) -> DictationEngineInfo;
    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>>;
    fn create_session(&self, options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError>;
    /// Lets go of the models. A decode that still runs keeps its model until it ends.
    fn dispose(&self) -> BoxFuture<()>;
}

/// Locks state that no caller holds across a panic or an `.await`.
fn lock<State>(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The decode a session has running, so another call can wait for its end.
#[derive(Default)]
struct RunningDecode(Mutex<Option<watch::Receiver<()>>>);

impl RunningDecode {
    /// Decodes on a thread that may block.
    fn start(
        &self,
        recognizer: Arc<dyn OfflineRecognizer>,
        language: Option<String>,
        samples: Vec<f32>,
    ) -> BoxFuture<Result<String, EngineError>> {
        if samples.is_empty() {
            return Box::pin(async { Ok(String::new()) });
        }
        let (running, ended) = watch::channel(());
        *lock(&self.0) = Some(ended);
        let decode = tokio::task::spawn_blocking(move || {
            // Dropped when the decode ends, however it ends, which is what `wait` waits for.
            let _running = running;
            let options: Vec<_> = language
                .iter()
                .map(|language| ("language", language.as_str()))
                .collect();
            recognizer.decode(&options, &samples)
        });
        Box::pin(async move {
            decode
                .await
                .map(|text| kangentic_shared_domain::js::trim(&text).to_owned())
                .map_err(|error| EngineError::Library(error.to_string()))
        })
    }

    fn wait(&self) -> BoxFuture<()> {
        let ended = lock(&self.0).clone();
        Box::pin(async move {
            if let Some(mut ended) = ended {
                // Nothing is ever sent, so this returns when the sender goes.
                let _ = ended.changed().await;
            }
        })
    }
}
