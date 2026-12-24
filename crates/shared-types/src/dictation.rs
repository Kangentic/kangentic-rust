//! Voice dictation.

use serde::{Deserialize, Serialize};

use crate::json::{present, required};
use crate::text_enum::string_enum;
use crate::{Bytes, Number, OrUnknown, Secret};

string_enum! {
    /// Concrete transcription engine ids.
    pub enum DictationEngineId {
        Stub = "stub",
        SherpaOnnx = "sherpa-onnx",
        WhisperCpp = "whisper-cpp",
        RemoteOpenai = "remote-openai",
        Hybrid = "hybrid",
        ChunkedOffline = "chunked-offline",
    }
}

string_enum! {
    /// User-facing engine selection.
    pub enum DictationEngineMode {
        Auto = "auto",
        SherpaOnnx = "sherpa-onnx",
        WhisperCpp = "whisper-cpp",
        Hybrid = "hybrid",
        Remote = "remote",
    }
}

string_enum! {
    /// Coarse hardware tier driving the auto engine/model choice.
    pub enum DictationEngineTier {
        Remote = "remote",
        StreamingTiny = "streaming-tiny",
        AccurateBase = "accurate-base",
    }
}

/// Static description of an engine, surfaced to the settings panel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationEngineInfo {
    pub id: DictationEngineId,
    pub display_name: String,
    /// Emits revising partials live (transducer) vs. a single final pass.
    pub streaming: bool,
    /// Produces punctuation + casing natively (whisper / remote).
    pub punctuation: bool,
    /// SPDX-ish license string for the engine code (not the model weights).
    pub license: String,
    pub requires_model_download: bool,
}

string_enum! {
    pub enum DictationHardwareProfileGpu {
        None = "none",
        Cuda = "cuda",
        Metal = "metal",
        Unknown = "unknown",
    }
}

/// Best-effort detected hardware used for engine/model auto-selection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationHardwareProfile {
    /// CPU brand string, e.g. "AMD Ryzen 9 9950X3D 16-Core Processor".
    pub cpu_model: String,
    /// Logical processors (threads).
    pub cpu_cores: Number,
    pub total_ram_gb: Number,
    pub has_avx2: bool,
    /// Acceleration backend our engines can use.
    pub gpu: DictationHardwareProfileGpu,
    /// Human-readable detected GPU vendor for display (e.g. "NVIDIA (CUDA)").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gpu_description: Option<String>,
    pub platform: String,
    pub arch: String,
}

/// Remote OpenAI-compatible `/v1/audio/transcriptions` backend config.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationRemoteEndpoint {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<Secret>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

/// Payload for `dictation.start` (renderer passes the current global config).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStartOptions {
    pub engine_mode: OrUnknown<DictationEngineMode>,
    /// The FINAL (accurate) model id in Custom, or null/undefined for the machine's default preset,
    /// or `'none'` for no post-processing pass.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub model_id: Option<Option<String>>,
    /// The LIVE (preview) model id in Custom: null/undefined = the Light preset's, an offline model
    /// id = chunked live, `'none'` = no live preview.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub live_model_id: Option<Option<String>>,
    /// The preset or `custom`; main resolves a preset's models itself
    /// (`src/shared/dictation/dictation-presets.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<OrUnknown<DictationMode>>,
    pub language: String,
}

/// Result of `dictation.start`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationStartResult {
    pub dictation_session_id: String,
    pub engine_id: DictationEngineId,
    #[serde(deserialize_with = "required")]
    pub model_id: Option<String>,
    pub needs_download: bool,
    /// True when the live model writes all caps (the Zipformer), so the committed text can be its
    /// own: with no refinement, or when a refinement falls back to the live text.
    pub sentence_case_final: bool,
}

string_enum! {
    pub enum DictationStartRefusalRefused {
        OtherWindow = "other-window",
    }
}

/// `dictation.start` declined because another window's dictation is still recording or sending.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DictationStartRefusal {
    pub refused: DictationStartRefusalRefused,
}

/// What `dictation.start` answers: a started session, or a refusal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DictationStartOutcome {
    DictationStartResult(DictationStartResult),
    DictationStartRefusal(DictationStartRefusal),
}

string_enum! {
    /// The native engine shape a dictation model drives.
    pub enum DictationModelEngineKind {
        OnlineTransducer = "online-transducer",
        OfflineWhisper = "offline-whisper",
        OfflineNemoTransducer = "offline-nemo-transducer",
        OfflineMoonshine = "offline-moonshine",
        OfflineCohereTranscribe = "offline-cohere-transcribe",
    }
}

string_enum! {
    /// A transcription model's accuracy, as main's registry names it.
    pub enum DictationAccuracyLabel {
        BestAccuracy = "Best accuracy",
        HighAccuracy = "High accuracy",
        GoodAccuracy = "Good accuracy",
        FairAccuracy = "Fair accuracy",
        BasicAccuracy = "Basic accuracy",
    }
}

