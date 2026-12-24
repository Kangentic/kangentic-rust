//! The app's main thread: its timers, and work that goes on by itself.
//!
//! The original is JavaScript on one thread, and between two of its `await`s nothing else runs. Here the same
//! code is futures that stay on one thread, so it holds its state in `Rc` and `RefCell` and takes no lock.

use std::any::Any;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{TimerId, Timers};
use tokio::sync::oneshot;

/// Stops listening when it is dropped, which can happen while the listener is being told.
pub type Listening = Box<dyn Any>;

#[derive(Clone)]
pub struct MainThread {
    pub timers: Rc<Timers>,
    /// Runs a future on this thread, after the call that started it has returned.
    pub spawn: Rc<dyn Fn(LocalBoxFuture<'static, ()>)>,
}

impl MainThread {
    pub(crate) fn run(&self, work: impl Future<Output = ()> + 'static) {
        (self.spawn)(Box::pin(work));
    }

    /// Waits from this call on, and not from the first poll. A wait that is dropped clears its timer.
    pub(crate) fn sleep(&self, delay: Duration) -> impl Future<Output = ()> + use<> {
        let (wake, woken) = oneshot::channel();
        let id = self.timers.after(delay, move || {
            // Nobody waits any more when this fails.
            let _ = wake.send(());
        });
        let timer = ClearedOnDrop {
            timers: Rc::clone(&self.timers),
            id,
        };
        async move {
            let _timer = timer;
            let _ = woken.await;
        }
    }
}

struct ClearedOnDrop {
    timers: Rc<Timers>,
    id: TimerId,
}

impl Drop for ClearedOnDrop {
    fn drop(&mut self) {
        self.timers.clear(self.id);
    }
}
