//! How an async function of the original starts and gives way.
//!
//! JavaScript runs an async function up to its first `await` within the call. A Rust future runs nothing until
//! it is polled, so work that has to begin within the call goes through [`start_now`] or [`begin`].

use std::time::Duration;

use futures_util::FutureExt;
use futures_util::future::{Either, LocalBoxFuture, Shared, ready, select};
use kangentic_pty_lifecycle::main_thread::MainThread;
use tokio::sync::oneshot;

/// A promise: work that goes on whether anybody waits or not, and an answer that many can wait for.
pub type Answer<T> = Shared<LocalBoxFuture<'static, T>>;

/// Runs the task up to its first wait within this call, and the rest as a task of the main thread.
pub(crate) fn start_now(main: &MainThread, task: impl Future<Output = ()> + 'static) {
    let mut task = Box::pin(task);
    if task.as_mut().now_or_never().is_none() {
        main.tasks.spawn(task);
    }
}

/// Lets the call that is running end first, as every `await` of the original does.
pub(crate) async fn next_turn() {
    tokio::task::yield_now().await;
}

/// `Promise.resolve(value)`
pub(crate) fn settled<T: Clone + 'static>(value: T) -> Answer<T> {
    ready(value).boxed_local().shared()
}

/// Calls an async function: it runs up to its first wait within this call.
pub(crate) fn begin<T: Clone + 'static>(
    main: &MainThread,
    work: impl Future<Output = T> + 'static,
) -> Answer<T> {
    let answer = work.boxed_local().shared();
    start_now(main, answer.clone().map(drop));
    answer
}

/// `promise.then(work)`: none of it runs within this call.
pub(crate) fn soon<T: Clone + 'static>(
    main: &MainThread,
    work: impl Future<Output = T> + 'static,
) -> Answer<T> {
    let answer = work.boxed_local().shared();
    main.spawn(answer.clone().map(drop));
    answer
}

/// Waits for the work, but no longer than this. `None` when the time was up first.
pub(crate) async fn within<T>(
    main: &MainThread,
    wait: Duration,
    work: impl Future<Output = T>,
) -> Option<T> {
    let (expire, expired) = oneshot::channel();
    let timer = main.timers.after(wait, move || {
        // Nobody waits any more when this fails.
        let _ = expire.send(());
    });
    let work = std::pin::pin!(work);
    let first = select(work, expired).await;
    main.timers.clear(timer);
    match first {
        Either::Left((answer, _)) => Some(answer),
        Either::Right(_) => None,
    }
}
