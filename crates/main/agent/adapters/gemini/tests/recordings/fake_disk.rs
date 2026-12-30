//! Files in memory, with `/` between folders. Another way to write a path finds the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard};

use kangentic_agent_adapters_shared::gemini_grok::FileTimes;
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
}

#[derive(Debug)]
struct Failing {
    call: &'static str,
    /// The start and the end of the path, or all of it.
    path: (String, Option<String>),
    kind: ErrorKind,
}

impl Failing {
    fn is_about(&self, call: &str, path: &str) -> bool {
        let is_path = match &self.path {
            (start, Some(end)) => path.starts_with(start.as_str()) && path.ends_with(end.as_str()),
            (whole, None) => path == whole,
        };
        self.call == call && is_path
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
}

/// A kind of call, its path, and what happens before it is answered.
type Interruption = (&'static str, String, Box<dyn FnOnce() + Send>);

#[derive(Default)]
pub struct FakeDisk {
    state: Mutex<State>,
    interruption: Mutex<Option<Interruption>>,
    asked: Mutex<Vec<&'static str>>,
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
        };
        self.state.lock().unwrap().files.insert(key(path), file);
    }

    pub fn put_folder(&self, path: &str) {
        self.state.lock().unwrap().folders.insert(key(path));
    }

    pub fn put_link(&self, path: &str, target: &str) {
        let mut state = self.state.lock().unwrap();
        state.links.insert(key(path), key(target));
    }

    /// Lets one kind of call about a path fail: `stat`, `read`, `list`, `write`, `rename` or `remove`. One `*` in
    /// the path stands for any text.
    pub fn fail(&self, call: &'static str, path: &str, kind: ErrorKind) {
        let path = match key(path).split_once('*') {
            Some((start, end)) => (start.to_owned(), Some(end.to_owned())),
            None => (key(path), None),
        };
        let failing = Failing { call, path, kind };
        self.state.lock().unwrap().failing.push(failing);
    }

    /// Nothing fails any more.
    pub fn repair(&self) {
        self.state.lock().unwrap().failing.clear();
    }

    /// Does something else right before the next call of this kind about this path is answered.
    pub fn before(&self, call: &'static str, path: &str, act: impl FnOnce() + Send + 'static) {
        *self.interruption.lock().unwrap() = Some((call, key(path), Box::new(act)));
    }

    /// How often a call of this kind was made.
    pub fn count(&self, call: &str) -> usize {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|made| **made == call).count()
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

    /// The files, once a call about this path does not fail.
    fn call(&self, call: &'static str, path: &str) -> io::Result<MutexGuard<'_, State>> {
        self.asked.lock().unwrap().push(call);
        let path = key(path);
        let is_awaited = |awaited: &mut Interruption| awaited.0 == call && awaited.1 == path;
        let interruption = self.interruption.lock().unwrap().take_if(is_awaited);
        if let Some((_, _, act)) = interruption {
            act();
        }
        let state = self.state.lock().unwrap();
        if let Some(failing) = state
            .failing
            .iter()
            .find(|entry| entry.is_about(call, &path))
        {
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
        if state.files.remove(&path).is_none() {
            let is_folder = state.has_folder(&path);
            return error(if is_folder {
                ErrorKind::PermissionDenied
            } else {
                ErrorKind::NotFound
            });
        }
        state.folders.insert(State::parent_of(&path).to_owned());
        Ok(())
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
        // As `fs::remove_dir_all`, which removes no file.
        if state.files.contains_key(&path) {
            return error(ErrorKind::NotADirectory);
        }
        if !state.has_folder(&path) {
            return Ok(());
        }
        state.files.retain(|file, _| !file.starts_with(&inside));
        state
            .folders
            .retain(|folder| *folder != path && !folder.starts_with(&inside));
        state.folders.insert(State::parent_of(&path).to_owned());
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
        Ok(Some(RECORDED_AT_MS))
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
        let state = self.call("read", path)?;
        Ok(Box::new(state.file(path)?.clone()))
    }

    fn entries_in(&self, folder: &str) -> io::Result<Vec<(String, EntryKind)>> {
        let state = self.call("list", folder)?;
        let folder = state.resolved(folder);
        if state.files.contains_key(&folder) {
            return error(ErrorKind::NotADirectory);
        }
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
        Ok(entries.into_iter().collect())
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut bytes = self.read(path).unwrap_or_default();
        bytes.extend_from_slice(contents);
        self.write(path, &bytes)
    }
}
