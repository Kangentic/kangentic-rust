//! The log as a test reads it. The tests of kangentic-artifacts use it too.

use std::fmt::Debug;
use std::sync::{Arc, Mutex, Once};

use tracing::subscriber::DefaultGuard;
use tracing_subscriber::layer::{Context, Layer, SubscriberExt as _};

/// The lines a test logged.
#[derive(Clone, Default)]
pub struct Lines(Arc<Mutex<Vec<String>>>);

impl Lines {
    /// Notes what this thread logs until the answer is dropped.
    ///
    /// Every other thread has a listener too, whose lines nobody reads. Without it, a test that reaches a log
    /// line first makes `tracing` remember for all threads that nobody listens.
    pub fn listen(&self) -> DefaultGuard {
        static EVERY_THREAD_LISTENS: Once = Once::new();
        EVERY_THREAD_LISTENS.call_once(|| {
            tracing::subscriber::set_global_default(tracing_subscriber::registry()).unwrap();
        });
        tracing::subscriber::set_default(tracing_subscriber::registry().with(self.clone()))
    }

    pub fn take(&self, holding: &str) -> Vec<String> {
        let lines = std::mem::take(&mut *self.0.lock().unwrap());
        lines
            .into_iter()
            .filter(|line| line.contains(holding))
            .collect()
    }
}

impl<S: tracing::Subscriber> Layer<S> for Lines {
    fn on_event(&self, event: &tracing::Event<'_>, _: Context<'_, S>) {
        let mut visit = |field: &tracing::field::Field, value: &dyn Debug| {
            if field.name() == "message" {
                self.0.lock().unwrap().push(format!("{value:?}"));
            }
        };
        event.record(&mut visit);
    }
}
