//! The speech library the engines run on.
//!
//! [`SpeechLibrary`] is what an engine sees, so a test can hand it a fake. [`SherpaOnnx`] is the real
//! one: sherpa-onnx 2.0.4, the version 0.74.0 uses, opened when the first engine loads.

mod ffi;
mod sherpa;

use serde::Serialize;

pub use sherpa::SherpaOnnx;

/// The rate every engine is fed at.
pub const SAMPLE_RATE: i32 = 16_000;

/// Why the speech library itself could not be used.
#[derive(Debug, thiserror::Error)]
pub enum SpeechLibraryError {
    #[error("{0}")]
    Open(#[source] libloading::Error),
    #[error("sherpa-onnx {found} is not the 2.0.4 this app was built for")]
    WrongVersion { found: String },
}

/// Why a model did not load. Only a refusal says anything about the model's files.
#[derive(Debug, thiserror::Error)]
pub enum RecognizerError {
    #[error(transparent)]
    Library(#[from] SpeechLibraryError),
    /// The text is what the library's Node addon says.
    #[error("{0}")]
    Refused(String),
}

impl RecognizerError {
    /// The addon's text: the config it was given, as indented JSON.
    fn refused(kind: &str, config: &impl Serialize) -> Self {
        let config = serde_json::to_string_pretty(config).unwrap_or_default();
        Self::Refused(format!(
            "Failed to create {kind} recognizer. Config:\n{config}"
        ))
    }
}

/// The library's result was not the JSON it should be.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct UnreadableResult(#[from] pub serde_json::Error);

/// Loads models.
pub trait SpeechLibrary: Send + Sync {
    fn online_recognizer(
        &self,
        config: &OnlineConfig,
    ) -> Result<Box<dyn OnlineRecognizer>, RecognizerError>;
    fn offline_recognizer(
        &self,
        config: &OfflineConfig,
    ) -> Result<Box<dyn OfflineRecognizer>, RecognizerError>;
}

/// A loaded streaming model.
pub trait OnlineRecognizer: Send + Sync {
    fn stream(&self) -> Box<dyn OnlineStream>;
}

/// One utterance on a streaming model.
pub trait OnlineStream: Send {
    fn set_option(&self, key: &str, value: &str);
    fn accept_waveform(&self, samples: &[f32]);
    fn input_finished(&self);
    /// Decodes all the audio that is ready.
    fn decode_ready(&self);
    fn text(&self) -> Result<String, UnreadableResult>;
}

/// A loaded model that reads a whole clip.
pub trait OfflineRecognizer: Send + Sync {
    /// Decodes one clip. `options` are set on its stream first. Blocks until the text is there.
    fn decode(&self, options: &[(&str, &str)], samples: &[f32])
    -> Result<String, UnreadableResult>;
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}

/// 80 is right for the Zipformer only. The library reads a NeMo model's own width from its encoder.
pub const FEATURES: FeatureConfig = FeatureConfig {
    sample_rate: SAMPLE_RATE,
    feature_dim: 80,
};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransducerFiles {
    pub encoder: String,
    pub decoder: String,
    pub joiner: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OnlineModelConfig,
    pub decoding_method: &'static str,
    pub enable_endpoint: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnlineModelConfig {
    pub transducer: TransducerFiles,
    pub tokens: String,
    pub num_threads: i32,
    pub provider: &'static str,
    pub debug: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OfflineModelConfig,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoding_method: Option<&'static str>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflineModelConfig {
    #[serde(flatten)]
    pub model: OfflineModel,
    pub tokens: String,
    pub num_threads: i32,
    pub provider: &'static str,
    pub debug: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_type: Option<&'static str>,
}

/// The files of one offline model, by its kind.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum OfflineModel {
    Transducer(TransducerFiles),
    CohereTranscribe {
        encoder: String,
        decoder: String,
        use_punct: i32,
        use_itn: i32,
    },
    Moonshine {
        preprocessor: String,
        encoder: String,
        uncached_decoder: String,
        cached_decoder: String,
    },
    Whisper {
        encoder: String,
        decoder: String,
        language: String,
        task: &'static str,
    },
}
