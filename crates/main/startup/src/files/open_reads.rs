//! The files this app reads right now (`open-reads.ts`).
//!
//! Windows refuses to put a file in the place of one that is open, and the reader can be the app itself. A writer
//! therefore asks here first, and waits for the reads to end.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kangentic_agent_common::Platform;
use kangentic_agent_common::shared::path_containment::comparable;
use kangentic_config::outside::{Later, OpenReads as AskOpenReads};
use tokio::sync::watch;

use crate::lock;

/// A read on a drive that stopped answering may never end. The write is then tried anyway.
const OPEN_READ_WAIT: Duration = Duration::from_secs(5);

/// Reads a file. It may block.
pub trait FileReads: Send + Sync {
    /// # Errors
    /// When the disk refuses.
    fn read(&self, path: &Path) -> io::Result<Vec<u8>>;
}

/// This computer's files.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalReads;

impl FileReads for LocalReads {
    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        std::fs::read(path)
    }
}

/// How many reads each file has. A file with none has no entry.
type Counts = Arc<Mutex<HashMap<String, watch::Sender<usize>>>>;

/// Counts one read for as long as it lives.
struct Reading {
    counts: Counts,
    key: String,
}

impl Reading {
    fn start(counts: &Counts, key: String) -> Self {
        lock(counts)
            .entry(key.clone())
            .or_insert_with(|| watch::Sender::new(0))
            .send_modify(|count| *count += 1);
        Self {
            counts: counts.clone(),
            key,
        }
    }
}

impl Drop for Reading {
    fn drop(&mut self) {
        let mut counts = lock(&self.counts);
        let Some(count) = counts.get(&self.key) else {
            return;
        };
        count.send_modify(|count| *count -= 1);
        if *count.borrow() == 0 {
            counts.remove(&self.key);
        }
    }
}

/// None when nobody reads the file.
fn subscribed(counts: &Counts, key: &str) -> Option<watch::Receiver<usize>> {
    lock(counts).get(key).map(watch::Sender::subscribe)
}

pub struct OpenReads {
    platform: Platform,
    files: Arc<dyn FileReads>,
    counts: Counts,
}

impl OpenReads {
    #[must_use]
    pub fn new(platform: Platform, files: Arc<dyn FileReads>) -> Self {
        Self {
            platform,
            files,
            counts: Counts::default(),
        }
    }

    /// One entry for a file, however its path is written: `C:\p\x` and `c:/p/X` are the same file on Windows.
    fn key(&self, path: &Path) -> String {
        comparable(&path.to_string_lossy(), self.platform)
    }
}

impl AskOpenReads for OpenReads {
    /// The read counts from this call on. Its count is gone before the caller has the content, so the caller may write
    /// the file it just read.
    fn read_tracked(&self, path: &Path) -> Later<io::Result<Vec<u8>>> {
        let reading = Reading::start(&self.counts, self.key(path));
        let (files, path): (_, PathBuf) = (self.files.clone(), path.to_path_buf());
        Box::pin(async move {
            let read = tokio::task::spawn_blocking(move || {
                let content = files.read(&path);
                drop(reading);
                content
            });
            read.await
                .unwrap_or_else(|error| Err(io::Error::other(error)))
        })
    }

    fn is_rename_blocked(&self, path: &Path) -> bool {
        self.platform.is_windows() && lock(&self.counts).contains_key(&self.key(path))
    }

