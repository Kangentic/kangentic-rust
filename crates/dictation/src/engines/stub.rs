//! An engine with no model. It ignores the sound and says the same sentence every time, so the way
//! from key to terminal can be tried without one.

use std::sync::Arc;
use std::time::Duration;

use kangentic_shared_types::{DictationEngineId, DictationEngineInfo};
use tokio::sync::watch;

use super::{BoxFuture, EngineError, EngineSession, ResolvedModel, SessionOptions, TranscriptionEngine};
use crate::selection::engine_info;

const PARTIALS: [&str; 5] = [
    "this",
    "this is",
    "this is a",
    "this is a test of",
    "this is a test of dictation",
];
const FINAL: &str = "This is a test of dictation.";
const PARTIAL_INTERVAL: Duration = Duration::from_millis(300);

pub struct StubEngine;

impl TranscriptionEngine for StubEngine {
    fn info(&self) -> DictationEngineInfo {
        engine_info(DictationEngineId::Stub)
    }

    fn load(&self, _models: Vec<ResolvedModel>) -> BoxFuture<Result<(), EngineError>> {
        Box::pin(async { Ok(()) })
    }

    fn create_session(&self, options: SessionOptions) -> Result<Arc<dyn EngineSession>, EngineError> {
        let stop = watch::Sender::new(false);
        let mut stopped = stop.subscribe();
        tokio::spawn(async move {
            for partial in PARTIALS {
                tokio::select! {
                    biased;
                    _ = stopped.wait_for(|stopped| *stopped) => return,
                    () = tokio::time::sleep(PARTIAL_INTERVAL) => (options.on_partial)(partial.to_owned()),
                }
            }
        });
        Ok(Arc::new(StubSession { stop }))
    }

    fn dispose(&self) -> BoxFuture<()> {
        Box::pin(async {})
    }
}

struct StubSession {
    stop: watch::Sender<bool>,
}

impl EngineSession for StubSession {
    fn push(&self, _pcm: &[i16]) {}

    fn finalize(&self) -> BoxFuture<Result<String, EngineError>> {
        self.stop.send_replace(true);
        Box::pin(async { Ok(FINAL.to_owned()) })
    }

    fn cancel(&self) {
        self.stop.send_replace(true);
    }
}
