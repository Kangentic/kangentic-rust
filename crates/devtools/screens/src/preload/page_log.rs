//! Writes what the page logs to its console, from `debug` up.

use std::fmt::{self, Write as _};

use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;
use web_sys::console;

pub struct PageLog;

impl PageLog {
    pub fn layer<S>() -> impl Layer<S>
    where
        S: Subscriber + for<'span> LookupSpan<'span>,
    {
        Self.with_filter(LevelFilter::DEBUG)
    }
}

/// The message, and each other field as `name=value`.
#[derive(Default)]
struct Line {
    message: String,
    fields: String,
}

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        // Writing to a `String` never fails.
        let _ = if field.name() == "message" {
            write!(self.message, "{value:?}")
        } else {
            write!(self.fields, " {}={value:?}", field.name())
        };
    }
}

/// One line of the console: the target, the message and the other fields.
fn said(event: &Event<'_>) -> String {
    let mut line = Line::default();
    event.record(&mut line);
    let target = event.metadata().target();
    format!("[{target}] {}{}", line.message, line.fields)
}

impl<S: Subscriber> Layer<S> for PageLog {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let text = said(event).into();
        match *event.metadata().level() {
            Level::ERROR => console::error_1(&text),
            Level::WARN => console::warn_1(&text),
            Level::INFO => console::info_1(&text),
            _ => console::debug_1(&text),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;

    struct Kept(Arc<Mutex<Vec<String>>>);

    impl<S: Subscriber> Layer<S> for Kept {
        fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
            self.0.lock().unwrap().push(said(event));
        }
    }

    #[test]
    fn a_line_names_where_it_is_from_and_has_its_fields_after_the_message() {
        kangentic_port_fixtures::keep_every_line();
        let lines = Arc::default();
        let subscriber = tracing_subscriber::registry().with(Kept(Arc::clone(&lines)));
        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!(target: "board", count = 2, "a card moved");
        });
        assert_eq!(*lines.lock().unwrap(), ["[board] a card moved count=2"]);
    }
}
