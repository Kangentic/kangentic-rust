//! Waiting inside work that is under way.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use kangentic_ui_common::page::Timeout;

/// Is over so many milliseconds later. With no page it is over at once.
pub async fn after(milliseconds: i32) {
    let waiting = Rc::new(RefCell::new(None::<Waker>));
    let is_due = Rc::new(Cell::new(false));
    let timeout = Timeout::new(milliseconds, {
        let (waiting, is_due) = (waiting.clone(), is_due.clone());
        move || {
            is_due.set(true);
            if let Some(waker) = waiting.take() {
                waker.wake();
            }
        }
    });
    poll_fn(|context| {
        if is_due.get() || timeout.is_none() {
            return Poll::Ready(());
        }
        waiting.replace(Some(context.waker().clone()));
        Poll::Pending
    })
    .await;
}
