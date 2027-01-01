//! Joins what a terminal sends in one go, such as a paste, into one write to the session.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use kangentic_ui_utils_text::page::Microtasks;

pub struct WriteBatcher {
    /// `None` when nothing was added, which is not the same as empty text.
    queue: RefCell<Option<String>>,
    is_flush_scheduled: Cell<bool>,
    microtasks: Rc<dyn Microtasks>,
    write: Box<dyn Fn(String)>,
}

impl WriteBatcher {
    pub fn new(microtasks: Rc<dyn Microtasks>, write: impl Fn(String) + 'static) -> Rc<Self> {
        Rc::new(Self {
            queue: RefCell::default(),
            is_flush_scheduled: Cell::new(false),
            microtasks,
            write: Box::new(write),
        })
    }

    /// Adds data, which is written once the code that runs now is done.
    pub fn schedule(self: &Rc<Self>, data: &str) {
        self.queue
            .borrow_mut()
            .get_or_insert_default()
            .push_str(data);
        if self.is_flush_scheduled.replace(true) {
            return;
        }
        let batcher = Rc::clone(self);
        self.microtasks.queue_microtask(Box::new(move || {
            batcher.is_flush_scheduled.set(false);
            batcher.flush();
        }));
    }

    /// Writes what is waiting now.
    pub fn flush(&self) {
        let payload = self.queue.take();
        if let Some(payload) = payload {
            (self.write)(payload);
        }
    }
}