    fn blocking_rename(&self, path: &Path) -> Option<Later<()>> {
        if !self.is_rename_blocked(path) {
            return None;
        }
        let (counts, key) = (self.counts.clone(), self.key(path));
        Some(Box::pin(async move {
            // Asked again after each wait, since another reader may have opened the file meanwhile.
            let closed = async {
                while let Some(mut count) = subscribed(&counts, &key) {
                    drop(count.wait_for(|count| *count == 0).await);
                }
            };
            // When the time is up, the write is tried anyway.
            let _ = tokio::time::timeout(OPEN_READ_WAIT, closed).await;
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use tokio::time::Instant;

    /// Each read waits until the test ends it. They are told apart by the spelling of the path, because the threads
    /// that read may start in any order.
    #[derive(Default)]
    struct HeldReads(Mutex<HashMap<PathBuf, mpsc::Receiver<io::Result<Vec<u8>>>>>);

    impl HeldReads {
        fn hold(&self, path: &Path) -> mpsc::Sender<io::Result<Vec<u8>>> {
            let (end, held) = mpsc::channel();
            self.0.lock().unwrap().insert(path.to_path_buf(), held);
            end
        }
    }

    impl FileReads for HeldReads {
        fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
            let held = self.0.lock().unwrap().remove(path).unwrap();
            held.recv()
                .unwrap_or_else(|_| Err(io::ErrorKind::NotFound.into()))
        }
    }

    fn reads(platform: Platform) -> (Arc<HeldReads>, OpenReads) {
        let held = Arc::new(HeldReads::default());
        (held.clone(), OpenReads::new(platform, held))
    }

    async fn started(
        read: Later<io::Result<Vec<u8>>>,
    ) -> tokio::task::JoinHandle<io::Result<Vec<u8>>> {
        let read = tokio::spawn(read);
        tokio::task::yield_now().await;
        read
    }

    #[tokio::test]
    async fn waits_for_every_read_of_the_file() {
        let (held, reads) = reads(Platform::Windows);
        let path = Path::new(r"C:\project\config.json");
        let fails = held.hold(path);
        let first = started(reads.read_tracked(path)).await;
        let other_spelling = Path::new("c:/project/CONFIG.json");
        assert!(reads.is_rename_blocked(other_spelling));
        assert!(!reads.is_rename_blocked(Path::new(r"C:\project\other.json")));
        let mut wait = tokio::spawn(reads.blocking_rename(other_spelling).unwrap());

        let later = held.hold(other_spelling);
        let second = started(reads.read_tracked(other_spelling)).await;
        fails.send(Err(io::ErrorKind::NotFound.into())).unwrap();
        assert!(first.await.unwrap().is_err());
        assert!(reads.is_rename_blocked(other_spelling));
        assert!(
            tokio::time::timeout(Duration::from_millis(30), &mut wait)
                .await
                .is_err()
        );

        later.send(Ok(b"{}".to_vec())).unwrap();
        assert_eq!(second.await.unwrap().unwrap(), b"{}");
        wait.await.unwrap();
        assert!(!reads.is_rename_blocked(other_spelling));
    }

    #[tokio::test]
    async fn waits_for_a_read_that_began_before_it_woke_up() {
        let (_, reads) = reads(Platform::Windows);
        let path = Path::new(r"C:\project\config.json");
        let first = reads.read_tracked(path);
        let wait = tokio::spawn(reads.blocking_rename(path).unwrap());
        tokio::task::yield_now().await;
        drop(first);
        let second = reads.read_tracked(path);
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        assert!(!wait.is_finished());
        drop(second);
        wait.await.unwrap();
    }

    #[tokio::test]
    async fn lets_the_reader_write_as_soon_as_it_has_the_text() {
        let (held, reads) = reads(Platform::Windows);
        let path = Path::new(r"C:\project\config.json");
        held.hold(path).send(Ok(Vec::new())).unwrap();
        reads.read_tracked(path).await.unwrap();
        assert!(reads.blocking_rename(path).is_none());
    }

    #[tokio::test]
    async fn counts_a_read_from_the_call_and_forgets_one_nobody_waited_for() {
        let (_, reads) = reads(Platform::Windows);
        let path = Path::new(r"C:\project\config.json");
        let read = reads.read_tracked(path);
        assert!(reads.is_rename_blocked(path));
        drop(read);
        assert!(!reads.is_rename_blocked(path));
    }

    #[tokio::test(start_paused = true)]
    async fn stops_waiting_for_a_read_that_never_ends() {
        let (_, reads) = reads(Platform::Windows);
        let path = Path::new(r"C:\project\config.json");
        let _never_polled = reads.read_tracked(path);
        let before = Instant::now();
        reads.blocking_rename(path).unwrap().await;
        assert_eq!(before.elapsed(), OPEN_READ_WAIT);
    }

    #[tokio::test]
    async fn never_holds_a_write_back_off_windows() {
        for platform in [Platform::Linux, Platform::MacOs] {
            let (_, reads) = reads(platform);
            let path = Path::new("/project/config.json");
            let _read = reads.read_tracked(path);
            assert!(!reads.is_rename_blocked(path));
            assert!(reads.blocking_rename(path).is_none());
        }
    }
}
