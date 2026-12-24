//! What is told to others, one after the other and never under the lock of the transport.

use std::collections::VecDeque;
use std::sync::Mutex;

use crate::lock;

type Delivery = Box<dyn FnOnce() + Send>;

/// What waits to be told. It is told in the order it was added, by one thread at a time.
#[derive(Default)]
pub(super) struct Deliveries(Mutex<Line>);

#[derive(Default)]
struct Line {
    waiting: VecDeque<Delivery>,
    is_delivering: bool,
}

/// Lets the next one be told, also after a panic.
struct Turn<'line>(&'line Mutex<Line>);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        lock(self.0).is_delivering = false;
    }
}

impl Deliveries {
    /// Add it under the lock of the transport, so the order is the one the transport saw.
    pub fn add(&self, delivery: impl FnOnce() + Send + 'static) {
        lock(&self.0).waiting.push_back(Box::new(delivery));
    }

    fn next(&self) -> Option<(Delivery, Turn<'_>)> {
        let mut line = lock(&self.0);
        if line.is_delivering {
            return None;
        }
        let next = line.waiting.pop_front()?;
        line.is_delivering = true;
        Some((next, Turn(&self.0)))
    }

    /// Tells all that waits. Does nothing while another call does it, which then tells the rest too.
    pub fn deliver(&self) {
        while let Some((next, turn)) = self.next() {
            next();
            drop(turn);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    #[test]
    fn what_is_added_while_something_is_told_is_told_after_it() {
        let deliveries = Arc::<Deliveries>::default();
        let told = Arc::<Mutex<Vec<&str>>>::default();
        let tell = |name: &'static str| {
            let told = Arc::clone(&told);
            move || lock(&told).push(name)
        };
        let (inner, first, last) = (Arc::clone(&deliveries), tell("first"), tell("last"));
        deliveries.add(move || {
            inner.add(last);
            inner.deliver();
            first();
        });
        deliveries.add(tell("second"));
        deliveries.deliver();
        assert_eq!(*lock(&told), ["first", "second", "last"]);
    }
}
