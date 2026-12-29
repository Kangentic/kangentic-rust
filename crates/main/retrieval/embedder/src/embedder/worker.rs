//! The embedding worker (`embed-worker.ts`): a process of its own that holds the model, so that a fault in
//! onnxruntime ends the worker and not the app.

use std::io::{BufRead, Write};
use std::sync::mpsc;

use super::messages::{EmbedInit, EmbedReply, EmbedRequest};
use super::model::{Device, ModelError, ModelSettings, OnnxModel, SentenceModel};

/// Loads the model of a request on one device.
pub type OpenModel =
    Box<dyn FnMut(&EmbedInit, &str) -> Result<Box<dyn SentenceModel>, ModelError> + Send>;

/// onnxruntime itself is not there or does not start. It is the same for every device and every try.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct LibraryFailure(pub String);

/// Answers one request after the other.
pub struct EmbedWorker {
    open: OpenModel,
    /// None before the first `Init`, and what went wrong when the model could not be loaded.
    model: Option<Result<Box<dyn SentenceModel>, String>>,
    query_prefix: String,
}

impl EmbedWorker {
    pub fn new(open: OpenModel) -> Self {
        Self {
            open,
            model: None,
            query_prefix: String::new(),
        }
    }

    /// The answer to a request. `Shutdown` has none.
    pub fn answer(&mut self, request: EmbedRequest) -> Result<Option<EmbedReply>, LibraryFailure> {
        match request {
            EmbedRequest::Init(init) => self.init(&init).map(Some),
            EmbedRequest::Embed {
                id,
                texts,
                is_query,
            } => Ok(Some(self.embed(id, texts, is_query))),
            EmbedRequest::Shutdown => Ok(None),
        }
    }

    fn init(&mut self, init: &EmbedInit) -> Result<EmbedReply, LibraryFailure> {
        self.query_prefix.clone_from(&init.query_prefix);
        let mut last_error = ModelError::NoDevice;
        for device in &init.devices {
            match (self.open)(init, device) {
                Ok(model) => {
                    self.model = Some(Ok(model));
                    return Ok(EmbedReply::Ready {
                        device: device.clone(),
                    });
                }
                Err(ModelError::Library(message)) => return Err(LibraryFailure(message)),
                Err(error) => last_error = error,
            }
        }
        let message = as_js_text(&last_error);
        self.model = Some(Err(message.clone()));
        Ok(EmbedReply::Error { id: None, message })
    }

    fn embed(&mut self, id: u64, mut texts: Vec<String>, is_query: bool) -> EmbedReply {
        let failed = |message| EmbedReply::Error {
            id: Some(id),
            message,
        };
        let model = match &mut self.model {
            None => return failed("embed before init".to_owned()),
            Some(Err(message)) => return failed(message.clone()),
            Some(Ok(model)) => model,
        };
        if is_query && !self.query_prefix.is_empty() {
            for text in &mut texts {
                text.insert_str(0, &self.query_prefix);
            }
        }
        match model.embed(&texts) {
            Ok(vectors) => EmbedReply::Result { id, vectors },
            Err(error) => failed(as_js_text(&error)),
        }
    }
}

/// `String(error)`
fn as_js_text(error: &ModelError) -> String {
    format!("Error: {error}")
}

/// Loads the real model.
pub fn open_onnx_model() -> OpenModel {
    Box::new(|init, device| {
        let settings = ModelSettings {
            library_dir: init.library_dir.clone(),
            model_dir: init.model_dir.join(&init.model_id),
            dtype: init.dtype,
            pooling: init.pooling,
        };
        let model = OnnxModel::open(&settings, Device::from_name(device)?)?;
        Ok(Box::new(model) as Box<dyn SentenceModel>)
    })
}

/// Runs the worker on this process's own input and output, and ends the process. Nothing else may write to its
/// output.
pub fn run_embed_worker(open: OpenModel) -> ! {
    let (requests, received) = mpsc::channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            match serde_json::from_str(&line) {
                // At once, even while a model loads.
                Ok(EmbedRequest::Shutdown) => break,
                Ok(request) => {
                    if requests.send(request).is_err() {
                        break;
                    }
                }
                // A line that is no request has nobody to answer. Whoever wrote it has a time
                // limit.
                Err(_) => {}
            }
        }
        // The app said so, or is gone.
        std::process::exit(0)
    });
    let mut worker = EmbedWorker::new(open);
    for request in received {
        match worker.answer(request) {
            Ok(Some(reply)) => post(&reply),
            Ok(None) => {}
            Err(failure) => {
                // What Node prints for a library it cannot load. The app's restart policy looks for the code, and
                // then starts no other worker in this run.
                let text = format!("Error: {failure}\n  code: 'ERR_DLOPEN_FAILED'\n");
                // The program ends next either way.
                let _ = std::io::stderr().write_all(text.as_bytes());
                std::process::exit(1)
            }
        }
    }
    std::process::exit(0)
}

fn post(reply: &EmbedReply) {
    if let Ok(mut line) = serde_json::to_vec(reply) {
        line.push(b'\n');
        let mut output = std::io::stdout().lock();
        // When the app is gone, so is this worker's input, and that ends it.
        let _ = output.write_all(&line).and_then(|()| output.flush());
    }
}
