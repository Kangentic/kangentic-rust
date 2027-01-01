//! When a terminal's agent has drawn itself again after a new size, for a terminal that holds its frame until
//! then (`terminal_layout_transition`).
//!
//! On Windows the first output after a new size, within 65 ms, is the console's own redraw of the old screen.
//! The agent's frame follows after 126 to 155 ms as one finished update (DEC 2026). So the first such update
//! that comes at least [`AGENT_FRAME_EARLIEST_MS`] after the size was sent counts. Without one, the output has
//! to go quiet, and the wait ends at [`REPAINT_WAIT_MAX_MS`] whatever comes.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, Shared};
use kangentic_ui_utils_board::terminal::terminal_grid_registry::TerminalTrace;
use serde_json::{Value, json};

use kangentic_ui_utils_text::page::{TimerId, Timers};
use kangentic_ui_utils_text::terminal::terminal_layout_transition::whole;

/// The wait never ends this soon after the new size on quiet alone.
pub const REPAINT_WAIT_MIN_MS: f64 = 190.0;
/// Then the output has to be quiet this long.
pub const REPAINT_WAIT_QUIET_MS: f64 = 40.0;
/// The wait ends by this long after the new size, under output that never stops too.
pub const REPAINT_WAIT_MAX_MS: f64 = 500.0;
/// The wait ends this long after it began when no new size was sent.
pub const REPAINT_WAIT_UNSENT_MS: f64 = 600.0;
/// A finished frame this long after the new size is the agent's.
pub const AGENT_FRAME_EARLIEST_MS: f64 = 90.0;
/// The time the terminal takes to draw the agent's frame.
pub const AGENT_FRAME_SETTLE_MS: f64 = 20.0;
/// The end of a finished update.
const SYNCHRONIZED_UPDATE_END: &str = "\x1b[?2026l";

/// How long until the agent's frame counts as drawn. 0 means now. `last_output_at` is `sent_at` when there was
/// no output since.
#[must_use]
pub fn ms_until_repaint_settles(
    now: f64,
    sent_at: f64,
    last_output_at: f64,
    finished_frame_at: Option<f64>,
) -> f64 {
    let ready = finished_frame_at.map_or_else(
        || (sent_at + REPAINT_WAIT_MIN_MS).max(last_output_at.max(sent_at) + REPAINT_WAIT_QUIET_MS),
        |frame_at| frame_at + AGENT_FRAME_SETTLE_MS,
    );
    (ready.min(sent_at + REPAINT_WAIT_MAX_MS) - now).max(0.0)
}

/// Whether output that came `since_send_ms` after the new size is the agent's finished frame.
#[must_use]
pub fn is_agent_finished_frame(data: &str, since_send_ms: f64) -> bool {
    since_send_ms >= AGENT_FRAME_EARLIEST_MS && data.contains(SYNCHRONIZED_UPDATE_END)
}

/// Ends when the agent's frame is in.
pub type RepaintLanded = Shared<LocalBoxFuture<'static, ()>>;

struct OpenWait {
    landed: RepaintLanded,
    settle: oneshot::Sender<()>,
}

/// The wait of one terminal. Nothing runs while none is open.
pub struct TerminalRepaintWait {
    timers: Rc<dyn Timers>,
    trace: Rc<TerminalTrace>,
    open: RefCell<Option<OpenWait>>,
    begun_at: Cell<f64>,
    sent_at: Cell<Option<f64>>,
    last_output_at: Cell<f64>,
    finished_frame_at: Cell<Option<f64>>,
    timer: Cell<Option<TimerId>>,
}

impl TerminalRepaintWait {
    pub fn new(timers: Rc<dyn Timers>, trace: Rc<TerminalTrace>) -> Rc<Self> {
        Rc::new(Self {
            timers,
            trace,
            open: RefCell::default(),
            begun_at: Cell::new(0.0),
            sent_at: Cell::new(None),
            last_output_at: Cell::new(0.0),
            finished_frame_at: Cell::new(None),
            timer: Cell::new(None),
        })
    }

