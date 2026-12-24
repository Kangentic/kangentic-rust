//! Live text from an offline model: it decodes all the sound so far, again and again.
//!
//! The wait after each pass is as long as the pass took, and never under [`MIN_DECODE_GAP`], so a
//! long hold keeps the processor busy about half the time at most.

use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use kangentic_shared_types::{DictationEngineId, DictationEngineInfo};
use tokio::sync::watch;
use tokio::time::Instant;

use super::offline::{LoadedOffline, load_offline};
use super::{
    BoxFuture, EngineError, EngineSession, ResolvedModel, RunningDecode, SessionOptions, TranscriptionEngine,
    lock,
};
use crate::pcm::concat_int16_to_float32;
use crate::selection::engine_info;
use crate::speech::{OfflineRecognizer, SpeechLibrary};

const MIN_DECODE_GAP: Duration = Duration::from_millis(350);

pub struct ChunkedOfflineEngine {
    library: Arc<dyn SpeechLibrary>,
    language: String,
    recognizer: LoadedOffline,
    /// The sessions handed out, so that letting go of the engine stops their loops.
    sessions: Mutex<Vec<Weak<ChunkedSession>>>,
}

impl ChunkedOfflineEngine {
    /// `language` is what the user speaks, which a Whisper model takes at load.
    pub fn new(library: Arc<dyn SpeechLibrary>, language: impl Into<String>) -> Self {
        Self {
            library,
            language: language.into(),
            recognizer: Arc::default(),
            sessions: Mutex::default(),
        }
    }
}

impl TranscriptionEngine for ChunkedOfflineEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::ChunkedOffline)
    }

    fn load(&self, models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        load_offline(
            Arc::clone(&self.library),
            Arc::clone(&self.recognizer),
            models,
            self.language.clone(),
            EngineError::NoOfflineModel,
        )
    }

    fn create_session(&self, options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        let recognizer = lock(&self.recognizer)
            .clone()
            .ok_or(EngineError::NotLoaded("Chunked-offline live engine"))?;
        let session = Arc::new(ChunkedSession {
            recognizer,
            frames: Mutex::default(),
            decode: RunningDecode::default(),
            stop: watch::Sender::new(false),
        });
        tokio::spawn(run_live_passes(Arc::clone(&session), options));
        let mut sessions = lock(&self.sessions);
        sessions.retain(|session| session.strong_count() > 0);
        sessions.push(Arc::downgrade(&session));
        Ok(Arc::new(ChunkedHandle(session)))
    }

    fn dispose(&self) -> BoxFuture<()> {
        for session in lock(&self.sessions).drain(..) {
            if let Some(session) = session.upgrade() {
                session.stop();
            }
        }
        *lock(&self.recognizer) = None;
        Box::pin(async {})
    }
}

struct ChunkedSession {
    recognizer: Arc<dyn OfflineRecognizer>,
    frames: Mutex<Vec<Vec<i16>>>,
    decode: RunningDecode,
    stop: watch::Sender<bool>,
}

impl ChunkedSession {
    /// Stops the live passes. It takes the frames' lock, as a pass does to start, so once this
    /// returns no new pass can.
    fn stop(&self) {
        let _frames = lock(&self.frames);
        self.stop.send_replace(true);
    }

    /// Kept from the original: a decode here does not set the clip's `language` option, though the
    /// offline engine's does. Only a live Cohere model would notice, and none is offered.
    fn decode(&self, frames: &[Vec<i16>]) -> BoxFuture<Result<String, EngineError>> {
        self.decode.start(
            Arc::clone(&self.recognizer),
            None,
            concat_int16_to_float32(frames),
        )
    }

    /// Starts a live pass over all the sound so far, or `None` once the session has stopped.
    fn start_pass(&self) -> Option<BoxFuture<Result<String, EngineError>>> {
        let frames = lock(&self.frames);
        (!*self.stop.borrow()).then(|| self.decode(&frames))
    }
}

async fn run_live_passes(session: Arc<ChunkedSession>, options: SessionOptions) {
    let mut stopped = session.stop.subscribe();
    let mut gap = MIN_DECODE_GAP;
    loop {
        tokio::select! {
            biased;
            _ = stopped.wait_for(|stopped| *stopped) => return,
            () = tokio::time::sleep(gap) => {}
        }
        let started = Instant::now();
        let Some(pass) = session.start_pass() else { return };
        // A failed pass shows nothing. The live text is only a preview.
        let text = pass.await.unwrap_or_default();
        if *stopped.borrow() {
            return;
        }
        if !text.is_empty() {
            (options.on_partial)(text);
        }
        gap = started.elapsed().max(MIN_DECODE_GAP);
    }
}

/// The handle a caller holds.
struct ChunkedHandle(Arc<ChunkedSession>);

impl EngineSession for ChunkedHandle {
    fn push(&self, pcm: &[i16]) {
        lock(&self.0.frames).push(pcm.to_vec());
    }

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        self.0.stop();
        let session = Arc::clone(&self.0);
        Box::pin(async move {
            // A recognizer decodes one clip at a time, so the last decode waits for the pass before.
            session.decode.wait().await;
            let last = {
                let frames = std::mem::take(&mut *lock(&session.frames));
                session.decode(&frames)
            };
            last.await
        })
    }

    fn cancel(&self) {
        self.0.stop();
        lock(&self.0.frames).clear();
    }

    fn drain(&self) -> BoxFuture<()> {
        self.0.decode.wait()
    }
}
