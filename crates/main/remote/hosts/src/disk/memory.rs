//! Files in memory for the tests, started from the ones a recording holds. A backslash in a path counts as a
//! slash, as it does in the recorder. A test that calls what is not here gets `Unsupported`.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::sync::{Arc, Mutex};

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};

use super::{Disk, DiskFile, WritableFile};
use crate::lock;

#[derive(Default)]
struct Entries {
    files: BTreeMap<String, Vec<u8>>,
    directories: BTreeSet<String>,
    unwritable: BTreeSet<String>,
    modes: BTreeMap<String, u32>,
    /// The calls that fail, each with the path it fails on.
    refused: BTreeSet<(&'static str, String)>,
    /// The start of every path on a network share that does not answer.
    away: Option<String>,
    /// The folders another program holds, each with how many more removals that stops.
    held: BTreeMap<String, u32>,
}

impl Entries {
    fn check(&self, call: &'static str, path: &str) -> io::Result<()> {
        if self
            .away
            .as_ref()
            .is_some_and(|away| path.starts_with(away))
        {
            // ERROR_BAD_NETPATH of Windows
            return Err(io::Error::from_raw_os_error(53));
        }
        match self.refused.contains(&(call, path.to_owned())) {
            true => Err(io::ErrorKind::PermissionDenied.into()),
            false => Ok(()),
        }
    }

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
            size: self
                .files
                .get(path)
                .map_or(0, |contents| contents.len() as u64),
            // The time the recorder gives every file.
            modified_ns: 1_767_225_600_000_000_000,
            inode: 0,
            owner: None,
            mode: self.modes.get(path).copied(),
        })
    }
}

#[derive(Default)]
pub struct MemoryDisk {
    entries: Arc<Mutex<Entries>>,
}

fn key(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.trim_end_matches('/') {
        "" => path,
        trimmed => trimmed.to_owned(),
    }
}

fn unsupported<T>() -> io::Result<T> {
    Err(io::ErrorKind::Unsupported.into())
}

