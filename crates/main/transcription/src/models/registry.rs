//! Every speech model the app offers, and where its files come from.
//!
//! How the lineup was chosen, with the measurements, is in the original's `model-registry.ts`.

use std::fmt;

use kangentic_shared_domain::dictation::preset_models::{
    NEMOTRON_ENGLISH, NEMOTRON_MULTILINGUAL, PARAKEET_V3, WHISPER_BASE_MULTI, WHISPER_SMALL_MULTI,
    ZIPFORMER,
};
use kangentic_shared_domain::dictation::{
    COHERE_TRANSCRIBE_LANGUAGE_CODES, MULTILINGUAL_LANGUAGE_CODES, PARAKEET_V3_LANGUAGE_CODES,
};
use kangentic_shared_types::{DictationAccuracyLabel, DictationModelEngineKind, ModelLicenseId};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer};

/// One file to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    /// Its name on the server, under the model's `base`.
    remote: &'static str,
    /// Its name on disk, under the model's folder.
    pub file: &'static str,
    /// What the engine uses it as. A file the engine never names has none.
    pub role: Option<&'static str>,
}

/// How accurate a model is next to the others. The dropdowns sort on `rank`, highest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ModelAccuracy {
    pub rank: u32,
    pub label: DictationAccuracyLabel,
}

/// One speech model.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDef {
    pub id: &'static str,
    pub engine_kind: DictationModelEngineKind,
    pub display_name: &'static str,
    pub license: ModelLicenseId,
    pub accuracy: ModelAccuracy,
    /// The download in MiB, which the downloader turns back into bytes for its progress bar.
    pub approx_size_mb: u32,
    /// Whether it is fast enough to show text while the user speaks.
    #[serde(skip_serializing_if = "is_false")]
    pub live_capable: bool,
    /// `None` is English only.
    #[serde(skip_serializing_if = "Option::is_none")]
    languages: Option<&'static [&'static str]>,
    /// The model writes capitals with no punctuation, so its text is put in sentence case.
    #[serde(skip_serializing_if = "is_false")]
    pub writes_all_caps: bool,
    #[serde(flatten)]
    pub files: ModelFiles,
}

/// The files of one model. Written as the original's `files` and `roles`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFiles {
    base: &'static str,
    pub list: &'static [ModelFile],
}

impl fmt::Debug for ModelDef {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "ModelDef({})", self.id)
    }
}

impl ModelDef {
    /// The languages it understands, as Whisper codes.
    pub fn languages(&self) -> &'static [&'static str] {
        self.languages.unwrap_or(&["en"])
    }

    /// Whether it reads a whole clip, so it can refine the text after the key comes up.
    pub fn is_offline(&self) -> bool {
        is_offline_kind(self.engine_kind)
    }

    /// Where `file` is downloaded from.
    pub fn url(&self, file: &ModelFile) -> String {
        self.files.url(file)
    }
}

impl ModelFiles {
    fn url(&self, file: &ModelFile) -> String {
        format!("https://huggingface.co/{}/{}", self.base, file.remote)
    }
}

impl Serialize for ModelFiles {
    fn serialize<Target: Serializer>(
        &self,
        serializer: Target,
    ) -> Result<Target::Ok, Target::Error> {
        struct Files<'files>(&'files ModelFiles);
        impl Serialize for Files<'_> {
            fn serialize<Target: Serializer>(
                &self,
                serializer: Target,
            ) -> Result<Target::Ok, Target::Error> {
                #[derive(Serialize)]
                struct File {
                    url: String,
                    file: &'static str,
                }
                let mut list = serializer.serialize_seq(Some(self.0.list.len()))?;
                for file in self.0.list {
                    list.serialize_element(&File {
                        url: self.0.url(file),
                        file: file.file,
                    })?;
                }
                list.end()
            }
        }
        struct Roles<'files>(&'files ModelFiles);
        impl Serialize for Roles<'_> {
            fn serialize<Target: Serializer>(
                &self,
                serializer: Target,
            ) -> Result<Target::Ok, Target::Error> {
                serializer.collect_map(
                    self.0
                        .list
                        .iter()
                        .filter_map(|file| Some((file.role?, file.file))),
                )
            }
        }
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("files", &Files(self))?;
        map.serialize_entry("roles", &Roles(self))?;
        map.end()
    }
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde hands the field over by reference"
)]
fn is_false(value: &bool) -> bool {
    !*value
}

