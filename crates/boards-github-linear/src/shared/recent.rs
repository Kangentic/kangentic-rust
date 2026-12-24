//! Keeps what was just read for a few seconds.
//!
//! A look for new items asks a source twice in a row: once for the items, and once for the ids of
//! everything it has. Both should see the same, and a slow source should be read once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt as _;
use futures_util::future::{BoxFuture, Shared};

use super::in_order::lock;
use crate::error::BoardError;

/// How long a read answers for, from its start.
const REUSE: Duration = Duration::from_secs(5);

type Reading<T> = Shared<BoxFuture<'static, Result<Arc<T>, BoardError>>>;

/// The reads of the last seconds, by what was read. A read that failed is not kept.
pub(crate) struct Recent<T>(Arc<Mutex<HashMap<String, Reading<T>>>>);

impl<T> Default for Recent<T> {
    fn default() -> Self {
        Self(Arc::default())
    }
}

impl<T: Send + Sync + 'static> Recent<T> {
    /// The read of the last seconds, or a new one.
    pub(crate) async fn get_or_read(
        &self,
        key: &str,
        read: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Result<Arc<T>, BoardError> {
        let recent = lock(&self.0).get(key).cloned();
        match recent {
            Some(reading) => self.finish(key, reading).await,
            None => self.read(key, read).await,
        }
    }

    /// A new read, which the next [`get_or_read`](Self::get_or_read) answers with.
    pub(crate) async fn read(
        &self,
        key: &str,
        read: impl Future<Output = Result<T, BoardError>> + Send + 'static,
    ) -> Result<Arc<T>, BoardError> {
        let reading = read.map(|read| read.map(Arc::new)).boxed().shared();
        lock(&self.0).insert(key.to_owned(), reading.clone());
        let (recent, ending) = (Self(self.0.clone()), (key.to_owned(), reading.clone()));
        tokio::spawn(async move {
            tokio::time::sleep(REUSE).await;
            recent.forget(&ending.0, &ending.1);
        });
        self.finish(key, reading).await
    }

    async fn finish(&self, key: &str, reading: Reading<T>) -> Result<Arc<T>, BoardError> {
        let read = reading.clone().await;
        if read.is_err() {
            self.forget(key, &reading);
        }
        read
    }

    /// Drops this read, unless a newer one took its place.
    fn forget(&self, key: &str, reading: &Reading<T>) {
        let mut recent = lock(&self.0);
        if recent.get(key).is_some_and(|current| current.ptr_eq(reading)) {
            recent.remove(key);
        }
    }
}
