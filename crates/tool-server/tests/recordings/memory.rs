//! The files of a case, in memory. A backslash in a path counts as a slash.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

use crate::world::lock;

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
            modified_ns: 0,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = lock(&self.0);
        match files.get(&key(path)) {
            Some(contents) => Ok(contents.clone()),
            None if names_under(&files, path).is_some() => Err(io::Error::from(io::ErrorKind::IsADirectory)),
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

    // The tools use none of these.

    fn link_stat(&self, _: &str) -> io::Result<FileStat> {
        unused()
    }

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

    fn remove_tree(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn create_directories(&self, _: &str) -> io::Result<()> {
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
