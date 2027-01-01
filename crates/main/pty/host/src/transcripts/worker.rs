//! `transcript-worker/`: the thread that writes transcripts, so that a locked database holds up no terminal.

use std::io;
use std::sync::Arc;

use kangentic_diagnostics::clock::SystemMeasuringClock;
use kangentic_diagnostics::lag::event_loop_lag::{LagMonitor, SpanRelay};
use tokio::sync::{mpsc, oneshot, watch};

use super::store::{TranscriptStore, TranscriptStoreOptions};
use crate::worker_thread::{named_spans, start_thread};

/// `ToTranscriptWorkerMessage`
#[derive(Debug)]
pub enum ToTranscriptWorker {
    Append {
        project_id: String,
        session_id: String,
        chunk: String,
    },
    Close {
        project_id: String,
        closed: oneshot::Sender<()>,
    },
    Drain {
        drained: oneshot::Sender<()>,
    },
}

/// `TranscriptWorkerHandle`. Dropping it ends the worker.
pub trait TranscriptWorker {
    fn post(&self, message: ToTranscriptWorker);
}

struct ThreadWorker(mpsc::UnboundedSender<ToTranscriptWorker>);

impl TranscriptWorker for ThreadWorker {
    fn post(&self, message: ToTranscriptWorker) {
        // A worker that is gone is told of by the end of its life.
        drop(self.0.send(message));
    }
}

/// `transcript-worker-entry.ts`: a worker on a thread of its own. It reports a failure itself.
///
/// `life` closes when the worker is over and holds no file open, however it ended.
///
/// # Errors
/// When the system has no thread to give.
pub fn start_transcript_worker(
    options: TranscriptStoreOptions,
    on_slow_span: Option<SpanRelay>,
    life: watch::Sender<()>,
) -> io::Result<Box<dyn TranscriptWorker>> {
    let monitor = Arc::new(LagMonitor::new(Arc::new(SystemMeasuringClock::default())));
    monitor
        .relay_slow_sync_spans(on_slow_span.map(|relay| named_spans("transcript-worker", relay)));
    let options = TranscriptStoreOptions { monitor, ..options };
    let (messages, mut waiting) = mpsc::unbounded_channel();
    start_thread("transcript worker", move || async move {
        // Made before the store, so it goes after the store's files.
        let _life = life;
        let store = TranscriptStore::new(options);
        while let Some(message) = waiting.recv().await {
            match message {
                ToTranscriptWorker::Append {
                    project_id,
                    session_id,
                    chunk,
                } => store.append(&project_id, &session_id, chunk),
                ToTranscriptWorker::Close { project_id, closed } => {
                    store.close(&project_id);
                    // Whoever asked may have gone.
                    let _ = closed.send(());
                }
                ToTranscriptWorker::Drain { drained } => store.drain(drained),
            }
        }
    })?;
    Ok(Box::new(ThreadWorker(messages)))
}
