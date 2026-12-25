//! A list of listeners on one thread.

use std::cell::RefCell;
use std::rc::{Rc, Weak};

type Listener<Event> = Rc<dyn Fn(&Event)>;

struct Entries<Event: ?Sized> {
    so_far: u64,
    /// In the order they came.
    listening: Vec<(u64, Listener<Event>)>,
}

/// Everyone who wants to hear of one kind of event.
pub struct Listeners<Event: ?Sized>(Rc<RefCell<Entries<Event>>>);

impl<Event: ?Sized> Default for Listeners<Event> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Entries {
            so_far: 0,
            listening: Vec::new(),
        })))
    }
}

/// Dropping it ends the listening.
#[must_use = "the listener is removed when this is dropped"]
pub struct Listening<Event: ?Sized> {
    entries: Weak<RefCell<Entries<Event>>>,
    number: u64,
}

impl<Event: ?Sized> Drop for Listening<Event> {
    fn drop(&mut self) {
        let Some(entries) = self.entries.upgrade() else {
            return;
        };
        let mut entries = entries.borrow_mut();
        let at = entries
            .listening
            .iter()
            .position(|(number, _)| *number == self.number);
        let removed = at.map(|at| entries.listening.remove(at));
        drop(entries);
        // It can hold anything, so it goes once nothing is borrowed.
        drop(removed);
    }
}

impl<Event: ?Sized> Listeners<Event> {
    pub fn add(&self, listener: impl Fn(&Event) + 'static) -> Listening<Event> {
        let mut entries = self.0.borrow_mut();
        entries.so_far += 1;
        let number = entries.so_far;
        entries.listening.push((number, Rc::new(listener)));
        Listening {
            entries: Rc::downgrade(&self.0),
            number,
        }
    }

    /// Tells everyone who listens now. One that is removed while this runs still hears it.
    pub fn tell(&self, event: &Event) {
        let entries = self.0.borrow();
        let listening: Vec<_> = entries
            .listening
            .iter()
            .map(|(_, listener)| Rc::clone(listener))
            .collect();
        drop(entries);
        for listener in listening {
            listener(event);
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.borrow().listening.is_empty()
    }

    pub fn clear(&self) {
        let removed = std::mem::take(&mut self.0.borrow_mut().listening);
        drop(removed);
    }
}
