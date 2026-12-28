//! A disk in memory. A backslash in a path counts as a slash, as it does in the recorder.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::SystemTime;

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_config::disk::{Disk, DiskError, FileStamp, Syscall};
use kangentic_pty_lifecycle::main_thread::SessionFiles;

/// When every file of the recorder was written: the first of January 2026.
const MODIFIED_NS: i128 = 1_767_225_600_000_000_000;

#[derive(Default)]
pub struct MemoryDisk(
    Mutex<BTreeMap<String, Vec<u8>>>,
    Mutex<BTreeSet<String>>,
    AtomicBool,
);

fn key(path: &str) -> String {
    path.replace('\\', "/")
}

fn not_faked<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl MemoryDisk {
    pub fn new(files: BTreeMap<String, String>) -> Self {
        let files = files
            .into_iter()
            .map(|(path, text)| (key(&path), text.into_bytes()));
        Self(
            Mutex::new(files.collect()),
            Mutex::default(),
            AtomicBool::default(),
        )
    }

    /// From now on no file can be deleted.
    pub fn lock(&self) {
        self.2.store(true, Ordering::Relaxed);
    }

    /// The files whose paths begin with this, in order.
    pub fn files_below(&self, folder: &str) -> Vec<String> {
        let files = self.0.lock().unwrap();
        files
            .keys()
            .filter(|file| file.starts_with(folder))
            .cloned()
            .collect()
    }

    /// A file is not written into a folder that is not there.
    fn check_parent(&self, path: &str) -> io::Result<()> {
        match key(path).rsplit_once('/') {
            None | Some(("", _)) => Ok(()),
            Some((parent, _)) if self.kind(parent)? == EntryKind::Directory => Ok(()),
            Some(_) => Err(io::ErrorKind::NotFound.into()),
        }
    }

    fn kind(&self, path: &str) -> io::Result<EntryKind> {
        let (files, below) = (self.0.lock().unwrap(), format!("{path}/"));
        if files.contains_key(path) {
            Ok(EntryKind::File)
        } else if self
            .1
            .lock()
            .unwrap()
            .iter()
            .any(|made| made == path || made.starts_with(&below))
            || files.keys().any(|file| file.starts_with(&below))
        {
            Ok(EntryKind::Directory)
        } else {
            Err(io::ErrorKind::NotFound.into())
        }
    }
}

impl Files for MemoryDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let kind = self.kind(&key(path))?;
        let size = self
            .0
            .lock()
            .unwrap()
            .get(&key(path))
            .map_or(0, |contents| contents.len() as u64);
        Ok(FileStat {
            kind,
            size,
            modified_ns: MODIFIED_NS,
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

    /// Its path and size tell a file apart here, as in the recorder.
    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        Ok(FileIdentity {
            real_path: path.to_owned(),
            device: 0,
            inode: 0,
            size: self.stat(path)?.size,
            modified_ns: 0,
        })
    }

    fn is_executable(&self, path: &str) -> bool {
        self.stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let files = self.0.lock().unwrap();
        files
            .get(&key(path))
            .cloned()
            .ok_or(io::ErrorKind::NotFound.into())
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut contents = Files::read(self, path)?;
        contents.truncate(length);
        Ok(contents)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        self.kind(&key(directory))?;
        let (files, below) = (self.0.lock().unwrap(), format!("{}/", key(directory)));
        let names = files
            .keys()
            .filter_map(|path| path.strip_prefix(&below)?.split('/').next());
        Ok(names
            .map(str::to_owned)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.check_parent(path)?;
        self.0.lock().unwrap().insert(key(path), contents.to_vec());
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        Files::write(self, to, &Files::read(self, from)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.copy(from, to)?;
        self.remove_file(from)
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        if self.2.load(Ordering::Relaxed) {
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        let removed = self.0.lock().unwrap().remove(&key(path));
        removed.map(drop).ok_or(io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, _path: &str) -> io::Result<()> {
        not_faked()
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let path = key(path);
        let below = format!("{path}/");
        let stays = |entry: &String| *entry != path && !entry.starts_with(&below);
        self.0.lock().unwrap().retain(|file, _| stays(file));
        self.1.lock().unwrap().retain(stays);
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        self.1.lock().unwrap().insert(key(path));
        Ok(())
    }

    fn create_private_directory(&self, _path: &str) -> io::Result<()> {
        Ok(())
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
        let contents = Files::read(self, path)?;
        let (from, length) = (
            usize::try_from(from).unwrap(),
            usize::try_from(length).unwrap(),
        );
        let mut read: Vec<u8> = contents.into_iter().skip(from).take(length).collect();
        read.resize(length, 0);
        Ok(read)
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        self.check_parent(path)?;
        self.0
            .lock()
            .unwrap()
            .entry(key(path))
            .or_default()
            .extend(contents);
        Ok(())
    }

    fn write_for_owner(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        Files::write(self, path, contents)
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// The same disk, as the settings write to it.
impl Disk for MemoryDisk {
    fn exists(&self, path: &Path) -> bool {
        Files::exists(self, text(path))
    }

    fn is_link(&self, _path: &Path) -> bool {
        false
    }

    fn create_folder(&self, path: &Path) -> io::Result<()> {
        self.create_directories(text(path))
    }

    fn read(&self, path: &Path) -> io::Result<Vec<u8>> {
        Files::read(self, text(path))
    }

    fn write(&self, path: &Path, content: &[u8]) -> Result<(), DiskError> {
        Files::write(self, text(path), content).map_err(|source| DiskError {
            syscall: Syscall::Write,
            path: path.to_owned(),
            target: None,
            source,
        })
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        Files::rename(self, text(from), text(to))
    }

    fn stamp(&self, path: &Path) -> io::Result<FileStamp> {
        Ok(FileStamp {
            modified: SystemTime::UNIX_EPOCH,
            size: self.stat(text(path))?.size,
        })
    }
}
