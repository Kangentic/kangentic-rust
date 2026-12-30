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

    /// sherpa-onnx's functions, written here: each notes what it was given.
    mod fake {
        use std::cell::{Cell, RefCell};
        use std::ffi::{CStr, CString, c_char};

        use super::super::SherpaOnnx;
        use super::super::ffi::{
            Functions, OfflineRecognizerConfig, OnlineRecognizerConfig, Opaque,
        };

        thread_local! {
            static CALLS: RefCell<Vec<String>> = RefCell::default();
            static RESULT: RefCell<Option<CString>> = RefCell::default();
            static REFUSES: Cell<bool> = Cell::default();
            static READY: Cell<u32> = Cell::default();
        }

        pub fn calls() -> Vec<String> {
            CALLS.with(|calls| calls.take())
        }

        pub fn answers(json: Option<&str>) {
            let json = json.map(|json| CString::new(json).unwrap());
            RESULT.with(|result| *result.borrow_mut() = json);
        }

        pub fn refuses() {
            REFUSES.set(true);
        }

        pub fn has_ready(count: u32) {
            READY.set(count);
        }

        fn note(call: impl Into<String>) {
            CALLS.with(|calls| calls.borrow_mut().push(call.into()));
        }

        /// What a setting that was left unset reads as is `-`.
        fn text(pointer: *const c_char) -> String {
            if pointer.is_null() {
                return "-".to_owned();
            }
            // SAFETY: every text the code under test passes ends in a zero byte and is alive.
            unsafe { CStr::from_ptr(pointer) }
                .to_string_lossy()
                .into_owned()
        }

        fn handle() -> *const Opaque {
            if REFUSES.get() {
                std::ptr::null()
            } else {
                std::ptr::dangling()
            }
        }

        fn result() -> *const c_char {
            RESULT.with(|result| {
                let result = result.borrow();
                result
                    .as_ref()
                    .map_or(std::ptr::null(), |json| json.as_ptr())
            })
        }

        unsafe extern "C" fn create_online(config: *const OnlineRecognizerConfig) -> *const Opaque {
            // SAFETY: the caller passes a config that lives past this call.
            let config = unsafe { &*config };
            let model = &config.model_config;
            note(format!(
                "online {} {} {} {} {} {} {} {} {} {} {}",
                config.feat_config.sample_rate,
                config.feat_config.feature_dim,
                text(model.transducer.encoder),
                text(model.transducer.decoder),
                text(model.transducer.joiner),
                text(model.tokens),
                model.num_threads,
                text(model.provider),
                model.debug,
                text(config.decoding_method),
                config.enable_endpoint,
            ));
            handle()
        }

        unsafe extern "C" fn create_offline(
            config: *const OfflineRecognizerConfig,
        ) -> *const Opaque {
            // SAFETY: the caller passes a config that lives past this call.
            let config = unsafe { &*config };
            let model = &config.model_config;
            let transducer = &model.transducer;
            let whisper = &model.whisper;
            let moonshine = &model.moonshine;
            let cohere = &model.cohere_transcribe;
            note(format!(
                "transducer {} {} {}; whisper {} {} {} {}; moonshine {} {} {} {}; cohere {} {} {} {}",
                text(transducer.encoder),
                text(transducer.decoder),
                text(transducer.joiner),
                text(whisper.encoder),
                text(whisper.decoder),
                text(whisper.language),
                text(whisper.task),
                text(moonshine.preprocessor),
                text(moonshine.encoder),
                text(moonshine.uncached_decoder),
                text(moonshine.cached_decoder),
                text(cohere.encoder),
                text(cohere.decoder),
                cohere.use_punct,
                cohere.use_itn,
            ));
            note(format!(
                "{} {} {} {} {} {} {} {}",
                config.feat_config.sample_rate,
                config.feat_config.feature_dim,
                text(model.tokens),
                model.num_threads,
                text(model.provider),
                model.debug,
                text(model.model_type),
                text(config.decoding_method),
            ));
            handle()
        }

        extern "C" fn destroy_online(_: *const Opaque) {
            note("destroy online recognizer");
        }

        extern "C" fn destroy_offline(_: *const Opaque) {
            note("destroy offline recognizer");
        }

        extern "C" fn create_online_stream(_: *const Opaque) -> *const Opaque {
            note("online stream");
            std::ptr::dangling()
        }

        extern "C" fn destroy_online_stream(_: *const Opaque) {
            note("destroy online stream");
        }

        extern "C" fn create_offline_stream(_: *const Opaque) -> *const Opaque {
            note("offline stream");
            std::ptr::dangling()
        }

        extern "C" fn destroy_offline_stream(_: *const Opaque) {
            note("destroy offline stream");
        }

        extern "C" fn accept(_: *const Opaque, rate: i32, _: *const f32, count: i32) {
            note(format!("samples {rate} {count}"));
        }

        extern "C" fn input_finished(_: *const Opaque) {
            note("input finished");
        }

        extern "C" fn set_option(_: *const Opaque, key: *const c_char, value: *const c_char) {
            note(format!("option {}={}", text(key), text(value)));
        }

        extern "C" fn is_ready(_: *const Opaque, _: *const Opaque) -> i32 {
            i32::from(READY.get() > 0)
        }

        extern "C" fn decode(_: *const Opaque, _: *const Opaque) {
            READY.set(READY.get().saturating_sub(1));
            note("decode");
        }

        extern "C" fn online_result(_: *const Opaque, _: *const Opaque) -> *const c_char {
            result()
        }

        extern "C" fn offline_result(_: *const Opaque) -> *const c_char {
            result()
        }

        extern "C" fn destroy_online_result(_: *const c_char) {
            note("destroy online result");
        }

        extern "C" fn destroy_offline_result(_: *const c_char) {
            note("destroy offline result");
        }

        pub fn library() -> SherpaOnnx {
            let table = Box::leak(Box::new(Functions {
                create_online_recognizer: create_online,
                destroy_online_recognizer: destroy_online,
                create_online_stream,
                destroy_online_stream,
                online_accept_waveform: accept,
                online_input_finished: input_finished,
                online_set_option: set_option,
                online_is_ready: is_ready,
                online_decode: decode,
                online_result,
                destroy_online_result,
                create_offline_recognizer: create_offline,
                destroy_offline_recognizer: destroy_offline,
                create_offline_stream,
                destroy_offline_stream,
                offline_accept_waveform: accept,
                offline_set_option: set_option,
                offline_decode: decode,
                offline_result,
                destroy_offline_result,
            }));
            let library = SherpaOnnx::new("never opened");
            assert!(library.functions.set(table).is_ok());
            library
        }
    }

    fn transducer() -> TransducerFiles {
        TransducerFiles {
            encoder: "e".to_owned(),
            decoder: "d".to_owned(),
            joiner: "j".to_owned(),
        }
    }

    fn online_config() -> OnlineConfig {
        OnlineConfig {
            feat_config: crate::speech::FEATURES,
            model_config: crate::speech::OnlineModelConfig {
                transducer: transducer(),
                // C stops at the zero byte.
                tokens: "t\u{f6}kens\0rest".to_owned(),
                num_threads: 2,
                provider: "cpu",
                debug: 0,
            },
            decoding_method: "greedy_search",
            enable_endpoint: true,
        }
    }

    fn offline_config(model: OfflineModel) -> OfflineConfig {
        OfflineConfig {
            feat_config: crate::speech::FEATURES,
            model_config: crate::speech::OfflineModelConfig {
                model,
                tokens: "t".to_owned(),
                num_threads: 4,
                provider: "cpu",
                debug: 0,
                model_type: None,
            },
            decoding_method: None,
        }
    }

    #[test]
    fn a_streaming_model_is_given_its_settings_and_its_sound() {
        let library = fake::library();
        let recognizer = library.online_recognizer(&online_config()).ok().unwrap();
        assert_eq!(
            fake::calls(),
            ["online 16000 80 e d j t\u{f6}kens 2 cpu 0 greedy_search 1"]
        );

        let stream = recognizer.stream();
        stream.set_option("language", "de");
        stream.accept_waveform(&[0.0; 3]);
        stream.input_finished();
        fake::has_ready(2);
        stream.decode_ready();
        fake::answers(Some(r#"{"text":" hallo"}"#));
        assert_eq!(stream.text().unwrap(), " hallo");
        assert_eq!(
            fake::calls(),
            [
                "online stream",
                "option language=de",
                "samples 16000 3",
                "input finished",
                "decode",
                "decode",
                "destroy online result",
            ]
        );

        // No result yet is no text, and there is nothing to free.
        fake::answers(None);
        assert_eq!(stream.text().unwrap(), "");
        assert!(fake::calls().is_empty());

        // The stream keeps its model: the model goes after it.
        drop(recognizer);
        assert!(fake::calls().is_empty());
        drop(stream);
        assert_eq!(
            fake::calls(),
            ["destroy online stream", "destroy online recognizer"]
        );
    }

    #[test]
    fn each_offline_model_fills_its_own_group_of_settings() {
        let library = fake::library();
        let unset = "- - - -";
        let cases = [
            (
                OfflineModel::Transducer(transducer()),
                format!("transducer e d j; whisper {unset}; moonshine {unset}; cohere - - 0 0"),
            ),
            (
                OfflineModel::CohereTranscribe {
                    encoder: "e".to_owned(),
                    decoder: "d".to_owned(),
                    use_punct: 1,
                    use_itn: 1,
                },
                format!("transducer - - -; whisper {unset}; moonshine {unset}; cohere e d 1 1"),
            ),
            (
                OfflineModel::Moonshine {
                    preprocessor: "p".to_owned(),
                    encoder: "e".to_owned(),
                    uncached_decoder: "u".to_owned(),
                    cached_decoder: "c".to_owned(),
                },
                format!("transducer - - -; whisper {unset}; moonshine p e u c; cohere - - 0 0"),
            ),
            (
                OfflineModel::Whisper {
                    encoder: "e".to_owned(),
                    decoder: "d".to_owned(),
                    language: "de".to_owned(),
                    task: "transcribe",
                },
                format!(
                    "transducer - - -; whisper e d de transcribe; moonshine {unset}; cohere - - 0 0"
                ),
            ),
        ];
        for (model, expected) in cases {
            drop(
                library
                    .offline_recognizer(&offline_config(model))
                    .ok()
                    .unwrap(),
            );
            assert_eq!(
                fake::calls(),
                [
                    expected.as_str(),
                    "16000 80 t 4 cpu 0 - -",
                    "destroy offline recognizer",
                ]
            );
        }

        let mut nemo = offline_config(OfflineModel::Transducer(transducer()));
        nemo.model_config.model_type = Some("nemo_transducer");
        nemo.decoding_method = Some("greedy_search");
        drop(library.offline_recognizer(&nemo).ok().unwrap());
        assert_eq!(
            fake::calls()[1],
            "16000 80 t 4 cpu 0 nemo_transducer greedy_search"
        );
    }

    #[test]
    fn an_offline_decode_frees_its_stream_and_its_result() {
        let library = fake::library();
        let config = offline_config(OfflineModel::Transducer(transducer()));
        let recognizer = library.offline_recognizer(&config).ok().unwrap();
        fake::calls();

        fake::answers(Some(r#"{"text":"ja"}"#));
        let text = recognizer.decode(&[("language", "de")], &[0.0; 5]);
        assert_eq!(text.unwrap(), "ja");
        assert_eq!(
            fake::calls(),
            [
                "offline stream",
                "option language=de",
                "samples 16000 5",
                "decode",
                "destroy offline result",
                "destroy offline stream",
            ]
        );

        fake::answers(None);
        assert_eq!(recognizer.decode(&[], &[]).unwrap(), "");
        assert_eq!(
            fake::calls(),
            [
                "offline stream",
                "samples 16000 0",
                "decode",
                "destroy offline stream",
            ]
        );
    }

    /// A refusal names the settings the library was given, as the original's addon does.
    #[test]
    fn a_model_the_library_refuses_is_an_error_with_its_settings() {
        let library = fake::library();
        fake::refuses();
        let online = library.online_recognizer(&online_config()).err().unwrap();
        let config = offline_config(OfflineModel::Transducer(transducer()));
        let offline = library.offline_recognizer(&config).err().unwrap();
        for (kind, error) in [("online", online), ("offline", offline)] {
            let RecognizerError::Refused(message) = error else {
                panic!("{error:?}");
            };
            let start = format!("Failed to create {kind} recognizer. Config:\n{{\n");
            assert!(message.starts_with(&start), "{message}");
            assert!(message.contains("\"sampleRate\": 16000"), "{message}");
        }
    }
}
