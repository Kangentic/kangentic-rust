//! Builds at most one terminal per frame, and none while the user drags a card or types.
//!
//! Building a terminal takes the window's only thread for about 10 ms. Panes that open together would add up to
//! one long block, and one built during a drag makes the card jump.
//!
//! Terminals are built in the order they were asked for. The first is built on the next frame. After a drag
//! the next one waits for the frame after the drop's. While keys come, it takes the next gap between two of them.
//! 0.74.0 waits for a pause of 500 ms first, for up to 3 seconds, because its terminal takes 21 to 130 ms to build.
//!
//! One kind steps back: the terminal that the bottom panel falls back to when a window takes the one it showed. Nobody
//! asked for it, and building it first holds up the terminal that the user opened. So it waits until that one shows.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;

use crate::page::{Frames, TimerId, Timers};
use crate::registration::Registration;
use crate::terminal::terminal_typing::TerminalTyping;

/// A terminal is built this long after the last key, when the key's echo is on the screen.
pub const ECHO_SETTLE_MS: f64 = 40.0;
/// It is built here whatever the keys do: a key that is held down repeats faster than the echo's time.
pub const TYPING_HOLD_CAP_MS: f64 = 500.0;
/// A terminal that steps back is built here at the latest: one in a pane without room never shows.
pub const STEP_BACK_CAP_MS: f64 = 250.0;

struct PendingInit {
    key: u64,
    init: Box<dyn FnOnce()>,
    enqueued_at: f64,
    steps_back: bool,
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
    next_look: Cell<Option<TimerId>>,
    /// How many terminals that the user opened do not show yet.
    arriving: Cell<usize>,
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
            next_look: Cell::new(None),
            arriving: Cell::new(0),
        })
    }

    /// Runs `init` on a frame that builds no other terminal. Dropping the answer before then takes it back.
    pub fn enqueue(self: &Rc<Self>, init: impl FnOnce() + 'static) -> Registration {
        self.enqueue_as(false, init)
    }

    /// The same for a terminal that nobody asked for. It lets every other one go first, until that one shows.
    pub fn enqueue_behind(self: &Rc<Self>, init: impl FnOnce() + 'static) -> Registration {
        self.enqueue_as(true, init)
    }

    /// Says that a terminal the user opened is on its way. Drop the answer when it shows.
    pub fn arriving(self: &Rc<Self>) -> Registration {
        self.arriving.set(self.arriving.get() + 1);
        let queue = Rc::downgrade(self);
        Registration::new(move || {
            if let Some(queue) = queue.upgrade() {
                queue.arriving.set(queue.arriving.get() - 1);
                queue.pump_after_this_frame();
            }
        })
    }

    fn enqueue_as(
        self: &Rc<Self>,
        steps_back: bool,
        init: impl FnOnce() + 'static,
    ) -> Registration {
        let key = self.last_key.get() + 1;
        self.last_key.set(key);
        self.pending.borrow_mut().push_back(PendingInit {
            key,
            init: Box::new(init),
            enqueued_at: self.timers.now(),
            steps_back,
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
        self.pump_after_this_frame();
    }

    /// A frame asked for now is the one that shows the drop or the terminal, which has enough to do.
    fn pump_after_this_frame(self: &Rc<Self>) {
        if self.pending.borrow().is_empty() {
            return;
        }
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
        let now = self.timers.now();
        let hold_ms = self
            .typing_hold_remaining_ms(now)
            .max(self.step_back_remaining_ms(now));
        if hold_ms > 0.0 {
            self.retry_after(hold_ms);
            return;
        }
        let next = {
            let mut pending = self.pending.borrow_mut();
            let asked_for = pending.iter().position(|waiting| !waiting.steps_back);
            pending.remove(asked_for.unwrap_or(0))
        };
        if let Some(next) = next {
            (next.init)();
        }
        if !self.pending.borrow().is_empty() {
            self.schedule_pump();
        }
    }

    /// How much longer typing holds the queue.
    fn typing_hold_remaining_ms(&self, now: f64) -> f64 {
        let Some(enqueued_at) = self
            .pending
            .borrow()
            .front()
            .map(|oldest| oldest.enqueued_at)
        else {
            return 0.0;
        };
        let since_key = self.typing.ms_since_keydown(now);
        let waited = now - enqueued_at;
        (ECHO_SETTLE_MS - since_key)
            .min(TYPING_HOLD_CAP_MS - waited)
            .max(0.0)
    }

    /// How much longer a terminal that steps back waits, when no other one is left to build.
    fn step_back_remaining_ms(&self, now: f64) -> f64 {
        let pending = self.pending.borrow();
        if self.arriving.get() == 0 || pending.iter().any(|waiting| !waiting.steps_back) {
            return 0.0;
        }
        pending.front().map_or(0.0, |oldest| {
            (STEP_BACK_CAP_MS - (now - oldest.enqueued_at)).max(0.0)
        })
    }

    fn retry_after(self: &Rc<Self>, delay_ms: f64) {
        // What holds the queue now can be another thing than before, and can end sooner.
        if let Some(earlier) = self.next_look.take() {
            self.timers.clear_timeout(earlier);
        }
        let queue = Rc::clone(self);
        let look_again = move || {
            queue.next_look.set(None);
            queue.schedule_pump();
        };
        let timer = self.timers.set_timeout(delay_ms, Box::new(look_again));
        self.next_look.set(Some(timer));
    }

    /// How many terminals still wait.
    #[must_use]
    pub fn pending_count(&self) -> usize {
        self.pending.borrow().len()
    }
}
