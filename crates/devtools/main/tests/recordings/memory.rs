//! A disk in memory, started from the files a recording holds. A backslash in a path counts as a slash, as it
//! does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_diagnostics::logs::append_queue::AppendFiles;

struct Entry {
    contents: Vec<u8>,
    modified_ns: i128,
}

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Entry>,
    folders: BTreeSet<String>,
    held: BTreeSet<String>,
}

impl Entries {
    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        if self.files.contains_key(path) {
            return Ok(EntryKind::File);
        }
        let below = format!("{path}/");
        let mut all = self.files.keys().chain(&self.folders);
        match all.any(|entry| entry == path || entry.starts_with(&below)) {
            true => Ok(EntryKind::Directory),
            false => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn refuse_held(&self, path: &str) -> io::Result<()> {
        match self.held.contains(path) {
            true => Err(io::ErrorKind::ResourceBusy.into()),
            false => Ok(()),
        }
    }
}

/// The time the recorder gives every file.
const RECORDED_TIME_NS: i128 = 1_767_225_600_000_000_000;

#[derive(Default)]
pub struct MemoryFiles(Mutex<Entries>);

fn key(path: &str) -> String {
    path.replace('\\', "/").trim_end_matches('/').to_owned()
}

fn unused<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl MemoryFiles {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let disk = Self::default();
        for (path, text) in files {
            disk.write(path, text.as_bytes()).unwrap();
        }
        disk
    }

    /// Refuses to change this file from now on, as when somebody has it open.
    pub fn hold(&self, path: &str) {
        self.0.lock().unwrap().held.insert(key(path));
    }

    /// Gives a file another time.
    pub fn touch(&self, path: &str, modified_ns: i128) {
        let mut entries = self.0.lock().unwrap();
        entries.files.get_mut(&key(path)).unwrap().modified_ns = modified_ns;
    }

    /// Every file, path to text, for `Case::assert_files`.
    pub fn left(&self) -> BTreeMap<String, String> {
        let entries = self.0.lock().unwrap();
        let text = |(path, entry): (&String, &Entry)| {
            (
                path.clone(),
                String::from_utf8_lossy(&entry.contents).into_owned(),
            )
        };
        entries.files.iter().map(text).collect()
    }
}

impl AppendFiles for MemoryFiles {
    fn append(&self, path: &str, text: &str) -> io::Result<()> {
        let mut contents = self.read(path).unwrap_or_default();
        contents.extend_from_slice(text.as_bytes());
        self.write(path, &contents)
    }
}

impl Files for MemoryFiles {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let entries = self.0.lock().unwrap();
        let kind = entries.kind(&key(path))?;
        let entry = entries.files.get(&key(path));
        Ok(FileStat {
            kind,
            size: entry.map_or(0, |entry| entry.contents.len() as u64),
            modified_ns: entry.map_or(RECORDED_TIME_NS, |entry| entry.modified_ns),
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path)?;
        Ok(path.to_owned())
    }

    fn identity(&self, _: &str) -> io::Result<FileIdentity> {
        unused()
    }

    fn is_executable(&self, _: &str) -> bool {
        false
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let entries = self.0.lock().unwrap();
        match entries.kind(&key(path))? {
            EntryKind::File => Ok(entries.files[&key(path)].contents.clone()),
            _ => Err(io::ErrorKind::IsADirectory.into()),
        }
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut contents = self.read(path)?;
        contents.truncate(length);
        Ok(contents)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let entries = self.0.lock().unwrap();
        if entries.kind(&key(directory))? != EntryKind::Directory {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        let start = format!("{}/", key(directory));
        let names: BTreeSet<&str> = (entries.files.keys().chain(&entries.folders))
            .filter_map(|path| path.strip_prefix(&start)?.split('/').next())
            .collect();
        Ok(names.into_iter().map(str::to_owned).collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut entries = self.0.lock().unwrap();
        entries.refuse_held(&key(path))?;
        let entry = Entry {
            contents: contents.to_vec(),
            modified_ns: RECORDED_TIME_NS,
        };
        entries.files.insert(key(path), entry);
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.write(to, &self.read(from)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.lock().unwrap().refuse_held(&key(from))?;
        self.copy(from, to)?;
        self.remove_file(from)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let mut entries = self.0.lock().unwrap();
        entries.refuse_held(&key(path))?;
        let removed = entries.files.remove(&key(path));
        removed
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, _: &str) -> io::Result<()> {
        unused()
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let (path, below) = (key(path), format!("{}/", key(path)));
        let mut entries = self.0.lock().unwrap();
        let stays = |entry: &String| *entry != path && !entry.starts_with(&below);
        entries.files.retain(|entry, _| stays(entry));
        entries.folders.retain(stays);
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        let mut entries = self.0.lock().unwrap();
        entries.refuse_held(&key(path))?;
        entries.folders.insert(key(path));
        Ok(())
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
