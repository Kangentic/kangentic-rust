//! Tells when one file changed.
//!
//! The system's own watch is fast and can stop without a word, so a poll runs beside it. The poll asks
//! nothing while the watch still works.
//!
//! On Windows a watch on a folder that is deleted can send events without end, 150,000 a second. A watch that
//! floods is released, and the poll sets a new one on the file once the file is back.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::io;
use std::rc::{Rc, Weak};
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::TimerId;

use super::{last_segment, parent_folder};
use crate::main_thread::{MainThread, modified_ms};

/// This many events in [`STORM_WINDOW_MS`] with no change passed on is a flood.
const STORM_EVENT_THRESHOLD: u32 = 1000;
const STORM_WINDOW_MS: f64 = 1000.0;

const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(50);
const DEFAULT_POLL_INTERVAL: Duration = Duration::from_millis(1000);

/// What a watch says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Something changed. For a watch on a folder this names the entry, when the system names one.
    Changed(Option<String>),
    /// The watch stopped working.
    Failed,
}

/// `fs.watch`
pub trait FileWatches {
    /// Watches a file, or the entries of a folder. The listener is called later, on this thread. Dropping
    /// what comes back ends the watch.
    ///
    /// # Errors
    /// When there is nothing at `path`, or the system gives no watch.
    fn watch(&self, path: &str, listener: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>>;
}

/// Asks whether the file has something new, for a poll.
pub type StaleCheck = Box<dyn Fn() -> LocalBoxFuture<'static, bool>>;

pub struct FileWatcherOptions {
    pub file_path: String,
    pub on_change: Box<dyn Fn()>,
    /// Changes closer together than this are one.
    pub debounce: Duration,
    pub poll_interval: Duration,
    /// Without one, a file is stale when it was written after the last change that was seen.
    pub is_stale: Option<StaleCheck>,
}

impl FileWatcherOptions {
    pub fn new(file_path: impl Into<String>, on_change: impl Fn() + 'static) -> Self {
        Self {
            file_path: file_path.into(),
            on_change: Box::new(on_change),
            debounce: DEFAULT_DEBOUNCE,
            poll_interval: DEFAULT_POLL_INTERVAL,
            is_stale: None,
        }
    }
}

/// Watches until it is closed or dropped.
pub struct FileWatcher(Rc<Watcher>);

impl FileWatcher {
    #[must_use]
    pub fn new(main: MainThread, options: FileWatcherOptions) -> Self {
        let watcher = Rc::new_cyclic(|this| Watcher {
            this: this.clone(),
            last_fire_ms: Cell::new(main.timers.now_ms()),
            main,
            options,
            armed: RefCell::default(),
            arms_so_far: Cell::new(0),
            poll_timer: Cell::new(None),
            debounce_timer: Cell::new(None),
            last_native_fire_ms: Cell::new(0.0),
            native_event_count: Cell::new(0),
            native_event_window_start_ms: Cell::new(0.0),
            closed: Cell::new(false),
            poll_in_flight: Cell::new(false),
        });
        watcher.set_up();
        watcher.start_polling();
        Self(watcher)
    }

    /// No change is told after this.
    pub fn close(&self) {
        self.0.close();
    }
}

impl Drop for FileWatcher {
    fn drop(&mut self) {
        self.close();
    }
}

/// A watch of the system. The number tells it from the ones before it.
struct Armed {
    number: u64,
    /// Held for its drop, which ends the watch.
    _handle: Box<dyn Any>,
}

struct Watcher {
    this: Weak<Self>,
    main: MainThread,
    options: FileWatcherOptions,
    armed: RefCell<Option<Armed>>,
    arms_so_far: Cell<u64>,
    poll_timer: Cell<Option<TimerId>>,
    debounce_timer: Cell<Option<TimerId>>,
    /// The last change, from the watch or a poll.
    last_fire_ms: Cell<f64>,
    /// The last change from the watch.
    last_native_fire_ms: Cell<f64>,
    native_event_count: Cell<u32>,
    native_event_window_start_ms: Cell<f64>,
    closed: Cell<bool>,
    poll_in_flight: Cell<bool>,
}

impl Watcher {
    fn close(&self) {
        if self.closed.replace(true) {
            return;
        }
        self.release();
        for timer in [&self.poll_timer, &self.debounce_timer] {
            if let Some(timer) = timer.take() {
                self.main.timers.clear(timer);
            }
        }
    }

    /// Ends the watch. Whether there was one.
    fn release(&self) -> bool {
        // Taken out first, since a drop can run any code.
        let armed = self.armed.borrow_mut().take();
        armed.is_some()
    }

    fn is_armed(&self) -> bool {
        self.armed.borrow().is_some()
    }

