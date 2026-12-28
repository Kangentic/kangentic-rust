//! Holds back what would disturb a drag on the board, and puts session updates that come together into one
//! change: `lib/session-update-coalescer.ts`.
//!
//! - **Usage and events** wait until the code that runs now is over, during a drag too.
//! - **A reload in the background** waits for the end of a drag, because new rows make the cards jump. One the
//!   user asked for does not come through here.
//! - **Any other session update** needs none of this. The original hands it to `enqueueSessionUpdate`, which
//!   runs it at once.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;
use kangentic_shared_types::{SessionEvent, SessionUsage};
use kangentic_ui_stores::Subscription;
use kangentic_ui_stores::sessions::SessionReplica;
use kangentic_ui_utils_text::page::{Microtasks, TimerId, Timers};

use crate::window::WindowFocus;

/// A drag whose end never came counts as over after this long. No real one takes it.
const DRAG_GATE_WATCHDOG_MS: f64 = 30_000.0;

/// Where the gathered updates go. [`SessionReplica`] is one.
pub trait SessionBatches {
    fn batch_update_usage(&self, reports: IndexMap<String, SessionUsage>);
    fn batch_add_events(&self, events: Vec<(String, SessionEvent)>);
}

impl SessionBatches for SessionReplica {
    fn batch_update_usage(&self, reports: IndexMap<String, SessionUsage>) {
        SessionReplica::batch_update_usage(self, reports);
    }

    fn batch_add_events(&self, events: Vec<(String, SessionEvent)>) {
        SessionReplica::batch_add_events(self, events);
    }
}

/// What a reload in the background loads. During a drag, a second one of a kind takes the first one's place.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReloadKey {
    Board,
    Backlog,
    Config,
    ApplyConfig,
}

type Listener = Rc<dyn Fn()>;

struct Inner {
    sessions: Rc<dyn SessionBatches>,
    timers: Rc<dyn Timers>,
    microtasks: Rc<dyn Microtasks>,
    focus: Rc<dyn WindowFocus>,
    usage: RefCell<IndexMap<String, SessionUsage>>,
    events: RefCell<Vec<(String, SessionEvent)>>,
    reloads: RefCell<IndexMap<ReloadKey, Box<dyn FnOnce()>>>,
    is_drag_active: Cell<bool>,
    is_flush_scheduled: Cell<bool>,
    watchdog: Cell<Option<TimerId>>,
    blur: RefCell<Option<Subscription>>,
    drag_end_listeners: RefCell<Vec<(u64, Listener)>>,
    next_listener: Cell<u64>,
}

/// The updates on their way to the stores. A window makes one, and a clone is the same one.
#[derive(Clone)]
pub struct SessionUpdates(Rc<Inner>);

impl SessionUpdates {
    #[must_use]
    pub fn new(
        sessions: Rc<dyn SessionBatches>,
        timers: Rc<dyn Timers>,
        microtasks: Rc<dyn Microtasks>,
        focus: Rc<dyn WindowFocus>,
    ) -> Self {
        Self(Rc::new(Inner {
            sessions,
            timers,
            microtasks,
            focus,
            usage: RefCell::default(),
            events: RefCell::default(),
            reloads: RefCell::default(),
            is_drag_active: Cell::default(),
            is_flush_scheduled: Cell::default(),
            watchdog: Cell::default(),
            blur: RefCell::default(),
            drag_end_listeners: RefCell::default(),
            next_listener: Cell::default(),
        }))
    }

    /// Takes a session's usage. The last one before the change counts.
    pub fn enqueue_usage(&self, session_id: &str, usage: SessionUsage) {
        self.0
            .usage
            .borrow_mut()
            .insert(session_id.to_owned(), usage);
        self.schedule();
    }

    /// Takes one line of a session's activity log.
    pub fn enqueue_event(&self, session_id: &str, event: SessionEvent) {
        self.0
            .events
            .borrow_mut()
            .push((session_id.to_owned(), event));
        self.schedule();
    }

    /// Runs a reload now, or when the drag is over.
    pub fn enqueue_reload(&self, key: ReloadKey, reload: impl FnOnce() + 'static) {
        if self.is_board_drag_active() {
            self.0.reloads.borrow_mut().insert(key, Box::new(reload));
        } else {
            reload();
        }
    }

    #[must_use]
    pub fn is_board_drag_active(&self) -> bool {
        self.0.is_drag_active.get()
    }

    /// Calls `listener` after each drag, however it ended, until what comes back is dropped.
    pub fn on_board_drag_end(&self, listener: impl Fn() + 'static) -> Subscription {
        let id = self.0.next_listener.get();
        self.0.next_listener.set(id + 1);
        self.0
            .drag_end_listeners
            .borrow_mut()
            .push((id, Rc::new(listener)));
        let updates = Rc::downgrade(&self.0);
        Subscription::new(move || {
            if let Some(updates) = updates.upgrade() {
                let ended = {
                    let mut listeners = updates.drag_end_listeners.borrow_mut();
                    let place = listeners.iter().position(|(known, _)| *known == id);
                    place.map(|place| listeners.remove(place))
                };
                // It can hold a subscription of its own, which borrows the list again when it goes.
                drop(ended);
            }
        })
    }

    pub fn begin_board_drag(&self) {
        self.0.is_drag_active.set(true);
        self.clear_backstops();
        let updates = self.clone();
        let watchdog = self.0.timers.set_timeout(
            DRAG_GATE_WATCHDOG_MS,
            Box::new(move || {
                tracing::warn!(
                    "[reload-gate] watchdog fired after {DRAG_GATE_WATCHDOG_MS} ms with no drag end; \
                     force-clearing a stuck drag gate"
                );
                updates.end_board_drag();
            }),
        );
        self.0.watchdog.set(Some(watchdog));
        // A window without the focus is not told that the button was let go.
        let updates = self.clone();
        let blur = self.0.focus.on_blur(Box::new(move || {
            if updates.is_board_drag_active() {
                tracing::warn!("[reload-gate] window blur during active drag; flushing gate");
                updates.end_board_drag();
            }
        }));
        self.0.blur.replace(Some(blur));
    }

    /// Lets everything through that waited. Call it before anything the drop waits for. It can be called again,
    /// or without a drag.
    pub fn end_board_drag(&self) {
        self.clear_backstops();
        self.0.is_drag_active.set(false);
        self.flush();
        let listeners: Vec<Listener> = {
            let listeners = self.0.drag_end_listeners.borrow();
            listeners
                .iter()
                .map(|(_, listener)| Rc::clone(listener))
                .collect()
        };
        for listener in listeners {
            listener();
        }
    }

    fn clear_backstops(&self) {
        if let Some(watchdog) = self.0.watchdog.take() {
            self.0.timers.clear_timeout(watchdog);
        }
        let blur = self.0.blur.take();
        drop(blur);
    }

    fn schedule(&self) {
        if !self.0.is_flush_scheduled.replace(true) {
            let updates = self.clone();
            self.0
                .microtasks
                .queue_microtask(Box::new(move || updates.flush()));
        }
    }

    fn flush(&self) {
        self.0.is_flush_scheduled.set(false);
        let usage = self.0.usage.take();
        if !usage.is_empty() {
            self.0.sessions.batch_update_usage(usage);
        }
        let events = self.0.events.take();
        if !events.is_empty() {
            self.0.sessions.batch_add_events(events);
        }
        if self.is_board_drag_active() {
            return;
        }
        let reloads = self.0.reloads.take();
        for reload in reloads.into_values() {
            reload();
        }
    }
}
