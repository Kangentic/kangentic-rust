//! sherpa-onnx behind the [`SpeechLibrary`] trait. Every call into C is in this file.

use std::ffi::{CStr, CString, c_char};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use serde::Deserialize;

use super::ffi::{self, Functions};
use super::{
    OfflineConfig, OfflineModel, OfflineRecognizer, OnlineConfig, OnlineRecognizer, OnlineStream,
    RecognizerError, SAMPLE_RATE, SpeechLibrary, SpeechLibraryError, TransducerFiles,
    UnreadableResult,
};

/// The library's file name on this system.
const LIBRARY_FILE: &str = if cfg!(windows) {
    "sherpa-onnx-c-api.dll"
} else if cfg!(target_os = "macos") {
    "libsherpa-onnx-c-api.dylib"
} else {
    "libsherpa-onnx-c-api.so"
};

/// sherpa-onnx 2.0.4, opened on first use from the folder that holds it and its onnxruntime.
pub struct SherpaOnnx {
    folder: PathBuf,
    functions: OnceLock<&'static Functions>,
}

impl SherpaOnnx {
    /// `folder` is absolute, and holds sherpa's and onnxruntime's library files side by side.
    pub fn new(folder: impl Into<PathBuf>) -> Self {
        Self {
            folder: folder.into(),
            functions: OnceLock::new(),
        }
    }

    /// Whether `folder` has the library in it.
    pub fn is_in(folder: &Path) -> bool {
        folder.join(LIBRARY_FILE).is_file()
    }

    fn functions(&self) -> Result<&'static Functions, SpeechLibraryError> {
        if let Some(functions) = self.functions.get() {
            return Ok(functions);
        }
        let functions = ffi::open(&self.folder.join(LIBRARY_FILE))?;
        Ok(self.functions.get_or_init(|| functions))
    }
}

/// Texts the library reads during one call. They live until this is dropped.
#[derive(Default)]
struct Texts(Vec<CString>);

impl Texts {
    fn pointer(&mut self, text: &str) -> *const c_char {
        let text = c_text(text);
        let pointer = text.as_ptr();
        self.0.push(text);
        pointer
    }

    fn transducer(&mut self, files: &TransducerFiles) -> ffi::TransducerConfig {
        ffi::TransducerConfig {
            encoder: self.pointer(&files.encoder),
            decoder: self.pointer(&files.decoder),
            joiner: self.pointer(&files.joiner),
        }
    }
}

/// C reads a text up to its first zero byte, so a text with one inside ends there.
fn c_text(text: &str) -> CString {
    let end = text.find('\0').unwrap_or(text.len());
    CString::new(&text[..end]).unwrap_or_default()
}

fn features(config: &super::FeatureConfig) -> ffi::FeatureConfig {
    ffi::FeatureConfig {
        sample_rate: config.sample_rate,
        feature_dim: config.feature_dim,
    }
}

impl SpeechLibrary for SherpaOnnx {
    fn online_recognizer(
        &self,
        config: &OnlineConfig,
    ) -> Result<Box<dyn OnlineRecognizer>, RecognizerError> {
        let functions = self.functions()?;
        let mut texts = Texts::default();
        let mut native = ffi::OnlineRecognizerConfig::zeroed();
        native.feat_config = features(&config.feat_config);
        native.model_config.transducer = texts.transducer(&config.model_config.transducer);
        native.model_config.tokens = texts.pointer(&config.model_config.tokens);
        native.model_config.num_threads = config.model_config.num_threads;
        native.model_config.provider = texts.pointer(config.model_config.provider);
        native.model_config.debug = config.model_config.debug;
        native.decoding_method = texts.pointer(config.decoding_method);
        native.enable_endpoint = i32::from(config.enable_endpoint);

        // SAFETY: `native` and the texts it points at live past this call, and the library copies
        // what it keeps.
        let handle = unsafe { (functions.create_online_recognizer)(&raw const native) };
        if handle.is_null() {
            return Err(RecognizerError::refused("online", config));
        }
        Ok(Box::new(Arc::new(SherpaOnlineRecognizer {
            functions,
            handle,
        })))
    }

