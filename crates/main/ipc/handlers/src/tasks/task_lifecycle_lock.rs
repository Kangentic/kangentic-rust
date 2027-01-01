//! `task-lifecycle-lock.ts`: one piece of work at a time for each task, in the order they asked.
//!
//! The app has one [`TaskLifecycleLocks`]. Every crate that asks for the lock through a trait of its own gets a
//! clone of it, so they keep each other out.
//!
//! The order of the work is the original's. One thing is sooner: work that never waits gives the task back as it
//! ends, and the original's queue only once the code that is running has returned.

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};

use futures_util::FutureExt;
use futures_util::future::{BoxFuture, LocalBoxFuture};
use kangentic_ipc_task_lifecycle::app::{TaskLock, TaskLocks};
use tokio::sync::oneshot;

/// Those who wait for each task that is held, first in line first.
type Lines = HashMap<String, VecDeque<oneshot::Sender<HeldTask>>>;

/// `taskLifecycleQueues`
#[derive(Clone, Default)]
pub struct TaskLifecycleLocks(Arc<Mutex<Lines>>);

/// The task is held until this is dropped.
#[must_use = "the task is free again when this is dropped"]
pub struct HeldTask {
    lines: Arc<Mutex<Lines>>,
    /// `None` once it has been handed on.
    task_id: Option<String>,
}

/// A place in line for a task. Dropping it gives the place up.
#[must_use = "the place in line is given up when this is dropped"]
pub struct TaskPlace(Place);

enum Place {
    First(Option<HeldTask>),
    InLine(oneshot::Receiver<HeldTask>),
}

fn open(lines: &Mutex<Lines>) -> MutexGuard<'_, Lines> {
    // Nothing panics while it holds the lines, so what they say is right also after a panic.
    lines.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TaskLifecycleLocks {
    /// `withTaskLock`, up to the start of its work. The place in line is taken by this call, and not by the first
    /// poll.
    pub fn place(&self, task_id: &str) -> TaskPlace {
        let mut lines = open(&self.0);
        if let Some(line) = lines.get_mut(task_id) {
            let (hand_over, handed) = oneshot::channel();
            line.push_back(hand_over);
            return TaskPlace(Place::InLine(handed));
        }
        lines.insert(task_id.to_owned(), VecDeque::new());
        TaskPlace(Place::First(Some(HeldTask {
            lines: self.0.clone(),
            task_id: Some(task_id.to_owned()),
        })))
    }

    /// `_taskLockCountForTesting`
    #[must_use]
    pub fn held_count(&self) -> usize {
        open(&self.0).len()
    }
}

impl Drop for HeldTask {
    fn drop(&mut self) {
        let Some(mut task_id) = self.task_id.take() else {
            return;
        };
        loop {
            let mut lines = open(&self.lines);
            let Some(next) = lines.get_mut(&task_id).and_then(VecDeque::pop_front) else {
                lines.remove(&task_id);
                return;
            };
            drop(lines);
            let held = Self {
                lines: self.lines.clone(),
                task_id: Some(task_id),
            };
            // One who no longer waits hands it back, and it is the next one's turn.
            let Err(mut held) = next.send(held) else {
                return;
            };
            let Some(handed_back) = held.task_id.take() else {
                return;
            };
            task_id = handed_back;
        }
    }
}

impl Future for TaskPlace {
    type Output = HeldTask;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<HeldTask> {
        let held = match &mut self.0 {
            Place::First(held) => held.take(),
            // It never closes: whoever leaves hands the task on.
            Place::InLine(handed) => match handed.poll_unpin(context) {
                Poll::Ready(handed) => handed.ok(),
                Poll::Pending => None,
            },
        };
        held.map_or(Poll::Pending, Poll::Ready)
    }
}

impl TaskLocks for TaskLifecycleLocks {
    fn lock(&self, task_id: &str) -> LocalBoxFuture<'static, TaskLock> {
        let place = self.place(task_id);
        Box::pin(async move { Box::new(place.await) as TaskLock })
    }
}

impl kangentic_artifacts::outside::TaskLocks for TaskLifecycleLocks {
    fn lock(&self, task_id: &str) -> BoxFuture<'static, Box<dyn Send>> {
        let place = self.place(task_id);
        Box::pin(async move { Box::new(place.await) as Box<dyn Send> })
    }
}

impl kangentic_pr::linking::TaskLocks for TaskLifecycleLocks {
    fn lock<'call>(
        &'call self,
        task_id: &'call str,
    ) -> BoxFuture<'call, kangentic_pr::linking::TaskLock> {
        let place = self.place(task_id);
        Box::pin(async move { Box::new(place.await) as kangentic_pr::linking::TaskLock })
    }
}

impl fmt::Debug for TaskLifecycleLocks {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let held = self.held_count();
        formatter
            .debug_struct("TaskLifecycleLocks")
            .field("held", &held)
            .finish()
    }
}

impl fmt::Debug for HeldTask {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_tuple("HeldTask")
            .field(&self.task_id)
            .finish()
    }
}

impl fmt::Debug for TaskPlace {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("TaskPlace").finish_non_exhaustive()
    }
}
