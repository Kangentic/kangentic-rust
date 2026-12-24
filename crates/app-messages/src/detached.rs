//! Work that nobody waits for.

use std::task::{Context, Waker};

use futures_util::FutureExt;

use crate::app::Background;

/// Runs work that nobody waits for. As with a call of an `async` function, what comes before the first wait
/// happens now.
pub(crate) fn detach(background: &dyn Background, work: impl Future<Output = ()> + 'static) {
    let mut work = work.boxed_local();
    let mut now = Context::from_waker(Waker::noop());
    // Whoever runs it polls it again, which is when its first wait learns whom to wake.
    if work.poll_unpin(&mut now).is_pending() {
        background.spawn(work);
    }
}
