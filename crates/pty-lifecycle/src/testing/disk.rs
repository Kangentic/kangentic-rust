//! A disk in memory. A backslash in a path counts as a slash, as it does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    folders: BTreeSet<String>,
}

impl Entries {
    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        let below = format!("{path}/");
        if self.files.contains_key(path) {
            Ok(EntryKind::File)
        } else if self.folders.contains(path) || self.files.keys().any(|file| file.starts_with(&below)) {
            Ok(EntryKind::Directory)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }
}

#[derive(Default)]
pub struct MemoryDisk(Mutex<Entries>);

fn key(path: &str) -> String {
    path.replace('\\', "/")
}

impl MemoryDisk {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (key(path), text.clone().into_bytes()));
        Self(Mutex::new(Entries {
            files: files.collect(),
            folders: BTreeSet::new(),
        }))
    }
}

fn not_faked<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl Files for MemoryDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let (entries, path) = (self.0.lock().unwrap(), key(path));
        Ok(FileStat {
            kind: entries.kind(&path)?,
            size: entries
                .files
                .get(&path)
                .map_or(0, |contents| contents.len() as u64),
            modified_ns: 0,
            inode: 0,
            owner: None,
            mode: None,
        })
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path).map(|_| path.to_owned())
    }

    fn identity(&self, _path: &str) -> io::Result<FileIdentity> {
        not_faked()
    }

    fn is_executable(&self, path: &str) -> bool {
        self.stat(path).is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let entries = self.0.lock().unwrap();
        entries
            .files
            .get(&key(path))
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut contents = self.read(path)?;
        contents.truncate(length);
        Ok(contents)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let entries = self.0.lock().unwrap();
        let below = format!("{}/", key(directory));
        entries.kind(&key(directory))?;
        let inside = entries.files.keys().chain(&entries.folders);
        let names = inside.filter_map(|path| path.strip_prefix(&below)?.split('/').next());
        Ok(names
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.0.lock().unwrap().files.insert(key(path), contents.to_vec());
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        self.write(to, &self.read(from)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.copy(from, to)?;
        self.remove_file(from)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let removed = self.0.lock().unwrap().files.remove(&key(path));
        removed.map(|_| ()).ok_or(io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, _path: &str) -> io::Result<()> {
        not_faked()
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let mut entries = self.0.lock().unwrap();
        let (path, below) = (key(path), format!("{}/", key(path)));
        entries
            .files
            .retain(|file, _| *file != path && !file.starts_with(&below));
        entries
            .folders
            .retain(|folder| *folder != path && !folder.starts_with(&below));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.0.lock().unwrap().folders.insert(key(path));
        Ok(())
    }

    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        self.create_directories(path)
    }

    fn make_private(&self, _directory: &str) -> io::Result<()> {
        Ok(())
    }

    fn create_temp_directory(&self, _prefix: &str) -> io::Result<String> {
        not_faked()
    }
}
