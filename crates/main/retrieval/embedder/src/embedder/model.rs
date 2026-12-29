//! A sentence model run by onnxruntime, with the settings transformers.js 4.3 gives onnxruntime-node.

use std::mem::ManuallyDrop;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use kangentic_shared_content::retrieval::embedding_models::{EmbeddingDtype, EmbeddingPooling};
use kangentic_transcription::library_file::open_with_neighbors;
use ort::environment::Environment;
use ort::ep::{DirectML, WebGPU};
use ort::logging::LogLevel;
use ort::session::{Session, SessionInputValue};
use ort::value::Tensor;
use thiserror::Error;

use super::text_tokens::{TextTokens, TokenBatch, TokensError};

/// The outputs `feature-extraction` reads, the first one a model has.
const OUTPUT_NAMES: [&str; 3] = ["last_hidden_state", "logits", "token_embeddings"];

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("the onnxruntime library could not be loaded: {0}")]
    Library(String),
    #[error("{0}")]
    Runtime(String),
    #[error(transparent)]
    Tokens(#[from] TokensError),
    #[error("the model asks for an input it cannot be given: {0}")]
    UnknownInput(String),
    #[error("the model's answer has no sentence in it")]
    UnexpectedOutput,
    #[error("Unsupported device: \"{0}\".")]
    UnsupportedDevice(String),
    #[error("no embedding execution provider available")]
    NoDevice,
}

/// Where a model runs. The names are what the app's status shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Device {
    DirectMl,
    WebGpu,
    Cpu,
}

impl Device {
    pub fn from_name(name: &str) -> Result<Self, ModelError> {
        match name {
            "dml" if cfg!(windows) => Ok(Self::DirectMl),
            "webgpu" => Ok(Self::WebGpu),
            "cpu" => Ok(Self::Cpu),
            _ => Err(ModelError::UnsupportedDevice(name.to_owned())),
        }
    }
}

#[derive(Debug, Clone)]
pub struct ModelSettings {
    /// The folder onnxruntime and the files beside it are in.
    pub library_dir: PathBuf,
    /// The model's own folder, with `tokenizer.json` and `onnx/`.
    pub model_dir: PathBuf,
    pub dtype: EmbeddingDtype,
    pub pooling: EmbeddingPooling,
}

/// Several texts in, one vector of length 1 for each out.
pub trait SentenceModel: Send {
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError>;
}

pub struct OnnxModel {
    session: Session,
    tokens: TextTokens,
    pooling: EmbeddingPooling,
}

impl OnnxModel {
    /// Load the model on `device`, and fail when that device cannot run it, so that the caller can try the next.
    pub fn open(settings: &ModelSettings, device: Device) -> Result<Self, ModelError> {
        // The library first, as in the original: without it no device works, whatever else is missing.
        let environment = open_library(&settings.library_dir)?;
        let tokens = TextTokens::open(&settings.model_dir)?;
        if device == Device::DirectMl {
            preload_direct_ml(&settings.library_dir)?;
        }
        let builder = Session::builder(&environment).map_err(runtime_error)?;
        let builder = builder
            .with_log_level(LogLevel::Error)
            .map_err(runtime_error)?;
        // `error_on_failure`: otherwise the session silently runs on the processor.
        let mut builder = match device {
            // onnxruntime-node takes the first card, and turns memory patterns off as DirectML requires.
            Device::DirectMl => builder
                .with_memory_pattern(false)
                .map_err(runtime_error)?
                .with_execution_providers([DirectML::default()
                    .with_device_id(0)
                    .build()
                    .error_on_failure()])
                .map_err(runtime_error)?,
            Device::WebGpu => builder
                .with_execution_providers([WebGPU::default().build().error_on_failure()])
                .map_err(runtime_error)?,
            Device::Cpu => builder,
        };
        let session = builder
            .commit_from_file(
                settings
                    .model_dir
                    .join("onnx")
                    .join(model_file(settings.dtype)),
            )
            .map_err(runtime_error)?;
        Ok(Self {
            session,
            tokens,
            pooling: settings.pooling,
        })
    }

