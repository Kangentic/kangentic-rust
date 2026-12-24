//! Files in memory, started from the ones a recording holds. A backslash in a path counts as a slash, as it
//! does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use super::{EntryKind, FileIdentity, FileStat, Files};
use crate::lock;

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    directories: BTreeSet<String>,
    /// A path that leads somewhere else.
    links: BTreeMap<String, String>,
    unreadable: BTreeSet<String>,
    asked: Vec<String>,
    made: u32,
}

impl Entries {
    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        let below = format!("{path}/");
        let holds = |entry: &String| entry.starts_with(&below);
        if self.files.contains_key(path) {
            Ok(EntryKind::File)
        } else if self.directories.contains(path)
            || self.files.keys().any(holds)
            || self.directories.iter().any(holds)
        {
            Ok(EntryKind::Directory)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }

    fn stat(&self, path: &str) -> io::Result<FileStat> {
        Ok(FileStat {
            kind: self.kind(path)?,
            size: self.files.get(path).map_or(0, |contents| contents.len() as u64),
            // The time the recorder gives every file.
            modified_ns: 1_767_225_600_000_000_000,
            inode: 0,
            owner: None,
        })
    }

    fn put(&mut self, path: String, contents: Vec<u8>) -> io::Result<()> {
        if let Some((parent, _)) = path.rsplit_once('/').filter(|(parent, _)| !parent.is_empty()) {
            self.kind(parent)?;
        }
        self.files.insert(path, contents);
        Ok(())
    }
}

/// Files in memory.
#[derive(Default)]
pub struct MemoryFiles {
    entries: Mutex<Entries>,
}

fn key(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.trim_end_matches('/') {
        "" => path,
        trimmed => trimmed.to_owned(),
    }
}

impl MemoryFiles {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (key(path), text.clone().into_bytes()));
        Self {
            entries: Mutex::new(Entries {
                files: files.collect(),
                ..Entries::default()
            }),
        }
    }

    /// Every file, path to text, for `Case::assert_files`.
    pub fn left(&self) -> BTreeMap<String, String> {
        let entries = lock(&self.entries);
        let text = |(path, contents): (&String, &Vec<u8>)| {
            (path.clone(), String::from_utf8_lossy(contents).into_owned())
        };
        entries.files.iter().map(text).collect()
    }

    /// Every path [`Files::stat`] was asked for.
    pub fn asked(&self) -> Vec<String> {
        lock(&self.entries).asked.clone()
    }

    pub fn refuse_to_read(&self, path: &str) {
        lock(&self.entries).unreadable.insert(key(path));
    }

    pub fn link(&self, path: &str, target: &str) {
        lock(&self.entries).links.insert(key(path), key(target));
    }

    fn follow(&self, path: &str) -> String {
        let path = key(path);
        lock(&self.entries).links.get(&path).cloned().unwrap_or(path)
    }
}

impl Files for MemoryFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        lock(&self.entries).asked.push(key(path));
        let path = self.follow(path);
        lock(&self.entries).stat(&path)
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        let entries = lock(&self.entries);
        if entries.links.contains_key(&key(path)) {
            return Ok(FileStat {
                kind: EntryKind::Link,
                size: 0,
                modified_ns: 0,
                inode: 0,
                owner: None,
            });
        }
        entries.stat(&key(path))
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        let resolved = self.follow(path);
        lock(&self.entries).kind(&resolved)?;
        Ok(if resolved == key(path) {
            path.to_owned()
        } else {
            resolved
        })
    }

    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        let real_path = self.real_path(path)?;
        let followed = self.follow(path);
        let stat = lock(&self.entries).stat(&followed)?;
        Ok(FileIdentity {
            real_path,
            device: 0,
            inode: stat.inode,
            size: stat.size,
            modified_ns: stat.modified_ns,
        })
    }

    fn is_executable(&self, path: &str) -> bool {
        self.stat(path).is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let path = self.follow(path);
        let entries = lock(&self.entries);
        if entries.unreadable.contains(&path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let missing = || io::Error::from(io::ErrorKind::NotFound);
        entries.files.get(&path).cloned().ok_or_else(missing)
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut contents = self.read(path)?;
        contents.truncate(length);
        Ok(contents)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let entries = lock(&self.entries);
        let start = format!("{}/", key(directory));
        entries.kind(&key(directory))?;
        let paths = entries.files.keys().chain(&entries.directories);
        let names: BTreeSet<String> = paths
            .filter_map(|path| path.strip_prefix(&start)?.split('/').next().map(str::to_owned))
            .collect();
        Ok(names.into_iter().collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        lock(&self.entries).put(key(path), contents.to_vec())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        let contents = self.read(from)?;
        self.write(to, &contents)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.copy(from, to)?;
        self.remove_file(from)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = lock(&self.entries).files.remove(&key(path));
        removed.map(|_| ()).ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        if !self.names_in(path)?.is_empty() {
            return Err(io::ErrorKind::DirectoryNotEmpty.into());
        }
        lock(&self.entries).directories.remove(&key(path));
        Ok(())
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let path = key(path);
        let inside = |entry: &str| {
            entry
                .strip_prefix(&path)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let mut entries = lock(&self.entries);
        entries.files.retain(|entry, _| !inside(entry));
        entries.directories.retain(|entry| !inside(entry));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        lock(&self.entries).directories.insert(key(path));
        Ok(())
    }

    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        if lock(&self.entries).kind(&key(path)).is_ok() {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        self.create_directories(path)
    }

    fn make_private(&self, directory: &str) -> io::Result<()> {
        lock(&self.entries).kind(&key(directory)).map(|_| ())
    }

    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        let made = {
            let mut entries = lock(&self.entries);
            entries.made += 1;
            entries.made
        };
        let path = format!("{prefix}{made:06}");
        self.create_directories(&path)?;
        Ok(path)
    }
}
