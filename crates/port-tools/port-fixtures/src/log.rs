//! What a test needs before it reads the log.

use std::sync::OnceLock;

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
