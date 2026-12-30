//! Files in memory, with `/` between folders. Another way to write a path finds the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard};

use kangentic_agent_common::files::{EntryKind, FileIdentity, FileStat, Files};
use kangentic_agent_launch::disk::{Disk, OpenFile};
use kangentic_port_fixtures::Case;

/// The time the recorder gives every file: 2026-01-01.
pub const RECORDED_AT_MS: i64 = 1_767_225_600_000;

#[derive(Debug, Clone)]
struct FakeFile {
    bytes: Vec<u8>,
    changed_at_ms: i64,
    inode: u64,
    /// What the system says of its size, when that is not what a read finds.
    stated_size: Option<u64>,
    /// Every byte of the stated size is this one, and no bytes are kept.
    filler: Option<u8>,
}

#[derive(Debug, Default)]
struct State {
    files: BTreeMap<String, FakeFile>,
    /// Folders that stay when they are empty.
    folders: BTreeSet<String>,
    links: BTreeMap<String, String>,
    /// What a call about a path fails with.
    failing: BTreeMap<(&'static str, String), ErrorKind>,
    /// How many more renames onto a path fail.
    refused: BTreeMap<String, u32>,
    lists_backwards: bool,
    calls: Vec<String>,
}

#[derive(Debug, Default)]
pub struct FakeDisk {
    state: Mutex<State>,
}

/// The path as the files are kept, with no `/` at its end.
fn key(path: &str) -> String {
    let path = path.replace('\\', "/");
    match path.trim_end_matches('/') {
        "" => "/".to_owned(),
        path => path.to_owned(),
    }
}

fn error<Answer>(kind: ErrorKind) -> io::Result<Answer> {
    Err(kind.into())
}

impl State {
    /// The path with the link it starts with followed.
    fn resolved(&self, path: &str) -> String {
        let path = key(path);
        for (link, target) in &self.links {
            if path == *link || path.starts_with(&format!("{link}/")) {
                return self.resolved(&path.replacen(link, target, 1));
            }
        }
        path
    }

    fn has_folder(&self, path: &str) -> bool {
        let inside = format!("{}/", path.trim_end_matches('/'));
        let is_inside = |entry: &String| entry.starts_with(&inside);
        self.folders.contains(path)
            || self.files.keys().any(is_inside)
            || self.folders.iter().any(is_inside)
            || self.links.keys().any(is_inside)
    }

    fn has(&self, path: &str) -> bool {
        self.files.contains_key(path) || self.has_folder(path)
    }

    fn parent_of(path: &str) -> &str {
        path.rsplit_once('/').map_or("", |(parent, _)| parent)
    }

    /// Whether a file can be made here, as the disk decides.
    fn may_hold(&self, path: &str) -> io::Result<()> {
        let parent = Self::parent_of(path);
        if parent.is_empty() || self.has_folder(parent) {
            Ok(())
        } else {
            error(ErrorKind::NotFound)
        }
    }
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
            stated_size: None,
            filler: None,
        };
        self.state.lock().unwrap().files.insert(key(path), file);
    }

    /// A file that got shorter after the system told its size.
    pub fn put_shrunk(&self, path: &str, bytes: &str, stated_size: u64) {
        self.put(path, bytes);
        let mut state = self.state.lock().unwrap();
        state.files.get_mut(&key(path)).unwrap().stated_size = Some(stated_size);
    }

    /// One line of this many bytes with no end.
    pub fn put_long_line(&self, path: &str, size: u64) {
        self.put_shrunk(path, "", size);
        let mut state = self.state.lock().unwrap();
        state.files.get_mut(&key(path)).unwrap().filler = Some(b'x');
    }

    /// Lets the next renames onto a path fail.
    pub fn refuse_renames_onto(&self, path: &str, times: u32) {
        self.state.lock().unwrap().refused.insert(key(path), times);
    }

    pub fn put_folder(&self, path: &str) {
        self.state.lock().unwrap().folders.insert(key(path));
    }

    pub fn put_link(&self, path: &str, target: &str) {
        self.state
            .lock()
            .unwrap()
            .links
            .insert(key(path), key(target));
    }

    pub fn remove(&self, path: &str) {
        self.state.lock().unwrap().files.remove(&key(path));
    }

    /// Lists every folder in an order that is not the one of its names, as a disk of Linux may.
    pub fn list_backwards(&self) {
        self.state.lock().unwrap().lists_backwards = true;
    }

    /// Lets one kind of call about a path fail: `stat`, `read`, `list`, `write`, `rename`, `remove` or
    /// `replace`, which is a rename onto the path.
    pub fn fail(&self, call: &'static str, path: &str, kind: ErrorKind) {
        self.state
            .lock()
            .unwrap()
            .failing
            .insert((call, key(path)), kind);
    }

    /// Every file, as `Case::assert_files` takes them.
    pub fn files(&self) -> BTreeMap<String, String> {
        let state = self.state.lock().unwrap();
        let text = |file: &FakeFile| String::from_utf8_lossy(&file.bytes).into_owned();
        state
            .files
            .iter()
            .map(|(path, file)| (path.clone(), text(file)))
            .collect()
    }

    /// How often a kind of call was made.
    pub fn count(&self, call: &str) -> usize {
        let state = self.state.lock().unwrap();
        state.calls.iter().filter(|made| *made == call).count()
    }

    /// The files, once a call about this path does not fail.
    fn call(&self, call: &'static str, path: &str) -> io::Result<MutexGuard<'_, State>> {
        let mut state = self.state.lock().unwrap();
        state.calls.push(call.to_owned());
        match state.failing.get(&(call, key(path))) {
            Some(kind) => error(*kind),
            None => Ok(state),
        }
    }
}

