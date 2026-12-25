//! What the log of a slow request says: how long its parts took, and how long the app's thread was held up
//! meanwhile.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_activity_tracking::{Clock, TimerId, Timers};

/// A phone that goes away never collects its notes, so the oldest go.
const MAX_TRACKED_REQUESTS: usize = 256;

const BLOCK_PROBE_INTERVAL: Duration = Duration::from_millis(20);
const BLOCK_PROBE_MAX: Duration = Duration::from_millis(120_000);

/// The notes a handler leaves about its own parts, until the log takes them.
#[derive(Default)]
pub struct RequestSpans {
    by_request: RefCell<IndexMap<(String, String), Vec<String>>>,
}

impl RequestSpans {
    /// `noteRequestSpan`
    pub fn note(&self, device_id: &str, request_id: &str, span: String) {
        let mut by_request = self.by_request.borrow_mut();
        let key = (device_id.to_owned(), request_id.to_owned());
        if let Some(spans) = by_request.get_mut(&key) {
            spans.push(span);
            return;
        }
        if by_request.len() >= MAX_TRACKED_REQUESTS {
            by_request.shift_remove_index(0);
        }
        by_request.insert(key, vec![span]);
    }

    /// `takeRequestSpans`
    pub fn take(&self, device_id: &str, request_id: &str) -> Vec<String> {
        let key = (device_id.to_owned(), request_id.to_owned());
        self.by_request
            .borrow_mut()
            .shift_remove(&key)
            .unwrap_or_default()
    }
}

struct Watcher {
    started_at: Duration,
    longest_block: Cell<Duration>,
}

/// Measures how long the app's thread was held up, by how late a timer runs. All requests share the timer.
pub struct BlockProbe {
    this: Weak<Self>,
    clock: Rc<dyn Clock>,
    timers: Rc<Timers>,
    watchers: RefCell<Vec<Rc<Watcher>>>,
    timer: Cell<Option<TimerId>>,
    expected_tick_at: Cell<Duration>,
}

/// One request being watched.
pub struct BlockWatch {
    probe: Rc<BlockProbe>,
    watcher: Rc<Watcher>,
}

impl BlockProbe {
    /// The clock is the one the timers run by.
    #[must_use]
    pub fn new(clock: Rc<dyn Clock>, timers: Rc<Timers>) -> Rc<Self> {
        Rc::new_cyclic(|this| Self {
            this: this.clone(),
            clock,
            timers,
            watchers: RefCell::default(),
            timer: Cell::new(None),
            expected_tick_at: Cell::new(Duration::ZERO),
        })
    }

    /// A block from before the request came is not the request's.
    fn note_block(&self, watcher: &Watcher, now: Duration) {
        let late = now.saturating_sub(self.expected_tick_at.get());
        let block = late.min(now.saturating_sub(watcher.started_at));
        watcher.longest_block.set(watcher.longest_block.get().max(block));
    }

    fn stop_timer(&self) {
        if let Some(timer) = self.timer.take() {
            self.timers.clear(timer);
        }
    }

    fn tick(&self) {
        let now = self.clock.elapsed();
        let mut watchers = self.watchers.borrow_mut();
        watchers.retain(|watcher| {
            self.note_block(watcher, now);
            now.saturating_sub(watcher.started_at) < BLOCK_PROBE_MAX
        });
        self.expected_tick_at.set(now + BLOCK_PROBE_INTERVAL);
        if watchers.is_empty() {
            self.stop_timer();
        }
    }

    /// `startMainLoopBlockProbe`
    #[must_use]
    pub fn start(self: &Rc<Self>) -> BlockWatch {
        let started_at = self.clock.elapsed();
        let watcher = Rc::new(Watcher {
            started_at,
            longest_block: Cell::new(Duration::ZERO),
        });
        self.watchers.borrow_mut().push(Rc::clone(&watcher));
        if self.timer.get().is_none() {
            self.expected_tick_at.set(started_at + BLOCK_PROBE_INTERVAL);
            let probe = self.this.clone();
            let timer = self.timers.every(BLOCK_PROBE_INTERVAL, move || {
                if let Some(probe) = probe.upgrade() {
                    probe.tick();
                }
            });
            self.timer.set(Some(timer));
        }
        BlockWatch {
            probe: Rc::clone(self),
            watcher,
        }
    }

    /// Whether the timer runs.
    #[cfg(test)]
    pub(crate) fn is_ticking(&self) -> bool {
        self.timer.get().is_some()
    }
}

impl BlockWatch {
    /// The longest the thread was held up since the start, in milliseconds. After two minutes the request is
    /// no longer watched, and this is the longest until then.
    #[must_use]
    pub fn stop(self) -> u128 {
        let mut watchers = self.probe.watchers.borrow_mut();
        if let Some(at) = watchers
            .iter()
            .position(|watcher| Rc::ptr_eq(watcher, &self.watcher))
        {
            watchers.remove(at);
            self.probe.note_block(&self.watcher, self.probe.clock.elapsed());
            if watchers.is_empty() {
                self.probe.stop_timer();
            }
        }
        // `Math.round`: a half goes up.
        (self.watcher.longest_block.get().as_micros() + 500) / 1000
    }
}
