//! Sends what the worker logs to the app, which prints it as its own.
//!
//! The original takes over `console.log` and its siblings. Here the crates write `tracing` events, as in the app.

use std::fmt::{Debug, Write as _};
use std::io::Write as _;

use kangentic_retrieval_index::worker::worker_messages::{FromWorkerMessage, LogLevel};
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

use super::app_nap::Post;

/// The layer that sends. An error is also written to the worker's own stderr, which explains a crash.
pub struct WorkerLog(pub Post);

/// A library is heard only when it warns.
fn is_heard(metadata: &Metadata<'_>) -> bool {
    let least = if metadata.target().starts_with("kangentic_") {
        Level::INFO
    } else {
        Level::WARN
    };
    *metadata.level() <= least
}

/// The message, and `name=value` for each other field.
#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
        // Writing to a text cannot fail.
        let _ = if field.name() == "message" {
            write!(self.message, "{value:?}")
        } else {
            write!(self.fields, " {}={value:?}", field.name())
        };
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.record_debug(field, &format_args!("{value}"));
    }
}

impl<S: Subscriber> Layer<S> for WorkerLog {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        if !is_heard(event.metadata()) {
            return;
        }
        let level = match *event.metadata().level() {
            Level::ERROR => LogLevel::Error,
            Level::WARN => LogLevel::Warn,
            _ => LogLevel::Log,
        };
        let mut line = Line::default();
        event.record(&mut line);
        let text = line.message + &line.fields;
        if level == LogLevel::Error {
            // With stderr gone the process is on its way out.
            let _ = writeln!(std::io::stderr(), "{text}");
        }
        (self.0)(FromWorkerMessage::Log { level, text });
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;
    use crate::lock;

    #[test]
    fn the_app_hears_what_the_worker_logs() {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let list = Arc::clone(&sent);
        let log = WorkerLog(Arc::new(move |message| lock(&list).push(message)));
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(tracing_subscriber::registry().with(log), || {
            tracing::info!("[retrieval-worker] {} projects", 2);
            tracing::debug!("not sent");
            tracing::warn!(target: "some_library", "careful");
            tracing::info!(target: "some_library", "not sent");
            tracing::error!(project = "p", code = 5, "it failed");
        });
        let line = |level, text: &str| FromWorkerMessage::Log {
            level,
            text: text.to_owned(),
        };
        assert_eq!(
            *lock(&sent),
            [
                line(LogLevel::Log, "[retrieval-worker] 2 projects"),
                line(LogLevel::Warn, "careful"),
                line(LogLevel::Error, "it failed project=p code=5"),
            ]
        );
    }
}
