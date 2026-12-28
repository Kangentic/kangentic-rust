//! What one phone is subscribed to, and how each of them ends.

use std::cell::RefCell;

use indexmap::IndexMap;

type Teardown = Box<dyn FnOnce()>;

/// The subscriptions of one phone, by key. A key holds one at a time.
#[derive(Default)]
pub struct SubscriptionRegistry {
    teardowns: RefCell<IndexMap<String, Teardown>>,
    on_changed: Option<Box<dyn Fn()>>,
}

impl SubscriptionRegistry {
    #[must_use]
    pub fn new(on_changed: Option<Box<dyn Fn()>>) -> Self {
        Self {
            teardowns: RefCell::default(),
            on_changed,
        }
    }

    fn changed(&self) {
        if let Some(on_changed) = &self.on_changed {
            on_changed();
        }
    }

    /// Ends what the key held before, and counts as a change of its own when there was something.
    pub fn set(&self, key: &str, teardown: impl FnOnce() + 'static) {
        self.remove(key);
        self.teardowns
            .borrow_mut()
            .insert(key.to_owned(), Box::new(teardown));
        self.changed();
    }

    pub fn remove(&self, key: &str) {
        // A teardown can come back here, so nothing is borrowed while it runs.
        let teardown = self.teardowns.borrow_mut().shift_remove(key);
        if let Some(teardown) = teardown {
            teardown();
            self.changed();
        }
    }

    #[must_use]
    pub fn has(&self, key: &str) -> bool {
        self.teardowns.borrow().contains_key(key)
    }

    /// In the order they were set.
    #[must_use]
    pub fn keys(&self) -> Vec<String> {
        self.teardowns.borrow().keys().cloned().collect()
    }

    /// Ends them all, as one change.
    pub fn dispose(&self) {
        let teardowns = self.teardowns.take();
        if teardowns.is_empty() {
            return;
        }
        for teardown in teardowns.into_values() {
            teardown();
        }
        self.changed();
    }
}
