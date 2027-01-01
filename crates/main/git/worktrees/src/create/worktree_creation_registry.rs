//! `worktree-creation-registry.ts`: the worktrees that are being made right now, which nothing may remove or
//! make a second time.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::abort_utils::AbortError;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use crate::error::WorktreeError;
use crate::worktrees::{Worktrees, lock};

/// `pathKey(worktreePath)`
#[must_use]
pub fn path_key(platform: Platform, worktree_path: &str) -> String {
    let resolved = platform.resolve(&[worktree_path]);
    if platform.is_windows() {
        resolved.to_lowercase()
    } else {
        resolved
    }
}

/// One who waits for a path that is held.
enum Waiter {
    /// To make a worktree there.
    Turn(oneshot::Sender<CreationHold>),
    /// Until nothing is made there.
    Idle(oneshot::Sender<()>),
}

/// Who waits, in the order in which they look at a path that gets free. In the original all of them wake up,
/// and the first creation among them takes the path before the ones after it look.
#[derive(Default)]
struct Waiting {
    first: VecDeque<Waiter>,
    /// Creations that can be called off. These wake up one step later there.
    second: VecDeque<Waiter>,
}

impl Waiting {
    fn next(&mut self) -> Option<Waiter> {
        self.first.pop_front().or_else(|| self.second.pop_front())
    }
}

#[derive(Default)]
struct Paths {
    /// A path is held when it is in here.
    held: HashMap<String, Waiting>,
    /// The scripts that run after their worktree was handed over, and what stops each.
    setups: HashMap<String, (u64, CancellationToken)>,
    setups_so_far: u64,
}

/// The paths of every project.
#[derive(Default)]
pub(crate) struct CreationRegistry(Arc<Mutex<Paths>>);

/// A path that is held, until this goes away.
pub struct CreationHold {
    paths: Arc<Mutex<Paths>>,
    key: String,
}

impl Drop for CreationHold {
    fn drop(&mut self) {
        let next = {
            let mut paths = lock(&self.paths);
            loop {
                match paths.held.get_mut(&self.key).and_then(Waiting::next) {
                    Some(Waiter::Turn(turn)) => break Some(turn),
                    Some(Waiter::Idle(idle)) => {
                        // One that no longer waits needs no answer.
                        let _ = idle.send(());
                    }
                    None => {
                        paths.held.remove(&self.key);
                        break None;
                    }
                }
            }
        };
        if let Some(turn) = next {
            let hold = Self {
                paths: Arc::clone(&self.paths),
                key: std::mem::take(&mut self.key),
            };
            // One that no longer waits gives it back, and this runs again for the one behind it.
            drop(turn.send(hold));
        }
    }
}

/// A script that can be stopped by its path, until this goes away.
pub struct BackgroundSetup {
    paths: Arc<Mutex<Paths>>,
    key: String,
    id: u64,
}

impl Drop for BackgroundSetup {
    fn drop(&mut self) {
        let mut paths = lock(&self.paths);
        if paths
            .setups
            .get(&self.key)
            .is_some_and(|(id, _)| *id == self.id)
        {
            paths.setups.remove(&self.key);
        }
    }
}

impl Worktrees {
    fn creation_key(&self, worktree_path: &str) -> String {
        path_key(self.platform(), worktree_path)
    }

    /// `runWorktreeCreation(worktreePath, signal, creation)`: runs it once no other runs at that path. It is
    /// told whether it had to wait for one.
    ///
    /// # Errors
    /// When it is called off while it waits, or with the error of `creation`.
    pub async fn run_worktree_creation<Answer, Creation>(
        &self,
        worktree_path: &str,
        signal: Option<&CancellationToken>,
        creation: impl FnOnce(bool) -> Creation,
    ) -> Result<Answer, WorktreeError>
    where
        Creation: Future<Output = Result<Answer, WorktreeError>>,
    {
        let turn = match self.hold_or_queue(worktree_path, signal.is_some()) {
            Ok(_hold) => return creation(false).await,
            Err(turn) => turn,
        };
        let is_called_off = || signal.is_some_and(CancellationToken::is_cancelled);
        let called_off = async {
            match signal {
                Some(signal) => signal.cancelled().await,
                None => std::future::pending().await,
            }
        };
        let hold = tokio::select! {
            biased;
            () = called_off => None,
            hold = turn => hold.ok(),
        };
        match hold {
            Some(_hold) if !is_called_off() => creation(true).await,
            _ => Err(AbortError.into()),
        }
    }

    /// Holds the path, or gets in line for it.
    fn hold_or_queue(
        &self,
        worktree_path: &str,
        has_signal: bool,
    ) -> Result<CreationHold, oneshot::Receiver<CreationHold>> {
        let key = self.creation_key(worktree_path);
        let mut paths = lock(&self.creations().0);
        if let Some(waiting) = paths.held.get_mut(&key) {
            let (sender, turn) = oneshot::channel();
            let line = if has_signal {
                &mut waiting.second
            } else {
                &mut waiting.first
            };
            line.push_back(Waiter::Turn(sender));
            return Err(turn);
        }
        paths.held.insert(key.clone(), Waiting::default());
        Ok(CreationHold {
            paths: Arc::clone(&self.creations().0),
            key,
        })
    }

