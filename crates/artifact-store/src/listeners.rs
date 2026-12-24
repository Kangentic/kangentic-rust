//! `EventEmitter`, for one event.

use std::sync::{Arc, Mutex, Weak};

use crate::lock;

type Listener<Event> = Arc<dyn Fn(&Event) + Send + Sync>;

struct Held<Event: ?Sized> {
    next_id: u64,
    listeners: Vec<(u64, Listener<Event>)>,
}

/// Who listens to an event. A clone is the same event.
pub struct Listeners<Event: ?Sized>(Arc<Mutex<Held<Event>>>);

impl<Event: ?Sized> Clone for Listeners<Event> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<Event: ?Sized> Default for Listeners<Event> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Held {
            next_id: 0,
            listeners: Vec::new(),
        })))
    }
}

/// Listens until it is dropped.
#[must_use = "it stops listening when it is dropped"]
pub struct Listening(Option<Box<dyn FnOnce() + Send + Sync>>);

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(stop) = self.0.take() {
            stop();
        }
    }
}

impl<Event: ?Sized + 'static> Listeners<Event> {
    /// Calls `listener` for each event from now on, in the order the listeners came.
    pub fn listen(&self, listener: impl Fn(&Event) + Send + Sync + 'static) -> Listening {
        let mut held = lock(&self.0);
        let id = held.next_id;
        held.next_id += 1;
        held.listeners.push((id, Arc::new(listener)));
        let list: Weak<_> = Arc::downgrade(&self.0);
        Listening(Some(Box::new(move || {
            if let Some(list) = list.upgrade() {
                lock(&list).listeners.retain(|(other, _)| *other != id);
            }
        })))
    }

    pub fn emit(&self, event: &Event) {
        // Out of the lock, so a listener may listen or stop.
        let listeners: Vec<_> = lock(&self.0)
            .listeners
            .iter()
            .map(|(_, listener)| listener.clone())
            .collect();
        for listener in listeners {
            listener(event);
        }
    }
}
