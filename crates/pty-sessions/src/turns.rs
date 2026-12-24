//! How an async function of the original starts and gives way.
//!
//! JavaScript runs an async function up to its first `await` within the call. A Rust future runs nothing until
//! it is polled, so work that has to begin within the call goes through [`start_now`].

use futures_util::FutureExt;
use kangentic_pty_lifecycle::main_thread::MainThread;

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
