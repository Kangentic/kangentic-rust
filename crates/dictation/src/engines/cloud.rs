//! The user's own cloud endpoint, one that answers like OpenAI's `/v1/audio/transcriptions`. It
//! sends the whole utterance as a WAV when the key comes up.

use std::sync::{Arc, Mutex};

use kangentic_shared_domain::js;
use kangentic_shared_types::{DictationEngineId, DictationEngineInfo, DictationRemoteEndpoint};
use serde_json::Value;

use super::{
    BoxFuture, EngineError, EngineSession, ResolvedModel, SessionOptions, TranscriptionEngine, lock,
};
use crate::selection::engine_info;

/// One form to post.
#[derive(Clone, PartialEq, Eq)]
pub struct CloudRequest {
    pub url: String,
    /// Sent as a bearer token.
    pub api_key: Option<String>,
    pub model: String,
    /// Sent as a file named `audio.wav`.
    pub wav: Vec<u8>,
}

/// What the endpoint answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudAnswer {
    pub status: u16,
    pub body: String,
}

/// Posts a form. An error is the text Node's `fetch` gives.
pub trait CloudHttp: Send + Sync {
    fn post(&self, request: CloudRequest) -> BoxFuture<Result<CloudAnswer, String>>;
}

pub struct CloudEngine {
    config: DictationRemoteEndpoint,
    http: Arc<dyn CloudHttp>,
}

impl CloudEngine {
    pub fn new(http: Arc<dyn CloudHttp>, config: DictationRemoteEndpoint) -> Self {
        Self { config, http }
    }
}

impl TranscriptionEngine for CloudEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::RemoteOpenai)
    }

    fn load(&self, _models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }

    fn create_session(&self, _options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        Ok(Arc::new(CloudSession {
            config: self.config.clone(),
            http: Arc::clone(&self.http),
            frames: Mutex::default(),
        }))
    }

    fn dispose(&self) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

struct CloudSession {
    config: DictationRemoteEndpoint,
    http: Arc<dyn CloudHttp>,
    frames: Mutex<Vec<Vec<i16>>>,
}

impl EngineSession for CloudSession {
    fn push(&self, pcm: &[i16]) {
        lock(&self.frames).push(pcm.to_vec());
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        let frames = std::mem::take(&mut *lock(&self.frames));
        let Some(url) = self.config.url.clone().filter(|url| !url.is_empty()) else {
            return Box::pin(async { Err(EngineError::NoCloudEndpoint) });
        };
        if frames.is_empty() {
            return Box::pin(async { Ok(String::new()) });
        }
        let answer = self.http.post(CloudRequest {
            url,
            api_key: self
                .config
                .api_key
                .as_ref()
                .map(|key| key.0.clone())
                .filter(|key| !key.is_empty()),
            model: self
                .config
                .model
                .clone()
                .unwrap_or_else(|| "whisper-1".to_owned()),
            wav: encode_wav(&frames),
        });
        Box::pin(async move {
            let answer = answer.await.map_err(EngineError::Cloud)?;
            if !(200..300).contains(&answer.status) {
                return Err(EngineError::CloudStatus(answer.status));
            }
            answer_text(&answer.body)
        })
    }

    fn cancel(&self) {
        lock(&self.frames).clear();
    }
}

/// Reads `text`. An answer without one is no text, as in the original.
fn answer_text(body: &str) -> Result<String, EngineError> {
    let answer: Value = serde_json::from_str(body).map_err(|error| EngineError::Cloud(error.to_string()))?;
    if answer.is_null() {
        let message = "Cannot read properties of null (reading 'text')";
        return Err(EngineError::Cloud(message.to_owned()));
    }
    match answer.get("text") {
        None | Some(Value::Null) => Ok(String::new()),
        Some(Value::String(text)) => Ok(js::trim(text).to_owned()),
        Some(_) => Err(EngineError::Cloud(
            "(data.text ?? \"\").trim is not a function".to_owned(),
        )),
    }
}

/// Writes frames as a 16 kHz mono 16-bit WAV.
fn encode_wav(frames: &[Vec<i16>]) -> Vec<u8> {
    const HEADER_BYTES: usize = 44;
    const SAMPLE_RATE: u32 = 16_000;
    let data_bytes = frames.iter().map(Vec::len).sum::<usize>() * 2;
    let data_size = u32::try_from(data_bytes).unwrap_or(u32::MAX);

    let mut wav = Vec::with_capacity(HEADER_BYTES + data_bytes);
    wav.extend(b"RIFF");
    wav.extend(data_size.saturating_add(36).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16_u32.to_le_bytes());
    wav.extend(1_u16.to_le_bytes()); // PCM
    wav.extend(1_u16.to_le_bytes()); // mono
    wav.extend(SAMPLE_RATE.to_le_bytes());
    wav.extend((SAMPLE_RATE * 2).to_le_bytes()); // bytes a second
    wav.extend(2_u16.to_le_bytes()); // bytes a sample
    wav.extend(16_u16.to_le_bytes()); // bits a sample
    wav.extend(b"data");
    wav.extend(data_size.to_le_bytes());
    wav.extend(frames.iter().flatten().flat_map(|sample| sample.to_le_bytes()));
    wav
}

/// The real endpoint, over HTTP.
pub struct HttpCloud;

impl CloudHttp for HttpCloud {
    fn post(&self, request: CloudRequest) -> BoxFuture<Result<CloudAnswer, String>> {
        Box::pin(async move {
            let url = reqwest::Url::parse(&request.url)
                .map_err(|_| format!("Failed to parse URL from {}", request.url))?;
            send(url, request).await.map_err(|_| "fetch failed".to_owned())
        })
    }
}

async fn send(url: reqwest::Url, request: CloudRequest) -> Result<CloudAnswer, reqwest::Error> {
    // Node's fetch reads no proxy settings, and follows 20 redirects.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::limited(20))
        .user_agent("node")
        .build()?;
    let wav = reqwest::multipart::Part::bytes(request.wav)
        .file_name("audio.wav")
        .mime_str("audio/wav")?;
    let form = reqwest::multipart::Form::new()
        .part("file", wav)
        .text("model", request.model);
    let mut post = client.post(url).multipart(form);
    if let Some(key) = request.api_key {
        post = post.bearer_auth(key);
    }
    let response = post.send().await?;
    Ok(CloudAnswer {
        status: response.status().as_u16(),
        body: response.text().await?,
    })
}