    fn offline_recognizer(
        &self,
        config: &OfflineConfig,
    ) -> Result<Box<dyn OfflineRecognizer>, RecognizerError> {
        let functions = self.functions()?;
        let mut texts = Texts::default();
        let mut native = ffi::OfflineRecognizerConfig::zeroed();
        native.feat_config = features(&config.feat_config);
        let model = &mut native.model_config;
        match &config.model_config.model {
            OfflineModel::Transducer(files) => model.transducer = texts.transducer(files),
            OfflineModel::CohereTranscribe {
                encoder,
                decoder,
                use_punct,
                use_itn,
            } => {
                model.cohere_transcribe.encoder = texts.pointer(encoder);
                model.cohere_transcribe.decoder = texts.pointer(decoder);
                model.cohere_transcribe.use_punct = *use_punct;
                model.cohere_transcribe.use_itn = *use_itn;
            }
            OfflineModel::Moonshine {
                preprocessor,
                encoder,
                uncached_decoder,
                cached_decoder,
            } => {
                model.moonshine.preprocessor = texts.pointer(preprocessor);
                model.moonshine.encoder = texts.pointer(encoder);
                model.moonshine.uncached_decoder = texts.pointer(uncached_decoder);
                model.moonshine.cached_decoder = texts.pointer(cached_decoder);
            }
            OfflineModel::Whisper {
                encoder,
                decoder,
                language,
                task,
            } => {
                model.whisper.encoder = texts.pointer(encoder);
                model.whisper.decoder = texts.pointer(decoder);
                model.whisper.language = texts.pointer(language);
                model.whisper.task = texts.pointer(task);
            }
        }
        model.tokens = texts.pointer(&config.model_config.tokens);
        model.num_threads = config.model_config.num_threads;
        model.provider = texts.pointer(config.model_config.provider);
        model.debug = config.model_config.debug;
        if let Some(model_type) = config.model_config.model_type {
            model.model_type = texts.pointer(model_type);
        }
        if let Some(method) = config.decoding_method {
            native.decoding_method = texts.pointer(method);
        }

        // SAFETY: `native` and the texts it points at live past this call, and the library copies
        // what it keeps.
        let handle = unsafe { (functions.create_offline_recognizer)(&raw const native) };
        if handle.is_null() {
            return Err(RecognizerError::refused("offline", config));
        }
        Ok(Box::new(SherpaOfflineRecognizer { functions, handle }))
    }
}

/// What both kinds of result hold that the engines read.
#[derive(Deserialize)]
struct ResultText {
    text: String,
}

/// Reads a result's text. A null pointer reads as no text.
///
/// # Safety
/// `pointer` is null or a text that ends in a zero byte.
unsafe fn result_text(pointer: *const c_char) -> Result<String, UnreadableResult> {
    if pointer.is_null() {
        return Ok(String::new());
    }
    // SAFETY: the caller promises a text that ends in a zero byte.
    let json = unsafe { CStr::from_ptr(pointer) }.to_string_lossy();
    Ok(serde_json::from_str::<ResultText>(&json)?.text)
}

fn sample_count(samples: &[f32]) -> i32 {
    i32::try_from(samples.len()).unwrap_or(i32::MAX)
}

struct SherpaOnlineRecognizer {
    functions: &'static Functions,
    handle: *const ffi::Opaque,
}

// SAFETY: the library lets any thread use a recognizer, and its models take calls from several.
unsafe impl Send for SherpaOnlineRecognizer {}
// SAFETY: as above.
unsafe impl Sync for SherpaOnlineRecognizer {}

impl OnlineRecognizer for Arc<SherpaOnlineRecognizer> {
    fn stream(&self) -> Box<dyn OnlineStream> {
        // SAFETY: the recognizer is alive, and the stream keeps it so.
        let handle = unsafe { (self.functions.create_online_stream)(self.handle) };
        Box::new(SherpaOnlineStream {
            recognizer: Arc::clone(self),
            handle,
        })
    }
}

impl Drop for SherpaOnlineRecognizer {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the handle, and every stream has gone.
        unsafe { (self.functions.destroy_online_recognizer)(self.handle) };
    }
}

struct SherpaOnlineStream {
    recognizer: Arc<SherpaOnlineRecognizer>,
    handle: *const ffi::Opaque,
}

// SAFETY: one owner uses the stream at a time, and the library does not tie it to a thread.
unsafe impl Send for SherpaOnlineStream {}

impl OnlineStream for SherpaOnlineStream {
    fn set_option(&self, key: &str, value: &str) {
        let (key, value) = (c_text(key), c_text(value));
        // SAFETY: the stream is alive, and the library copies both texts.
        unsafe {
            (self.recognizer.functions.online_set_option)(self.handle, key.as_ptr(), value.as_ptr())
        };
    }

    fn accept_waveform(&self, samples: &[f32]) {
        let (pointer, count) = (samples.as_ptr(), sample_count(samples));
        // SAFETY: `pointer` holds `count` samples, and the library copies them.
        unsafe {
            (self.recognizer.functions.online_accept_waveform)(
                self.handle,
                SAMPLE_RATE,
                pointer,
                count,
            )
        };
    }

    fn input_finished(&self) {
        // SAFETY: the stream is alive.
        unsafe { (self.recognizer.functions.online_input_finished)(self.handle) };
    }

