//! The log lines of the crate that the recorder notes too.

use std::fmt::{Debug, Write};
use std::sync::Arc;

use serde_json::json;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Level, Metadata, Subscriber};

use crate::testing::Log;

pub(super) struct LogLines {
    pub(super) log: Arc<Log>,
    /// How a line begins that is noted, after `[mobile-bridge] `.
    pub(super) starts: &'static [&'static str],
}

#[derive(Default)]
struct Message(String);

impl Visit for Message {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        if field.name() == "message" {
            write!(self.0, "{value:?}").unwrap();
        }
    }
}

impl Subscriber for LogLines {
    fn enabled(&self, line: &Metadata<'_>) -> bool {
        // The recorder leaves errors out: the original prints the whole error.
        *line.level() != Level::ERROR
    }

    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }

    fn record(&self, _: &Id, _: &Record<'_>) {}

    fn record_follows_from(&self, _: &Id, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut message = Message::default();
        event.record(&mut message);
        let text = message
            .0
            .strip_prefix("[mobile-bridge] ")
            .unwrap_or_default();
        if self.starts.iter().any(|start| text.starts_with(start)) {
            self.log.note(json!({ "logs": message.0 }));
        }
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// The lines the crate logs while `run` runs, errors left out.
pub(super) fn lines_of(run: impl FnOnce()) -> Vec<String> {
    let log = Arc::new(Log::default());
    let lines = LogLines {
        log: Arc::clone(&log),
        starts: &[""],
    };
    kangentic_port_fixtures::keep_every_line();
    tracing::subscriber::with_default(lines, run);
    let entries = log.entries().into_iter();
    entries
        .map(|entry| entry["logs"].as_str().unwrap().to_owned())
        .collect()
}
