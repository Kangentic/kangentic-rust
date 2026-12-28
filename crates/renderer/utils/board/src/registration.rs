//! Lists that screens add themselves to and leave again.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fmt;
use std::ops::Bound;
use std::rc::Rc;

/// A place in a list. Dropping it leaves the list, which is what a screen does when it goes.
#[must_use = "dropping it leaves the list at once"]
#[derive(Default)]
pub struct Registration(Option<Box<dyn FnOnce()>>);

impl Registration {
    /// `leave` runs when it is dropped.
    pub fn new(leave: impl FnOnce() + 'static) -> Self {
        Self(Some(Box::new(leave)))
    }
}

impl Drop for Registration {
    fn drop(&mut self) {
        if let Some(leave) = self.0.take() {
            leave();
        }
    }
}

impl fmt::Debug for Registration {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Registration")
    }
}

/// A list in the order things were added. A clone is the same list.
///
/// No borrow outlives a call, so whatever a caller does with an entry may come back to the list.
pub(crate) struct Registry<Entry>(Rc<RefCell<Entries<Entry>>>);

struct Entries<Entry> {
    next: u64,
    by_key: BTreeMap<u64, Entry>,
}

impl<Entry> Default for Registry<Entry> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(Entries {
            next: 1,
            by_key: BTreeMap::new(),
        })))
    }
}

impl<Entry> Clone for Registry<Entry> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<Entry: Clone + 'static> Registry<Entry> {
    /// Adds an entry under a number no other entry had, counted from 1.
    pub(crate) fn add(&self, entry: Entry) -> u64 {
        let mut entries = self.0.borrow_mut();
        let key = entries.next;
        entries.next += 1;
        entries.by_key.insert(key, entry);
        key
    }

    pub(crate) fn remove(&self, key: u64) -> Option<Entry> {
        self.0.borrow_mut().by_key.remove(&key)
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.borrow().by_key.is_empty()
    }

    pub(crate) fn register(&self, entry: Entry) -> Registration {
        let key = self.add(entry);
        let list = self.clone();
        Registration::new(move || drop(list.remove(key)))
    }

    /// The entries as they are now.
    pub(crate) fn all(&self) -> Vec<(u64, Entry)> {
        let entries = self.0.borrow();
        entries
            .by_key
            .iter()
            .map(|(key, entry)| (*key, entry.clone()))
            .collect()
    }

    /// Calls `visit` for each entry the way JavaScript walks a `Set`: one that leaves before its turn is
    /// skipped, and one that comes during the walk gets a turn.
    pub(crate) fn for_each_live(&self, visit: impl Fn(Entry)) {
        let mut last = 0;
        loop {
            let next = {
                let entries = self.0.borrow();
                let mut later = entries
                    .by_key
                    .range((Bound::Excluded(last), Bound::Unbounded));
                later.next().map(|(key, entry)| (*key, entry.clone()))
            };
            let Some((key, entry)) = next else { return };
            last = key;
            visit(entry);
        }
    }
}
