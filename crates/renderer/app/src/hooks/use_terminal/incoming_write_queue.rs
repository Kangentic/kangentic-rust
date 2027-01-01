//! The way of a session's output into its terminal, in slices, so that a flood of it leaves the window time
//! for input and drawing.
//!
//! Each slice is acknowledged once the terminal has taken it in or it was dropped. The main process pauses a
//! session with too much on the way. Lengths count UTF-16 units, as the main process counts them.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use futures_channel::oneshot;
use futures_util::FutureExt;
use futures_util::future::{LocalBoxFuture, ready};
use kangentic_shared_domain::js;

use kangentic_ui_utils_text::page::Microtasks;

/// The longest slice, small enough that the terminal takes it in well within a frame.
pub const DEFAULT_INCOMING_CHUNK: usize = 64 * 1024;

/// A terminal that takes output in.
pub trait OutputTerminal {
    /// Hands over output and calls `done` once it is taken in.
    fn write(&self, data: &str, done: Box<dyn FnOnce()>);
}

/// What the queue asks of the pane it feeds.
pub trait IncomingWrites {
    /// The terminal, or `None` while there is none.
    fn terminal(&self) -> Option<Rc<dyn OutputTerminal>>;
    /// Whether output is to be thrown away now: recorded output or a cover has the screen.
    fn should_drop(&self) -> bool;
    /// Whether output is to wait now. Nothing is acknowledged meanwhile. Call [`IncomingWriteQueue::kick`]
    /// when that ends.
    fn should_hold(&self) -> bool {
        false
    }
    /// Tells the main process that this much was taken in or dropped.
    fn ack(&self, length: usize);
    /// Hears that the terminal took a slice in. Only the scroll latency probe uses it.
    fn slice_parsed(&self, _length: usize) {}
}

/// Output that waits, read from the front.
#[derive(Default)]
struct Buffer {
    text: String,
    start: usize,
}

impl Buffer {
    fn rest(&self) -> &str {
        &self.text[self.start..]
    }

    fn push(&mut self, data: &str) {
        // Gives back what was read once that is the larger part, so a flood that never ends stays bounded.
        if self.start > self.text.len() / 2 {
            self.text.drain(..self.start);
            self.start = 0;
        }
        self.text.push_str(data);
    }

    fn take_slice(&mut self, units: usize) -> String {
        let slice = js::first_units(self.rest(), units).to_owned();
        self.start += slice.len();
        if self.start == self.text.len() {
            *self = Self::default();
        }
        slice
    }
}

/// The queue of one terminal.
pub struct IncomingWriteQueue {
    pane: Box<dyn IncomingWrites>,
    microtasks: Rc<dyn Microtasks>,
    chunk_size: usize,
    buffer: RefCell<Buffer>,
    is_draining: Cell<bool>,
    settled_waiters: RefCell<Vec<oneshot::Sender<()>>>,
}

impl IncomingWriteQueue {
    /// `chunk_size` is [`DEFAULT_INCOMING_CHUNK`] in the app, and never below 2, the length of one character.
    pub fn new(
        pane: Box<dyn IncomingWrites>,
        microtasks: Rc<dyn Microtasks>,
        chunk_size: usize,
    ) -> Rc<Self> {
        Rc::new(Self {
            pane,
            microtasks,
            chunk_size: chunk_size.max(2),
            buffer: RefCell::default(),
            is_draining: Cell::new(false),
            settled_waiters: RefCell::default(),
        })
    }

    /// Adds output that came.
    pub fn push(self: &Rc<Self>, data: &str) {
        if data.is_empty() {
            return;
        }
        self.buffer.borrow_mut().push(data);
        if !self.is_draining.replace(true) {
            self.drain();
        }
    }

    /// Goes on after [`IncomingWrites::should_hold`].
    pub fn kick(self: &Rc<Self>) {
        if self.is_empty() || self.is_draining.replace(true) {
            return;
        }
        self.drain();
    }