impl OpenFile for FakeFile {
    fn size(&self) -> io::Result<u64> {
        Ok(self.stated_size.unwrap_or(self.bytes.len() as u64))
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        if let Some(byte) = self.filler {
            let left = self.size()?.saturating_sub(position);
            let length = length.min(usize::try_from(left).unwrap());
            return Ok(vec![byte; length]);
        }
        let start = usize::try_from(position).unwrap().min(self.bytes.len());
        let end = start.saturating_add(length).min(self.bytes.len());
        Ok(self.bytes[start..end].to_vec())
    }
}

fn stat_of(kind: EntryKind, file: Option<&FakeFile>) -> FileStat {
    FileStat {
        kind,
        size: file.map_or(0, |file| {
            file.stated_size.unwrap_or(file.bytes.len() as u64)
        }),
        modified_ns: i128::from(file.map_or(RECORDED_AT_MS, |file| file.changed_at_ms)) * 1_000_000,
        inode: file.map_or(0, |file| file.inode),
        owner: None,
        mode: None,
    }
}

impl Files for FakeDisk {
    fn stat(&self, path: &str) -> io::Result<FileStat> {
        let state = self.call("stat", path)?;
        let path = state.resolved(path);
        if let Some(file) = state.files.get(&path) {
            return Ok(stat_of(EntryKind::File, Some(file)));
        }
        if !state.has_folder(&path) {
            return error(ErrorKind::NotFound);
        }
        Ok(stat_of(EntryKind::Directory, None))
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        if self.state.lock().unwrap().links.contains_key(&key(path)) {
            return Ok(stat_of(EntryKind::Link, None));
        }
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path)?;
        Ok(self.state.lock().unwrap().resolved(path))
    }

    fn identity(&self, path: &str) -> io::Result<FileIdentity> {
        let stat = self.stat(path)?;
        Ok(FileIdentity {
            real_path: self.real_path(path)?,
            device: 1,
            inode: stat.inode,
            size: stat.size,
            modified_ns: stat.modified_ns,
        })
    }

    fn is_executable(&self, path: &str) -> bool {
        self.stat(path)
            .is_ok_and(|stat| stat.kind == EntryKind::File)
    }

    fn read(&self, path: &str) -> io::Result<Vec<u8>> {
        let state = self.call("read", path)?;
        let file = state.files.get(&state.resolved(path));
        file.map_or_else(|| error(ErrorKind::NotFound), |file| Ok(file.bytes.clone()))
    }

    fn read_start(&self, path: &str, length: usize) -> io::Result<Vec<u8>> {
        let mut bytes = self.read(path)?;
        bytes.truncate(length);
        Ok(bytes)
    }

    fn names_in(&self, directory: &str) -> io::Result<Vec<String>> {
        let entries = self.entries_in(directory)?;
        Ok(entries.into_iter().map(|(name, _)| name).collect())
    }

    fn write(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut state = self.call("write", path)?;
        let path = state.resolved(path);
        state.may_hold(&path)?;
        let file = FakeFile {
            bytes: contents.to_vec(),
            changed_at_ms: RECORDED_AT_MS,
            inode: 1,
            stated_size: None,
            filler: None,
        };
        state.files.insert(path, file);
        Ok(())
    }

    fn copy(&self, from: &str, to: &str) -> io::Result<()> {
        let bytes = self.read(from)?;
        self.write(to, &bytes)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let mut state = self.call("rename", from)?;
        let (from, to) = (state.resolved(from), key(to));
        state.may_hold(&to)?;
        if !state.has(&from) {
            return error(ErrorKind::NotFound);
        }
        if let Some(kind) = state.failing.get(&("replace", to.clone())) {
            return error(*kind);
        }
        if let Some(left) = state.refused.get_mut(&to).filter(|left| **left > 0) {
            *left -= 1;
            return error(ErrorKind::PermissionDenied);
        }
        if from != to {
            state.files.remove(&to);
        }
        let moved = |path: &String| {
            let rest = path.strip_prefix(&from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        // What kept the file from being replaced goes with it.
        state.failing.remove(&("replace", from.clone()));
        let parent = State::parent_of(&from).to_owned();
        let files = std::mem::take(&mut state.files).into_iter();
        state.files = files
            .map(|(path, file)| (moved(&path).unwrap_or(path), file))
            .collect();
        let folders = std::mem::take(&mut state.folders).into_iter();
        state.folders = folders.map(|path| moved(&path).unwrap_or(path)).collect();
        state.folders.insert(parent);
        Ok(())
    }

    fn remove_file(&self, path: &str) -> io::Result<()> {
        let mut state = self.call("remove", path)?;
        let path = state.resolved(path);
        let removed = state.files.remove(&path);
        state.folders.insert(State::parent_of(&path).to_owned());
        removed.map_or_else(|| error(ErrorKind::NotFound), |_| Ok(()))
    }

    fn remove_directory(&self, path: &str) -> io::Result<()> {
        if !self.entries_in(path)?.is_empty() {
            return error(ErrorKind::DirectoryNotEmpty);
        }
        self.state.lock().unwrap().folders.remove(&key(path));
        Ok(())
    }

    fn remove_tree(&self, path: &str) -> io::Result<()> {
        let mut state = self.call("remove", path)?;
        let (path, inside) = (key(path), format!("{}/", key(path)));
        state
            .files
            .retain(|file, _| *file != path && !file.starts_with(&inside));
        state
            .folders
            .retain(|folder| *folder != path && !folder.starts_with(&inside));
        Ok(())
    }

    fn create_directories(&self, path: &str) -> io::Result<()> {
        let mut state = self.call("write", path)?;
        let path = state.resolved(path);
        state.folders.insert(path);
        Ok(())
    }

    fn create_private_directory(&self, path: &str) -> io::Result<()> {
        if self.exists(path) {
            return error(ErrorKind::AlreadyExists);
        }
        self.create_directories(path)
    }

    fn make_private(&self, _directory: &str) -> io::Result<()> {
        Ok(())
    }

    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        let path = format!("{prefix}000001");
        self.create_private_directory(&path)?;
        Ok(path)
    }
}

