//! Folders that are not on the disk.

use std::collections::BTreeSet;
use std::io;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

/// Knows folders, and refuses all else.
pub struct Folders(Mutex<BTreeSet<String>>, AtomicBool);

impl Folders {
    pub fn new(folders: impl IntoIterator<Item = String>) -> Self {
        Self(
            Mutex::new(folders.into_iter().collect()),
            AtomicBool::new(false),
        )
    }

    /// From here on no temporary folder can be made.
    pub fn fill_up(&self) {
        self.1.store(true, Ordering::Relaxed);
    }
}

fn refuse<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Files for Folders {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        if !self.0.lock().unwrap().contains(path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        Ok(FileStat {
            kind: EntryKind::Directory,
            size: 0,
            modified_ns: 0,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path).map(|_| path.to_owned())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.0.lock().unwrap().insert(path.to_owned());
        Ok(())
    }

    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        if self.1.load(Ordering::Relaxed) {
            return Err(io::Error::other("no space left on the device"));
        }
        let mut folders = self.0.lock().unwrap();
        let folder = format!("{prefix}{}", folders.len());
        folders.insert(folder.clone());
        Ok(folder)
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        self.0.lock().unwrap().remove(path);
        Ok(())
    }

    fn is_executable(&self, _: &str) -> bool {
        false
    }

    fn link_stat(&self, _: &str) -> io::Result<FileStat> {
        refuse()
    }

    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        refuse()
    }

    fn read(&self, _: &str) -> io::Result<Vec<u8>> {
        refuse()
    }

    fn read_start(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        refuse()
    }

    fn names_in(&self, _: &str) -> io::Result<Vec<String>> {
        refuse()
    }

    fn write(&self, _: &str, _: &[u8]) -> io::Result<()> {
        refuse()
    }

    fn copy(&self, _: &str, _: &str) -> io::Result<()> {
        refuse()
    }

    fn rename(&self, _: &str, _: &str) -> io::Result<()> {
        refuse()
    }

    fn remove_file(&self, _: &str) -> io::Result<()> {
        refuse()
    }

    fn remove_directory(&self, _: &str) -> io::Result<()> {
        refuse()
    }

    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        refuse()
    }

    fn make_private(&self, _: &str) -> io::Result<()> {
        refuse()
    }
}