    fn on_file_change(&self) {
        if self.closed.get() {
            return;
        }
        self.last_fire_ms.set(self.main.timers.now_ms());
        if let Some(timer) = self.debounce_timer.take() {
            self.main.timers.clear(timer);
        }
        let this = self.this.clone();
        let timer = self.main.timers.after(self.options.debounce, move || {
            let Some(this) = this.upgrade() else { return };
            this.debounce_timer.set(None);
            // A change passed on means the watch is healthy.
            this.native_event_count.set(0);
            (this.options.on_change)();
        });
        self.debounce_timer.set(Some(timer));
    }

    fn on_watcher_event(&self) {
        self.last_native_fire_ms.set(self.main.timers.now_ms());
        self.on_file_change();
    }

    /// Counts every event of the watch, those of other files in the folder included.
    fn on_raw_event(&self) {
        if self.closed.get() || !self.is_armed() {
            return;
        }
        let count = self.native_event_count.get() + 1;
        self.native_event_count.set(count);
        if count == 1 {
            self.native_event_window_start_ms
                .set(self.main.timers.now_ms());
            return;
        }
        if count < STORM_EVENT_THRESHOLD {
            return;
        }
        if self.main.timers.now_ms() - self.native_event_window_start_ms.get() <= STORM_WINDOW_MS {
            self.disarm();
            return;
        }
        self.native_event_count.set(0);
    }

    fn set_up(&self) {
        if self.arm_file() {
            return;
        }
        // The file is not there yet, so its folder tells when it comes.
        let expected = last_segment(&self.options.file_path).to_owned();
        self.arm(
            parent_folder(&self.options.file_path),
            move |this, entry| {
                this.on_raw_event();
                if entry.as_ref() == Some(&expected) {
                    this.on_watcher_event();
                }
            },
        );
        // With neither, the poll does the work.
    }

    fn arm_file(&self) -> bool {
        self.arm(&self.options.file_path, |this, _| {
            this.on_raw_event();
            // After a flood too: the event that ended the watch still says the file changed.
            this.on_watcher_event();
        })
    }

    fn arm(&self, path: &str, on_event: impl Fn(&Self, Option<String>) + 'static) -> bool {
        let number = self.arms_so_far.get() + 1;
        self.arms_so_far.set(number);
        let this = self.this.clone();
        let listener = move |event| {
            let Some(this) = this.upgrade() else { return };
            match event {
                WatchEvent::Changed(entry) => on_event(&this, entry),
                WatchEvent::Failed => this.on_watch_failed(number),
            }
        };
        let Ok(handle) = self.main.watches.watch(path, Box::new(listener)) else {
            return false;
        };
        *self.armed.borrow_mut() = Some(Armed {
            number,
            _handle: handle,
        });
        self.native_event_count.set(0);
        true
    }

    fn on_watch_failed(&self, number: u64) {
        let is_current = self
            .armed
            .borrow()
            .as_ref()
            .is_some_and(|armed| armed.number == number);
        if !is_current {
            return;
        }
        self.release();
        self.native_event_count.set(0);
        self.last_native_fire_ms.set(0.0);
    }

    /// Ends a watch that floods.
    fn disarm(&self) {
        if self.release() {
            tracing::warn!(
                "[file-watcher] released a flooding fs.watch handle for {} - falling back to polling",
                self.options.file_path
            );
        }
        self.native_event_count.set(0);
        self.native_event_window_start_ms.set(0.0);
        self.last_native_fire_ms.set(0.0);
    }

    async fn arm_file_again(&self) {
        if self.is_armed() {
            return;
        }
        let path = self.options.file_path.clone();
        let is_there = self.main.with_files(move |files| files.exists(&path)).await;
        if is_there && !self.closed.get() && !self.is_armed() {
            // Never the folder again, which is the watch that floods.
            self.arm_file();
        }
    }

    async fn is_stale(&self) -> bool {
        if let Some(is_stale) = &self.options.is_stale {
            return is_stale().await;
        }
        let path = self.options.file_path.clone();
        let stat = self.main.with_files(move |files| files.stat(&path)).await;
        stat.is_ok_and(|stat| modified_ms(stat.modified_ns) > self.last_fire_ms.get())
    }

    async fn poll(&self) {
        self.arm_file_again().await;
        if self.closed.get() || self.debounce_timer.get().is_some() {
            return;
        }
        let quiet_ms = self.main.timers.now_ms() - self.last_native_fire_ms.get();
        if quiet_ms < self.options.poll_interval.as_secs_f64() * 1000.0 {
            return;
        }
        if self.is_stale().await {
            self.on_file_change();
        }
    }

    fn start_polling(&self) {
        let this = self.this.clone();
        let timer = self.main.timers.every(self.options.poll_interval, move || {
            let Some(this) = this.upgrade() else { return };
            if this.closed.get() || this.poll_in_flight.replace(true) {
                return;
            }
            let main = this.main.clone();
            main.spawn(async move {
                this.poll().await;
                this.poll_in_flight.set(false);
            });
        });
        self.poll_timer.set(Some(timer));
    }
}

#[cfg(test)]
mod tests;
