//! What the host logs, and how it tells that it crashed.
//!
//! The original takes over `console.log` and its siblings. Here the crates write `tracing` events, as in the app,
//! and `kangentic_diagnostics::logs::log_mirror` has the table of which event is which line.

use std::fmt::{Debug, Write as _};
use std::panic::{PanicHookInfo, set_hook, take_hook};
use std::sync::Arc;
use std::thread;

use kangentic_remote_link::error::RemoteError;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;

use crate::core::handle::{CORE_THREAD, message_of};
use crate::host_link::Outbox;
use crate::protocol::{FromHost, LogLevel, PANIC};

/// Sends each line to the app, which logs it as its own. An error is also written to the stderr of the host.
pub struct HostLog(pub Arc<Outbox>);

/// The link itself logs too, and a line about sending must not cause another.
fn is_heard(metadata: &Metadata<'_>) -> bool {
    let target = metadata.target();
    if target.starts_with("kangentic_core_link") {
        return false;
    }
    let least = if target.starts_with("kangentic_") {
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

impl<S: Subscriber> Layer<S> for HostLog {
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
            self.0.write_stderr(&text);
        }
        self.0.post(FromHost::Log { level, text });
    }
}

/// `process.on('uncaughtException')`: a panic on the thread of the core ends the host, because that thread has every
/// terminal. Any other is only written down: whoever started that thread or task sees it end.
pub(super) fn tell_of_crashes(outbox: Arc<Outbox>) {
    let previous = take_hook();
    set_hook(Box::new(move |panic: &PanicHookInfo<'_>| {
        let place = panic
            .location()
            .map(ToString::to_string)
            .unwrap_or_default();
        tell_of(
            &outbox,
            thread::current().name(),
            message_of(panic.payload()),
            &place,
        );
        previous(panic);
    }));
}

fn tell_of(outbox: &Outbox, thread: Option<&str>, message: &str, place: &str) {
    if thread == Some(CORE_THREAD) {
        outbox.crash(&RemoteError::named(PANIC, message));
        // The original writes the stack of the error here.
        outbox.write_stderr(&format!("    at {place}"));
    } else {
        let thread = thread.unwrap_or("without a name");
        outbox.write_stderr(&format!(
            "[pty-host] thread {thread} panicked at {place}: {message}"
        ));
    }
}

#[cfg(test)]
mod tests {
    use tracing_subscriber::layer::SubscriberExt as _;

    use super::*;
    use crate::host_link::OutboxItem;

    #[tokio::test]
    async fn sends_the_lines_of_the_app_and_writes_the_errors_to_stderr_too() {
        let outbox = Arc::<Outbox>::default();
        let subscriber = tracing_subscriber::registry().with(HostLog(Arc::clone(&outbox)));
        kangentic_port_fixtures::keep_every_line();
        tracing::subscriber::with_default(subscriber, || {
            tracing::info!("[pty-host] {} terminals", 2);
            tracing::debug!("not sent");
            tracing::warn!(target: "some_library", "careful");
            tracing::info!(target: "some_library", "not sent");
            tracing::error!(target: "kangentic_core_link::server", "not sent");
            tracing::error!(session = "session-1", code = 5, "[pty] it failed");
        });
        let line = |level, text: &str| {
            OutboxItem::Message(FromHost::Log {
                level,
                text: text.to_owned(),
            })
        };
        let failed = "[pty] it failed session=session-1 code=5";
        let sent = outbox.next(0).await;
        let sent: Vec<OutboxItem> = sent
            .iter()
            .map(|item| serde_json::from_str(item.get()).unwrap())
            .collect();
        assert_eq!(
            sent,
            [
                line(LogLevel::Log, "[pty-host] 2 terminals"),
                line(LogLevel::Warn, "careful"),
                OutboxItem::Stderr(format!("{failed}\n")),
                line(LogLevel::Error, failed),
            ]
        );
    }

    #[tokio::test]
    async fn only_a_panic_on_the_thread_of_the_core_is_a_crash() {
        assert_eq!(message_of(&String::from("index 3")), "index 3");
        assert_eq!(message_of(&"plain"), "plain");
        assert_eq!(message_of(&7), "a panic without a message");

        let outbox = Outbox::default();
        tell_of(&outbox, Some("a-worker"), "index 3", "src/a.rs:1:2");
        tell_of(&outbox, None, "plain", "src/b.rs:3:4");
        let is_over = futures_util::FutureExt::now_or_never(outbox.crashed()).is_some();
        assert!(!is_over);
        tell_of(&outbox, Some(CORE_THREAD), "x is gone", "src/c.rs:5:6");
        outbox.crashed().await;
        let written: Vec<String> = outbox
            .next(0)
            .await
            .iter()
            .filter_map(|item| match serde_json::from_str(item.get()).unwrap() {
                OutboxItem::Stderr(line) => Some(line),
                OutboxItem::Message(_) => None,
            })
            .collect();
        assert_eq!(
            written.concat(),
            "[pty-host] thread a-worker panicked at src/a.rs:1:2: index 3\n\
             [pty-host] thread without a name panicked at src/b.rs:3:4: plain\n\
             [pty-host] uncaught exception; the host exits: Panic: x is gone\n    at src/c.rs:5:6\n"
        );
    }

    /// The hook stays for the rest of the run. It hands on to the one that was there.
    #[tokio::test]
    async fn a_panic_on_the_thread_of_the_core_is_told_to_the_app_with_its_place() {
        let outbox = Arc::<Outbox>::default();
        tell_of_crashes(Arc::clone(&outbox));
        let thread = thread::Builder::new().name(CORE_THREAD.to_owned());
        let panicking = thread
            .spawn(|| panic!("kangentic-hook-marker {}", 7))
            .unwrap();
        assert!(panicking.join().is_err());
        outbox.crashed().await;
        outbox.close();
        let written = outbox.next(0).await;
        let written: String = written.iter().map(|item| item.get()).collect();
        assert!(written.contains("kangentic-hook-marker 7"), "{written}");
        assert!(written.contains("    at "), "{written}");
    }
}