    fn decode_ready(&self) {
        let functions = self.recognizer.functions;
        // SAFETY: the stream belongs to this recognizer, and both are alive.
        while unsafe { (functions.online_is_ready)(self.recognizer.handle, self.handle) } != 0 {
            // SAFETY: as above, and the library just said the stream has audio to decode.
            unsafe { (functions.online_decode)(self.recognizer.handle, self.handle) };
        }
    }

    fn text(&self) -> Result<String, UnreadableResult> {
        let functions = self.recognizer.functions;
        // SAFETY: the stream belongs to this recognizer, and both are alive.
        let json = unsafe { (functions.online_result)(self.recognizer.handle, self.handle) };
        // SAFETY: the library returns null or a text that ends in a zero byte.
        let text = unsafe { result_text(json) };
        if !json.is_null() {
            // SAFETY: the library made this text, and nothing reads it after this.
            unsafe { (functions.destroy_online_result)(json) };
        }
        text
    }
}

impl Drop for SherpaOnlineStream {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the handle.
        unsafe { (self.recognizer.functions.destroy_online_stream)(self.handle) };
    }
}

struct SherpaOfflineRecognizer {
    functions: &'static Functions,
    handle: *const ffi::Opaque,
}

// SAFETY: the library lets any thread use a recognizer, and its models take calls from several.
unsafe impl Send for SherpaOfflineRecognizer {}
// SAFETY: as above.
unsafe impl Sync for SherpaOfflineRecognizer {}

impl OfflineRecognizer for SherpaOfflineRecognizer {
    fn decode(
        &self,
        options: &[(&str, &str)],
        samples: &[f32],
    ) -> Result<String, UnreadableResult> {
        let functions = self.functions;
        // SAFETY: the recognizer is alive.
        let stream = unsafe { (functions.create_offline_stream)(self.handle) };
        for (key, value) in options {
            let (key, value) = (c_text(key), c_text(value));
            // SAFETY: the stream is alive, and the library copies both texts.
            unsafe { (functions.offline_set_option)(stream, key.as_ptr(), value.as_ptr()) };
        }
        // SAFETY: the pointer holds that many samples, and the library copies them.
        unsafe {
            (functions.offline_accept_waveform)(
                stream,
                SAMPLE_RATE,
                samples.as_ptr(),
                sample_count(samples),
            )
        };
        // SAFETY: the stream belongs to this recognizer, and both are alive.
        unsafe { (functions.offline_decode)(self.handle, stream) };
        // SAFETY: the stream is alive.
        let json = unsafe { (functions.offline_result)(stream) };
        // SAFETY: the library returns null or a text that ends in a zero byte.
        let text = unsafe { result_text(json) };
        if !json.is_null() {
            // SAFETY: the library made this text, and nothing reads it after this.
            unsafe { (functions.destroy_offline_result)(json) };
        }
        // SAFETY: this is the only owner of the stream.
        unsafe { (functions.destroy_offline_stream)(stream) };
        text
    }
}

impl Drop for SherpaOfflineRecognizer {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of the handle, and a decode borrows `self`.
        unsafe { (self.functions.destroy_offline_recognizer)(self.handle) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_without_the_library_is_an_error() {
        let folder = tempfile::tempdir().unwrap();
        let opened = SherpaOnnx::new(folder.path()).functions().map(drop);
        assert!(
            matches!(opened, Err(SpeechLibraryError::Open(_))),
            "{opened:?}"
        );
    }

    /// Each system has the one that is named here, and it has no function of sherpa's.
    #[test]
    fn another_library_is_refused() {
        let other = if cfg!(windows) {
            let system = std::env::var_os("SystemRoot").unwrap();
            Path::new(&system).join("System32").join("version.dll")
        } else if cfg!(target_os = "macos") {
            PathBuf::from("/usr/lib/libSystem.B.dylib")
        } else {
            PathBuf::from("libc.so.6")
        };
        // The same as for a file that is not there, so this shows that it is.
        assert!(crate::library_file::open_with_neighbors(&other).is_ok());
        let opened = ffi::open(&other).map(drop);
        assert!(
            matches!(opened, Err(SpeechLibraryError::Open(_))),
            "{opened:?}"
        );
    }

    #[test]
    fn a_result_that_is_not_json_is_an_error_and_not_an_empty_text() {
        let read = |json: &CStr| {
            // SAFETY: a `CStr` ends in a zero byte, and it lives past this call.
            unsafe { result_text(json.as_ptr()) }.ok()
        };
        assert_eq!(
            read(c"{\"text\":\" hi\",\"tokens\":[]}").as_deref(),
            Some(" hi")
        );
        assert_eq!(read(c"{\"text\":\"cut"), None);
        assert_eq!(read(c""), None);
    }
}