    /// The states of every token, as `[rows, width, dimensions]`, pooled to one vector a row.
    fn run(&mut self, batch: &TokenBatch) -> Result<Vec<Vec<f32>>, ModelError> {
        let shape = [batch.rows, batch.width];
        let mut inputs: Vec<(String, SessionInputValue)> = Vec::new();
        for input in self.session.inputs() {
            let values = match input.name() {
                "input_ids" => batch.ids.clone(),
                "attention_mask" => batch.attention.clone(),
                // One text at a time is never a pair, so every token is of the first.
                "token_type_ids" => vec![0; batch.ids.len()],
                other => return Err(ModelError::UnknownInput(other.to_owned())),
            };
            let tensor = Tensor::from_array((shape, values)).map_err(runtime_error)?;
            inputs.push((input.name().to_owned(), tensor.into()));
        }
        let outputs = self.session.run(inputs).map_err(runtime_error)?;
        let output = OUTPUT_NAMES
            .iter()
            .find_map(|name| outputs.get(name))
            .ok_or(ModelError::UnexpectedOutput)?;
        let (shape, states) = output.try_extract_tensor::<f32>().map_err(runtime_error)?;
        let dimensions = match **shape {
            [_, _, dimensions] if dimensions > 0 => {
                usize::try_from(dimensions).map_err(|_| ModelError::UnexpectedOutput)?
            }
            _ => return Err(ModelError::UnexpectedOutput),
        };
        if batch.width == 0 || states.len() != batch.rows * batch.width * dimensions {
            return Err(ModelError::UnexpectedOutput);
        }
        let rows = states
            .chunks_exact(batch.width * dimensions)
            .zip(batch.attention.chunks_exact(batch.width));
        Ok(rows
            .map(|(states, attention)| {
                normalized(pool(states, attention, dimensions, self.pooling))
            })
            .collect())
    }
}

impl SentenceModel for OnnxModel {
    /// The whole batch is one run. The quantized models scale over everything in it, so one text at a time gives
    /// slightly different numbers.
    fn embed(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, ModelError> {
        let batch = self.tokens.batch(texts)?;
        self.run(&batch)
    }
}

/// The name transformers.js looks for.
const fn model_file(dtype: EmbeddingDtype) -> &'static str {
    match dtype {
        EmbeddingDtype::Q8 => "model_quantized.onnx",
    }
}

fn pool(
    states: &[f32],
    attention: &[i64],
    dimensions: usize,
    pooling: EmbeddingPooling,
) -> Vec<f32> {
    match pooling {
        EmbeddingPooling::Cls => states[..dimensions].to_vec(),
        EmbeddingPooling::Mean => {
            let mut sums = vec![0.0_f64; dimensions];
            let mut count = 0.0_f64;
            for (state, _) in states
                .chunks_exact(dimensions)
                .zip(attention)
                .filter(|(_, attended)| **attended != 0)
            {
                count += 1.0;
                for (sum, value) in sums.iter_mut().zip(state) {
                    *sum += f64::from(*value);
                }
            }
            sums.into_iter().map(|sum| (sum / count) as f32).collect()
        }
    }
}

fn normalized(mut vector: Vec<f32>) -> Vec<f32> {
    // The original keeps the sum in a 32 bit number after each value, and the length as well.
    let squares = vector.iter().fold(0.0_f32, |sum, value| {
        (f64::from(sum) + f64::from(*value) * f64::from(*value)) as f32
    });
    let length = f64::from(f64::from(squares).sqrt() as f32);
    for value in &mut vector {
        *value = (f64::from(*value) / length) as f32;
    }
    vector
}

/// onnxruntime's one environment. A process may make only one, and each device that is tried needs it.
static ENVIRONMENT: Mutex<Option<Environment>> = Mutex::new(None);

fn open_library(library_dir: &Path) -> Result<Environment, ModelError> {
    let mut opened = ENVIRONMENT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(environment) = &*opened {
        return Ok(environment.clone());
    }
    let library = library_file(library_dir);
    if cfg!(windows) {
        // `ort` does not ask Windows to look beside the library for the C++ runtime that the app ships
        // there. It takes the library that is loaded already, so this one stays until the process ends.
        let _loaded = ManuallyDrop::new(
            open_with_neighbors(&library)
                .map_err(|error| ModelError::Library(error.to_string()))?,
        );
    }
    let environment = ort::init_from(library)
        .map_err(|error| ModelError::Library(error.to_string()))?
        .with_name("kangentic-embeddings")
        .with_telemetry(false)
        .build()
        .map_err(runtime_error)?;
    *opened = Some(environment.clone());
    Ok(environment)
}

/// Windows looks in System32 before it looks beside onnxruntime, and has an older DirectML there. One that is loaded
/// already wins over both. onnxruntime itself needs it only for this device, so without it the next one gets its turn.
fn preload_direct_ml(library_dir: &Path) -> Result<(), ModelError> {
    let direct_ml = library_dir.join("DirectML.dll");
    if direct_ml.exists() {
        ort::util::preload_dylib(&direct_ml)
            .map_err(|error| ModelError::Runtime(error.to_string()))?;
    }
    Ok(())
}

/// The names onnxruntime-node gives the library.
fn library_file(library_dir: &Path) -> PathBuf {
    library_dir.join(if cfg!(windows) {
        "onnxruntime.dll"
    } else if cfg!(target_os = "macos") {
        "libonnxruntime.1.dylib"
    } else {
        "libonnxruntime.so.1"
    })
}

fn runtime_error<Recover>(error: ort::Error<Recover>) -> ModelError {
    ModelError::Runtime(error.to_string())
}
