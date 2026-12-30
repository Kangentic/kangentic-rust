//! A disk in memory. A backslash in a path counts as a slash, as it does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::Mutex;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

use crate::main_thread::SessionFiles;

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    folders: BTreeSet<String>,
    /// Set by a test. Any other entry was written in 1970.
    modified_ns: BTreeMap<String, i128>,
    /// Every call on these paths fails with this.
    broken: BTreeMap<String, io::ErrorKind>,
    /// These cannot be removed.
    kept: BTreeSet<String>,
    /// These are there, and cannot be read.
    unreadable: BTreeSet<String>,
}

impl Entries {
    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        if let Some(kind) = self.broken.get(path) {
            return Err((*kind).into());
        }
        let below = format!("{path}/");
        if self.files.contains_key(path) {
            Ok(EntryKind::File)
        } else if self.folders.contains(path)
            || self.files.keys().any(|file| file.starts_with(&below))
        {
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
            ..Entries::default()
        }))
    }

    pub fn set_modified_ms(&self, path: &str, milliseconds: f64) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a time is a whole number here"
        )]
        let modified_ns = milliseconds as i128 * 1_000_000;
        self.0
            .lock()
            .unwrap()
            .modified_ns
            .insert(key(path), modified_ns);
    }

    /// Makes every call on `path` fail, or work again.
    pub fn set_broken(&self, path: &str, kind: Option<io::ErrorKind>) {
        let mut entries = self.0.lock().unwrap();
        match kind {
            Some(kind) => entries.broken.insert(key(path), kind),
            None => entries.broken.remove(&key(path)),
        };
    }

    /// Makes every removal of the file `path` fail, or work again.
    pub fn set_kept(&self, path: &str, is_kept: bool) {
        let mut entries = self.0.lock().unwrap();
        if is_kept {
            entries.kept.insert(key(path));
        } else {
            entries.kept.remove(&key(path));
        }
    }

    /// Makes every read of the file `path` fail, or work again. It is still there.
    pub fn set_unreadable(&self, path: &str, is_unreadable: bool) {
        let mut entries = self.0.lock().unwrap();
        if is_unreadable {
            entries.unreadable.insert(key(path));
        } else {
            entries.unreadable.remove(&key(path));
        }
    }

    pub fn append(&self, path: &str, text: &str) {
        SessionFiles::append(self, path, text.as_bytes()).unwrap();
    }

    /// Every file, as text.
    pub fn texts(&self) -> BTreeMap<String, String> {
        let entries = self.0.lock().unwrap();
        let files = entries.files.iter();
        files
            .map(|(path, contents)| (path.clone(), String::from_utf8_lossy(contents).into_owned()))
            .collect()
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
            modified_ns: entries.modified_ns.get(&path).copied().unwrap_or_default(),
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
        self.stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let entries = self.0.lock().unwrap();
        entries.kind(&key(path))?;
        if entries.unreadable.contains(&key(path)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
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
        let mut entries = self.0.lock().unwrap();
        if let Some(kind) = entries.broken.get(&key(path)) {
            return Err((*kind).into());
        }
        let path = key(path);
        if path
            .rsplit_once('/')
            .is_some_and(|(folder, _)| entries.files.contains_key(folder))
        {
            return Err(io::ErrorKind::NotFound.into());
        }
        entries.files.insert(path, contents.to_vec());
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
        let mut entries = self.0.lock().unwrap();
        if let Some(kind) = entries.broken.get(&key(path)) {
            return Err((*kind).into());
        }
        if entries.kept.contains(&key(path)) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let removed = entries.files.remove(&key(path));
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
        let mut entries = self.0.lock().unwrap();
        if let Some(kind) = entries.broken.get(&key(path)) {
            return Err((*kind).into());
        }
        if entries.files.contains_key(&key(path)) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        entries.folders.insert(key(path));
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

impl SessionFiles for MemoryDisk {
    fn read_at(&self, path: &str, from: u64, length: u64) -> io::Result<Vec<u8>> {
        let contents = self.read(path)?;
        let (from, length) = (
            usize::try_from(from).unwrap(),
            usize::try_from(length).unwrap(),
        );
        let mut read: Vec<u8> = contents.into_iter().skip(from).take(length).collect();
        read.resize(length, 0);
        Ok(read)
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut entries = self.0.lock().unwrap();
        if let Some(kind) = entries.broken.get(&key(path)) {
            return Err((*kind).into());
        }
        entries.files.entry(key(path)).or_default().extend(contents);
        Ok(())
    }

    fn write_for_owner(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.write(path, contents)
    }
}
