//! Work with the files for a thread that others wait for, such as the core's.

use std::collections::VecDeque;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::{Condvar, Mutex};
use tokio::runtime::Handle;
use tokio::sync::oneshot;

use super::{BoardConfigManager, Open};

type Work = Box<dyn FnOnce() + Send>;

/// What waits for its turn on another thread. One at a time, in the order it was asked.
#[derive(Default)]
pub(super) struct WorkQueue {
    waiting: Mutex<Waiting>,
    /// Told when nothing is left.
    done: Condvar,
}

#[derive(Default)]
struct Waiting {
    works: VecDeque<Work>,
    is_running: bool,
}

impl WorkQueue {
    fn add(self: &Arc<Self>, runtime: &Handle, work: Work) {
        let is_running = {
            let mut waiting = self.waiting.lock();
            waiting.works.push_back(work);
            std::mem::replace(&mut waiting.is_running, true)
        };
        if !is_running {
            let queue = Arc::clone(self);
            runtime.spawn_blocking(move || queue.run());
        }
    }

    fn run(&self) {
        loop {
            let work = {
                let mut waiting = self.waiting.lock();
                let Some(work) = waiting.works.pop_front() else {
                    waiting.is_running = false;
                    self.done.notify_all();
                    return;
                };
                work
            };
            // One that panics gives no answer, and what waits behind it still gets its own.
            let _ = catch_unwind(AssertUnwindSafe(work));
        }
    }
}

impl BoardConfigManager {
    /// Runs `work` on a thread that may wait for the disk. What was asked first is done first, and it is done without anybody
    /// waiting for the answer too. For `work`, the open project is the one that is open now, also when another is
    /// opened before its turn comes.
    ///
    /// The answer is None when `work` panicked, or when the app is on its way out.
    pub fn later<T: Send + 'static, Work: FnOnce(&Self) -> T + Send + 'static>(
        &self,
        work: Work,
    ) -> impl Future<Output = Option<T>> + Send + use<T, Work> {
        let (sender, answer) = oneshot::channel();
        let mut manager = self.clone();
        manager.asked = Some(self.open_now());
        let work = move || {
            let _ = sender.send(work(&manager));
        };
        self.queue.add(&self.inner.outside.runtime, Box::new(work));
        async move { answer.await.ok() }
    }

    /// Looks at the files of a project, or of the open one. It does so at once while they are known and nothing waits to
    /// change them, and else as [`Self::later`] does.
    pub fn soon<T: Send + 'static, Work: FnOnce(&Self) -> T + Send + 'static>(
        &self,
        project: Option<&Path>,
        work: Work,
    ) -> impl Future<Output = Option<T>> + Send + use<T, Work> {
        let is_known = !self.queue.waiting.lock().is_running && self.inner.knows_files(project);
        let (answer, waits) = if is_known {
            (Some(work(self)), None)
        } else {
            (None, Some(self.later(work)))
        };
        async move {
            match waits {
                Some(waits) => waits.await,
                None => answer,
            }
        }
    }

    /// Waits until everything that [`Self::later`] was given is done, when the app quits. False when that takes longer than
    /// `at_most`.
    pub fn finish_later_work(&self, at_most: Duration) -> bool {
        let mut waiting = self.queue.waiting.lock();
        let is_running = |waiting: &mut Waiting| waiting.is_running;
        let waited = self.queue.done.wait_while_for(&mut waiting, is_running, at_most);
        !waited.timed_out()
    }

    /// The open project of this manager's work.
    pub(super) fn open_now(&self) -> Option<Open> {
        match &self.asked {
            Some(asked) => asked.clone(),
            None => self.inner.open.lock().clone(),
        }
    }
}
