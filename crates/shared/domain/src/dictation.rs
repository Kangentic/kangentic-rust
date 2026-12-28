//! Dictation: the languages, which models a quality uses, and the models' licenses.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{
    DictationConfig, DictationEngineTier, DictationMode, ModelLicenseId, OrUnknown, StringEnum,
};
use serde::Serialize;

use crate::i18n::LocalizedText;
use crate::text_enum::text_enum;

/// A language to dictate in.
#[derive(Debug, Clone, Copy)]
pub struct DictationLanguage {
    pub code: &'static str,
    pub label: Message,
}

macro_rules! languages {
    ($($code:literal $label:literal,)+) => {
        [$(DictationLanguage { code: $code, label: msg!($label, context: "spoken language") },)+]
    };
}

/// Every language a model knows, in the order the picker shows them.
pub const DICTATION_LANGUAGES: [DictationLanguage; 15] = languages! {
    "en" "English",
    "pt" "Portuguese",
    "es" "Spanish",
    "it" "Italian",
    "fr" "French",
    "de" "German",
    "nl" "Dutch",
    "ru" "Russian",
    "pl" "Polish",
    "uk" "Ukrainian",
    "tr" "Turkish",
    "zh" "Chinese",
    "ja" "Japanese",
    "ko" "Korean",
    "ar" "Arabic",
};

/// The codes of [`DICTATION_LANGUAGES`].
pub const MULTILINGUAL_LANGUAGE_CODES: [&str; DICTATION_LANGUAGES.len()] = {
    let mut codes = [""; DICTATION_LANGUAGES.len()];
    let mut index = 0;
    while index < codes.len() {
        codes[index] = DICTATION_LANGUAGES[index].code;
        index += 1;
    }
    codes
};
pub const PARAKEET_V3_LANGUAGE_CODES: [&str; 10] =
    ["en", "pt", "es", "it", "fr", "de", "nl", "ru", "pl", "uk"];
pub const COHERE_TRANSCRIBE_LANGUAGE_CODES: [&str; 12] = [
    "en", "pt", "es", "it", "fr", "de", "nl", "pl", "zh", "ja", "ko", "ar",
];

/// A language's name, or its code when the app has none.
#[must_use]
pub fn language_label(code: &str) -> LocalizedText {
    DICTATION_LANGUAGES
        .iter()
        .find(|language| language.code == code)
        .map_or_else(|| code.to_owned().into(), |language| language.label.into())
}

/// The languages of these codes, in the picker's order.
pub fn order_languages(codes: &[&str]) -> impl Iterator<Item = DictationLanguage> {
    DICTATION_LANGUAGES
        .into_iter()
        .filter(|language| codes.contains(&language.code))
}

text_enum! {
    /// A quality to choose, in the order they are shown.
    pub enum DictationPreset {
        Accurate = "accurate",
        Balanced = "balanced",
        Fast = "fast",
    }
}

impl DictationPreset {
    #[must_use]
    pub const fn label(self) -> Message {
        match self {
            Self::Accurate => msg!("Best", context: "quality preset"),
            Self::Balanced => msg!("Balanced", context: "quality preset"),
            Self::Fast => msg!("Light", context: "quality preset"),
        }
    }

    /// The preset a computer starts with, by what it can run.
    #[must_use]
    pub const fn default_for(tier: DictationEngineTier) -> Self {
        match tier {
            DictationEngineTier::AccurateBase | DictationEngineTier::Remote => Self::Accurate,
            DictationEngineTier::StreamingTiny => Self::Fast,
        }
    }

    const fn mode(self) -> DictationMode {
        match self {
            Self::Accurate => DictationMode::Accurate,
            Self::Balanced => DictationMode::Balanced,
            Self::Fast => DictationMode::Fast,
        }
    }
}

/// Stands for no model in a [`DictationSlotIds`].
pub const NO_MODEL: &str = "none";

/// The models the presets use.
pub mod preset_models {
    pub const ZIPFORMER: &str = "streaming-zipformer-en";
    pub const NEMOTRON_ENGLISH: &str = "nemotron-streaming-0.6b-en";
    pub const NEMOTRON_MULTILINGUAL: &str = "nemotron-3.5-streaming-0.6b";
    pub const PARAKEET_V3: &str = "parakeet-tdt-0.6b-v3";
    pub const WHISPER_BASE_MULTI: &str = "whisper-base-multi";
    pub const WHISPER_SMALL_MULTI: &str = "whisper-small-multi";
}

/// The two models of a dictation, each [`NO_MODEL`] when there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationSlotIds {
    /// Shows text while the user speaks.
    pub live_model_id: String,
    /// Writes the final text.
    pub model_id: String,
}

/// The live and the final model of a preset.
const fn preset_pair(
    preset: DictationPreset,
    english: bool,
    parakeet: bool,
) -> (&'static str, &'static str) {
    use preset_models::*;
    match preset {
        DictationPreset::Fast if english => (ZIPFORMER, NO_MODEL),
        DictationPreset::Fast => (WHISPER_BASE_MULTI, NO_MODEL),
        DictationPreset::Balanced if parakeet => (PARAKEET_V3, NO_MODEL),
        DictationPreset::Balanced => (NEMOTRON_MULTILINGUAL, NO_MODEL),
        DictationPreset::Accurate => (
            if english {
                NEMOTRON_ENGLISH
            } else {
                NEMOTRON_MULTILINGUAL
            },
            if parakeet {
                PARAKEET_V3
            } else {
                WHISPER_SMALL_MULTI
            },
        ),
    }
}