impl MemoryDisk {
    pub fn new(files: &BTreeMap<String, String>) -> Self {
        let files = files
            .iter()
            .map(|(path, text)| (key(path), text.clone().into_bytes()));
        Self {
            entries: Arc::new(Mutex::new(Entries {
                files: files.collect(),
                ..Entries::default()
            })),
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

    /// Every later write to the path fails.
    pub fn refuse_to_write(&self, path: &str) {
        lock(&self.entries).unwritable.insert(key(path));
    }

    pub fn allow_to_write(&self, path: &str) {
        lock(&self.entries).unwritable.remove(&key(path));
    }

    /// The share that holds this folder does not answer any more.
    pub fn lose_share(&self, folder: &str) {
        lock(&self.entries).away = Some(key(folder));
    }

    /// Every later `access`, `rm` or `unlink` of the path fails.
    pub fn refuse(&self, call: &'static str, path: &str) {
        lock(&self.entries).refused.insert((call, key(path)));
    }

    /// The next removals of the folder fail as they do while another program uses it.
    pub fn hold(&self, path: &str, removals: u32) {
        lock(&self.entries).held.insert(key(path), removals);
    }

    /// The mode the path was made with, if one was given.
    pub fn mode_of(&self, path: &str) -> Option<u32> {
        lock(&self.entries).modes.get(&key(path)).copied()
    }
}

impl Files for MemoryDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let entries = lock(&self.entries);
        entries.check("access", &key(path))?;
        entries.stat(&key(path))
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path).map(|_| path.to_owned())
    }

    fn identity(&self, _path: &str) -> io::Result<FileIdentity> {
        unsupported()
    }

    fn is_executable(&self, path: &str) -> bool {
        self.stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let (entries, path) = (lock(&self.entries), key(path));
        entries.check("read", &path)?;
        let contents = entries.files.get(&path).cloned();
        contents.ok_or_else(|| match entries.kind(&path) {
            Ok(_) => io::ErrorKind::IsADirectory.into(),
            Err(missing) => missing,
        })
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
        let names: BTreeSet<String> = entries
            .files
            .keys()
            .chain(&entries.directories)
            .filter_map(|path| {
                path.strip_prefix(&start)?
                    .split('/')
                    .next()
                    .map(str::to_owned)
            })
            .collect();
        Ok(names.into_iter().collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let path = key(path);
        let mut entries = lock(&self.entries);
        if entries.unwritable.contains(&path) {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Some((parent, _)) = path
            .rsplit_once('/')
            .filter(|(parent, _)| !parent.is_empty())
        {
            entries.kind(parent)?;
        }
        entries.files.insert(path, contents.to_vec());
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        let contents = self.read(from)?;
        self.write(to, &contents)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        if self.stat(from)?.kind == EntryKind::File {
            self.copy(from, to)?;
            return self.remove_file(from);
        }
        let (from, to) = (key(from), key(to));
        let moved = |path: &str| match path.strip_prefix(&from) {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("{to}{rest}"),
            _ => path.to_owned(),
        };
        let mut entries = lock(&self.entries);
        let files = std::mem::take(&mut entries.files).into_iter();
        entries.files = files.map(|(path, bytes)| (moved(&path), bytes)).collect();
        entries.directories = entries.directories.iter().map(|path| moved(path)).collect();
        Ok(())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let mut entries = lock(&self.entries);
        entries.check("unlink", &key(path))?;
        let removed = entries.files.remove(&key(path));
        removed
            .map(|_| ())
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }

    fn remove_directory(&self, _path: &str) -> io::Result<()> {
        unsupported()
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let path = key(path);
        let inside = |entry: &str| {
            let rest = entry.strip_prefix(&path);
            rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        };
        let mut entries = lock(&self.entries);
        entries.check("rm", &path)?;
        if let Some(removals) = entries
            .held
            .get_mut(&path)
            .filter(|removals| **removals > 0)
        {
            *removals -= 1;
            return Err(io::ErrorKind::ResourceBusy.into());
        }
        entries.files.retain(|entry, _| !inside(entry));
        entries.directories.retain(|entry| !inside(entry));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        let mut entries = lock(&self.entries);
        if entries.files.contains_key(&key(path)) {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        entries.directories.insert(key(path));
        Ok(())
    }

    fn create_private_directory(&self, _path: &str) -> io::Result<()> {
        unsupported()
    }

    fn make_private(&self, _directory: &str) -> io::Result<()> {
        unsupported()
    }

    fn create_temp_directory(&self, _prefix: &str) -> io::Result<String> {
        unsupported()
    }
}

impl Disk for MemoryDisk {
    fn write_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        self.write(path, contents)?;
        lock(&self.entries).modes.entry(key(path)).or_insert(mode);
        Ok(())
    }

    fn append_with_mode(&self, path: &str, contents: &[u8], mode: u32) -> io::Result<()> {
        let mut whole = self.read(path).unwrap_or_default();
        whole.extend_from_slice(contents);
        self.write_with_mode(path, &whole, mode)
    }

    fn create_private_directories(&self, path: &str) -> io::Result<()> {
        self.create_directories(path)?;
        lock(&self.entries).modes.entry(key(path)).or_insert(0o700);
        Ok(())
    }

    fn open_to_read(&self, path: &str) -> io::Result<Box<dyn DiskFile>> {
        Ok(Box::new(self.read(path)?))
    }

    fn open_to_write(&self, path: &str, create: bool) -> io::Result<Box<dyn WritableFile>> {
        let contents = match self.read(path) {
            Err(_) if create => Vec::new(),
            contents => contents?,
        };
        self.write(path, &contents)?;
        let (entries, path) = (self.entries.clone(), key(path));
        Ok(Box::new(OpenFile { entries, path }))
    }
}

struct OpenFile {
    entries: Arc<Mutex<Entries>>,
    path: String,
}

impl OpenFile {
    fn change<T>(&self, change: impl FnOnce(&mut Vec<u8>) -> T) -> io::Result<T> {
        let mut entries = lock(&self.entries);
        entries
            .files
            .get_mut(&self.path)
            .map(change)
            .ok_or_else(|| io::ErrorKind::NotFound.into())
    }
}

impl WritableFile for OpenFile {
    fn size(&mut self) -> io::Result<u64> {
        self.change(|contents| contents.len() as u64)
    }

    fn empty(&mut self) -> io::Result<()> {
        self.change(Vec::clear)
    }

    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        lock(&self.entries).check("write", &self.path)?;
        let start = usize::try_from(offset).unwrap();
        self.change(|contents| {
            contents.resize(contents.len().max(start + bytes.len()), 0);
            contents[start..start + bytes.len()].copy_from_slice(bytes);
        })
    }
}

/// The file as it was when it was opened.
impl DiskFile for Vec<u8> {
    fn size(&mut self) -> io::Result<u64> {
        Ok(self.len() as u64)
    }

    fn read_at(&mut self, offset: u64, length: u64) -> io::Result<Vec<u8>> {
        let bytes = self.iter().skip(usize::try_from(offset).unwrap());
        Ok(bytes
            .take(usize::try_from(length).unwrap())
            .copied()
            .collect())
    }
}