    /// `isWorktreeCreationInFlight(worktreePath)`
    #[must_use]
    pub fn is_worktree_creation_in_flight(&self, worktree_path: &str) -> bool {
        let key = self.creation_key(worktree_path);
        lock(&self.creations().0).held.contains_key(&key)
    }

    /// `tryHoldWorktreeCreation(worktreePath)`: holds the path now, or not at all.
    #[must_use]
    pub fn try_hold_worktree_creation(&self, worktree_path: &str) -> Option<CreationHold> {
        // A place in line that is given up is passed over.
        self.hold_or_queue(worktree_path, false).ok()
    }

    /// `registerBackgroundSetup(worktreePath, controller)`: what stops the script that still runs there.
    #[must_use]
    pub fn register_background_setup(
        &self,
        worktree_path: &str,
        controller: CancellationToken,
    ) -> BackgroundSetup {
        let key = self.creation_key(worktree_path);
        let mut paths = lock(&self.creations().0);
        paths.setups_so_far += 1;
        let id = paths.setups_so_far;
        paths.setups.insert(key.clone(), (id, controller));
        BackgroundSetup {
            paths: Arc::clone(&self.creations().0),
            key,
            id,
        }
    }

    /// `abortWorktreeSetup(worktreePath)`: whether a script ran there.
    pub fn abort_worktree_setup(&self, worktree_path: &str) -> bool {
        let key = self.creation_key(worktree_path);
        let controller = lock(&self.creations().0)
            .setups
            .get(&key)
            .map(|(_, controller)| controller.clone());
        // Outside the lock, because it wakes whoever waits on it.
        controller.inspect(CancellationToken::cancel).is_some()
    }

    /// `waitForWorktreeCreation(worktreePath)`: until what is made there now is done, and what waits before this. Whether it had to wait.
    pub async fn wait_for_worktree_creation(&self, worktree_path: &str) -> bool {
        let key = self.creation_key(worktree_path);
        let idle = {
            let mut paths = lock(&self.creations().0);
            let Some(waiting) = paths.held.get_mut(&key) else {
                return false;
            };
            let (sender, idle) = oneshot::channel();
            waiting.first.push_back(Waiter::Idle(sender));
            idle
        };
        // It was free when this was told, though a creation behind this one may have it by now.
        let _ = idle.await;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{FaultyDisk, fake_worktrees_on, real_worktrees};
    use futures_util::FutureExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const PATH: &str = "/repo/.kangentic/worktrees/5";

    #[tokio::test]
    async fn makes_one_at_a_time_in_the_order_they_came() {
        let worktrees = real_worktrees();
        let log = Mutex::new(Vec::new());
        let running = AtomicUsize::new(0);
        let create = |name: &'static str| {
            worktrees.run_worktree_creation(PATH, None, {
                let (log, running) = (&log, &running);
                move |waited| async move {
                    assert_eq!(running.fetch_add(1, Ordering::SeqCst), 0);
                    log.lock().unwrap().push((name, waited));
                    tokio::task::yield_now().await;
                    running.fetch_sub(1, Ordering::SeqCst);
                    // One that fails lets the next one go all the same.
                    if name == "b" {
                        Err(WorktreeError::plain("b failed"))
                    } else {
                        Ok(name)
                    }
                }
            })
        };
        let (a, b, c) = tokio::join!(create("a"), create("b"), create("c"));
        assert_eq!((a.unwrap(), c.unwrap()), ("a", "c"));
        assert_eq!(b.unwrap_err().to_string(), "b failed");
        assert_eq!(
            *log.lock().unwrap(),
            [("a", false), ("b", true), ("c", true)]
        );
        assert!(!worktrees.is_worktree_creation_in_flight(PATH));
    }

    #[tokio::test]
    async fn a_hold_keeps_others_off_until_it_goes() {
        let worktrees = real_worktrees();
        assert!(!worktrees.wait_for_worktree_creation(PATH).await);
        let hold = worktrees.try_hold_worktree_creation(PATH).unwrap();
        assert!(worktrees.try_hold_worktree_creation(PATH).is_none());
        assert!(
            worktrees
                .try_hold_worktree_creation("/repo/other")
                .is_some()
        );
        let mut wait = Box::pin(worktrees.wait_for_worktree_creation(PATH));
        assert!((&mut wait).now_or_never().is_none());
        let mut creation =
            Box::pin(
                worktrees.run_worktree_creation(PATH, None, |waited| async move {
                    tokio::task::yield_now().await;
                    Ok(waited)
                }),
            );
        assert!((&mut creation).now_or_never().is_none());
        drop(hold);
        // The creation has it now, before it knows. Who waited before it saw the path free, and who comes now
        // waits for it.
        assert!(worktrees.is_worktree_creation_in_flight(PATH));
        assert_eq!(wait.now_or_never(), Some(true));
        let mut later = Box::pin(worktrees.wait_for_worktree_creation(PATH));
        assert!((&mut later).now_or_never().is_none());
        assert!(creation.await.unwrap());
        assert!(later.await);
    }