const fn file(remote: &'static str, file: &'static str, role: &'static str) -> ModelFile {
    ModelFile {
        remote,
        file,
        role: Some(role),
    }
}

const TRANSDUCER: &[ModelFile] = &[
    file("encoder.int8.onnx", "encoder.int8.onnx", "encoder"),
    file("decoder.int8.onnx", "decoder.int8.onnx", "decoder"),
    file("joiner.int8.onnx", "joiner.int8.onnx", "joiner"),
    file("tokens.txt", "tokens.txt", "tokens"),
];

const MOONSHINE: &[ModelFile] = &[
    file("preprocess.onnx", "preprocess.onnx", "preprocessor"),
    file("encode.int8.onnx", "encode.int8.onnx", "encoder"),
    file(
        "uncached_decode.int8.onnx",
        "uncached_decode.int8.onnx",
        "uncachedDecoder",
    ),
    file(
        "cached_decode.int8.onnx",
        "cached_decode.int8.onnx",
        "cachedDecoder",
    ),
    file("tokens.txt", "tokens.txt", "tokens"),
];

/// The files of a Whisper build, whose names on the server start with the build's own name.
macro_rules! whisper_files {
    ($build:literal) => {
        &[
            file(
                concat!($build, "-encoder.int8.onnx"),
                "encoder.int8.onnx",
                "encoder",
            ),
            file(
                concat!($build, "-decoder.int8.onnx"),
                "decoder.int8.onnx",
                "decoder",
            ),
            file(concat!($build, "-tokens.txt"), "tokens.txt", "tokens"),
        ]
    };
}

const fn accuracy(rank: u32, label: DictationAccuracyLabel) -> ModelAccuracy {
    ModelAccuracy { rank, label }
}

const fn hosted(base: &'static str, list: &'static [ModelFile]) -> ModelFiles {
    ModelFiles { base, list }
}

/// An English model that only refines. The entries below say what else they are.
const fn model(
    id: &'static str,
    engine_kind: DictationModelEngineKind,
    display_name: &'static str,
    license: ModelLicenseId,
    accuracy: ModelAccuracy,
    approx_size_mb: u32,
    files: ModelFiles,
) -> ModelDef {
    ModelDef {
        id,
        engine_kind,
        display_name,
        license,
        accuracy,
        approx_size_mb,
        live_capable: false,
        languages: None,
        writes_all_caps: false,
        files,
    }
}

impl ModelDef {
    const fn live(mut self) -> Self {
        self.live_capable = true;
        self
    }

    const fn speaks(mut self, languages: &'static [&'static str]) -> Self {
        self.languages = Some(languages);
        self
    }
}

use DictationAccuracyLabel::{
    BasicAccuracy, BestAccuracy, FairAccuracy, GoodAccuracy, HighAccuracy,
};
use DictationModelEngineKind::{
    OfflineCohereTranscribe, OfflineMoonshine, OfflineNemoTransducer, OfflineWhisper,
    OnlineTransducer,
};
use ModelLicenseId::{Apache20, CcBy40, Mit, NvidiaOpenModelLicense, OpenMdw11};

