//! The log as a test reads it. The tests of kangentic-artifacts use it too.

use std::fmt::Debug;
use std::sync::{Arc, Mutex};

use tracing_subscriber::layer::{Context, Layer};

/// The lines a test logged.
#[derive(Clone, Default)]
pub struct Lines(Arc<Mutex<Vec<String>>>);

impl Lines {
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
