//! Work that runs whether or not anybody waits for it, the way a JavaScript promise does.
//!
//! The original leans on two facts about an `async` function. It runs up to its first wait inside the
//! call, so what it sends first goes out at once. And it runs to its end when its caller gave up on it,
//! so a mouse press is always released. A Rust future does neither: it does nothing until it is polled,
//! and dropping it stops it. [`start`] gives a future both.

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::drive_tier::{active_drive_tier, run_with_drive_tier};

/// Work already under way. Dropping it stops waiting and leaves the work running.
#[must_use = "the work runs on, but its answer is lost"]
pub struct Started<Output> {
    state: State<Output>,
}

enum State<Output> {
    /// It ended inside the call. `None` once the answer was taken.
    Ended(Option<Output>),
    Running(JoinHandle<Output>),
}

impl<Output> Started<Output> {
    /// Work that is over, with this answer.
    pub fn ended(output: Output) -> Self {
        Self {
            state: State::Ended(Some(output)),
        }
    }
}

// The state is only ever moved out of, never pinned.
impl<Output> Unpin for Started<Output> {}

impl<Output: Send + 'static> Future for Started<Output> {
    type Output = Output;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Output> {
        match &mut self.state {
            State::Ended(output) => output.take().map_or(Poll::Pending, Poll::Ready),
            State::Running(task) => match Pin::new(task).poll(context) {
                Poll::Ready(Ok(output)) => Poll::Ready(output),
                Poll::Ready(Err(error)) => match error.try_into_panic() {
                    Ok(panic) => std::panic::resume_unwind(panic),
                    // The runtime is shutting down. Nothing is left to answer, and nothing waits.
                    Err(_) => Poll::Pending,
                },
                Poll::Pending => Poll::Pending,
            },
        }
    }
}

/// Runs `work` up to its first wait before returning, and the rest on `runtime`. It keeps the drive tier
/// it was started under.
pub fn start<Work>(runtime: &Handle, work: Work) -> Started<Work::Output>
where
    Work: Future + Send + 'static,
    Work::Output: Send + 'static,
{
    match active_drive_tier() {
        Some(tier) => start_boxed(runtime, Box::pin(run_with_drive_tier(tier, work))),
        None => start_boxed(runtime, Box::pin(work)),
    }
}

fn start_boxed<Output: Send + 'static>(
    runtime: &Handle,
    mut work: Pin<Box<dyn Future<Output = Output> + Send>>,
) -> Started<Output> {
    // A timer the first part makes needs a runtime to belong to.
    let entered = runtime.enter();
    // The task polls the work again when it starts, which gives it a waker that wakes something.
    let first = work.as_mut().poll(&mut Context::from_waker(Waker::noop()));
    drop(entered);
    Started {
        state: match first {
            Poll::Ready(output) => State::Ended(Some(output)),
            Poll::Pending => State::Running(runtime.spawn(work)),
        },
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::time::Duration;

    use tokio::time::sleep;

    use super::*;
    use crate::drive_tier::{DriveTier, assert_may_act_on_page};

    #[tokio::test(start_paused = true)]
    async fn the_first_part_runs_inside_the_call_and_the_rest_after_a_drop() {
        let steps = Arc::new(AtomicU32::new(0));
        let counted = Arc::clone(&steps);
        let work = start(&Handle::current(), async move {
            counted.fetch_add(1, Ordering::SeqCst);
            sleep(Duration::from_millis(5)).await;
            counted.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(steps.load(Ordering::SeqCst), 1);
        drop(work);
        sleep(Duration::from_millis(6)).await;
        assert_eq!(steps.load(Ordering::SeqCst), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn answers_whether_or_not_it_had_to_wait() {
        assert_eq!(start(&Handle::current(), async { 1 }).await, 1);
        let slow = start(&Handle::current(), async {
            sleep(Duration::from_millis(5)).await;
            2
        });
        assert_eq!(slow.await, 2);
    }

    #[tokio::test]
    #[should_panic(expected = "the work broke")]
    async fn a_panic_in_the_work_reaches_whoever_waits() {
        start(&Handle::current(), async {
            tokio::task::yield_now().await;
            panic!("the work broke");
        })
        .await;
    }

    #[test]
    fn work_cut_off_by_the_end_of_the_program_answers_nobody() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let mut work = start(runtime.handle(), std::future::pending::<()>());
        drop(runtime);
        let mut context = Context::from_waker(Waker::noop());
        assert!(Pin::new(&mut work).poll(&mut context).is_pending());
    }

    /// A page action deep in work the driver moved to another task still knows it runs for an observe
    /// tool. Losing the tier there would type into the user's page.
    #[tokio::test(start_paused = true)]
    async fn work_on_another_task_keeps_the_tier_it_was_started_under() {
        let mut refused = None;
        run_with_drive_tier(DriveTier::Observe, async {
            refused = Some(start(&Handle::current(), async {
                sleep(Duration::from_millis(5)).await;
                assert_may_act_on_page("typeText").is_err()
            }));
        })
        .await;
        // The tool's own body is over by now, and the work goes on under its tier.
        assert!(assert_may_act_on_page("typeText").is_ok());
        assert!(refused.unwrap().await);
    }
}
