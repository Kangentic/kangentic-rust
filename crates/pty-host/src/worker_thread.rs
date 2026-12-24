//! A thread of the host that waits for messages, as the original's `worker_threads` do.

use std::io;
use std::sync::Arc;
use std::thread;

use kangentic_diagnostics::event_loop_lag::{LagMonitor, SpanRelay};
use kangentic_shared_domain::js;
use tokio::runtime::{Builder, Runtime};
use tokio::task::LocalSet;

/// Lets go of the runtime without a wait. A read of the output of a program that still runs would hold it.
struct Ending(Option<Runtime>);

impl Drop for Ending {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Runs what `start` gives on a thread of its own, on a tokio `LocalSet`. `worker` is its name in the log, such
/// as `spawn worker`.
///
/// # Errors
/// When the system has no thread to give.
pub(crate) fn start_thread<Work: Future>(
    worker: &'static str,
    start: impl FnOnce() -> Work + Send + 'static,
) -> io::Result<()> {
    let run = move || {
        let runtime = match Builder::new_current_thread().enable_all().build() {
            Ok(runtime) => Ending(Some(runtime)),
            Err(error) => {
                tracing::warn!("[pty-host] the {worker} failed: {error}");
                return;
            }
        };
        let tasks = LocalSet::new();
        if let Some(runtime) = &runtime.0 {
            tasks.block_on(runtime, async { start().await });
        }
    };
    let name = format!("pty-host-{}", worker.replace(' ', "-"));
    thread::Builder::new().name(name).spawn(run).map(drop)
}

/// Adds the worker's name to each slow span it tells of, and drops the part of a millisecond.
pub(crate) fn named_spans(worker: &'static str, relay: SpanRelay) -> SpanRelay {
    Arc::new(move |label, ms| relay(&format!("{worker}:{label}"), js::round(ms)))
}

/// `relayWorkerSpan(relay)`: also counts the span in the host's own report, as one of another thread.
#[must_use]
pub fn relay_worker_span(monitor: Arc<LagMonitor>, relay: SpanRelay) -> SpanRelay {
    Arc::new(move |label, ms| {
        monitor.record_relayed_sync_span(label, ms);
        relay(label, ms);
    })
}
