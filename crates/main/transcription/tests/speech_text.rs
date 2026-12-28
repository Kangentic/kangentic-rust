//! The same clip and the same model give the same text as the app, partial texts included.
//!
//! `fixtures/record-speech.mjs` ran the original engines and wrote `fixtures/speech-text.json`. The
//! models are too large to commit, so a model that is not on this computer is skipped, and said so.
//! They are read from the folder `scripts/smoke-dictation.mjs` keeps them in. The library is the
//! app's own, from `node_modules`.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use kangentic_shared_types::DictationModelEngineKind;
use kangentic_transcription::engines::{
    ChunkedOfflineEngine, EngineError, OfflineEngine, OnlineEngine, ResolvedModel, SessionOptions,
    TranscriptionEngine,
};
use kangentic_transcription::speech::{SherpaOnnx, SpeechLibrary};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// How many models are in memory at once. The large ones take over 600 MB each.
const AT_ONCE: usize = 3;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Recording {
    library: String,
    frame_samples: usize,
    runs: Vec<Run>,
    refusals: Vec<Refusal>,
}

#[derive(Deserialize)]
struct Model {
    engine: String,
    folder: String,
    kind: DictationModelEngineKind,
    language: String,
    files: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Run {
    #[serde(flatten)]
    model: Model,
    sizes: BTreeMap<String, u64>,
    clips: Vec<Clip>,
}

#[derive(Deserialize)]
struct Clip {
    clip: String,
    sha256: String,
    partials: Vec<String>,
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Refusal {
    #[serde(flatten)]
    model: Model,
    kept_bytes: usize,
    message: String,
}

/// Cargo hides what a passing test prints with `eprintln!`, so this writes past it.
fn say(line: &str) {
    let _ = writeln!(std::io::stderr(), "{line}");
}

fn recording() -> Recording {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/speech-text.json");
    serde_json::from_str(&std::fs::read_to_string(file).unwrap()).unwrap()
}

fn cache() -> PathBuf {
    std::env::var_os("KANGENTIC_SPEECH_CACHE").map_or_else(
        || std::env::temp_dir().join("kangentic-dictation-smoke"),
        PathBuf::from,
    )
}

/// The app's own library, or `None` where `npm install` did not run.
fn library() -> Option<Arc<dyn SpeechLibrary>> {
    let system = match std::env::consts::OS {
        "windows" => "win",
        "macos" => "darwin",
        other => other,
    };
    let arch = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x64"
    };
    let folder = std::path::absolute(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../node_modules")
            .join(format!("sherpa-onnx-{system}-{arch}")),
    )
    .unwrap();
    if !SherpaOnnx::is_in(&folder) {
        say(&format!(
            "SKIPPED: no speech library in {}",
            folder.display()
        ));
        return None;
    }
    Some(Arc::new(SherpaOnnx::new(folder)))
}

impl Model {
    fn engine(&self, library: &Arc<dyn SpeechLibrary>) -> Box<dyn TranscriptionEngine> {
        let library = Arc::clone(library);
        match self.engine.as_str() {
            "online" => Box::new(OnlineEngine::new(library, &self.language)),
            "offline" => Box::new(OfflineEngine::new(library, &self.language)),
            "chunked" => Box::new(ChunkedOfflineEngine::new(library, &self.language)),
            other => panic!("no engine {other}"),
        }
    }

    fn resolved(&self, folder: &Path) -> Vec<ResolvedModel> {
        let path = |file: &String| folder.join(file).to_str().unwrap().to_owned();
        vec![ResolvedModel {
            id: self.folder.clone(),
            engine_id: self.engine.clone(),
            kind: self.kind,
            paths: self
                .files
                .iter()
                .map(|(role, file)| (role.clone(), path(file)))
                .collect(),
        }]
    }

