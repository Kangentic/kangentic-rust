//! Files in memory.

use std::collections::BTreeMap;
use std::io;
use std::sync::Mutex;

use kangentic_agent_launch::disk::{Disk, EntryKind, FileStat, OpenFile};
use kangentic_port_fixtures::Case;

/// The time the recorder gives every file: 2026-01-01.
pub const RECORDED_AT_MS: i64 = 1_767_225_600_000;

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    changed_at_ms: i64,
    inode: u64,
}

#[derive(Debug, Default)]
pub struct FakeDisk {
    files: Mutex<BTreeMap<String, FakeFile>>,
}

impl FakeDisk {
    /// The files the original found.
    pub fn of(case: &Case) -> Self {
        let disk = Self::default();
        for (path, text) in case.files() {
            disk.put(path, text);
        }
        disk
    }

    pub fn put(&self, path: &str, bytes: impl AsRef<[u8]>) {
        self.put_at(path, bytes, RECORDED_AT_MS, 1);
    }

    pub fn put_at(&self, path: &str, bytes: impl AsRef<[u8]>, changed_at_ms: i64, inode: u64) {
        let file = FakeFile {
            bytes: bytes.as_ref().to_vec(),
            changed_at_ms,
            inode,
        };
        self.files.lock().unwrap().insert(path.to_owned(), file);
    }

    pub fn remove(&self, path: &str) {
        self.files.lock().unwrap().remove(path);
    }

    fn file(&self, path: &str) -> io::Result<FakeFile> {
        let files = self.files.lock().unwrap();
        files.get(path).cloned().ok_or_else(missing)
    }
}

fn missing() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

impl OpenFile for FakeFile {
    fn size(&self) -> io::Result<u64> {
        Ok(self.bytes.len() as u64)
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        let start = usize::try_from(position).unwrap().min(self.bytes.len());
        let end = start.saturating_add(length).min(self.bytes.len());
        Ok(self.bytes[start..end].to_vec())
    }
}

impl Disk for FakeDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        if let Ok(file) = self.file(path) {
            return Ok(FileStat {
                kind: EntryKind::File,
                size: file.bytes.len() as u64,
                modified_ns: i128::from(file.changed_at_ms) * 1_000_000,
                inode: file.inode,
            });
        }
        self.entries_in(path).map(|_| FileStat {
            kind: EntryKind::Directory,
            size: 0,
            modified_ns: i128::from(RECORDED_AT_MS) * 1_000_000,
            inode: 0,
        })
    }

    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        Ok(Box::new(self.file(path)?))
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        self.file(path).map(|file| file.bytes)
    }

    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>> {
        let files = self.files.lock().unwrap();
        let start = format!("{}/", folder.trim_end_matches('/'));
        let mut entries: Vec<(String, EntryKind)> = files
            .keys()
            .filter_map(|path| path.strip_prefix(&start))
            .map(|rest| match rest.split_once('/') {
                Some((name, _)) => (name.to_owned(), EntryKind::Directory),
                None => (rest.to_owned(), EntryKind::File),
            })
            .collect();
        entries.sort_by(|left, right| left.0.cmp(&right.0));
        entries.dedup();
        if entries.is_empty() {
            return Err(missing());
        }
        Ok(entries)
    }
}
