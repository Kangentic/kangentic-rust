//! Who listens to a page. A listener is called with no lock held, and never after it was dropped.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use kangentic_browser_driver::Subscription;

use crate::sync::{guarded, lock};

pub(super) type Listener = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct List {
    last: u64,
    by_number: BTreeMap<u64, Listener>,
}

#[derive(Default)]
pub(super) struct Listeners(Mutex<List>);

/// Runs its work when it is dropped.
pub(super) struct OnDrop<Work: FnMut()>(pub(super) Work);

impl<Work: FnMut()> Drop for OnDrop<Work> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl Listeners {
    pub(super) fn add(self: &Arc<Self>, listener: Listener) -> (u64, Subscription) {
        let number = {
            let mut list = lock(&self.0);
            list.last += 1;
            let number = list.last;
            list.by_number.insert(number, listener);
            number
        };
        let this = Arc::clone(self);
        let ending = OnDrop(move || drop(this.take(number)));
        (number, Subscription::new(ending))
    }

    fn take(&self, number: u64) -> Option<Listener> {
        lock(&self.0).by_number.remove(&number)
    }

    fn numbers(&self) -> Vec<u64> {
        lock(&self.0).by_number.keys().copied().collect()
    }

    pub(super) fn tell(&self, word: &str) {
        for number in self.numbers() {
            let listener = lock(&self.0).by_number.get(&number).cloned();
            if let Some(listener) = listener {
                guarded("[browser-pane] a page listener", || listener(word));
            }
        }
    }

    /// Calls one listener and forgets it, so it hears this once.
    pub(super) fn tell_last(&self, number: u64) {
        if let Some(listener) = self.take(number) {
            guarded("[browser-pane] a page listener", || listener(""));
        }
    }

    pub(super) fn tell_all_last(&self) {
        for number in self.numbers() {
            self.tell_last(number);
        }
    }
}
