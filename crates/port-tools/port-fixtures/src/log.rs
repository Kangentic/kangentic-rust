//! What a test reads the log with.

use std::fmt::Debug;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Dispatch, Event, Metadata, Subscriber};

/// Call it before a test listens to the log on its own thread with `set_default` or `with_default`.
///
/// With one listener alone, `tracing` asks only the thread that reaches a line first whether anyone wants
/// it, and keeps that answer for every thread. So another test could switch a line off for the test that
/// reads it. With a second listener it asks them all.
pub fn keep_every_line() {
    static SECOND: OnceLock<Dispatch> = OnceLock::new();
    SECOND.get_or_init(|| Dispatch::new(Deaf));
}

/// The lines this thread writes to the log, each with its level and all its fields.
pub struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    _listening: tracing::subscriber::DefaultGuard,
}

fn locked(lines: &Mutex<Vec<String>>) -> MutexGuard<'_, Vec<String>> {
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Log {
    #[must_use]
    pub fn listen() -> Self {
        keep_every_line();
        let lines = Arc::default();
        Self {
            _listening: tracing::subscriber::set_default(Lines(Arc::clone(&lines))),
            lines,
        }
    }

    /// The lines that hold this.
    #[must_use]
    pub fn holding(&self, part: &str) -> Vec<String> {
        let lines = locked(&self.lines);
        let holds = lines.iter().filter(|line| line.contains(part));
        holds.cloned().collect()
    }

    /// A line holds every part of `named`, and no line holds any of `absent`. Gives how many lines hold them.
    ///
    /// # Panics
    /// When no line holds them all, or one holds what has to be absent.
    pub fn assert_says(&self, named: &[&str], absent: &[&str]) -> usize {
        let lines = locked(&self.lines);
        let all = lines.join("\n");
        let holds = |line: &&String| named.iter().all(|part| line.contains(part));
        let found = lines.iter().filter(holds).count();
        assert!(found > 0, "{named:?} is not in\n{all}");
        for text in absent {
            assert!(!all.contains(text), "{text} is in\n{all}");
        }
        found
    }
}

struct Line(String);

impl Visit for Line {
    fn record_debug(&mut self, field: &Field, value: &dyn Debug) {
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
        locked(&self.0).push(line.0);
    }

    fn enter(&self, _: &Id) {}

    fn exit(&self, _: &Id) {}
}

/// Hears nothing. It only has to be there.
struct Deaf;

impl Subscriber for Deaf {
    fn enabled(&self, _: &Metadata<'_>) -> bool {
        false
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::thread;

    use super::*;

    struct Counts(Arc<AtomicUsize>);

    impl Subscriber for Counts {
        fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &Attributes<'_>) -> Id {
            Id::from_u64(1)
        }

        fn record(&self, _: &Id, _: &Record<'_>) {}

        fn record_follows_from(&self, _: &Id, _: &Id) {}

        fn event(&self, _: &Event<'_>) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }

        fn enter(&self, _: &Id) {}

        fn exit(&self, _: &Id) {}
    }

    #[test]
    fn a_test_reads_the_lines_of_its_own_thread() {
        let log = Log::listen();
        tracing::warn!(name = "one", "a line");
        tracing::info!("a line");
        thread::spawn(|| tracing::info!("a line of another"))
            .join()
            .unwrap();
        assert_eq!(log.assert_says(&["a line"], &["another"]), 2);
        assert_eq!(log.assert_says(&["WARN", "one"], &[]), 1);
        assert_eq!(log.holding("INFO"), ["INFO message=a line"]);
        let absent = std::panic::AssertUnwindSafe(|| log.assert_says(&["a line"], &["one"]));
        assert!(std::panic::catch_unwind(absent).is_err());
        let missing = std::panic::AssertUnwindSafe(|| log.assert_says(&["a line", "two"], &[]));
        assert!(std::panic::catch_unwind(missing).is_err());
    }

    #[test]
    fn a_thread_that_listens_to_nothing_switches_no_line_off() {
        let say = || tracing::info!("a line");
        let heard = Arc::new(AtomicUsize::new(0));
        keep_every_line();
        tracing::subscriber::with_default(Counts(Arc::clone(&heard)), || {
            thread::spawn(say).join().unwrap();
            say();
        });
        assert_eq!(heard.load(Ordering::Relaxed), 1);
    }
}
