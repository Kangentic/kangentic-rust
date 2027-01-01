//! Which sessions have a terminal in this window, told to the main process as a whole set.
//!
//! A terminal that is out of sight still holds its size, and it tells the main process of a size only when its
//! own changes. So the main process leaves the size of these sessions alone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use indexmap::IndexMap;

use crate::page::Microtasks;
use crate::registration::Registration;

/// The terminals of one window.
pub struct MountedTerminals {
    /// How many terminals each session has. Two panes can hold the same session while one hands it over.
    counts: RefCell<IndexMap<String, usize>>,
    is_publish_scheduled: Cell<bool>,
    microtasks: Rc<dyn Microtasks>,
    set_mounted: Box<dyn Fn(Vec<String>)>,
}

impl MountedTerminals {
    /// `set_mounted` replaces the main process's set (`sessions.setMounted`).
    pub fn new(
        microtasks: Rc<dyn Microtasks>,
        set_mounted: impl Fn(Vec<String>) + 'static,
    ) -> Rc<Self> {
        Rc::new(Self {
            counts: RefCell::default(),
            is_publish_scheduled: Cell::new(false),
            microtasks,
            set_mounted: Box::new(set_mounted),
        })
    }

    /// Adds a terminal, until the answer is dropped. A pane without a session holds nothing.
    pub fn register(self: &Rc<Self>, session_id: Option<&str>) -> Registration {
        let Some(session_id) = session_id.filter(|id| !id.is_empty()) else {
            return Registration::default();
        };
        *self
            .counts
            .borrow_mut()
            .entry(session_id.to_owned())
            .or_default() += 1;
        self.schedule_publish();
        let (terminals, session_id) = (Rc::clone(self), session_id.to_owned());
        Registration::new(move || {
            {
                let mut counts = terminals.counts.borrow_mut();
                if let Some(count) = counts.get_mut(&session_id) {
                    *count -= 1;
                    if *count == 0 {
                        counts.shift_remove(&session_id);
                    }
                }
            }
            terminals.schedule_publish();
        })
    }

    /// Terminals that come and go together make one message.
    fn schedule_publish(self: &Rc<Self>) {
        if self.is_publish_scheduled.replace(true) {
            return;
        }
        let terminals = Rc::clone(self);
        let publish = move || {
            terminals.is_publish_scheduled.set(false);
            let mounted = terminals.counts.borrow().keys().cloned().collect();
            (terminals.set_mounted)(mounted);
        };
        self.microtasks.queue_microtask(Box::new(publish));
    }
}