impl Disk for FakeDisk {
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        let state = self.call("read", path)?;
        match state.files.get(&state.resolved(path)) {
            Some(file) => Ok(Box::new(file.clone())),
            None => error(ErrorKind::NotFound),
        }
    }

    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>> {
        let state = self.call("list", folder)?;
        let folder = state.resolved(folder);
        if !state.has_folder(&folder) {
            return error(ErrorKind::NotFound);
        }
        let start = format!("{}/", folder.trim_end_matches('/'));
        let mut entries = BTreeMap::new();
        let files = state.files.keys().map(|path| (path, EntryKind::File));
        let folders = state
            .folders
            .iter()
            .map(|path| (path, EntryKind::Directory));
        let links = state.links.keys().map(|path| (path, EntryKind::Link));
        for (path, kind) in files.chain(folders).chain(links) {
            let Some(rest) = path.strip_prefix(&start).filter(|rest| !rest.is_empty()) else {
                continue;
            };
            match rest.split_once('/') {
                Some((name, _)) => entries
                    .entry(name.to_owned())
                    .or_insert(EntryKind::Directory),
                None => entries.entry(rest.to_owned()).or_insert(kind),
            };
        }
        let mut entries: Vec<_> = entries.into_iter().collect();
        if state.lists_backwards {
            entries.reverse();
        }
        Ok(entries)
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut bytes = self.read(path).unwrap_or_default();
        bytes.extend_from_slice(contents);
        self.write(path, &bytes)
    }
}
