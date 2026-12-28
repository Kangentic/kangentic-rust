//! Which engine and models a computer and its settings lead to.
//!
//! It only decides. [`crate::engines::build_engine`] makes the engine, in the worker.

use kangentic_shared_domain::dictation::{
    DictationPreset, NO_MODEL, preset_slots, resolve_dictation_slots,
};
use kangentic_shared_types::{
    DictationConfig, DictationEngineId, DictationEngineInfo, DictationEngineMode,
    DictationHardwareProfile, DictationModelEngineKind,
};
use serde::{Deserialize, Deserializer, Serialize};

use crate::hardware::select_tier;
use crate::models::registry::{ModelDef, get_model};

/// The engine for one session, as data the worker can be sent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineSelection {
    pub id: DictationEngineId,
    pub info: DictationEngineInfo,
    #[serde(deserialize_with = "models_by_id")]
    pub models: Vec<&'static ModelDef>,
    pub live_model_id: Option<String>,
    /// Whether the live model streams by itself or is run again and again on the sound so far.
    pub live_model_kind: Option<DictationModelEngineKind>,
    pub final_model_id: Option<String>,
    pub is_remote: bool,
    /// The language the engines are built for, one every model in use understands.
    pub language: String,
}

/// Both ends have the same list of models, so the id is enough to read one back.
fn models_by_id<'de, Source: Deserializer<'de>>(
    source: Source,
) -> Result<Vec<&'static ModelDef>, Source::Error> {
    #[derive(Deserialize)]
    struct Id {
        id: String,
    }
    Vec::<Id>::deserialize(source)?
        .into_iter()
        .map(|Id { id }| {
            get_model(&id).ok_or_else(|| serde::de::Error::custom(format!("no speech model {id}")))
        })
        .collect()
}

/// What each engine says about itself.
pub fn engine_info(id: DictationEngineId) -> DictationEngineInfo {
    let (display_name, streaming, punctuation, license, requires_model_download) = match id {
        DictationEngineId::Hybrid => (
            "Hybrid (live + accurate)",
            true,
            true,
            "Apache-2.0 + MIT",
            true,
        ),
        DictationEngineId::SherpaOnnx => {
            ("sherpa-onnx (streaming)", true, false, "Apache-2.0", true)
        }
        DictationEngineId::WhisperCpp => {
            ("Accurate (offline)", false, true, "CC-BY-4.0 / MIT", true)
        }
        DictationEngineId::ChunkedOffline => (
            "Accurate live (chunked)",
            true,
            true,
            "CC-BY-4.0 / MIT",
            true,
        ),
        // The local live model still shows the text as it comes, so this streams and downloads too.
        DictationEngineId::RemoteOpenai => (
            "Cloud (live preview + remote final)",
            true,
            true,
            "remote",
            true,
        ),
        DictationEngineId::Stub => ("Stub (test)", true, true, "none", false),
    };
    DictationEngineInfo {
        id,
        display_name: display_name.to_owned(),
        streaming,
        punctuation,
        license: license.to_owned(),
        requires_model_download,
    }
}

/// The engines the settings panel lists.
pub fn list_engine_infos() -> Vec<DictationEngineInfo> {
    [
        DictationEngineId::Hybrid,
        DictationEngineId::WhisperCpp,
        DictationEngineId::SherpaOnnx,
        DictationEngineId::RemoteOpenai,
    ]
    .map(engine_info)
    .into()
}

/// The model of one slot. An id that no longer exists reads as the computer's default for the slot.
fn slot_model(model_id: &str, fallback_id: &str) -> Option<&'static ModelDef> {
    if model_id == NO_MODEL {
        return None;
    }
    get_model(model_id).or_else(|| get_model(fallback_id))
}

/// The wanted language when every model in use understands it, and English when one does not.
fn resolve_language(requested: &str, slots: [Option<&ModelDef>; 2]) -> String {
    let mut active = slots.into_iter().flatten().peekable();
    let understood =
        active.peek().is_some() && active.all(|model| model.languages().contains(&requested));
    if understood { requested } else { "en" }.to_owned()
}

/// Picks the engine and models for a session: a live model that shows text while the user speaks,
/// and a final one that writes the text to keep. Either can be missing, but not both.
pub fn select_engine(
    profile: &DictationHardwareProfile,
    config: &DictationConfig,
) -> EngineSelection {
    let tier = select_tier(profile);
    let is_remote = config
        .engine_mode
        .as_ref()
        .is_some_and(|mode| *mode == DictationEngineMode::Remote);
    let requested_language = config.language.as_deref().unwrap_or("en");

    let slots = resolve_dictation_slots(config, tier);
    let fallback = preset_slots(DictationPreset::default_for(tier), requested_language);
    let live = slot_model(&slots.live_model_id, &fallback.live_model_id);
    let mut refine = if is_remote {
        None
    } else {
        slot_model(&slots.model_id, &fallback.model_id)
    };
    if !is_remote && live.is_none() && refine.is_none() {
        refine = get_model(&preset_slots(DictationPreset::Accurate, requested_language).model_id);
    }

    let mut models: Vec<_> = live.into_iter().chain(refine).collect();
    models.dedup_by_key(|model| model.id);

    let id = if is_remote {
        DictationEngineId::RemoteOpenai
    } else {
        DictationEngineId::Hybrid
    };
    EngineSelection {
        id,
        info: engine_info(id),
        models,
        live_model_id: live.map(|model| model.id.to_owned()),
        live_model_kind: live.map(|model| model.engine_kind),
        final_model_id: refine.map(|model| model.id.to_owned()),
        is_remote,
        language: resolve_language(requested_language, [live, refine]),
    }
}

/// Whether the text a session ends with can be all capitals, because the live model writes that way
/// and its text is what is kept when the final model is missing, late or fails.
pub fn final_needs_sentence_case(selected: &EngineSelection) -> bool {
    selected
        .models
        .iter()
        .find(|model| Some(model.id) == selected.live_model_id.as_deref())
        .is_some_and(|model| model.writes_all_caps)
}

/// Names an engine with all it was built from. The app and the worker both use it, so a loaded
/// engine is found again.
pub fn compute_engine_key(selected: &EngineSelection, config: &DictationConfig) -> String {
    let remote = config.remote.as_ref();
    [
        selected.id.as_str(),
        selected.live_model_id.as_deref().unwrap_or(NO_MODEL),
        selected.final_model_id.as_deref().unwrap_or(NO_MODEL),
        &selected.language,
        remote
            .and_then(|remote| remote.url.as_deref())
            .unwrap_or_default(),
        remote
            .and_then(|remote| remote.api_key.as_ref())
            .map(|key| key.0.as_str())
            .unwrap_or_default(),
        remote
            .and_then(|remote| remote.model.as_deref())
            .unwrap_or_default(),
    ]
    .join("|")
}
