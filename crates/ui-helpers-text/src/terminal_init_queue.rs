//! Builds at most one terminal per frame, and none while the user drags a card or types.
//!
//! Building a terminal takes the window's only thread for tens of milliseconds. Panes that open together
//! would add up to one long block, and one built during a drag makes the card jump.
//!
//! Terminals are built in the order they were asked for. The first is built on the next frame. After a drag
//! the next one waits for the frame after the drop's. While keys come, it waits for a pause of
//! [`TYPING_QUIET_MS`], for at most [`TYPING_HOLD_CAP_MS`]. Then it takes the next gap between two keys.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::page::{Frames, TimerId, Timers};
use crate::registration::Registration;
use crate::terminal_typing::TerminalTyping;

/// A pause in typing this long lets a terminal be built.
pub const TYPING_QUIET_MS: f64 = 500.0;
/// The longest that typing holds the oldest terminal for a pause.
pub const TYPING_HOLD_CAP_MS: f64 = 3000.0;
/// Past that, it is built this long after the last key, when the key's echo is on the screen.
pub const ECHO_SETTLE_MS: f64 = 40.0;
/// It is built here whatever the keys do: a key that is held down repeats faster than the echo's time.
pub const TYPING_HOLD_HARD_CAP_MS: f64 = 6000.0;

struct PendingInit {
    key: u64,
    init: Box<dyn FnOnce()>,
    enqueued_at: f64,
}

/// The terminals of one window that wait to be built.
pub struct TerminalInitQueue {
    timers: Rc<dyn Timers>,
    frames: Rc<dyn Frames>,
    typing: Rc<TerminalTyping>,
    /// Whether a card is dragged now (`isBoardDragActive` in
    /// `src/renderer/lib/session-update-coalescer.ts`).
    is_board_drag_active: Box<dyn Fn() -> bool>,
    pending: RefCell<VecDeque<PendingInit>>,
    last_key: Cell<u64>,
    is_pump_scheduled: Cell<bool>,
    typing_pause: Cell<Option<TimerId>>,
}

impl TerminalInitQueue {
    pub fn new(
        timers: Rc<dyn Timers>,
        frames: Rc<dyn Frames>,
        typing: Rc<TerminalTyping>,
        is_board_drag_active: Box<dyn Fn() -> bool>,
    ) -> Rc<Self> {
        Rc::new(Self {
            timers,
            frames,
            typing,
            is_board_drag_active,
            pending: RefCell::default(),
            last_key: Cell::new(0),
            is_pump_scheduled: Cell::new(false),
            typing_pause: Cell::new(None),
        })
    }

    /// Runs `init` on a frame that builds no other terminal. Dropping the answer before then takes it back.
    pub fn enqueue(self: &Rc<Self>, init: impl FnOnce() + 'static) -> Registration {
        let key = self.last_key.get() + 1;
        self.last_key.set(key);
        self.pending.borrow_mut().push_back(PendingInit {
            key,
            init: Box::new(init),
            enqueued_at: self.timers.now(),
        });
        self.schedule_pump();
        let queue = Rc::downgrade(self);
        Registration::new(move || {
            let Some(queue) = queue.upgrade() else {
                return;
            };
            let cancelled = {
                let mut pending = queue.pending.borrow_mut();
                let place = pending.iter().position(|waiting| waiting.key == key);
                place.and_then(|place| pending.remove(place))
            };
            drop(cancelled);
        })
    }

    /// Goes on after a drag. Call it for each drag that ends (`onBoardDragEnd` in
    /// `src/renderer/lib/session-update-coalescer.ts`).
    pub fn board_drag_ended(self: &Rc<Self>) {
        if self.pending.borrow().is_empty() {
            return;
        }
        // A frame asked for now is the drop's own, which has enough to do.
        let queue = Rc::clone(self);
        self.frames
            .request_frame(Box::new(move |_| queue.schedule_pump()));
    }

    fn schedule_pump(self: &Rc<Self>) {
        // A frame asked for during a drag would come with the drop.
        if self.is_pump_scheduled.get() || (self.is_board_drag_active)() {
            return;
        }
        self.is_pump_scheduled.set(true);
        let queue = Rc::clone(self);
        self.frames.request_frame(Box::new(move |_| queue.pump()));
    }

    fn pump(self: &Rc<Self>) {
        self.is_pump_scheduled.set(false);
        // A drag that began after the frame was asked for.
        if self.pending.borrow().is_empty() || (self.is_board_drag_active)() {
            return;
        }
        let hold_ms = self.typing_hold_remaining_ms(self.timers.now());
        if hold_ms > 0.0 {
            self.retry_after_typing_pause(hold_ms);
            return;
        }
        let next = self.pending.borrow_mut().pop_front();
        if let Some(next) = next {
            (next.init)();
        }
        if !self.pending.borrow().is_empty() {
            self.schedule_pump();
        }
    }

    /// How much longer typing holds the queue.
    fn typing_hold_remaining_ms(&self, now: f64) -> f64 {
        let Some(enqueued_at) = self.pending.borrow().front().map(|oldest| oldest.enqueued_at) else {
            return 0.0;
        };
        let since_key = self.typing.ms_since_keydown(now);
        let waited = now - enqueued_at;
        if since_key >= TYPING_QUIET_MS || waited >= TYPING_HOLD_HARD_CAP_MS {
            0.0
        } else if waited < TYPING_HOLD_CAP_MS {
            (TYPING_QUIET_MS - since_key).min(TYPING_HOLD_CAP_MS - waited)
        } else if since_key >= ECHO_SETTLE_MS {
            0.0
        } else {
            (ECHO_SETTLE_MS - since_key).min(TYPING_HOLD_HARD_CAP_MS - waited)
        }
    }

    fn retry_after_typing_pause(self: &Rc<Self>, delay_ms: f64) {
        if self.typing_pause.get().is_some() {
            return;
        }
        let queue = Rc::clone(self);
        let look_again = move || {
            queue.typing_pause.set(None);
            queue.schedule_pump();
        };
        let timer = self.timers.set_timeout(delay_ms, Box::new(look_again));
        self.typing_pause.set(Some(timer));
    }

    /// How many terminals still wait.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.borrow().len()
    }
}