/// Every model. The order breaks ties in the dropdowns, which sort by accuracy.
///
/// The models with a commit in their address are pinned to it: a file already on disk is never
/// downloaded again, so new weights need a new id.
pub const MODELS: &[ModelDef] = &[
    // Its encoder keeps its weights in a second file, under the name the graph refers to.
    model(
        "cohere-transcribe-2b",
        OfflineCohereTranscribe,
        "Cohere Transcribe",
        Apache20,
        accuracy(7, BestAccuracy),
        2754,
        hosted(
"csukuangfj2/sherpa-onnx-cohere-transcribe-14-lang-int8-2026-04-01/resolve/156a470cf08eefe706a0004f3c52d9ee567ca7a0",
&[
            file("encoder.int8.onnx", "encoder.int8.onnx", "encoder"),
            ModelFile {
                remote: "encoder.int8.onnx.data",
                file: "encoder.int8.onnx.data",
                role: None,
            },
            file("decoder.int8.onnx", "decoder.int8.onnx", "decoder"),
            file("tokens.txt", "tokens.txt", "tokens"),
],
),
    )
    .speaks(&COHERE_TRANSCRIBE_LANGUAGE_CODES),
    model(
        PARAKEET_V3,
        OfflineNemoTransducer,
        "Parakeet v3 (multilingual)",
        CcBy40,
        accuracy(6, HighAccuracy),
        639,
        hosted(
"csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v3-int8/resolve/2bda32ec70b097a55adaa07d9a7173915b43cc78",
TRANSDUCER,
),
    )
    .live()
    .speaks(&PARAKEET_V3_LANGUAGE_CODES),
    model(
        NEMOTRON_ENGLISH,
        OnlineTransducer,
        "Nemotron streaming",
        NvidiaOpenModelLicense,
        accuracy(5, HighAccuracy),
        631,
        hosted(
"csukuangfj2/sherpa-onnx-nemotron-speech-streaming-en-0.6b-560ms-int8-2026-04-25/resolve/52056fdc070914a48dcd68b31b44d6a6f5b85902",
TRANSDUCER,
),
    )
    .live(),
    model(
        "parakeet-tdt-0.6b-en",
        OfflineNemoTransducer,
        "Parakeet v2",
        CcBy40,
        accuracy(5, HighAccuracy),
        631,
        hosted(
"csukuangfj/sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8/resolve/main",
TRANSDUCER,
),
    )
    .live(),
    model(
        "parakeet-unified-0.6b-en",
        OfflineNemoTransducer,
        "Parakeet unified",
        NvidiaOpenModelLicense,
        accuracy(5, HighAccuracy),
        632,
        hosted(
"csukuangfj2/sherpa-onnx-nemo-parakeet-unified-en-0.6b-int8-non-streaming/resolve/8c3a10fb13408c7a7054f6898958bf1c64a8d6c7",
TRANSDUCER,
),
    )
    .live(),
    model(
        NEMOTRON_MULTILINGUAL,
        OnlineTransducer,
        "Nemotron 3.5 (multilingual)",
        OpenMdw11,
        accuracy(4, HighAccuracy),
        651,
        hosted(
"csukuangfj2/sherpa-onnx-nemotron-3.5-asr-streaming-0.6b-560ms-int8-2026-06-11/resolve/ab43d895f5985b1bbab8b6eac8607fcdc05343f3",
TRANSDUCER,
),
    )
    .live()
    .speaks(&MULTILINGUAL_LANGUAGE_CODES),
    model(
        "whisper-tiny-en",
        OfflineWhisper,
        "Whisper tiny",
        Mit,
        accuracy(1, BasicAccuracy),
        99,
        hosted(
"csukuangfj/sherpa-onnx-whisper-tiny.en/resolve/main",
whisper_files!("tiny.en"),
),
    )
    .live(),
    model(
        "whisper-base-en",
        OfflineWhisper,
        "Whisper base",
        Mit,
        accuracy(2, FairAccuracy),
        153,
        hosted(
"csukuangfj/sherpa-onnx-whisper-base.en/resolve/main",
whisper_files!("base.en"),
),
    )
    .live(),
    model(
        "whisper-small-en",
        OfflineWhisper,
        "Whisper small",
        Mit,
        accuracy(3, GoodAccuracy),
        358,
        hosted(
"csukuangfj/sherpa-onnx-whisper-small.en/resolve/main",
whisper_files!("small.en"),
),
    ),
    model(
        "whisper-medium-en",
        OfflineWhisper,
        "Whisper medium",
        Mit,
        accuracy(4, HighAccuracy),
        902,
        hosted(
"csukuangfj/sherpa-onnx-whisper-medium.en/resolve/main",
whisper_files!("medium.en"),
),
    ),
    model(
        "moonshine-tiny-en",
        OfflineMoonshine,
        "Moonshine tiny",
        Mit,
        accuracy(1, BasicAccuracy),
        118,
        hosted(
"csukuangfj/sherpa-onnx-moonshine-tiny-en-int8/resolve/main",
MOONSHINE,
),
    )
    .live(),
    model(
        "moonshine-base-en",
        OfflineMoonshine,
        "Moonshine base",
        Mit,
        accuracy(3, GoodAccuracy),
        274,
        hosted(
"csukuangfj/sherpa-onnx-moonshine-base-en-int8/resolve/main",
MOONSHINE,
),
    )
    .live(),
    model(
        "whisper-distil-small-en",
        OfflineWhisper,
        "Distil-Whisper small",
        Mit,
        accuracy(3, GoodAccuracy),
        285,
        hosted(
"csukuangfj/sherpa-onnx-whisper-distil-small.en/resolve/main",
whisper_files!("distil-small.en"),
),
    )
    .live(),
    model(
        "whisper-distil-medium-en",
        OfflineWhisper,
        "Distil-Whisper medium",
        Mit,
        accuracy(4, HighAccuracy),
        547,
        hosted(
"csukuangfj/sherpa-onnx-whisper-distil-medium.en/resolve/main",
whisper_files!("distil-medium.en"),
),
    ),
    model(
        WHISPER_BASE_MULTI,
        OfflineWhisper,
        "Whisper base (multilingual)",
        Mit,
        accuracy(2, FairAccuracy),
        153,
        hosted(
"csukuangfj/sherpa-onnx-whisper-base/resolve/main",
whisper_files!("base"),
),
    )
    .live()
    .speaks(&MULTILINGUAL_LANGUAGE_CODES),
    model(
        WHISPER_SMALL_MULTI,
        OfflineWhisper,
        "Whisper small (multilingual)",
        Mit,
        accuracy(3, GoodAccuracy),
        358,
        hosted(
"csukuangfj/sherpa-onnx-whisper-small/resolve/main",
whisper_files!("small"),
),
    )
    .speaks(&MULTILINGUAL_LANGUAGE_CODES),
    ModelDef {
        writes_all_caps: true,
        ..model(
            ZIPFORMER,
            OnlineTransducer,
            "Streaming Zipformer",
            Apache20,
            accuracy(1, BasicAccuracy),
            70,
            hosted(
"csukuangfj/sherpa-onnx-streaming-zipformer-en-2023-06-26/resolve/main",
&[
                file(
                    "encoder-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
                    "encoder.int8.onnx",
                    "encoder",
                ),
                file(
                    "decoder-epoch-99-avg-1-chunk-16-left-128.onnx",
                    "decoder.onnx",
                    "decoder",
                ),
                file(
                    "joiner-epoch-99-avg-1-chunk-16-left-128.int8.onnx",
                    "joiner.int8.onnx",
                    "joiner",
                ),
                file("tokens.txt", "tokens.txt", "tokens"),
],
),
        )
        .live()
    },
];

/// Whether an offline recognizer decodes this kind.
pub const fn is_offline_kind(kind: DictationModelEngineKind) -> bool {
    match kind {
        OnlineTransducer => false,
        OfflineWhisper | OfflineNemoTransducer | OfflineMoonshine | OfflineCohereTranscribe => true,
    }
}

pub fn get_model(model_id: &str) -> Option<&'static ModelDef> {
    MODELS.iter().find(|model| model.id == model_id)
}

/// The models that can show text while the user speaks.
pub fn live_capable_models() -> impl Iterator<Item = &'static ModelDef> {
    MODELS.iter().filter(|model| model.live_capable)
}

/// The models that can write the final text.
pub fn final_capable_models() -> impl Iterator<Item = &'static ModelDef> {
    MODELS.iter().filter(|model| model.is_offline())
}
