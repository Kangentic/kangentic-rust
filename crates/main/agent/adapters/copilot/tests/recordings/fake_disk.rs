//! Files in memory, with `/` between folders. Another way to write a path finds the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard};

use kangentic_agent_adapters_shared::copilot_kimi_cursor::FileTimes;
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
    /// Once open, only its first part can be read.
    ends_early: bool,
}

#[derive(Debug)]
struct Failing {
    call: &'static str,
    /// The start and the end of the path, or all of it.
    path: (String, Option<String>),
    kind: ErrorKind,
    /// How often it still fails. `None` is always.
    left: Option<usize>,
}

impl Failing {
    fn is_about(&self, call: &str, path: &str) -> bool {
        let is_path = match &self.path {
            (start, Some(end)) => path.starts_with(start.as_str()) && path.ends_with(end.as_str()),
            (whole, None) => path == whole,
        };
        self.call == call && is_path && self.left != Some(0)
    }
}

#[derive(Debug, Default)]
struct State {
    files: BTreeMap<String, FakeFile>,
    /// Folders that stay when they are empty.
    folders: BTreeSet<String>,
    links: BTreeMap<String, String>,
    /// What a call about a path fails with.
    failing: Vec<Failing>,
    /// When a path was made, where that is not when it changed.
    created: BTreeMap<String, Option<i64>>,
    /// When a folder changed, where that is not when the files were recorded.
    folder_times: BTreeMap<String, i64>,
    lists_backwards: bool,
    /// What is neither a file, a folder nor a link, such as a socket.
    others: Vec<String>,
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

    fn file(&self, path: &str) -> io::Result<&FakeFile> {
        let path = self.resolved(path);
        match self.files.get(&path) {
            Some(file) => Ok(file),
            None if self.has_folder(&path) => error(ErrorKind::IsADirectory),
            None => error(ErrorKind::NotFound),
        }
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
            ends_early: false,
        };
        self.state.lock().unwrap().files.insert(key(path), file);
    }

    pub fn put_folder(&self, path: &str) {
        self.state.lock().unwrap().folders.insert(key(path));
    }

    pub fn put_other(&self, path: &str) {
        self.state.lock().unwrap().others.push(key(path));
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

    /// `None` for a disk that keeps no such time.
    pub fn put_created(&self, path: &str, created_at_ms: impl Into<Option<i64>>) {
        let mut state = self.state.lock().unwrap();
        state.created.insert(key(path), created_at_ms.into());
    }

    pub fn put_folder_time(&self, path: &str, changed_at_ms: i64) {
        let mut state = self.state.lock().unwrap();
        state.folder_times.insert(key(path), changed_at_ms);
    }

    /// Lists what is in a folder in another order than by name, as a disk may.
    pub fn list_backwards(&self) {
        self.state.lock().unwrap().lists_backwards = true;
    }

    /// Lets one kind of call about a path fail: `stat`, `read`, `list`, `write`, `rename` or `remove`. With `read on`
    /// a file opens, and all after the first part of it fails.
    pub fn fail(&self, call: &'static str, path: &str, kind: ErrorKind) {
        self.fail_times(call, path, kind, None);
    }

    /// The same, for the next few calls only. One `*` in the path stands for any text.
    pub fn fail_times(&self, call: &'static str, path: &str, kind: ErrorKind, left: Option<usize>) {
        let path = match key(path).split_once('*') {
            Some((start, end)) => (start.to_owned(), Some(end.to_owned())),
            None => (key(path), None),
        };
        let failing = Failing {
            call,
            path,
            kind,
            left,
        };
        self.state.lock().unwrap().failing.push(failing);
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
        let path = key(path);
        if let Some(failing) = state
            .failing
            .iter_mut()
            .find(|entry| entry.is_about(call, &path))
        {
            failing.left = failing.left.map(|left| left - 1);
            return error(failing.kind);
        }
        Ok(state)
    }
}

impl OpenFile for FakeFile {
    fn size(&self) -> io::Result<u64> {
        Ok(self.bytes.len() as u64)
    }

    fn read_at(&self, position: u64, length: usize) -> io::Result<Vec<u8>> {
        if self.ends_early && position > 0 {
            return error(ErrorKind::Other);
        }
        let start = usize::try_from(position).unwrap().min(self.bytes.len());
        let end = start.saturating_add(length).min(self.bytes.len());
        Ok(self.bytes[start..end].to_vec())
    }
}

fn stat_of(kind: EntryKind, file: Option<&FakeFile>) -> FileStat {
    FileStat {
        kind,
        size: file.map_or(0, |file| file.bytes.len() as u64),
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
        let changed_at_ms = state.folder_times.get(&path);
        let changed_at_ms = changed_at_ms.copied().unwrap_or(RECORDED_AT_MS);
        Ok(FileStat {
            modified_ns: i128::from(changed_at_ms) * 1_000_000,
            ..stat_of(EntryKind::Directory, None)
        })
    }

    fn link_stat(&self, path: &str) -> io::Result<FileStat> {
        if self.state.lock().unwrap().links.contains_key(&key(path)) {
            return Ok(stat_of(EntryKind::Link, None));
        }
        self.stat(path)
    }

    fn real_path(&self, path: &str) -> io::Result<String> {
        self.stat(path)?;
        let resolved = self.state.lock().unwrap().resolved(path);
        // With no link in it, the path is written as it was given.
        Ok(if resolved == key(path) {
            path.to_owned()
        } else {
            resolved
        })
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
        state.file(path).map(|file| file.bytes.clone())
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
            ends_early: false,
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
        let moved = |path: &String| {
            let rest = path.strip_prefix(&from)?;
            (rest.is_empty() || rest.starts_with('/')).then(|| format!("{to}{rest}"))
        };
        // What kept the file from being written goes with it.
        state
            .failing
            .retain(|entry| !entry.is_about("write", &from));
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

impl FileTimes for FakeDisk {
    fn created_ms(&self, path: &str) -> io::Result<Option<i64>> {
        self.stat(path)?;
        let state = self.call("created", path)?;
        let created = state.created.get(&state.resolved(path));
        Ok(created.copied().unwrap_or(Some(RECORDED_AT_MS)))
    }

    fn set_changed_ms(&self, path: &str, now_ms: i64) -> io::Result<()> {
        let mut state = self.call("touch", path)?;
        let path = state.resolved(path);
        match state.files.get_mut(&path) {
            Some(file) => file.changed_at_ms = now_ms,
            None => return error(ErrorKind::NotFound),
        }
        Ok(())
    }
}

impl Disk for FakeDisk {
    fn open(&self, path: &str) -> io::Result<Box<dyn OpenFile>> {
        let ends_early = self.call("read on", path).is_err();
        let state = self.call("read", path)?;
        let file = state.file(path)?.clone();
        Ok(Box::new(FakeFile { ends_early, ..file }))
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
        let others = state.others.iter().map(|path| (path, EntryKind::Other));
        for (path, kind) in files.chain(folders).chain(links).chain(others) {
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
