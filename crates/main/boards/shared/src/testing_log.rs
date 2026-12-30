//! What the tests of the boards read the log with.

use std::sync::{Arc, Mutex};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

/// The lines this thread writes to the log, each with its level and all its fields.
pub(crate) struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

impl Log {
    pub fn listen() -> Self {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Arc::clone(&lines))),
            lines,
        }
    }

    /// A line holds every part of `named`, and no line holds any of `secrets`. Gives how many lines
    /// hold them.
    pub fn assert_says(&self, named: &[&str], secrets: &[&str]) -> usize {
        let lines = self.lines.lock().unwrap();
        let all = lines.join("\n");
        let holds = |line: &&String| named.iter().all(|part| line.contains(part));
        let found = lines.iter().filter(holds).count();
        assert!(found > 0, "{named:?} is not in\n{all}");
        for secret in secrets {
            assert!(!all.contains(secret), "{secret} is in\n{all}");
        }
        found
    }
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.0 = format!("{} {}={value:?}", self.0, field.name());
    }
}

/// Keeps every line.
struct Lines(Arc<Mutex<Vec<String>>>);

impl Subscriber for Lines {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut line = Line(event.metadata().level().to_string());
        event.record(&mut line);
        self.0.lock().unwrap().push(line.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}
