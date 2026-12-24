//! Work that waits for the main process.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use futures_util::future::LocalBoxFuture;

struct Slot<T> {
    value: Option<T>,
    reader: Option<Waker>,
}

/// Work that is under way, whether or not anyone waits for it.
///
/// Drop it to let the work go on alone, or await it for its result. When the window closes first, the wait
/// never ends, as in the original.
pub struct Running<T>(Rc<RefCell<Slot<T>>>);

impl<T> Future for Running<T> {
    type Output = T;

    fn poll(self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<T> {
        let mut slot = self.0.borrow_mut();
        if let Some(value) = slot.value.take() {
            return Poll::Ready(value);
        }
        slot.reader = Some(context.waker().clone());
        Poll::Pending
    }
}

impl<T> Running<T> {
    /// The result, when the work is over already.
    #[must_use]
    pub fn finished(&self) -> Option<T> {
        self.0.borrow_mut().value.take()
    }
}

/// Runs `work` up to its first wait before this returns, and hands the rest to `spawn`.
///
/// A JavaScript `async` function does the same. A Rust future does nothing until somebody polls it, so
/// without this a dropped card would go back to its old column for one drawing, and a second call made in
/// the same moment would not see that the first is under way.
pub fn start<T: 'static>(
    spawn: impl FnOnce(LocalBoxFuture<'static, ()>),
    work: impl Future<Output = T> + 'static,
) -> Running<T> {
    let slot = Rc::new(RefCell::new(Slot {
        value: None,
        reader: None,
    }));
    let mut work = Box::pin(work);
    match work.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => slot.borrow_mut().value = Some(value),
        Poll::Pending => {
            let result = Rc::clone(&slot);
            spawn(Box::pin(async move {
                let value = work.await;
                let reader = {
                    let mut slot = result.borrow_mut();
                    slot.value = Some(value);
                    slot.reader.take()
                };
                if let Some(reader) = reader {
                    reader.wake();
                }
            }));
        }
    }
    Running(slot)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn work_with_nothing_to_wait_for_is_over_at_once() {
        let running = start(|_| panic!("nothing is left to spawn"), async { 3 });
        assert_eq!(running.finished(), Some(3));
    }

    #[test]
    fn the_part_before_the_first_wait_runs_before_the_call_returns() {
        let seen = Rc::new(Cell::new(0));
        let sees = Rc::clone(&seen);
        let mut spawned: Option<LocalBoxFuture<'static, ()>> = None;
        let answer = Rc::new(RefCell::new(Slot {
            value: None,
            reader: None,
        }));
        let wait = Running(Rc::clone(&answer));
        let running = start(|work| spawned = Some(work), async move {
            sees.set(1);
            let answered: u32 = wait.await;
            sees.set(answered);
            answered
        });
        assert_eq!(seen.get(), 1);
        assert_eq!(running.finished(), None);

        answer.borrow_mut().value = Some(7);
        let mut context = Context::from_waker(Waker::noop());
        let mut work = spawned.expect("the rest was spawned");
        assert!(work.as_mut().poll(&mut context).is_ready());
        assert_eq!(seen.get(), 7);
        assert_eq!(running.finished(), Some(7));
    }
}
