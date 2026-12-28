//! The files of a case, in memory. A backslash in a path counts as a slash.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Mutex;

use jiff::Timestamp;
use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_browser_cdp::{ShotFile, ShotFiles};

use crate::world::lock;

/// When every file was written: as 2026 began, the way the recorder has it.
const WRITTEN_MS: i64 = 1_767_225_600_000;

pub struct MemoryFiles(Mutex<BTreeMap<String, Vec<u8>>>);

fn key(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.trim_end_matches('/') {
        "" => path,
        trimmed => trimmed.to_owned(),
    }
}

/// The names under a folder, or `None` when there is no such folder.
fn names_under(files: &BTreeMap<String, Vec<u8>>, folder: &str) -> Option<Vec<String>> {
    let start = format!("{}/", key(folder).trim_end_matches('/'));
    let inside = files.keys().filter_map(|path| path.strip_prefix(&start));
    let names: BTreeSet<_> = inside.filter_map(|path| path.split('/').next()).collect();
    (!names.is_empty()).then(|| names.into_iter().map(str::to_owned).collect())
}

fn missing() -> io::Error {
    io::Error::from(io::ErrorKind::NotFound)
}

fn unused<T>() -> io::Result<T> {
    Err(io::Error::from(io::ErrorKind::Unsupported))
}

impl MemoryFiles {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (key(path), text.clone().into_bytes()));
        Self(Mutex::new(files.collect()))
    }

    /// The files as a recording has them.
    pub fn all(&self) -> BTreeMap<String, String> {
        let text = |contents: &Vec<u8>| String::from_utf8_lossy(contents).into_owned();
        let files = lock(&self.0);
        files
            .iter()
            .map(|(path, contents)| (path.clone(), text(contents)))
            .collect()
    }

    fn remove_under(&self, folder: &str) {
        let start = format!("{}/", key(folder));
        lock(&self.0).retain(|path, _| !path.starts_with(&start));
    }
}

impl Files for MemoryFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let files = lock(&self.0);
        let (kind, size) = match files.get(&key(path)) {
            Some(contents) => (EntryKind::File, contents.len()),
            None if names_under(&files, path).is_some() => (EntryKind::Directory, 0),
            None => return Err(missing()),
        };
        Ok(FileStat {
            kind,
            size: u64::try_from(size).unwrap(),
            modified_ns: i128::from(WRITTEN_MS) * 1_000_000,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = lock(&self.0);
        match files.get(&key(path)) {
            Some(contents) => Ok(contents.clone()),
            None if names_under(&files, path).is_some() => {
                Err(io::Error::from(io::ErrorKind::IsADirectory))
            }
            None => Err(missing()),
        }
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        names_under(&lock(&self.0), directory).ok_or_else(missing)
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        lock(&self.0).insert(key(path), contents.to_vec());
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let mut files = lock(&self.0);
        let contents = files.remove(&key(from)).ok_or_else(missing)?;
        files.insert(key(to), contents);
        Ok(())
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        self.remove_under(path);
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        if lock(&self.0).contains_key(&key(path)) {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        Ok(())
    }

    // The tools use none of these.

    fn real_path(&self, _: &str) -> io::Result<String> {
        unused()
    }

    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        unused()
    }

    fn is_executable(&self, _: &str) -> bool {
        false
    }

    fn read_start(&self, _: &str, _: usize) -> io::Result<Vec<u8>> {
        unused()
    }

    fn copy(&self, _: &str, _: &str) -> io::Result<()> {
        unused()
    }

    fn remove_file(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn remove_directory(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn create_private_directory(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn make_private(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn create_temp_directory(&self, _: &str) -> io::Result<String> {
        unused()
    }
}

impl ShotFiles for MemoryFiles {
    fn create_folder(&self, folder: &Path) -> io::Result<()> {
        self.create_directories(&folder.to_string_lossy())
    }

    fn files(&self, folder: &Path) -> io::Result<Vec<ShotFile>> {
        let folder = key(&folder.to_string_lossy());
        let files = lock(&self.0);
        let names = names_under(&files, &folder).unwrap_or_default();
        let plain = names
            .into_iter()
            .filter(|name| files.contains_key(&format!("{folder}/{name}")));
        let found = plain.map(|name| ShotFile {
            name: name.into(),
            modified: Timestamp::from_millisecond(WRITTEN_MS).unwrap(),
        });
        Ok(found.collect())
    }

    fn write(&self, file: &Path, bytes: &[u8]) -> io::Result<()> {
        Files::write(self, &file.to_string_lossy(), bytes)
    }

    fn remove(&self, file: &Path) -> io::Result<()> {
        let removed = lock(&self.0).remove(&key(&file.to_string_lossy()));
        removed.map(drop).ok_or_else(missing)
    }

    fn remove_folder(&self, folder: &Path) -> io::Result<()> {
        self.remove_tree(&folder.to_string_lossy())
    }

    /// The first number of the recorder's count. No case takes a second.
    fn random(&self) -> [u8; 3] {
        [0, 0, 1]
    }
}
