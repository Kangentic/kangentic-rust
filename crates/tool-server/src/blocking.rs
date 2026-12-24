//! Tools read the board and the settings where they need them, and those reads block.

use std::pin::pin;

use tokio::runtime::{Handle, RuntimeFlavor};

/// Does work that may block, while another thread takes over what else waits for this one.
///
/// Not `spawn_blocking`: a wait for another agent's turn lasts minutes, and the app cannot quit before the
/// threads of that pool are done. And only for work a tool or a task of ours does: inside a `LocalSet`, where
/// session events come from, the hand-over panics.
fn may_block<Done>(work: impl FnOnce() -> Done) -> Done {
    match Handle::try_current().map(|handle| handle.runtime_flavor()) {
        Ok(RuntimeFlavor::MultiThread) => tokio::task::block_in_place(work),
        // The one thread of a test's runtime has nobody to hand over to.
        _ => work(),
    }
}

/// Runs what `start` gives. Between two waits, each step of it may block.
pub(crate) async fn steps_may_block<Work: Future>(start: impl FnOnce() -> Work) -> Work::Output {
    let mut work = pin!(may_block(start));
    std::future::poll_fn(|context| may_block(|| work.as_mut().poll(context))).await
}
