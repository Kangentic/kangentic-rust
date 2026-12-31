//! `src/shared/retrieval/embedding-models.ts`: the models that turn a text into a vector on this computer.

use kangentic_i18n::{Message, msg};
use kangentic_shared_types::{EmbeddingTier, ModelLicenseId};
use serde::Serialize;

use kangentic_shared_types::text_enum;

text_enum! {
    /// How a model's outputs become one vector.
    pub enum EmbeddingPooling {
        Mean = "mean",
        Cls = "cls",
    }
}

text_enum! {
    /// The number type of the weights to download.
    pub enum EmbeddingDtype {
        Q8 = "q8",
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EmbeddingModelDef {
    pub id: &'static str,
    pub tier: EmbeddingTier,
    /// The model's repository on Hugging Face.
    pub hf_id: &'static str,
    /// The commit or branch of that repository.
    pub revision: &'static str,
    pub tier_label: Message,
    pub display_name: &'static str,
    pub dimensions: usize,
    pub dtype: EmbeddingDtype,
    /// Whether the weights are in a file next to the model.
    pub external_data: bool,
    pub pooling: EmbeddingPooling,
    pub approx_size_mb: u32,
    pub license: ModelLicenseId,
    /// What the model wants in front of a question.
    pub query_prefix: &'static str,
    /// The likeness two unrelated texts have.
    pub noise_floor: f64,
    /// Marks a stored vector with what made it.
    pub model_tag: &'static str,
}

pub const DEFAULT_EMBEDDING_MODEL_ID: &str = "granite-r2";

pub static EMBEDDING_MODELS: [EmbeddingModelDef; 2] = [
    EmbeddingModelDef {
        id: DEFAULT_EMBEDDING_MODEL_ID,
        tier: EmbeddingTier::Best,
        hf_id: "onnx-community/granite-embedding-english-r2-ONNX",
        revision: "2a49b9c076aa627b14bc528b36b67462808ccc23",
        tier_label: msg!("Best", context: "quality preset"),
        display_name: "Granite English R2",
        dimensions: 768,
        dtype: EmbeddingDtype::Q8,
        external_data: true,
        pooling: EmbeddingPooling::Cls,
        approx_size_mb: 153,
        license: ModelLicenseId::Apache20,
        query_prefix: "",
        noise_floor: 0.66,
        model_tag: "granite-r2@q8-cls",
    },
    EmbeddingModelDef {
        id: "bge-small",
        tier: EmbeddingTier::Light,
        hf_id: "Xenova/bge-small-en-v1.5",
        revision: "main",
        tier_label: msg!("Light", context: "quality preset"),
        display_name: "bge small",
        dimensions: 384,
        dtype: EmbeddingDtype::Q8,
        external_data: false,
        pooling: EmbeddingPooling::Cls,
        approx_size_mb: 33,
        license: ModelLicenseId::Mit,
        query_prefix: "Represent this sentence for searching relevant passages: ",
        noise_floor: 0.52,
        model_tag: "bge-small@q8-cls",
    },
];

/// The model with this id, or the default one.
#[must_use]
pub fn resolve_embedding_model(id: Option<&str>) -> &'static EmbeddingModelDef {
    let [default, ..] = &EMBEDDING_MODELS;
    EMBEDDING_MODELS
        .iter()
        .find(|model| Some(model.id) == id)
        .unwrap_or(default)
}

/// A file to download, and where it goes under the models folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EmbeddingModelFile {
    pub url: String,
    pub file: String,
}

#[must_use]
pub fn embedding_model_files(model: &EmbeddingModelDef) -> Vec<EmbeddingModelFile> {
    let EmbeddingModelDef {
        hf_id, revision, ..
    } = model;
    let names = [
        "config.json",
        "tokenizer.json",
        "tokenizer_config.json",
        "special_tokens_map.json",
        "onnx/model_quantized.onnx",
    ];
    names
        .into_iter()
        .chain(
            model
                .external_data
                .then_some("onnx/model_quantized.onnx_data"),
        )
        .map(|name| EmbeddingModelFile {
            url: format!("https://huggingface.co/{hf_id}/resolve/{revision}/{name}"),
            file: format!("{hf_id}/{name}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;
    use serde_json::json;

    #[test]
    fn has_the_same_models() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "embedding-models") {
            let models = EMBEDDING_MODELS.each_ref().map(|model| {
                json!({
                    "id": model.id,
                    "tier": model.tier,
                    "hfId": model.hf_id,
                    "revision": model.revision,
                    "tierLabel": [model.tier_label.id(), &model.tier_label.english()],
                    "displayName": model.display_name,
                    "dimensions": model.dimensions,
                    "dtype": model.dtype,
                    "externalData": model.external_data,
                    "pooling": model.pooling,
                    "approxSizeMb": model.approx_size_mb,
                    "license": model.license,
                    "queryPrefix": model.query_prefix,
                    "noiseFloor": model.noise_floor,
                    "modelTag": model.model_tag,
                    "files": embedding_model_files(model),
                })
            });
            case.assert_returns(&models);
        }
    }

    #[test]
    fn falls_back_to_the_default_model() {
        for case in load(env!("CARGO_MANIFEST_DIR"), "resolve-embedding-model") {
            let id: Option<String> = case.argument(0);
            case.assert_returns(&resolve_embedding_model(id.as_deref()).id);
        }
    }
}
