//! Keeps what was just read for a few seconds.
//!
//! A look for new items asks a source twice in a row: once for the items, and once for the ids of
//! everything it has. Both should see the same, and a slow source should be read once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};

use super::in_order::{lock, unfinished};
use crate::error::BoardError;

/// How long a read answers for, from its start.
const REUSE: Duration = Duration::from_secs(5);

type Reading<T> = Shared<BoxFuture<'static, Result<Arc<T>, BoardError>>>;

struct Reads<T> {
    /// Each with its number, which tells it from a later one of the same.
    by_key: HashMap<String, (u64, Reading<T>)>,
    started: u64,
}

/// The reads of the last seconds, by what was read. A read that failed is not kept.
pub struct Recent<T>(Arc<Mutex<Reads<T>>>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(Reads {
            by_key: HashMap::new(),
            started: 0,
        })))
    }
}

impl<T: Send + Sync + 'static> Recent<T> {
    /// The read of the last seconds, or a new one.
    pub async fn get_or_read(
        &self,
        key: &str,
        read: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Result<Arc<T>, BoardError> {
        let reading = {
            let mut reads = lock(&self.0);
            match reads.by_key.get(key) {
                Some((_, reading)) => reading.clone(),
                None => self.start(&mut reads, key, read),
            }
        };
        reading.await
    }

    /// A new read, which the next [`get_or_read`](Self::get_or_read) answers with.
    pub async fn read(
        &self,
        key: &str,
        read: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Result<Arc<T>, BoardError> {
        let reading = self.start(&mut lock(&self.0), key, read);
        reading.await
    }

    /// Starts a read, which goes on to its end also when nobody waits for it any more.
    fn start(
        &self,
        reads: &mut Reads<T>,
        key: &str,
        read: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Reading<T> {
        reads.started += 1;
        let number = reads.started;
        let forget = {
            let (recent, key) = (self.0.clone(), key.to_owned());
            // A newer read may have taken its place.
            move || {
                let mut reads = lock(&recent);
                if reads
                    .by_key
                    .get(&key)
                    .is_some_and(|(current, _)| *current == number)
                {
                    reads.by_key.remove(&key);
                }
            }
        };
        let forget_failed = forget.clone();
        let running = tokio::spawn(async move {
            let read = read.await;
            if read.is_err() {
                forget_failed();
            }
            read.map(Arc::new)
        });
        tokio::spawn(async move {
            tokio::time::sleep(REUSE).await;
            forget();
        });
        let reading = running
            .map(|read| read.unwrap_or_else(|error| Err(unfinished(&error))))
            .boxed()
            .shared();
        reads
            .by_key
            .insert(key.to_owned(), (number, reading.clone()));
        reading
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[derive(Default)]
    struct Source {
        recent: Recent<u32>,
        reads: Arc<AtomicU32>,
    }

    impl Source {
        /// A read that takes this long and answers with its number.
        fn read(
            &self,
            delay: u64,
        ) -> impl Future<Output = Result<u32, BoardError>> + Send + 'static {
            let reads = self.reads.clone();
            async move {
                let number = reads.fetch_add(1, Ordering::SeqCst) + 1;
                tokio::time::sleep(Duration::from_millis(delay)).await;
                Ok(number)
            }
        }

        async fn ask(&self) -> u32 {
            *self
                .recent
                .get_or_read("key", self.read(100))
                .await
                .unwrap()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn callers_at_once_share_one_read() {
        let source = Source::default();
        assert_eq!(tokio::join!(source.ask(), source.ask()), (1, 1));
        assert_eq!(source.reads.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_read_goes_on_when_its_caller_is_gone() {
        let source = Source::default();
        let left = tokio::time::timeout(Duration::from_millis(50), source.ask()).await;
        assert!(left.is_err());
        tokio::time::sleep(Duration::from_millis(60)).await;
        let begun = tokio::time::Instant::now();
        assert_eq!((source.ask().await, begun.elapsed()), (1, Duration::ZERO));
        // Nobody waits for this one, and it is forgotten all the same.
        let failing = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            Err(BoardError::refusal("no"))
        };
        let left = tokio::time::timeout(
            Duration::from_millis(50),
            source.recent.read("key", failing),
        )
        .await;
        assert!(left.is_err());
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(source.ask().await, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn the_end_of_an_old_read_leaves_a_newer_one_alone() {
        let source = Source::default();
        assert_eq!(source.ask().await, 1);
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(*source.recent.read("key", source.read(0)).await.unwrap(), 2);
        tokio::time::sleep(Duration::from_secs(4)).await;
        assert_eq!(source.ask().await, 2);
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(source.ask().await, 3);
    }
}
