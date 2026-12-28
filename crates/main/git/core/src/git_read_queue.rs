//! `git-read-queue.ts`: how many reads of a repository run at once, and which goes first.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio::sync::oneshot;

use crate::git::Git;

/// `GIT_READ_CONCURRENCY`
pub const GIT_READ_CONCURRENCY: usize = 2;

/// `GitReadPriority`
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GitReadPriority {
    /// Nobody looks at the result yet.
    Background,
    /// The user waits for it.
    #[default]
    User,
}

#[derive(Default)]
struct Waiting {
    running: usize,
    user: VecDeque<oneshot::Sender<Slot>>,
    background: VecDeque<oneshot::Sender<Slot>>,
}

/// The queue. Among reads of one priority, the first to ask goes first.
#[derive(Clone, Default)]
pub(crate) struct GitReadQueue(Arc<Mutex<Waiting>>);

/// The right to run one read. Dropping it hands it on.
struct Slot(GitReadQueue);

impl Drop for Slot {
    fn drop(&mut self) {
        let mut next = {
            let mut waiting = self.0.lock();
            let next = waiting
                .user
                .pop_front()
                .or_else(|| waiting.background.pop_front());
            if next.is_none() {
                waiting.running -= 1;
            }
            next
        };
        if let Some(next) = next.take() {
            // One that no longer waits drops the slot it gets, which hands it on again.
            drop(next.send(Self(self.0.clone())));
        }
    }
}

impl GitReadQueue {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn slot(&self, priority: GitReadPriority) -> Slot {
        let turn = {
            let mut waiting = self.lock();
            if waiting.running < GIT_READ_CONCURRENCY {
                waiting.running += 1;
                return Slot(self.clone());
            }
            let (sender, turn) = oneshot::channel();
            match priority {
                GitReadPriority::User => waiting.user.push_back(sender),
                GitReadPriority::Background => waiting.background.push_back(sender),
            }
            turn
        };
        match turn.await {
            Ok(slot) => slot,
            // The queue keeps every sender until it uses it.
            Err(_) => std::future::pending().await,
        }
    }
}

impl Git {
    /// `viaGitRead(operation, { priority })`: runs the read when it is its turn.
    pub async fn via_git_read<T>(
        &self,
        priority: GitReadPriority,
        operation: impl Future<Output = T>,
    ) -> T {
        let _slot = self.reads().slot(priority).await;
        operation.await
    }
}

/// The cases of `tests/unit/git-read-queue.test.ts`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::fake_git;
    use tokio::task::yield_now;

    async fn settle() {
        for _ in 0..20 {
            yield_now().await;
        }
    }

    #[tokio::test]
    async fn runs_no_more_than_two_at_once() {
        let git = fake_git().git;
        let running = Arc::new(Mutex::new((0_usize, 0_usize)));
        let mut gates = Vec::new();
        let mut jobs = Vec::new();
        for _ in 0..5 {
            let (open, gate) = oneshot::channel::<()>();
            gates.push(open);
            let (git, running) = (git.clone(), Arc::clone(&running));
            jobs.push(tokio::spawn(async move {
                git.via_git_read(GitReadPriority::User, async {
                    running.lock().unwrap().0 += 1;
                    running.lock().unwrap().1 += 1;
                    gate.await.unwrap();
                    running.lock().unwrap().0 -= 1;
                })
                .await;
            }));
        }
        for started in 2..=5 {
            settle().await;
            let (now, ever) = *running.lock().unwrap();
            assert_eq!((now, ever), (2, started));
            gates.remove(0).send(()).unwrap();
        }
        gates.remove(0).send(()).unwrap();
        for job in jobs {
            job.await.unwrap();
        }
        assert_eq!(*running.lock().unwrap(), (0, 5));
    }

    #[tokio::test]
    async fn takes_the_users_reads_first_and_skips_one_nobody_waits_for() {
        let git = fake_git().git;
        let order = Arc::new(Mutex::new(Vec::new()));
        let blockers = [
            git.reads().slot(GitReadPriority::User).await,
            git.reads().slot(GitReadPriority::User).await,
        ];
        let mut jobs = Vec::new();
        for (name, priority) in [
            ("background", GitReadPriority::Background),
            ("gone", GitReadPriority::User),
            ("user", GitReadPriority::User),
        ] {
            let (git, order) = (git.clone(), Arc::clone(&order));
            jobs.push(tokio::spawn(async move {
                git.via_git_read(priority, async { order.lock().unwrap().push(name) })
                    .await;
            }));
            settle().await;
        }
        let gone = jobs.remove(1);
        gone.abort();
        assert!(gone.await.unwrap_err().is_cancelled());
        drop(blockers);
        for job in jobs {
            job.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), ["user", "background"]);
        assert_eq!(git.reads().lock().running, 0);
    }
}