fn models_for(preset: DictationPreset, language: &str) -> (&'static str, &'static str) {
    preset_pair(
        preset,
        language == "en",
        PARAKEET_V3_LANGUAGE_CODES.contains(&language),
    )
}

/// The models a preset uses for a language.
#[must_use]
pub fn preset_slots(preset: DictationPreset, language: &str) -> DictationSlotIds {
    let (live_model_id, model_id) = models_for(preset, language);
    DictationSlotIds {
        live_model_id: live_model_id.to_owned(),
        model_id: model_id.to_owned(),
    }
}

/// The pairs an older version saved for its presets.
const LEGACY_PRESET_PAIRS: [(DictationPreset, &str, &str); 3] = [
    (DictationPreset::Fast, "streaming-zipformer-en", NO_MODEL),
    (DictationPreset::Balanced, "parakeet-tdt-0.6b-en", NO_MODEL),
    (
        DictationPreset::Accurate,
        "streaming-zipformer-en",
        "parakeet-tdt-0.6b-en",
    ),
];

const DEFAULT_LANGUAGE: &str = "en";

fn chosen_language(config: &DictationConfig) -> &str {
    config.language.as_deref().unwrap_or(DEFAULT_LANGUAGE)
}

/// What the settings call a model. A `null` there is the same as nothing.
fn chosen_model(model: &Option<Option<String>>) -> Option<&str> {
    model.as_ref()?.as_deref()
}

/// The quality in use: the one chosen, or the one the chosen models are.
#[must_use]
pub fn effective_mode(
    config: &DictationConfig,
    tier: DictationEngineTier,
) -> OrUnknown<DictationMode> {
    if let Some(mode) = config
        .mode
        .as_ref()
        .filter(|mode| !mode.as_str().is_empty())
    {
        return mode.clone();
    }
    let chosen = match (
        chosen_model(&config.live_model_id),
        chosen_model(&config.model_id),
    ) {
        (None, None) => return OrUnknown::Known(DictationPreset::default_for(tier).mode()),
        (Some(live), Some(last)) => (live, last),
        // One model alone is no preset.
        _ => return OrUnknown::Known(DictationMode::Custom),
    };
    let language = chosen_language(config);
    let current = DictationPreset::ALL
        .iter()
        .copied()
        .find(|preset| models_for(*preset, language) == chosen);
    let legacy = || {
        LEGACY_PRESET_PAIRS
            .into_iter()
            .find(|(_, live, last)| (*live, *last) == chosen)
            .map(|(preset, ..)| preset)
    };
    OrUnknown::Known(
        current
            .or_else(legacy)
            .map_or(DictationMode::Custom, DictationPreset::mode),
    )
}

/// The models to run.
#[must_use]
pub fn resolve_dictation_slots(
    config: &DictationConfig,
    tier: DictationEngineTier,
) -> DictationSlotIds {
    let language = chosen_language(config);
    let preset = match effective_mode(config, tier).known() {
        Some(DictationMode::Custom) => {
            let (live_model_id, _) = models_for(DictationPreset::Fast, language);
            let (_, model_id) = models_for(DictationPreset::default_for(tier), language);
            return DictationSlotIds {
                live_model_id: chosen_model(&config.live_model_id)
                    .unwrap_or(live_model_id)
                    .to_owned(),
                model_id: chosen_model(&config.model_id)
                    .unwrap_or(model_id)
                    .to_owned(),
            };
        }
        Some(DictationMode::Balanced) => DictationPreset::Balanced,
        Some(DictationMode::Fast) => DictationPreset::Fast,
        // A mode a later version saved gets the best models, as in the original.
        Some(DictationMode::Accurate) | None => DictationPreset::Accurate,
    };
    preset_slots(preset, language)
}

/// A license's name and its text's address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ModelLicense {
    pub name: &'static str,
    pub url: &'static str,
}

#[must_use]
pub const fn model_license(license: ModelLicenseId) -> ModelLicense {
    let (name, url) = match license {
        ModelLicenseId::Apache20 => ("Apache-2.0", "https://www.apache.org/licenses/LICENSE-2.0"),
        ModelLicenseId::Mit => ("MIT", "https://opensource.org/license/mit"),
        ModelLicenseId::CcBy40 => ("CC-BY-4.0", "https://creativecommons.org/licenses/by/4.0/"),
        ModelLicenseId::NvidiaOpenModelLicense => (
            "NVIDIA Open Model License",
            "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
        ),
        ModelLicenseId::OpenMdw11 => ("OpenMDW-1.1", "https://openmdw.ai/license/1-1/"),
    };
    ModelLicense { name, url }
}

/// The licenses to link to, each once.
#[must_use]
pub fn license_links(licenses: &[ModelLicenseId]) -> Vec<ModelLicense> {
    let mut links: Vec<ModelLicense> = Vec::new();
    for license in licenses.iter().copied().map(model_license) {
        if !links.contains(&license) {
            links.push(license);
        }
    }
    links
}
