//! The part of sherpa-onnx's C interface the engines use, version 2.0.4 only.
//!
//! The layouts are those of `c-api.h` at that version. A group of settings that holds one path is
//! written as that pointer, which has the same layout. Every group starts zeroed, which the C side
//! reads as "not set", as the app's Node addon does.

use std::ffi::{CStr, c_char, c_float};
use std::path::Path;

use libloading::Library;

use super::SpeechLibraryError;

/// The version whose layouts these are. Another one is refused.
pub const LIBRARY_VERSION: &str = "2.0.4";

type Text = *const c_char;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FeatureConfig {
    pub sample_rate: i32,
    pub feature_dim: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct TransducerConfig {
    pub encoder: Text,
    pub decoder: Text,
    pub joiner: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HomophoneConfig {
    pub dict_dir: Text,
    pub lexicon: Text,
    pub rule_fsts: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GraphDecoderConfig {
    pub graph: Text,
    pub max_active: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OnlineModelConfig {
    pub transducer: TransducerConfig,
    pub paraformer: [Text; 2],
    pub zipformer2_ctc: Text,
    pub tokens: Text,
    pub num_threads: i32,
    pub provider: Text,
    pub debug: i32,
    pub model_type: Text,
    pub modeling_unit: Text,
    pub bpe_vocab: Text,
    pub tokens_buf: *const u8,
    pub tokens_buf_size: i32,
    pub nemo_ctc: Text,
    pub t_one_ctc: Text,
    pub kaldi: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OnlineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OnlineModelConfig,
    pub decoding_method: Text,
    pub max_active_paths: i32,
    pub enable_endpoint: i32,
    pub rule1_min_trailing_silence: c_float,
    pub rule2_min_trailing_silence: c_float,
    pub rule3_min_utterance_length: c_float,
    pub hotwords_file: Text,
    pub hotwords_score: c_float,
    pub ctc_fst_decoder_config: GraphDecoderConfig,
    pub rule_fsts: Text,
    pub rule_fars: Text,
    pub blank_penalty: c_float,
    pub hotwords_buf: *const u8,
    pub hotwords_buf_size: i32,
    pub hr: HomophoneConfig,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WhisperConfig {
    pub encoder: Text,
    pub decoder: Text,
    pub language: Text,
    pub task: Text,
    pub tail_paddings: i32,
    pub enable_token_timestamps: i32,
    pub enable_segment_timestamps: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SenseVoiceConfig {
    pub model: Text,
    pub language: Text,
    pub use_itn: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MoonshineConfig {
    pub preprocessor: Text,
    pub encoder: Text,
    pub uncached_decoder: Text,
    pub cached_decoder: Text,
    pub merged_decoder: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CanaryConfig {
    pub encoder: Text,
    pub decoder: Text,
    pub src_lang: Text,
    pub tgt_lang: Text,
    pub use_pnc: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FunAsrNanoConfig {
    pub encoder_adaptor: Text,
    pub llm: Text,
    pub embedding: Text,
    pub tokenizer: Text,
    pub system_prompt: Text,
    pub user_prompt: Text,
    pub max_new_tokens: i32,
    pub temperature: c_float,
    pub top_p: c_float,
    pub seed: i32,
    pub language: Text,
    pub itn: i32,
    pub hotwords: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Qwen3AsrConfig {
    pub conv_frontend: Text,
    pub encoder: Text,
    pub decoder: Text,
    pub tokenizer: Text,
    pub max_total_len: i32,
    pub max_new_tokens: i32,
    pub temperature: c_float,
    pub top_p: c_float,
    pub seed: i32,
    pub hotwords: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CohereTranscribeConfig {
    pub encoder: Text,
    pub decoder: Text,
    pub language: Text,
    pub use_punct: i32,
    pub use_itn: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LanguageModelConfig {
    pub model: Text,
    pub scale: c_float,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineModelConfig {
    pub transducer: TransducerConfig,
    pub paraformer: Text,
    pub nemo_ctc: Text,
    pub whisper: WhisperConfig,
    pub tdnn: Text,
    pub tokens: Text,
    pub num_threads: i32,
    pub debug: i32,
    pub provider: Text,
    pub model_type: Text,
    pub modeling_unit: Text,
    pub bpe_vocab: Text,
    pub telespeech_ctc: Text,
    pub sense_voice: SenseVoiceConfig,
    pub moonshine: MoonshineConfig,
    pub fire_red_asr: [Text; 2],
    pub dolphin: Text,
    pub zipformer_ctc: Text,
    pub canary: CanaryConfig,
    pub wenet_ctc: Text,
    pub omnilingual: Text,
    pub medasr: Text,
    pub funasr_nano: FunAsrNanoConfig,
    pub fire_red_asr_ctc: Text,
    pub qwen3_asr: Qwen3AsrConfig,
    pub cohere_transcribe: CohereTranscribeConfig,
    pub w2v_bert_ctc: Text,
    pub kaldi: Text,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct OfflineRecognizerConfig {
    pub feat_config: FeatureConfig,
    pub model_config: OfflineModelConfig,
    pub lm_config: LanguageModelConfig,
    pub decoding_method: Text,
    pub max_active_paths: i32,
    pub hotwords_file: Text,
    pub hotwords_score: c_float,
    pub rule_fsts: Text,
    pub rule_fars: Text,
    pub blank_penalty: c_float,
    pub hr: HomophoneConfig,
    pub ctc_fst_decoder_config: GraphDecoderConfig,
}

impl OnlineRecognizerConfig {
    pub fn zeroed() -> Self {
        // SAFETY: every field is a number or a raw pointer, and all of them allow a zero pattern.
        unsafe { std::mem::zeroed() }
    }
}

impl OfflineRecognizerConfig {
    pub fn zeroed() -> Self {
        // SAFETY: every field is a number or a raw pointer, and all of them allow a zero pattern.
        unsafe { std::mem::zeroed() }
    }
}

/// Something the library made and only it can read.
#[repr(C)]
pub struct Opaque {
    _private: [u8; 0],
}

type Handle = *const Opaque;

/// The library's functions, by what they do.
pub struct Functions {
    pub create_online_recognizer: unsafe extern "C" fn(*const OnlineRecognizerConfig) -> Handle,
    pub destroy_online_recognizer: unsafe extern "C" fn(Handle),
    pub create_online_stream: unsafe extern "C" fn(Handle) -> Handle,
    pub destroy_online_stream: unsafe extern "C" fn(Handle),
    pub online_accept_waveform: unsafe extern "C" fn(Handle, i32, *const f32, i32),
    pub online_input_finished: unsafe extern "C" fn(Handle),
    pub online_set_option: unsafe extern "C" fn(Handle, Text, Text),
    pub online_is_ready: unsafe extern "C" fn(Handle, Handle) -> i32,
    pub online_decode: unsafe extern "C" fn(Handle, Handle),
    pub online_result: unsafe extern "C" fn(Handle, Handle) -> Text,
    pub destroy_online_result: unsafe extern "C" fn(Text),
    pub create_offline_recognizer: unsafe extern "C" fn(*const OfflineRecognizerConfig) -> Handle,
    pub destroy_offline_recognizer: unsafe extern "C" fn(Handle),
    pub create_offline_stream: unsafe extern "C" fn(Handle) -> Handle,
    pub destroy_offline_stream: unsafe extern "C" fn(Handle),
    pub offline_accept_waveform: unsafe extern "C" fn(Handle, i32, *const f32, i32),
    pub offline_set_option: unsafe extern "C" fn(Handle, Text, Text),
    pub offline_decode: unsafe extern "C" fn(Handle, Handle),
    pub offline_result: unsafe extern "C" fn(Handle) -> Text,
    pub destroy_offline_result: unsafe extern "C" fn(Text),
}

/// Opens the library at `file`, an absolute path, and finds its functions.
///
/// It stays open until the process ends: a decode can still be running when the last user lets go,
/// and unloading code under a running thread crashes.
pub fn open(file: &Path) -> Result<&'static Functions, SpeechLibraryError> {
    let library: &'static Library = Box::leak(Box::new(open_library(file)?));
    let version = library_version(library)?;
    if version != LIBRARY_VERSION {
        return Err(SpeechLibraryError::WrongVersion { found: version });
    }

    macro_rules! function {
        ($name:literal) => {
            // SAFETY: the version check above makes this the library whose header declares the
            // function with the type of the field it is stored in.
            unsafe { library.get($name) }
                .map(|symbol| *symbol)
                .map_err(SpeechLibraryError::Open)?
        };
    }

    Ok(Box::leak(Box::new(Functions {
        create_online_recognizer: function!(b"SherpaOnnxCreateOnlineRecognizer\0"),
        destroy_online_recognizer: function!(b"SherpaOnnxDestroyOnlineRecognizer\0"),
        create_online_stream: function!(b"SherpaOnnxCreateOnlineStream\0"),
        destroy_online_stream: function!(b"SherpaOnnxDestroyOnlineStream\0"),
        online_accept_waveform: function!(b"SherpaOnnxOnlineStreamAcceptWaveform\0"),
        online_input_finished: function!(b"SherpaOnnxOnlineStreamInputFinished\0"),
        online_set_option: function!(b"SherpaOnnxOnlineStreamSetOption\0"),
        online_is_ready: function!(b"SherpaOnnxIsOnlineStreamReady\0"),
        online_decode: function!(b"SherpaOnnxDecodeOnlineStream\0"),
        online_result: function!(b"SherpaOnnxGetOnlineStreamResultAsJson\0"),
        destroy_online_result: function!(b"SherpaOnnxDestroyOnlineStreamResultJson\0"),
        create_offline_recognizer: function!(b"SherpaOnnxCreateOfflineRecognizer\0"),
        destroy_offline_recognizer: function!(b"SherpaOnnxDestroyOfflineRecognizer\0"),
        create_offline_stream: function!(b"SherpaOnnxCreateOfflineStream\0"),
        destroy_offline_stream: function!(b"SherpaOnnxDestroyOfflineStream\0"),
        offline_accept_waveform: function!(b"SherpaOnnxAcceptWaveformOffline\0"),
        offline_set_option: function!(b"SherpaOnnxOfflineStreamSetOption\0"),
        offline_decode: function!(b"SherpaOnnxDecodeOfflineStream\0"),
        offline_result: function!(b"SherpaOnnxGetOfflineStreamResultAsJson\0"),
        destroy_offline_result: function!(b"SherpaOnnxDestroyOfflineStreamResultJson\0"),
    })))
}

/// Windows has an older onnxruntime of its own in System32 and looks there before `PATH`. This flag
/// makes it look beside `file` first, where the one sherpa was built with is.
#[cfg(windows)]
fn open_library(file: &Path) -> Result<Library, SpeechLibraryError> {
    use libloading::os::windows::{LOAD_WITH_ALTERED_SEARCH_PATH, Library as WindowsLibrary};
    // SAFETY: sherpa-onnx and onnxruntime only set up their own state when they are loaded.
    unsafe { WindowsLibrary::load_with_flags(file, LOAD_WITH_ALTERED_SEARCH_PATH) }
        .map(Library::from)
        .map_err(SpeechLibraryError::Open)
}

#[cfg(not(windows))]
fn open_library(file: &Path) -> Result<Library, SpeechLibraryError> {
    // SAFETY: sherpa-onnx and onnxruntime only set up their own state when they are loaded.
    unsafe { Library::new(file) }.map_err(SpeechLibraryError::Open)
}

fn library_version(library: &Library) -> Result<String, SpeechLibraryError> {
    // SAFETY: every version of the library declares this function with this type.
    let version =
        unsafe { library.get::<unsafe extern "C" fn() -> Text>(b"SherpaOnnxGetVersionStr\0") }
            .map_err(SpeechLibraryError::Open)?;
    // SAFETY: it takes nothing, and returns a constant text that ends in a zero byte.
    let text = unsafe { CStr::from_ptr(version()) };
    Ok(text.to_string_lossy().into_owned())
}

/// The sizes `c-api.h` 2.0.4 gives on a 64-bit computer. Every field was compared with the ones
/// `sherpa-onnx-sys` 2.0.4 declares, and all of them sit in the same place.
#[cfg(target_pointer_width = "64")]
const _: () = {
    assert!(size_of::<OnlineModelConfig>() == 144);
    assert!(size_of::<OnlineRecognizerConfig>() == 280);
    assert!(size_of::<OfflineModelConfig>() == 520);
    assert!(size_of::<OfflineRecognizerConfig>() == 640);
};
