//! What the original gets from having one thread: things happen one after another, each to its end.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Items that are handled in order, one at a time.
pub(crate) struct Queue<Item>(Mutex<Waiting<Item>>);

struct Waiting<Item> {
    items: VecDeque<Item>,
    is_draining: bool,
}

impl<Item> Default for Queue<Item> {
    fn default() -> Self {
        Self(Mutex::new(Waiting {
            items: VecDeque::new(),
            is_draining: false,
        }))
    }
}

impl<Item> Queue<Item> {
    fn waiting(&self) -> MutexGuard<'_, Waiting<Item>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn push(&self, item: Item) {
        self.waiting().items.push_back(item);
    }

    /// Drops the waiting items that `keep` does not hold for.
    pub(crate) fn retain(&self, keep: impl FnMut(&Item) -> bool) {
        self.waiting().items.retain(keep);
    }

    /// Hands every item to `handle`, with no lock held. A call from inside `handle`, or from another thread
    /// meanwhile, returns at once and leaves its items to the call that is at it.
    pub(crate) fn drain(&self, mut handle: impl FnMut(Item)) {
        {
            let mut waiting = self.waiting();
            if waiting.is_draining {
                return;
            }
            waiting.is_draining = true;
        }
        let mut turn = Turn {
            queue: self,
            is_over: false,
        };
        while let Some(item) = turn.next_item() {
            handle(item);
        }
    }
}

/// One call's time at the queue. It ends when a handler panics too, so the next call goes on.
struct Turn<'queue, Item> {
    queue: &'queue Queue<Item>,
    is_over: bool,
}

impl<Item> Turn<'_, Item> {
    /// Ends the turn in the same step that finds nothing left, so that no item is left behind.
    fn next_item(&mut self) -> Option<Item> {
        let mut waiting = self.queue.waiting();
        let item = waiting.items.pop_front();
        if item.is_none() {
            waiting.is_draining = false;
            self.is_over = true;
        }
        item
    }
}

impl<Item> Drop for Turn<'_, Item> {
    fn drop(&mut self) {
        if !self.is_over {
            self.queue.waiting().is_draining = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    use super::*;

    #[test]
    fn an_item_added_by_a_handler_waits_for_that_handler_to_end() {
        let (queue, seen) = (Queue::default(), RefCell::new(Vec::new()));
        queue.push(1);
        queue.drain(|item| {
            if item == 1 {
                queue.push(2);
                queue.drain(|item| seen.borrow_mut().push(format!("inner {item}")));
            }
            seen.borrow_mut().push(format!("outer {item}"));
        });
        assert_eq!(*seen.borrow(), ["outer 1", "outer 2"]);
    }

    #[test]
    fn a_handler_that_panics_does_not_stop_the_queue() {
        let (queue, seen) = (Queue::default(), RefCell::new(Vec::new()));
        queue.push(1);
        queue.push(2);
        let failed = catch_unwind(AssertUnwindSafe(|| {
            queue.drain(|item| assert_ne!(item, 1, "a listener of the app"));
        }));
        assert!(failed.is_err());
        queue.drain(|item| seen.borrow_mut().push(item));
        assert_eq!(*seen.borrow(), [2]);
    }
}
