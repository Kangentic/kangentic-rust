//! Waiting inside work that is under way.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Poll, Waker};

use kangentic_ui_common::page::Timeout;

/// Calls back every so many milliseconds until it is dropped: `setInterval`. With no page it never does.
pub(crate) struct Every(Rc<RefCell<Option<Timeout>>>);

impl Every {
    #[must_use = "it is called off when it is dropped"]
    pub fn new(milliseconds: i32, call: impl FnMut() + 'static) -> Self {
        let every = Self(Rc::default());
        every.wait(milliseconds, Rc::new(RefCell::new(call)));
        every
    }

    fn wait(&self, milliseconds: i32, call: Rc<RefCell<dyn FnMut()>>) {
        let waiting = Rc::downgrade(&self.0);
        let next = Timeout::new(milliseconds, move || {
            if let Some(waiting) = waiting.upgrade() {
                Self(waiting).wait(milliseconds, call.clone());
                (*call.borrow_mut())();
            }
        });
        // The one before has run.
        drop(self.0.replace(next));
    }
}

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
