//! Writes what the engine knows of a session to a file, for whoever looks into it later (`snapshot-writer.ts`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use kangentic_activity_tracking::DebugSnapshots;
use kangentic_shared_types::ActivityStatsSnapshot;
use kangentic_workflows::agent::agent_app::Background;
use tokio::sync::watch;

#[cfg(test)]
#[path = "snapshot_writer_tests.rs"]
mod tests;

/// The folder of the snapshots. Each call may block.
pub trait SnapshotFiles: Send + Sync {
    /// Makes the folder and those above it.
    ///
    /// # Errors
    /// When the disk refuses.
    fn make_folder(&self, folder: &Path) -> io::Result<()>;

    /// Writes the text to a file beside it first, so that no reader sees half of it.
    ///
    /// # Errors
    /// When the disk refuses.
    fn replace(&self, file: &Path, text: &str) -> io::Result<()>;

    /// # Errors
    /// When the disk refuses, also because there is no such file.
    fn remove(&self, file: &Path) -> io::Result<()>;
}

/// The disk.
#[derive(Debug, Clone, Copy, Default)]
pub struct DiskSnapshotFiles;

impl SnapshotFiles for DiskSnapshotFiles {
    fn make_folder(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)
    }

    fn replace(&self, file: &Path, text: &str) -> io::Result<()> {
        let mut beside = file.as_os_str().to_owned();
        beside.push(".tmp");
        let beside = PathBuf::from(beside);
        std::fs::write(&beside, text)?;
        std::fs::rename(beside, file)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        std::fs::remove_file(file)
    }
}

/// `ActivitySnapshotWriter`: the newest snapshot of each session, as `<folder>/<session>.json`. While one is
/// written, only the last of those that come is kept. A failure is dropped, because only a debug view reads these.
pub struct ActivitySnapshotWriter {
    folder: PathBuf,
    files: Arc<dyn SnapshotFiles>,
    background: Rc<dyn Background>,
    is_folder_ready: Cell<bool>,
    pending: RefCell<HashMap<String, ActivityStatsSnapshot>>,
    /// The sessions whose snapshots are written now. The sender is dropped when that is done.
    writing: RefCell<HashMap<String, watch::Receiver<()>>>,
}

impl ActivitySnapshotWriter {
    #[must_use]
    pub fn new(
        folder: PathBuf,
        files: Arc<dyn SnapshotFiles>,
        background: Rc<dyn Background>,
    ) -> Rc<Self> {
        Rc::new(Self {
            folder,
            files,
            background,
            is_folder_ready: Cell::default(),
            pending: RefCell::default(),
            writing: RefCell::default(),
        })
    }

    pub fn write(self: &Rc<Self>, session_id: &str, snapshot: ActivityStatsSnapshot) {
        self.pending
            .borrow_mut()
            .insert(session_id.to_owned(), snapshot);
        if self.writing.borrow().contains_key(session_id) {
            return;
        }
        let (done, writing) = watch::channel(());
        self.writing
            .borrow_mut()
            .insert(session_id.to_owned(), writing);
        let (writer, session_id) = (self.clone(), session_id.to_owned());
        self.background.spawn(Box::pin(async move {
            // What the session does in this same moment is part of the first file.
            tokio::task::yield_now().await;
            writer.write_pending(&session_id).await;
            writer.writing.borrow_mut().remove(&session_id);
            drop(done);
        }));
    }

    /// Removes the session's file, once what is being written is there.
    pub async fn remove(&self, session_id: &str) {
        self.pending.borrow_mut().remove(session_id);
        let writing = self.writing.borrow().get(session_id).cloned();
        if let Some(writing) = writing {
            finished(writing).await;
        }
        if !self.is_folder_ready.get() {
            return;
        }
        let file = self.file_of(session_id);
        // It may never have been written.
        self.on_disk(move |files| files.remove(&file)).await;
    }

    /// Waits until nothing is left to write.
    pub async fn flush(&self) {
        loop {
            let writing: Vec<_> = self.writing.borrow().values().cloned().collect();
            if writing.is_empty() {
                return;
            }
            for writing in writing {
                finished(writing).await;
            }
        }
    }

    fn file_of(&self, session_id: &str) -> PathBuf {
        self.folder.join(format!("{session_id}.json"))
    }

    async fn write_pending(&self, session_id: &str) {
        loop {
            let next = self.pending.borrow_mut().remove(session_id);
            let Some(snapshot) = next else {
                return;
            };
            if !self.is_folder_ready.get() {
                let folder = self.folder.clone();
                if !self.on_disk(move |files| files.make_folder(&folder)).await {
                    continue;
                }
                self.is_folder_ready.set(true);
            }
            let file = self.file_of(session_id);
            self.on_disk(move |files| {
                let text = serde_json::to_string_pretty(&snapshot).map_err(io::Error::other)?;
                files.replace(&file, &text)
            })
            .await;
        }
    }

    /// Does the work on a thread that may block. Gives back whether it went well.
    async fn on_disk(
        &self,
        work: impl FnOnce(&dyn SnapshotFiles) -> io::Result<()> + Send + 'static,
    ) -> bool {
        let files = self.files.clone();
        let done = tokio::task::spawn_blocking(move || work(&*files)).await;
        matches!(done, Ok(Ok(())))
    }
}

/// Waits until the sender is dropped.
async fn finished(mut writing: watch::Receiver<()>) {
    while writing.changed().await.is_ok() {}
}

/// The writer for the folder of the moment. The setting that turns the snapshots on can change while the app runs.
pub struct SnapshotDumps {
    folder: Box<dyn Fn() -> Option<PathBuf>>,
    files: Arc<dyn SnapshotFiles>,
    background: Rc<dyn Background>,
    writer: RefCell<Option<Rc<ActivitySnapshotWriter>>>,
}

impl SnapshotDumps {
    /// `folder` is `debugDumpDir`. It answers `None` while the setting is off.
    #[must_use]
    pub fn new(
        folder: Box<dyn Fn() -> Option<PathBuf>>,
        files: Arc<dyn SnapshotFiles>,
        background: Rc<dyn Background>,
    ) -> Self {
        Self {
            folder,
            files,
            background,
            writer: RefCell::default(),
        }
    }
}

impl DebugSnapshots for SnapshotDumps {
    fn folder(&self) -> Option<PathBuf> {
        let folder = (self.folder)();
        if folder.is_none() {
            // A folder that is asked for again may be gone by then, so a new writer makes it.
            self.writer.take();
        }
        folder
    }

    fn write(&self, folder: &Path, session_id: &str, snapshot: ActivityStatsSnapshot) {
        let writer = {
            let mut writer = self.writer.borrow_mut();
            let same = writer.take().filter(|writer| writer.folder == folder);
            let same = same.unwrap_or_else(|| {
                ActivitySnapshotWriter::new(
                    folder.to_owned(),
                    self.files.clone(),
                    self.background.clone(),
                )
            });
            writer.insert(same).clone()
        };
        writer.write(session_id, snapshot);
    }
}
