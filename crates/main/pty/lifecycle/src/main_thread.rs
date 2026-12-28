//! What the code of the app's main thread runs on: its timers, its tasks and the disk.
//!
//! The original is JavaScript on one thread, and between two of its `await`s nothing else runs. Here the same
//! code is futures that stay on one thread, so it holds its state in `Rc` and `Cell` and takes no lock. Work
//! that blocks, such as a read, goes to another thread and its answer comes back to this one.

use std::io;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use futures_util::future::LocalBoxFuture;
use kangentic_activity_tracking::{Timers, local_time};
use kangentic_agent_common::files::{Files, SystemFiles};
use tokio::sync::oneshot;

use crate::readers::file_watcher::FileWatches;

/// Runs futures on the main thread, and blocking work off it.
pub trait Tasks {
    /// Runs the future on this thread, after the call that started it has returned.
    fn spawn(&self, task: LocalBoxFuture<'static, ()>);

    /// Runs the work on another thread, at once.
    fn off_main(&self, work: Box<dyn FnOnce() + Send>);
}

/// [`Tasks`] of tokio. The main thread has to be inside a `LocalSet`.
#[derive(Debug, Clone, Copy, Default)]
pub struct TokioTasks;

impl Tasks for TokioTasks {
    fn spawn(&self, task: LocalBoxFuture<'static, ()>) {
        tokio::task::spawn_local(task);
    }

    fn off_main(&self, work: Box<dyn FnOnce() + Send>) {
        tokio::task::spawn_blocking(work);
    }
}

/// The disk, with what [`Files`] has no function for.
pub trait SessionFiles: Files {
    /// `length` bytes from the byte `from`. What the file no longer has reads as zeros, as it does in the
    /// original, which reads into a buffer of that length.
    ///
    /// # Errors
    /// When the file cannot be opened or read.
    fn read_at(&self, path: &str, from: u64, length: u64) -> io::Result<Vec<u8>>;

    /// Adds to the end of the file in one write, and creates it when it is not there.
    ///
    /// # Errors
    /// When the file cannot be opened or written.
    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()>;

    /// Writes the whole file. One that is new can be read by its owner alone, where the system has such modes.
    ///
    /// # Errors
    /// When the file cannot be opened or written.
    fn write_for_owner(&self, path: &str, contents: &[u8]) -> io::Result<()>;
}

impl SessionFiles for SystemFiles {
    fn read_at(&self, path: &str, from: u64, length: u64) -> io::Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};

        let mut file = std::fs::File::open(path)?;
        file.seek(SeekFrom::Start(from))?;
        let mut contents = Vec::new();
        file.take(length).read_to_end(&mut contents)?;
        contents.resize(usize::try_from(length).unwrap_or(usize::MAX), 0);
        Ok(contents)
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        use std::io::Write;

        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(path)?;
        file.write_all(contents)
    }

    fn write_for_owner(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        use std::io::Write;

        let mut options = std::fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(path)?.write_all(contents)
    }
}

/// `stat.mtimeMs`
#[expect(
    clippy::cast_precision_loss,
    reason = "Node gives the same rounded number"
)]
pub(crate) fn modified_ms(modified_ns: i128) -> f64 {
    modified_ns as f64 / 1e6
}

/// `new Date(time).toISOString()`, for a time the clock gave.
pub(crate) fn iso_text(time_ms: f64) -> String {
    local_time::iso_text(time_ms).unwrap_or_default()
}

/// Everything above, for the code that needs it.
#[derive(Clone)]
pub struct MainThread {
    pub timers: Rc<Timers>,
    pub tasks: Rc<dyn Tasks>,
    pub files: Arc<dyn SessionFiles>,
    pub watches: Rc<dyn FileWatches>,
}

impl MainThread {
    pub fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        self.tasks.spawn(Box::pin(task));
    }

    /// Works with the disk on another thread. It starts at once, and not when the answer is awaited.
    pub fn with_files<T: Send + 'static>(
        &self,
        work: impl FnOnce(&dyn SessionFiles) -> T + Send + 'static,
    ) -> impl Future<Output = T> + 'static {
        let (answer, answered) = oneshot::channel();
        let files = self.files.clone();
        self.tasks.off_main(Box::new(move || {
            // Nobody waits any more when this fails.
            let _ = answer.send(work(&*files));
        }));
        async move {
            match answered.await {
                Ok(value) => value,
                // The work never ran, which only happens while the app ends.
                Err(_) => std::future::pending().await,
            }
        }
    }

    /// `await new Promise((resolve) => setTimeout(resolve, delay))`
    pub async fn sleep(&self, delay: Duration) {
        let (wake, woken) = oneshot::channel();
        self.timers.after(delay, move || {
            let _ = wake.send(());
        });
        let _ = woken.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_from_the_middle_of_a_file_and_fills_what_is_gone_with_zeros() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("events.jsonl");
        std::fs::write(&path, "0123456789").unwrap();
        let path = path.to_str().unwrap();
        assert_eq!(SystemFiles.read_at(path, 3, 4).unwrap(), b"3456");
        assert_eq!(SystemFiles.read_at(path, 8, 4).unwrap(), b"89\0\0");
        assert_eq!(SystemFiles.read_at(path, 20, 2).unwrap(), b"\0\0");
        assert!(SystemFiles.read_at("no/such/file", 0, 1).is_err());
    }

    #[test]
    fn adds_to_a_file_and_creates_one_but_no_folder() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("events.jsonl");
        for text in ["one\n", "two\n"] {
            SystemFiles
                .append(path.to_str().unwrap(), text.as_bytes())
                .unwrap();
        }
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
        assert!(SystemFiles.append("no/such/file", b"").is_err());
    }

    /// "writes the launcher readable by its owner alone" of `session-spawn-flow.test.ts`
    #[test]
    fn writes_a_file_for_its_owner() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("launch.sh");
        for text in ["a longer text", "short"] {
            SystemFiles
                .write_for_owner(path.to_str().unwrap(), text.as_bytes())
                .unwrap();
            assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
