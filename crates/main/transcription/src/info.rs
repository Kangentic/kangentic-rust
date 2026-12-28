//! What the Dictation settings show for a computer, its settings and the models on its disk.

use kangentic_shared_types::{
    DictationConfig, DictationHardwareProfile, DictationInfo, DictationModelOption, Number,
};

use crate::hardware::select_tier;
use crate::models::registry::{ModelDef, final_capable_models, live_capable_models};
use crate::selection::{list_engine_infos, select_engine};

/// Builds the settings panel's facts. `worker_error` is why the worker gave up, when it has.
pub fn build_dictation_info(
    profile: DictationHardwareProfile,
    config: &DictationConfig,
    installed_models: Vec<String>,
    worker_unavailable: bool,
    worker_error: Option<String>,
) -> DictationInfo {
    let selected = select_engine(&profile, config);
    let finals: Vec<_> = final_capable_models().map(model_option).collect();
    let size_mb: u32 = selected
        .models
        .iter()
        .map(|model| model.approx_size_mb)
        .sum();
    DictationInfo {
        tier: select_tier(&profile),
        hardware: profile,
        selected_engine_id: selected.id,
        engines: list_engine_infos(),
        installed_models,
        selected_model_id: primary_model(&selected.models).map(|model| model.id.to_owned()),
        selected_model_size_mb: (!selected.models.is_empty()).then(|| Number::new(size_mb.into())),
        available_models: finals.clone(),
        live_models: live_capable_models().map(model_option).collect(),
        final_models: finals,
        selected_live_model_id: selected.live_model_id,
        selected_final_model_id: selected.final_model_id,
        worker_unavailable,
        worker_error,
    }
}

/// The model a user would name: the one that refines, or else the live one.
pub fn primary_model(models: &[&'static ModelDef]) -> Option<&'static ModelDef> {
    models
        .iter()
        .find(|model| model.is_offline())
        .or_else(|| models.first())
        .copied()
}

fn model_option(model: &'static ModelDef) -> DictationModelOption {
    DictationModelOption {
        id: model.id.to_owned(),
        display_name: model.display_name.to_owned(),
        size_mb: Number::new(model.approx_size_mb.into()),
        engine_kind: model.engine_kind,
        languages: model
            .languages()
            .iter()
            .map(|code| (*code).to_owned())
            .collect(),
        accuracy_rank: Number::new(model.accuracy.rank.into()),
        accuracy_label: model.accuracy.label,
        license: model.license,
    }
}
