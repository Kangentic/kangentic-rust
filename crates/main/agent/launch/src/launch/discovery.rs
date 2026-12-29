use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::watch;

use crate::bounded::bounded_wait;

/// How long a launch waits for what its CLI can do, before it goes on without.
pub const SPAWN_DISCOVERY_SETTLE: Duration = Duration::from_secs(8);

/// Ends when the read does: the read holds the other side and never sends.
type Running = watch::Receiver<()>;

/// Asks each CLI once what it can do, just before the first launch that needs to know. An adapter has one.
#[derive(Debug, Default)]
pub struct DiscoveryWarmup {
    /// By the path of the CLI, running or done. A failed read is not here, so the next launch asks again.
    reads: std::sync::Arc<Mutex<HashMap<String, Running>>>,
}

fn lock(reads: &Mutex<HashMap<String, Running>>) -> MutexGuard<'_, HashMap<String, Running>> {
    reads.lock().unwrap_or_else(PoisonError::into_inner)
}

impl DiscoveryWarmup {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Asks each CLI that was not asked yet, then waits for every read that still runs, at most `timeout`. A
    /// read that takes longer goes on. Has to be called inside a tokio runtime.
    pub async fn settle<Read, Answer, Failure>(
        &self,
        cli_paths: &[String],
        mut discover: impl FnMut(&str) -> Read,
        timeout: Duration,
    ) where
        Read: Future<Output = Result<Answer, Failure>> + Send + 'static,
        Answer: Send,
        Failure: Send,
    {
        let running: Vec<Running> = {
            let mut reads = lock(&self.reads);
            for cli_path in cli_paths {
                if !reads.contains_key(cli_path) {
                    let read = self.start(cli_path, discover(cli_path));
                    reads.insert(cli_path.clone(), read);
                }
            }
            let is_running = |read: &&Running| read.has_changed().is_ok();
            reads.values().filter(is_running).cloned().collect()
        };
        let all_ended = async {
            for mut read in running {
                // An error means that the read is over, which is what this waits for.
                let _ = read.changed().await;
            }
        };
        bounded_wait(all_ended, timeout).await;
    }

    fn start<Answer, Failure>(
        &self,
        cli_path: &str,
        read: impl Future<Output = Result<Answer, Failure>> + Send + 'static,
    ) -> Running {
        let (end, running) = watch::channel(());
        let (reads, cli_path, this_read) =
            (self.reads.clone(), cli_path.to_owned(), running.clone());
        tokio::spawn(async move {
            // Dropped last, also when the read panics.
            let _end = end;
            let has_failed = read.await.is_err();
            let mut reads = lock(&reads);
            let is_this_read = |held: &Running| held.same_channel(&this_read);
            if has_failed && reads.get(&cli_path).is_some_and(is_this_read) {
                reads.remove(&cli_path);
            }
        });
        running
    }

    /// Lets the next launch ask again, for when the CLI may be another one now.
    pub fn reset(&self) {
        lock(&self.reads).clear();
    }
}
