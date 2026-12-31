//! What a test hears of the log. The tests of the core take this file too.

use std::fmt::{Debug, Write as _};
use std::sync::{Arc, Mutex};

use tracing::field::Field;
use tracing::{Event, Subscriber};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::{Context, SubscriberExt as _};

struct Heard(Arc<Mutex<String>>);

impl<S: Subscriber> Layer<S> for Heard {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut lines = self.0.lock().unwrap();
        event.record(&mut |_: &Field, value: &dyn Debug| writeln!(lines, "{value:?}").unwrap());
    }
}

/// Writes down what is logged where it is the subscriber.
pub fn hears() -> (impl Subscriber + Send + Sync, Arc<Mutex<String>>) {
    let lines = Arc::<Mutex<String>>::default();
    let heard = tracing_subscriber::registry().with(Heard(Arc::clone(&lines)));
    (heard, lines)
}

/// What this thread logs while `work` runs.
pub fn logged(work: impl FnOnce()) -> String {
    let (heard, lines) = hears();
    tracing::subscriber::with_default(heard, work);
    std::mem::take(&mut *lines.lock().unwrap())
}
