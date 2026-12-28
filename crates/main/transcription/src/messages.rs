//! What the app and the dictation worker say to each other, one JSON object a line.

use kangentic_shared_types::DictationRemoteEndpoint;
use serde::{Deserialize, Serialize};

use crate::engines::{FinalizeStep, ResolvedModel};
use crate::selection::EngineSelection;

/// The engine a request needs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EnsureEngine {
    /// Two requests with the same key share an engine.
    pub engine_key: String,
    pub selection: EngineSelection,
    pub models: Vec<ResolvedModel>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote: Option<DictationRemoteEndpoint>,
    /// How many engines may stay loaded. It depends on the computer, which only the app looks at.
    pub warm_cap: usize,
}

/// What the app sends the worker.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorkerRequest {
    CreateSession {
        id: u64,
        dictation_session_id: String,
        #[serde(flatten)]
        engine: Box<EnsureEngine>,
    },
    /// One frame of 16 kHz mono sound.
    Push {
        dictation_session_id: String,
        pcm: Vec<i16>,
    },
    Finalize {
        id: u64,
        dictation_session_id: String,
    },
    Cancel {
        dictation_session_id: String,
    },
    /// Loads the engine and starts no session.
    Prewarm {
        id: u64,
        #[serde(flatten)]
        engine: Box<EnsureEngine>,
    },
    /// Lets go of every loaded engine.
    DisposeWarm,
    Shutdown,
}

/// What the worker sends the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "kebab-case",
    rename_all_fields = "camelCase"
)]
pub enum WorkerReply {
    Result {
        id: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    Error {
        id: u64,
        message: String,
    },
    Partial {
        dictation_session_id: String,
        text: String,
    },
    /// The speech library refused this model's files. It names no request, because the final model
    /// loads behind the live one, and the app has to replace the files.
    ModelLoadFailed {
        model_id: String,
    },
    /// The step a finalize has reached, for the report of one that takes too long.
    FinalizeStep {
        dictation_session_id: String,
        step: FinalizeStep,
    },
}