    /// Whether every file of the model is on this computer.
    fn is_here(&self) -> bool {
        let folder = cache().join(&self.folder);
        let here = self.files.values().all(|file| folder.join(file).is_file());
        if !here {
            say(&format!(
                "SKIPPED: {} is not in {}",
                self.folder,
                cache().display()
            ));
        }
        here
    }
}

impl Run {
    /// Whether the model and every clip are on this computer.
    fn is_here(&self) -> bool {
        let mut missing = self
            .clips
            .iter()
            .filter(|clip| !cache().join(&clip.clip).is_file());
        if let Some(clip) = missing.next() {
            say(&format!(
                "SKIPPED: {} is not in {}",
                clip.clip,
                cache().display()
            ));
            return false;
        }
        self.model.is_here()
    }
}

/// The samples of a mono 16-bit WAV at 16 kHz, resampled as `record-speech.mjs` does it.
fn read_samples(bytes: &[u8]) -> Vec<i16> {
    let number = |at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
    let (mut offset, mut rate) = (12, 0);
    loop {
        let (name, size) = (&bytes[offset..offset + 4], number(offset + 4));
        if name == b"fmt " {
            rate = number(offset + 12);
        }
        if name == b"data" {
            let samples: Vec<i16> = bytes[offset + 8..offset + 8 + size]
                .chunks_exact(2)
                .map(|pair| i16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            return if rate == 16_000 {
                samples
            } else {
                resample(&samples, rate)
            };
        }
        offset += 8 + size + size % 2;
    }
}

#[expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    reason = "a clip is short"
)]
fn resample(samples: &[i16], rate: usize) -> Vec<i16> {
    (0..(samples.len() - 1) * 16_000 / rate)
        .map(|index| {
            let before = index * rate / 16_000;
            let part = (index * rate) as f64 / 16_000.0 - before as f64;
            let (left, right) = (f64::from(samples[before]), f64::from(samples[before + 1]));
            (left + (right - left) * part) as i16
        })
        .collect()
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

/// Runs one model over its clips, and names each clip whose text is not the original's.
fn differences(run: &Run, frame_samples: usize, library: &Arc<dyn SpeechLibrary>) -> Vec<String> {
    let folder = cache().join(&run.model.folder);
    for (file, size) in &run.sizes {
        let actual = folder.join(file).metadata().unwrap().len();
        assert_eq!(
            actual, *size,
            "{file} of {} is another model",
            run.model.folder
        );
    }
    let engine = run.model.engine(library);
    let mut different = Vec::new();
    runtime().block_on(async {
        engine.load(run.model.resolved(&folder)).await.unwrap();
        for clip in &run.clips {
            let bytes = std::fs::read(cache().join(&clip.clip)).unwrap();
            let digest: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            assert_eq!(digest, clip.sha256, "{} is another clip", clip.clip);

            let partials = Arc::new(Mutex::new(Vec::new()));
            let heard = Arc::clone(&partials);
            let options = SessionOptions::partials(move |text| heard.lock().unwrap().push(text));
            let session = engine.create_session(options).unwrap();
            for frame in read_samples(&bytes).chunks(frame_samples) {
                session.push(frame);
            }
            let text = session.finalize().await.unwrap();
            let partials = partials.lock().unwrap();
            if text != clip.text || *partials != clip.partials {
                different.push(format!(
                    "{} {} {}\n  app:  {:?} {:?}\n  port: {text:?} {partials:?}",
                    run.model.engine, run.model.folder, clip.clip, clip.text, clip.partials
                ));
            }
        }
        engine.dispose().await;
    });
    different
}

#[test]
fn the_same_clip_gives_the_same_text_as_the_app() {
    let Some(library) = library() else { return };
    let recording = recording();
    assert_eq!(recording.library, "2.0.4");
    let waiting = Mutex::new(recording.runs.iter().filter(|run| run.is_here()));
    let different = Mutex::new(Vec::new());
    let clips = Mutex::new(0);
    std::thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                loop {
                    let Some(run) = waiting.lock().unwrap().next() else {
                        return;
                    };
                    let found = differences(run, recording.frame_samples, &library);
                    different.lock().unwrap().extend(found);
                    *clips.lock().unwrap() += run.clips.len();
                }
            });
        }
    });
    say(&format!("compared {} clips", clips.into_inner().unwrap()));
    let different = different.into_inner().unwrap();
    assert!(different.is_empty(), "{}", different.join("\n"));
}

#[test]
fn a_model_cut_short_is_refused_in_the_apps_words() {
    let Some(library) = library() else { return };
    for refusal in recording().refusals {
        if !refusal.model.is_here() {
            continue;
        }
        let whole = cache().join(&refusal.model.folder);
        let damaged = tempfile::tempdir().unwrap();
        for (role, file) in &refusal.model.files {
            let mut bytes = std::fs::read(whole.join(file)).unwrap();
            if role == "encoder" {
                bytes.truncate(refusal.kept_bytes);
            }
            std::fs::write(damaged.path().join(file), bytes).unwrap();
        }
        let engine = refusal.model.engine(&library);
        let error = runtime()
            .block_on(engine.load(refusal.model.resolved(damaged.path())))
            .unwrap_err();
        let EngineError::ModelLoad { model_id, message } = error else {
            panic!("{error:?}");
        };
        let folder = format!("{}{}", damaged.path().display(), std::path::MAIN_SEPARATOR);
        let folder = serde_json::to_string(&folder).unwrap();
        assert_eq!(model_id, refusal.model.folder);
        assert_eq!(
            message.replace(folder.trim_matches('"'), "FOLDER/"),
            refusal.message
        );
    }
}

#[test]
fn a_missing_library_never_blames_the_model() {
    let folder = tempfile::tempdir().unwrap();
    let engine = OfflineEngine::new(Arc::new(SherpaOnnx::new(folder.path())), "en");
    let model = Model {
        engine: "offline".to_owned(),
        folder: "whisper-tiny".to_owned(),
        kind: DictationModelEngineKind::OfflineWhisper,
        language: "en".to_owned(),
        files: BTreeMap::new(),
    };
    let error = runtime()
        .block_on(engine.load(model.resolved(folder.path())))
        .unwrap_err();
    assert!(matches!(error, EngineError::Library(_)), "{error:?}");
}