    /// Says that the terminal's size is about to change. A call while a wait is open shares its answer, and
    /// waits for the newest size.
    pub fn begin(self: &Rc<Self>) -> RepaintLanded {
        let now = self.timers.now();
        self.begun_at.set(now);
        let is_open = self.open.borrow().is_some();
        if !is_open {
            self.last_output_at.set(now);
        }
        let landed = self
            .open
            .borrow_mut()
            .get_or_insert_with(OpenWait::new)
            .landed
            .clone();
        self.sent_at.set(None);
        self.finished_frame_at.set(None);
        self.schedule();
        landed
    }

    /// Says that the session was just asked for the new size. The agent's frame is timed from here.
    pub fn note_pty_resize(self: &Rc<Self>) {
        if self.open.borrow().is_none() {
            return;
        }
        let now = self.timers.now();
        self.sent_at.set(Some(now));
        // Output from before is the old frame's.
        self.last_output_at.set(now);
        self.finished_frame_at.set(None);
        self.schedule();
    }

    /// Says that output came.
    pub fn note_output(self: &Rc<Self>, data: &str) {
        if self.open.borrow().is_none() {
            return;
        }
        let now = self.timers.now();
        self.last_output_at.set(now);
        if let Some(sent_at) = self.sent_at.get()
            && self.finished_frame_at.get().is_none()
            && is_agent_finished_frame(data, now - sent_at)
        {
            self.finished_frame_at.set(Some(now));
            self.schedule();
        }
    }

    /// Ends the wait: the main process kept another size, so no frame at this one comes.
    pub fn release(&self) {
        self.settle("released");
    }

    /// Ends the wait with the terminal.
    pub fn dispose(&self) {
        self.settle("disposed");
    }

    fn clear_timer(&self) {
        if let Some(timer) = self.timer.take() {
            self.timers.clear_timeout(timer);
        }
    }

    fn settle(&self, reason: &str) {
        self.clear_timer();
        let open = self.open.take();
        let (sent_at, frame_at) = (self.sent_at.take(), self.finished_frame_at.take());
        let Some(open) = open else {
            return;
        };
        let ended_at = frame_at.unwrap_or_else(|| self.timers.now());
        let since_send_ms = sent_at.map_or(Value::Null, |sent_at| whole(ended_at - sent_at));
        let detail = || json!({ "reason": reason, "sinceSendMs": since_send_ms });
        self.trace.trace_with(None, "repaint-wait-settled", detail);
        // Nobody may be waiting any more.
        let _ = open.settle.send(());
    }

    fn schedule(self: &Rc<Self>) {
        self.clear_timer();
        if self.open.borrow().is_none() {
            return;
        }
        let now = self.timers.now();
        let (sent_at, frame_at) = (self.sent_at.get(), self.finished_frame_at.get());
        let wait_ms = sent_at.map_or_else(
            || self.begun_at.get() + REPAINT_WAIT_UNSENT_MS - now,
            |sent_at| ms_until_repaint_settles(now, sent_at, self.last_output_at.get(), frame_at),
        );
        if wait_ms > 0.0 {
            let wait = Rc::downgrade(self);
            let look_again = move || {
                if let Some(wait) = wait.upgrade() {
                    wait.timer.set(None);
                    wait.schedule();
                }
            };
            let timer = self.timers.set_timeout(wait_ms, Box::new(look_again));
            self.timer.set(Some(timer));
            return;
        }
        self.settle(match (sent_at, frame_at) {
            (None, _) => "unsent",
            (Some(_), Some(_)) => "frame",
            (Some(sent_at), None) if now - sent_at >= REPAINT_WAIT_MAX_MS => "cap",
            (Some(_), None) => "quiet",
        });
    }
}

impl OpenWait {
    fn new() -> Self {
        let (settle, settled) = oneshot::channel();
        Self {
            landed: settled.map(drop).boxed_local().shared(),
            settle,
        }
    }
}
