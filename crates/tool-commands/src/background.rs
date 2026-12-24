//! Work that a command starts and does not wait for.

use futures_util::FutureExt;

/// Starts it. It runs to its first wait now, as a JavaScript function does, and goes on when the command is done.
/// Hold no database here: the work takes its own.
pub(crate) fn start(work: impl Future<Output = ()> + 'static) {
    let mut work = Box::pin(work);
    if work.as_mut().now_or_never().is_none() {
        tokio::task::spawn_local(work);
    }
}
