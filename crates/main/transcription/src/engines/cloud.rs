//! The user's own cloud endpoint, one that answers like OpenAI's `/v1/audio/transcriptions`. It
//! sends the whole utterance as a WAV when the key comes up.

use std::sync::{Arc, Mutex};

use kangentic_shared_domain::js;
use kangentic_shared_types::DictationRemoteEndpoint;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use serde_json::Value;

use super::{
    BoxFuture, EngineError, EngineSession, ResolvedModel, SessionOptions, TranscriptionEngine, lock,
};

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
    /// Empty when the status is not a success. The original does not read that one.
    pub body: String,
}

fn is_success(status: u16) -> bool {
    (200..300).contains(&status)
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
    fn load(&self, _models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }

    fn create_session(
        &self,
        _options: SessionOptions,
    ) -> Result<Arc<dyn EngineSession>, EngineError> {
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
            if !is_success(answer.status) {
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
    // Node drops a byte order mark before it reads an answer as JSON.
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    let answer: Value = serde_json::from_str(body)
        .map_err(|error| EngineError::Cloud(not_json(body).unwrap_or_else(|| error.to_string())))?;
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

/// What `JSON.parse` says about an answer that is empty, or is no JSON from its first word on, such as
/// a web page. `None` for JSON that goes wrong further on.
fn not_json(body: &str) -> Option<String> {
    /// A long answer is cut to this many characters on each side.
    const AROUND: usize = 10;
    if matches!(body, "NaN" | "Infinity" | "undefined") {
        return Some(format!("\"{body}\" is not valid JSON"));
    }
    let units: Vec<u16> = body.encode_utf16().collect();
    let is_space = |unit: &u16| [0x20, 0x09, 0x0a, 0x0d].contains(unit);
    let start = units.iter().take_while(|unit| is_space(unit)).count();
    let word = match units
        .get(start)
        .copied()
        .and_then(|unit| u8::try_from(unit).ok())
    {
        Some(b'{' | b'[' | b'"' | b'-' | b'0'..=b'9') => return None,
        Some(b't') => "true",
        Some(b'f') => "false",
        Some(b'n') => "null",
        _ => "",
    };
    let pairs = word.encode_utf16().zip(&units[start..]);
    let same = pairs
        .take_while(|(expected, unit)| expected == *unit)
        .count();
    if !word.is_empty() && same == word.len() {
        return None;
    }
    let Some(token) = units.get(start + same) else {
        return Some("Unexpected end of JSON input".to_owned());
    };
    let at = start + same;
    let is_long = units.len() > AROUND * 2;
    let shown = if is_long {
        at.saturating_sub(AROUND)..units.len().min(at + AROUND)
    } else {
        0..units.len()
    };
    Some(format!(
        "Unexpected token '{}', {}\"{}\"{} is not valid JSON",
        String::from_utf16_lossy(&[*token]),
        if is_long && at >= AROUND { "..." } else { "" },
        String::from_utf16_lossy(&units[shown.clone()]),
        if shown.end < units.len() { "..." } else { "" },
    ))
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
    wav.extend(
        frames
            .iter()
            .flatten()
            .flat_map(|sample| sample.to_le_bytes()),
    );
    wav
}

/// The real endpoint, over HTTP.
pub struct HttpCloud;

impl CloudHttp for HttpCloud {
    fn post(&self, request: CloudRequest) -> BoxFuture<Result<CloudAnswer, String>> {
        Box::pin(async move {
            let url = reqwest::Url::parse(&request.url)
                .map_err(|_| format!("Failed to parse URL from {}", request.url))?;
            if !url.username().is_empty() || url.password().is_some() {
                return Err(format!(
                    "Request cannot be constructed from a URL that includes credentials: {}",
                    request.url
                ));
            }
            let authorization = request.api_key.as_deref().map(authorization).transpose()?;
            let answer = send(url, authorization, request.wav, request.model)
                .await
                .map_err(|_| FETCH_FAILED.to_owned())?;
            let status = answer.status().as_u16();
            let body = if is_success(status) {
                answer.text().await.map_err(|_| "terminated".to_owned())?
            } else {
                String::new()
            };
            Ok(CloudAnswer { status, body })
        })
    }
}

const FETCH_FAILED: &str = "fetch failed";

/// The header for a key. Like Node's, it loses the spaces and line breaks at its end.
fn authorization(key: &str) -> Result<HeaderValue, String> {
    let value = format!("Bearer {key}");
    let mut bytes = Vec::with_capacity(value.len());
    for (index, unit) in value.encode_utf16().enumerate() {
        bytes.push(u8::try_from(unit).map_err(|_| {
            format!(
                "Cannot convert argument to a ByteString because the character at index {index} has a value of {unit} which is greater than 255."
            )
        })?);
    }
    let end = bytes.iter().rposition(|byte| !b" \t\r\n".contains(byte));
    let trimmed = &bytes[..end.map_or(0, |end| end + 1)];
    if trimmed.iter().any(|byte| b"\r\n\0".contains(byte)) {
        return Err(format!(
            "Headers.append: \"{value}\" is an invalid header value."
        ));
    }
    HeaderValue::from_bytes(trimmed).map_err(|_| FETCH_FAILED.to_owned())
}

/// Posts the form. It is not sent again after a 307 or 308, so that status is the answer. The call
/// fails there in the original too: Node sends the form with another boundary than its header names.
async fn send(
    url: reqwest::Url,
    authorization: Option<HeaderValue>,
    wav: Vec<u8>,
    model: String,
) -> Result<reqwest::Response, reqwest::Error> {
    // Node's fetch reads no proxy settings, and follows 20 redirects.
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::limited(20))
        .user_agent("node")
        .build()?;
    let wav = reqwest::multipart::Part::bytes(wav)
        .file_name("audio.wav")
        .mime_str("audio/wav")?;
    let form = reqwest::multipart::Form::new()
        .part("file", wav)
        .text("model", model);
    let mut post = client.post(url).multipart(form);
    if let Some(authorization) = authorization {
        post = post.header(AUTHORIZATION, authorization);
    }
    post.send().await
}
