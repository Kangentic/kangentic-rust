//! What happened in a story, in order: the calls on the fakes, and the lines the code logs.

use std::fmt;
use std::sync::{Arc, Mutex, Once, PoisonError};

use serde_json::Value;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

#[derive(Clone, Default)]
pub struct StoryLog(Arc<Mutex<Vec<Value>>>);

impl StoryLog {
    pub fn push(&self, entry: impl Into<Value>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(entry.into());
    }

    /// The entries since the last call.
    pub fn take(&self) -> Vec<Value> {
        std::mem::take(&mut *self.0.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// Runs `body`, and notes every line it logs.
    ///
    /// Every other thread of the program has a listener too, whose lines nobody reads. Without it, a test
    /// that reaches a log line first makes `tracing` remember for all threads that nobody listens.
    pub fn with_warnings<T>(&self, body: impl FnOnce() -> T) -> T {
        static EVERY_THREAD_LISTENS: Once = Once::new();
        EVERY_THREAD_LISTENS.call_once(|| tracing::subscriber::set_global_default(Unread).unwrap());
        tracing::subscriber::with_default(self.clone(), body)
    }
}

struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        if field.name() == "message" {
            self.0 = format!("{value:?}");
        }
    }
}

impl Subscriber for StoryLog {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message(String::new());
        event.record(&mut message);
        self.push(message.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Listens to every line and keeps none.
struct Unread;

impl Subscriber for Unread {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, _: &Event<'_>) {}

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
