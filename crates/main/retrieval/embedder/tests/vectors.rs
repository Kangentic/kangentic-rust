//! The same models and texts as the app: the tokens exactly, and the vectors within 0.001.
//!
//! `node crates/main/retrieval/embedder/fixtures/record-vectors.mjs` downloads the models and records what the original worker
//! says. A model that is not on this computer is skipped, and the test says so. For the graphics card, record with
//! `--device dml` and set `KANGENTIC_EMBEDDING_DEVICE=dml`.

use std::io::Write as _;
use std::path::{Path, PathBuf};

use base64::Engine as _;
#[cfg(windows)]
use kangentic_retrieval_embedder::embedder::ModelError;
use kangentic_retrieval_embedder::embedder::{
    Device, ModelSettings, OnnxModel, SentenceModel as _, TextTokens,
};
use kangentic_shared_content::retrieval::embedding_models::{EmbeddingDtype, EmbeddingPooling};
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

const TOLERANCE: f32 = 0.001;

#[derive(Deserialize)]
struct Recorded {
    model: String,
    device: String,
    runs: Vec<Run>,
    #[serde(rename = "batchIds")]
    batch_ids: Vec<Vec<i64>>,
    tokens: Vec<Tokens>,
    #[serde(rename = "pastEveryLimit")]
    past_every_limit: PastEveryLimit,
    sources: Vec<Source>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Run {
    name: String,
    texts: Vec<String>,
    is_query: bool,
    vectors: Vec<String>,
}

#[derive(Deserialize)]
struct Tokens {
    text: String,
    ids: Vec<i64>,
}

#[derive(Deserialize)]
struct PastEveryLimit {
    count: usize,
    last: i64,
    digest: String,
}

#[derive(Deserialize)]
struct Source {
    file: String,
    pieces: usize,
    digest: String,
}

fn cache() -> PathBuf {
    std::env::var_os("KANGENTIC_EMBEDDING_CACHE").map_or_else(
        || std::env::temp_dir().join("kangentic-embedding-models"),
        PathBuf::from,
    )
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../..")
}

fn device_name() -> String {
    std::env::var("KANGENTIC_EMBEDDING_DEVICE").unwrap_or_else(|_| "cpu".to_owned())
}

fn recordings() -> Vec<Recorded> {
    let device = device_name();
    let file = if device == "cpu" {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/vectors.json")
    } else {
        cache().join(format!("vectors-{device}.json"))
    };
    serde_json::from_str(&std::fs::read_to_string(file).expect("the recording"))
        .expect("a recording")
}

fn model_dir(model: &str) -> Option<PathBuf> {
    let folder = match model {
        "bge-small" => "Xenova/bge-small-en-v1.5",
        "granite-r2" => "onnx-community/granite-embedding-english-r2-ONNX",
        other => panic!("no folder for {other}"),
    };
    let folder = cache().join(folder);
    let here = folder.join("onnx/model_quantized.onnx").exists();
    if !here {
        // Cargo hides what a passing test prints with `eprintln!`, so this writes past it.
        let line = format!("SKIPPED: {model} is not in {}", cache().display());
        let _ = writeln!(std::io::stderr(), "{line}");
    }
    here.then_some(folder)
}

fn library_dir() -> PathBuf {
    let platform = match std::env::consts::OS {
        "windows" => "win32",
        "macos" => "darwin",
        other => other,
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    repository()
        .join("node_modules/onnxruntime-node/bin/napi-v6")
        .join(platform)
        .join(arch)
}

fn digest(ids: &[i64]) -> String {
    let text = ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn vector(text: &str) -> Vec<f32> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text)
        .expect("base64");
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

fn ids(tokens: &TextTokens, text: &str) -> Vec<i64> {
    tokens.batch(&[text.to_owned()]).expect("tokens").ids
}

#[test]
fn every_text_has_the_tokens_the_app_gives_it() {
    for recorded in recordings() {
        let Some(folder) = model_dir(&recorded.model) else {
            continue;
        };
        let model = &recorded.model;
        let tokens = TextTokens::open(&folder).expect("the tokenizer");
        let mut different = Vec::new();
        for case in &recorded.tokens {
            let ours = ids(&tokens, &case.text);
            if ours != case.ids {
                different.push(format!(
                    "{:?}\n  app  {:?}\n  port {ours:?}",
                    case.text, case.ids
                ));
            }
        }
        for source in &recorded.sources {
            let text =
                std::fs::read_to_string(repository().join(&source.file)).expect("a source file");
            let text = text.replace("\r\n", "\n");
            let pieces: Vec<&str> = text
                .split("\n\n")
                .filter(|piece| !piece.is_empty())
                .collect();
            assert_eq!(pieces.len(), source.pieces, "{}", source.file);
            let ours: Vec<i64> = pieces
                .iter()
                .flat_map(|piece| ids(&tokens, piece))
                .collect();
            if digest(&ours) != source.digest {
                different.push(source.file.clone());
            }
        }
        assert!(
            different.is_empty(),
            "{model}, {} differ:\n{}",
            different.len(),
            different.join("\n")
        );

        let past = ids(&tokens, &"word ".repeat(9000));
        assert_eq!(
            (past.len(), past.last()),
            (
                recorded.past_every_limit.count,
                Some(&recorded.past_every_limit.last)
            )
        );
        assert_eq!(digest(&past), recorded.past_every_limit.digest);
    }
}

#[test]
fn a_batch_is_filled_up_to_its_longest_text() {
    for recorded in recordings() {
        let Some(folder) = model_dir(&recorded.model) else {
            continue;
        };
        let tokens = TextTokens::open(&folder).expect("the tokenizer");
        let mixed = recorded
            .runs
            .iter()
            .find(|run| run.texts.len() == 8 && !run.is_query)
            .expect("the mixed batch");
        let batch = tokens.batch(&mixed.texts).expect("tokens");
        let rows: Vec<Vec<i64>> = batch
            .ids
            .chunks_exact(batch.width)
            .map(<[i64]>::to_vec)
            .collect();
        assert_eq!(rows, recorded.batch_ids);
    }
}

/// The app goes on with the processor when the `DirectML.dll` beside onnxruntime does not load.
#[cfg(windows)]
#[test]
fn a_broken_direct_ml_costs_only_the_graphics_card() {
    let Some(model_dir) = model_dir("bge-small") else {
        return;
    };
    let mut settings = ModelSettings {
        library_dir: library_dir(),
        model_dir,
        dtype: EmbeddingDtype::Q8,
        pooling: EmbeddingPooling::Cls,
    };
    // onnxruntime is loaded once in a process, from this folder.
    OnnxModel::open(&settings, Device::Cpu).expect("the model");
    let folder = tempfile::tempdir().expect("a folder");
    std::fs::write(folder.path().join("DirectML.dll"), "not a library").expect("a file");
    settings.library_dir = folder.path().to_owned();
    let failed = OnnxModel::open(&settings, Device::DirectMl).err();
    assert!(matches!(failed, Some(ModelError::Runtime(_))), "{failed:?}");
    OnnxModel::open(&settings, Device::Cpu).expect("the model on the processor");
}

#[test]
fn every_vector_is_within_a_thousandth_of_the_apps() {
    for recorded in recordings() {
        let Some(folder) = model_dir(&recorded.model) else {
            continue;
        };
        assert_eq!(recorded.device, device_name());
        let settings = ModelSettings {
            library_dir: library_dir(),
            model_dir: folder,
            dtype: EmbeddingDtype::Q8,
            pooling: EmbeddingPooling::Cls,
        };
        let device = Device::from_name(&recorded.device).expect("a device");
        let mut model = OnnxModel::open(&settings, device).expect("the model");
        let prefix = if recorded.model == "bge-small" {
            "Represent this sentence for searching relevant passages: "
        } else {
            ""
        };
        let mut worst = 0.0_f32;
        for run in &recorded.runs {
            let texts: Vec<String> = run
                .texts
                .iter()
                .map(|text| {
                    if run.is_query {
                        format!("{prefix}{text}")
                    } else {
                        text.clone()
                    }
                })
                .collect();
            let ours = model.embed(&texts).expect("vectors");
            assert_eq!(ours.len(), run.vectors.len(), "{}", run.name);
            for (ours, app) in ours.iter().zip(&run.vectors) {
                let app = vector(app);
                assert_eq!(ours.len(), app.len());
                let furthest = ours
                    .iter()
                    .zip(&app)
                    .map(|(ours, app)| (ours - app).abs())
                    .fold(0.0, f32::max);
                assert!(
                    furthest <= TOLERANCE,
                    "{}, {}: {furthest}",
                    recorded.model,
                    run.name
                );
                worst = worst.max(furthest);
            }
        }
        println!(
            "{} on {}: the furthest number is {worst:e} away",
            recorded.model, recorded.device
        );
    }
}