    /// Drops what waits, acknowledges it and says how much it was. A slice the terminal has already is not
    /// part of it.
    pub fn reset(&self) -> usize {
        let dropped = self.drop_waiting();
        self.notify_settled();
        dropped
    }

    /// Ends once the terminal took in everything that came until now, or it was dropped. A queue that holds
    /// stays open until its kick.
    pub fn settled(&self) -> LocalBoxFuture<'static, ()> {
        if !self.is_draining.get() && self.is_empty() {
            return ready(()).boxed_local();
        }
        let (settle, settled) = oneshot::channel();
        self.settled_waiters.borrow_mut().push(settle);
        settled.map(drop).boxed_local()
    }

    fn is_empty(&self) -> bool {
        self.buffer.borrow().rest().is_empty()
    }

    fn drop_waiting(&self) -> usize {
        let dropped = js::length(self.buffer.take().rest());
        self.is_draining.set(false);
        if dropped > 0 {
            self.pane.ack(dropped);
        }
        dropped
    }

    fn notify_settled(&self) {
        for waiter in self.settled_waiters.take() {
            // Nobody may be waiting any more.
            let _ = waiter.send(());
        }
    }

    fn drain(self: &Rc<Self>) {
        let Some(terminal) = self.pane.terminal() else {
            // A terminal that comes later reads the recorded output, this included.
            self.drop_waiting();
            self.notify_settled();
            return;
        };
        if self.is_empty() {
            self.is_draining.set(false);
            self.notify_settled();
            return;
        }
        if self.pane.should_hold() {
            self.is_draining.set(false);
            return;
        }
        let slice = self.buffer.borrow_mut().take_slice(self.chunk_size);
        let length = js::length(&slice);
        let queue = Rc::clone(self);
        if self.pane.should_drop() {
            self.pane.ack(length);
            self.microtasks
                .queue_microtask(Box::new(move || queue.drain()));
            return;
        }
        let done = move || {
            queue.pane.slice_parsed(length);
            queue.pane.ack(length);
            queue.drain();
        };
        terminal.write(&slice, Box::new(done));
    }
}

/// Writes a long text, such as recorded output, in slices, and calls `on_done` after the last one. Nothing is
/// acknowledged, because it was asked for.
///
/// `should_abort` is asked before each slice and before `on_done`: a newer replay has the terminal by then,
/// and `on_done` would open the way for live output too early.
pub fn write_chunked_to_terminal(
    terminal: Rc<dyn OutputTerminal>,
    data: String,
    on_done: impl FnOnce() + 'static,
    chunk_size: usize,
    should_abort: impl Fn() -> bool + 'static,
) {
    let is_short = js::length(&data) <= chunk_size;
    let replay = Replay {
        terminal,
        data,
        chunk_size,
        should_abort: Box::new(should_abort),
        on_done: Box::new(on_done),
    };
    if (replay.should_abort)() {
        return;
    }
    if is_short {
        // An empty one is written too, so `on_done` always comes from the terminal.
        replay.write_slice(0, usize::MAX);
    } else {
        replay.write_next(0);
    }
}

struct Replay {
    terminal: Rc<dyn OutputTerminal>,
    data: String,
    chunk_size: usize,
    should_abort: Box<dyn Fn() -> bool>,
    on_done: Box<dyn FnOnce()>,
}

impl Replay {
    fn write_next(self, offset: usize) {
        if (self.should_abort)() {
            return;
        }
        if offset >= self.data.len() {
            (self.on_done)();
            return;
        }
        let units = self.chunk_size.max(2);
        self.write_slice(offset, units);
    }

    fn write_slice(self, offset: usize, units: usize) {
        let terminal = Rc::clone(&self.terminal);
        let slice = js::first_units(&self.data[offset..], units).to_owned();
        let next = offset + slice.len();
        terminal.write(&slice, Box::new(move || self.write_next(next)));
    }
}
