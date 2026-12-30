//! Files in memory, with `/` between folders. Another way to write a path finds the same file.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, ErrorKind};
use std::sync::{Mutex, MutexGuard};

use kangentic_agent_adapters_shared::claude_droid_warp::HomeDisk;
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

#[derive(Debug, Default)]
struct State {
    files: BTreeMap<String, FakeFile>,
    /// Folders that stay when they are empty.
    folders: BTreeSet<String>,
    /// When a folder changed, for one that has a time of its own.
    folder_times: BTreeMap<String, i64>,
    links: BTreeMap<String, String>,
    /// What a call about a path fails with, and how often it still does.
    failing: BTreeMap<(&'static str, String), (ErrorKind, usize)>,
    /// What is neither a file, a folder nor a link, such as a socket.
    others: BTreeSet<String>,
    /// The files of a network share that does not answer.
    away: BTreeSet<String>,
    calls: Vec<String>,
}

#[derive(Debug, Default)]
pub struct FakeDisk {
    state: Mutex<State>,
    /// What a look at a file says its mode is, for one that has a mode.
    pub modes: Mutex<BTreeMap<String, u32>>,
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
        };
        self.state.lock().unwrap().files.insert(key(path), file);
    }

    pub fn put_folder(&self, path: &str) {
        self.state.lock().unwrap().folders.insert(key(path));
    }

    /// A folder that changed then. It stays when it is empty.
    pub fn put_folder_at(&self, path: &str, changed_at_ms: i64) {
        self.put_folder(path);
        let mut state = self.state.lock().unwrap();
        state.folder_times.insert(key(path), changed_at_ms);
    }

    pub fn put_other(&self, path: &str) {
        self.state.lock().unwrap().others.insert(key(path));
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

    /// Lets one kind of call about a path fail: `stat`, `read`, `list`, `write`, `mkdir`, `rename` or `remove`.
    pub fn fail(&self, call: &'static str, path: &str, kind: ErrorKind) {
        self.fail_times(call, path, kind, usize::MAX);
    }

    /// [`Self::fail`], for the next few calls.
    pub fn fail_times(&self, call: &'static str, path: &str, kind: ErrorKind, times: usize) {
        let mut state = self.state.lock().unwrap();
        state.failing.insert((call, key(path)), (kind, times));
    }

    /// The network share that holds this file does not answer any more.
    pub fn lose_share_of(&self, path: &str) {
        self.state.lock().unwrap().away.insert(key(path));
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

    /// When every file changed, in seconds after the start of the recordings.
    pub fn times(&self) -> BTreeMap<String, i64> {
        let state = self.state.lock().unwrap();
        let seconds = |file: &FakeFile| (file.changed_at_ms - RECORDED_AT_MS) / 1000;
        state
            .files
            .iter()
            .map(|(path, file)| (path.clone(), seconds(file)))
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
        if state.away.contains(&key(path)) {
            // ERROR_BAD_NETPATH of Windows
            return Err(io::Error::from_raw_os_error(53));
        }
        match state.failing.get_mut(&(call, key(path))) {
            Some((kind, times)) if *times > 0 => {
                *times -= 1;
                error(*kind)
            }
            _ => Ok(state),
        }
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
            let mut stat = stat_of(EntryKind::File, Some(file));
            stat.mode = self.modes.lock().unwrap().get(&path).copied();
            return Ok(stat);
        }
        if state.others.contains(&path) {
            return Ok(stat_of(EntryKind::Other, None));
        }
        if !state.has_folder(&path) {
            return error(ErrorKind::NotFound);
        }
        let mut stat = stat_of(EntryKind::Directory, None);
        if let Some(changed_at_ms) = state.folder_times.get(&path) {
            stat.modified_ns = i128::from(*changed_at_ms) * 1_000_000;
        }
        Ok(stat)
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
        state.failing.remove(&("write", from.clone()));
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
        if state.files.contains_key(&path) {
            return error(ErrorKind::NotADirectory);
        }
        state.files.retain(|file, _| !file.starts_with(&inside));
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
        let mut state = self.call("mkdir", path)?;
        let path = state.resolved(path);
        if state.has(&path) {
            return error(ErrorKind::AlreadyExists);
        }
        state.may_hold(&path)?;
        state.folder_times.remove(&path);
        state.folders.insert(path);
        Ok(())
    }

    fn make_private(&self, _directory: &str) -> io::Result<()> {
        Ok(())
    }

    fn create_temp_directory(&self, prefix: &str) -> io::Result<String> {
        let path = format!("{prefix}000001");
        self.create_directories(&path)?;
        Ok(path)
    }
}

impl HomeDisk for FakeDisk {
    fn copy_new(&self, from: &str, to: &str) -> io::Result<()> {
        if self.exists(to) {
            return error(ErrorKind::AlreadyExists);
        }
        self.copy(from, to)
    }

    fn copy_times(&self, from: &str, to: &str) -> io::Result<()> {
        let mut state = self.call("write", to)?;
        let (from, to) = (state.resolved(from), state.resolved(to));
        let changed_at_ms = state.files.get(&from).map(|file| file.changed_at_ms);
        match (changed_at_ms, state.files.get_mut(&to)) {
            (Some(changed_at_ms), Some(file)) => {
                file.changed_at_ms = changed_at_ms;
                Ok(())
            }
            _ => error(ErrorKind::NotFound),
        }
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
        Ok(entries.into_iter().collect())
    }

    fn append(&self, path: &str, contents: &[u8]) -> io::Result<()> {
        let mut bytes = self.read(path).unwrap_or_default();
        bytes.extend_from_slice(contents);
        self.write(path, &bytes)
    }
}