/// A user-selectable transcription model (for the settings model dropdown).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationModelOption {
    pub id: String,
    pub display_name: String,
    pub size_mb: Number,
    pub engine_kind: DictationModelEngineKind,
    /// Spoken languages this model can transcribe (Whisper / BCP-47 codes).
    pub languages: Vec<String>,
    /// Higher is more accurate; the dropdowns sort on it.
    pub accuracy_rank: Number,
    /// "Best accuracy" through "Basic accuracy", shown after the name.
    pub accuracy_label: DictationAccuracyLabel,
    pub license: ModelLicenseId,
}

/// Hardware + engine snapshot for the settings panel (`dictation.getInfo`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationInfo {
    pub hardware: DictationHardwareProfile,
    pub tier: DictationEngineTier,
    pub selected_engine_id: DictationEngineId,
    pub engines: Vec<DictationEngineInfo>,
    pub installed_models: Vec<String>,
    /// The model the selected engine will load, or null (remote/no model).
    #[serde(deserialize_with = "required")]
    pub selected_model_id: Option<String>,
    /// Approximate download size of the selected model in MB, or null.
    #[serde(deserialize_with = "required")]
    pub selected_model_size_mb: Option<Number>,
    /// Selectable offline models (accuracy/size trade-off) - kept as the union for any general
    /// consumer; the two-stage dropdowns use the lists below.
    pub available_models: Vec<DictationModelOption>,
    /// Live-preview model choices: the registry's live-capable models, the streaming transducers
    /// plus the offline models light enough to chunk.
    pub live_models: Vec<DictationModelOption>,
    /// Final/accurate model choices: every offline model in the registry.
    pub final_models: Vec<DictationModelOption>,
    /// The resolved live + final model ids for the current selection.
    #[serde(deserialize_with = "required")]
    pub selected_live_model_id: Option<String>,
    #[serde(deserialize_with = "required")]
    pub selected_final_model_id: Option<String>,
    /// True once the `kangentic-dictation` utilityProcess worker has crashed repeatedly and the
    /// restart policy has given up for this decay window - push-to-talk has no fallback engine, so
    /// the settings panel surfaces this rather than leaving it a silent dead end.
    pub worker_unavailable: bool,
    /// How the newest crash happened (`exited with code <n>` or `failed to start`) plus the first
    /// error line, when `workerUnavailable`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worker_error: Option<String>,
}

string_enum! {
    pub enum DictationModelProgressStatus {
        Downloading = "downloading",
        Verifying = "verifying",
        Done = "done",
        Error = "error",
    }
}

/// Progress event for an in-flight model download.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationModelProgress {
    pub model_id: String,
    pub status: DictationModelProgressStatus,
    pub downloaded_bytes: Number,
    pub total_bytes: Number,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_downloaded_bytes: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model_total_bytes: Option<Number>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

string_enum! {
    /// What ended a push-to-talk hold, as the `[dictation-hold]` log line names it.
    pub enum DictationHoldEndReason {
        Released = "released",
        LiftedWithOtherButton = "lifted-with-other-button",
        MissedRelease = "missed-release",
        Pointercancel = "pointercancel",
        WindowBlur = "window-blur",
        SecondPress = "second-press",
        NavigationTap = "navigation-tap",
        GuestUp = "guest-up",
        GuestSecondPress = "guest-second-press",
    }
}

string_enum! {
    pub enum DictationHoldTracePhase {
        Press = "press",
        End = "end",
        Refused = "refused",
    }
}

string_enum! {
    pub enum DictationHoldTraceTargetKind {
        Terminal = "terminal",
        Input = "input",
    }
}

/// One push-to-talk press, refused press, or hold end, for the app log.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationHoldTrace {
    pub phase: DictationHoldTracePhase,
    #[serde(deserialize_with = "required")]
    pub reason: Option<DictationHoldEndReason>,
    #[serde(deserialize_with = "required")]
    pub held_ms: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub buttons: Option<Number>,
    #[serde(deserialize_with = "required")]
    pub target_kind: Option<DictationHoldTraceTargetKind>,
}

/// One streamed PCM frame (16 kHz mono Int16, carried as a transferable ArrayBuffer).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationAudioChunk {
    pub dictation_session_id: String,
    pub seq: Number,
    pub pcm: Bytes,
}

string_enum! {
    /// Microphone permission outcome.
    pub enum DictationMicPermission {
        Granted = "granted",
        Denied = "denied",
        Unavailable = "unavailable",
    }
}

string_enum! {
    pub enum DictationMode {
        Accurate = "accurate",
        Balanced = "balanced",
        Fast = "fast",
        Custom = "custom",
    }
}

string_enum! {
    /// The licenses the downloadable local models ship under: dictation
    /// (`src/main/transcription/models/model-registry.ts`) and the Knowledge Graph's embedding
    /// models (`embedding-models.ts`).
    pub enum ModelLicenseId {
        Apache20 = "Apache-2.0",
        Mit = "MIT",
        CcBy40 = "CC-BY-4.0",
        NvidiaOpenModelLicense = "NVIDIA-Open-Model-License",
        OpenMdw11 = "OpenMDW-1.1",
    }
}