    /// The order is the one in which the promises of the original wake up.
    #[tokio::test]
    async fn one_that_can_be_called_off_looks_after_the_others() {
        let worktrees = real_worktrees();
        let hold = worktrees.try_hold_worktree_creation(PATH).unwrap();
        let log = Mutex::new(Vec::new());
        let signal = CancellationToken::new();
        let create = |name: &'static str, signal: Option<CancellationToken>| {
            let (worktrees, log) = (&worktrees, &log);
            async move {
                let creation = |_| async {
                    log.lock().unwrap().push(name);
                    Ok(())
                };
                worktrees
                    .run_worktree_creation(PATH, signal.as_ref(), creation)
                    .await
                    .unwrap();
            }
        };
        let mut signaled = Box::pin(create("signaled", Some(signal)));
        let mut plain = Box::pin(create("plain", None));
        assert!((&mut signaled).now_or_never().is_none());
        assert!((&mut plain).now_or_never().is_none());
        let mut wait = Box::pin(worktrees.wait_for_worktree_creation(PATH));
        assert!((&mut wait).now_or_never().is_none());
        drop(hold);
        // The plain creation came before it.
        assert!((&mut wait).now_or_never().is_none());
        tokio::join!(signaled, plain);
        assert!(wait.await);
        assert_eq!(*log.lock().unwrap(), ["plain", "signaled"]);
    }

    #[tokio::test]
    async fn one_that_no_longer_waits_is_passed_over() {
        let worktrees = real_worktrees();
        let run =
            || worktrees.run_worktree_creation(PATH, None, |waited| async move { Ok(waited) });
        let hold = worktrees.try_hold_worktree_creation(PATH).unwrap();
        let mut gone = Box::pin(run());
        let mut handed = Box::pin(run());
        let mut last = Box::pin(run());
        for creation in [&mut gone, &mut handed, &mut last] {
            assert!(creation.now_or_never().is_none());
        }
        drop(gone);
        drop(hold);
        // This one was given the path and never looked.
        drop(handed);
        assert!(last.await.unwrap());
        assert!(!worktrees.is_worktree_creation_in_flight(PATH));
    }

    #[tokio::test]
    async fn one_called_off_while_it_waits_never_runs() {
        let worktrees = real_worktrees();
        let run = |signal: CancellationToken| {
            let worktrees = worktrees.clone();
            async move {
                let creation = |waited| async move { Ok(waited) };
                worktrees
                    .run_worktree_creation(PATH, Some(&signal), creation)
                    .await
            }
        };
        let signal = CancellationToken::new();
        signal.cancel();
        // Nothing to wait for, so nobody looks at the signal.
        assert!(!run(signal.clone()).await.unwrap());
        let hold = worktrees.try_hold_worktree_creation(PATH).unwrap();
        assert!(matches!(run(signal).await, Err(WorktreeError::Aborted(_))));
        let later = CancellationToken::new();
        let mut waiting = Box::pin(run(later.clone()));
        assert!((&mut waiting).now_or_never().is_none());
        // In the same moment as the path gets free.
        drop(hold);
        later.cancel();
        assert!(matches!(waiting.await, Err(WorktreeError::Aborted(_))));
        assert!(!worktrees.is_worktree_creation_in_flight(PATH));
    }

    #[tokio::test]
    async fn stops_the_script_of_a_path() {
        let worktrees = real_worktrees();
        assert!(!worktrees.abort_worktree_setup(PATH));
        let (first, second) = (CancellationToken::new(), CancellationToken::new());
        let first_setup = worktrees.register_background_setup(PATH, first.clone());
        let second_setup = worktrees.register_background_setup(PATH, second.clone());
        drop(first_setup);
        assert!(worktrees.abort_worktree_setup(PATH));
        assert!(second.is_cancelled() && !first.is_cancelled());
        drop(second_setup);
        assert!(!worktrees.abort_worktree_setup(PATH));
    }

    #[tokio::test]
    async fn only_windows_takes_two_cases_for_one_path() {
        for (platform, is_one) in [(Platform::Windows, true), (Platform::Linux, false)] {
            let worktrees = fake_worktrees_on(platform, FaultyDisk::default()).worktrees;
            let _hold = worktrees.try_hold_worktree_creation("/Repo/A");
            assert_eq!(worktrees.is_worktree_creation_in_flight("/repo/a/"), is_one);
        }
    }
}
