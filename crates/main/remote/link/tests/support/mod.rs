//! A host's disk in memory.
#![allow(dead_code, reason = "each test file uses a part of it")]

pub mod log;
pub mod programs;
pub mod wire;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_remote_link::error::RemoteError;
use kangentic_remote_link::helper::host_files::{
    FileFacts, FileKind, FolderEntry, HostFiles, OpenHostFile,
};
use kangentic_shared_types::ExitSequenceStep;
use serde::Deserialize;
use tokio::time::{Instant, sleep};

/// `writeExitSteps`, which `startup` ports: each text at once, and what follows a pause after it.
pub fn type_exit_steps(write: Box<dyn Fn(&str) + Send + Sync>, steps: Vec<ExitSequenceStep>) {
    let mut steps = steps.into_iter();
    while let Some(step) = steps.next() {
        match step {
            ExitSequenceStep::Keys(keys) => write(&keys),
            ExitSequenceStep::Pause(pause) => {
                tokio::spawn(async move {
                    sleep(Duration::from_secs_f64(pause.delay_ms.get() / 1000.0)).await;
                    type_exit_steps(write, steps.collect());
                });
                return;
            }
        }
    }
}

/// The time every test starts at, in milliseconds since 1970.
pub const START_MS: f64 = 1_000_000.0;

/// What someone else does to the disk. The folders of a path are made on the way.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "do", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum DiskStep {
    Write {
        path: String,
        text: String,
        mode: Option<u32>,
    },
    Fill {
        path: String,
        bytes: usize,
    },
    Append {
        path: String,
        text: String,
    },
    Replace {
        path: String,
        text: String,
    },
    Folder {
        path: String,
        age_ms: Option<f64>,
    },
    Link {
        path: String,
        to: String,
    },
    Remove {
        path: String,
    },
    /// From now on this call, by Node's name for it, fails for this path.
    Fail {
        call: String,
        path: String,
        code: String,
    },
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub kind: FileKind,
    /// Shared, so an open file sees a write and outlives its name.
    bytes: Arc<Mutex<Vec<u8>>>,
    pub identity: u64,
    pub modified_ms: f64,
    pub mode: u32,
    leads_to: Option<String>,
}

impl Entry {
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Default)]
struct State {
    entries: IndexMap<String, Entry>,
    identities: u64,
    failing: HashMap<String, String>,
    log: Vec<String>,
}

type Hook = Arc<dyn Fn(&str) + Send + Sync>;

/// The disk. Its clock is Tokio's, so a paused test moves it.
#[derive(Clone)]
pub struct MemoryFiles {
    started: Instant,
    state: Arc<Mutex<State>>,
    on_call: Arc<Mutex<Option<Hook>>>,
}

fn failure(code: &str, call: &str, path: &str) -> RemoteError {
    let text = kangentic_remote_link::node_error::text_of(code).unwrap_or_default();
    RemoteError::new(format!("{code}: {text}, {call} '{path}'")).with_code(code)
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

impl State {
    fn add(&mut self, now: f64, path: &str, kind: FileKind, bytes: &[u8], mode: u32) {
        self.identities += 1;
        let entry = Entry {
            kind,
            bytes: Arc::new(Mutex::new(bytes.to_vec())),
            identity: self.identities,
            modified_ms: now,
            mode,
            leads_to: None,
        };
        self.entries.insert(path.to_owned(), entry);
    }

    fn add_folders(&mut self, now: f64, path: &str) {
        let ends = path.match_indices('/').map(|(index, _)| index).skip(1);
        for end in ends.chain([path.len()]) {
            if end > 0 && !self.entries.contains_key(&path[..end]) {
                self.add(now, &path[..end], FileKind::Folder, &[], 0o755);
            }
        }
    }

    fn put(&mut self, now: f64, path: &str, bytes: &[u8], mode: Option<u32>) {
        if let Some(existing) = self.entries.get_mut(path) {
            *existing
                .bytes
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = bytes.to_vec();
            existing.modified_ms = now;
            existing.mode = mode.unwrap_or(existing.mode);
            return;
        }
        self.add_folders(now, folder_of(path));
        self.add(now, path, FileKind::File, bytes, mode.unwrap_or(0o644));
    }

    fn remove(&mut self, path: &str) {
        let inside = format!("{path}/");
        self.entries
            .retain(|other, _| other != path && !other.starts_with(&inside));
    }

    fn follow(&self, call: &str, path: &str) -> Result<(String, Entry), RemoteError> {
        let entry = self
            .entries
            .get(path)
            .ok_or_else(|| failure("ENOENT", call, path))?;
        match &entry.leads_to {
            Some(to) => self.follow(call, to),
            None => Ok((path.to_owned(), entry.clone())),
        }
    }

    /// Note a change. The names of staged files count up in each program its own way, so they are left out.
    fn note(&mut self, text: &str) {
        let words = text.split(' ').map(|word| {
            let Some(staged) = word.strip_suffix(".tmp") else {
                return word.to_owned();
            };
            let mut target =
                staged.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '-');
            target = target.strip_suffix(".kangentic").unwrap_or(target);
            let target =
                target.trim_end_matches(|letter: char| letter.is_ascii_digit() || letter == '.');
            format!("{target}.staging")
        });
        let line = words.collect::<Vec<_>>().join(" ");
        self.log.push(line);
    }
}

fn facts_of(entry: &Entry) -> FileFacts {
    FileFacts {
        kind: entry.kind,
        size: entry.bytes().len() as u64,
        modified_ms: entry.modified_ms,
        identity: (1, entry.identity),
        mode: entry.mode,
    }
}

impl MemoryFiles {
    pub fn new() -> Self {
        Self {
            started: Instant::now(),
            state: Arc::default(),
            on_call: Arc::default(),
        }
    }

    /// Call this with `<call> <path>` before each call answers, with nothing locked.
    pub fn on_call(&self, hook: impl Fn(&str) + Send + Sync + 'static) {
        *self.on_call.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn write_text(&self, path: &str, text: &str) {
        self.state().put(self.now_ms(), path, text.as_bytes(), None);
    }

    pub fn text(&self, path: &str) -> Option<String> {
        let bytes = self.state().entries.get(path)?.bytes();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn set_modified(&self, path: &str, modified_ms: f64) {
        if let Some(entry) = self.state().entries.get_mut(path) {
            entry.modified_ms = modified_ms;
        }
    }

    pub fn entries(&self) -> IndexMap<String, Entry> {
        self.state().entries.clone()
    }

    /// What the port did to the disk.
    pub fn log(&self) -> Vec<String> {
        self.state().log.clone()
    }

    pub fn apply(&self, step: &DiskStep) {
        let now = self.now_ms();
        let mut state = self.state();
        match step {
            DiskStep::Write { path, text, mode } => state.put(now, path, text.as_bytes(), *mode),
            DiskStep::Fill { path, bytes } => {
                let bytes: Vec<u8> = (0..=250).cycle().take(*bytes).collect();
                state.put(now, path, &bytes, None);
            }
            DiskStep::Append { path, text } => {
                let mut bytes = state.entries.get(path).map_or_else(Vec::new, Entry::bytes);
                bytes.extend_from_slice(text.as_bytes());
                state.put(now, path, &bytes, None);
            }
            DiskStep::Replace { path, text } => {
                state.entries.shift_remove(path);
                state.put(now, path, text.as_bytes(), None);
            }
            DiskStep::Folder { path, age_ms } => {
                state.add_folders(now, path);
                state.entries[path].modified_ms = now - age_ms.unwrap_or_default();
            }
            DiskStep::Link { path, to } => {
                state.add_folders(now, folder_of(path));
                state.add(now, path, FileKind::Link, &[], 0o777);
                state.entries[path].leads_to = Some(to.clone());
            }
            DiskStep::Remove { path } => state.remove(path),
            DiskStep::Fail { call, path, code } => {
                state.failing.insert(format!("{call} {path}"), code.clone());
            }
        }
    }

    fn called(&self, call: &str, path: &str) -> Result<(), RemoteError> {
        let key = format!("{call} {path}");
        let hook = self
            .on_call
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        if let Some(hook) = hook {
            hook(&key);
        }
        match self.state().failing.get(&key) {
            Some(code) => Err(failure(code, call, path)),
            None => Ok(()),
        }
    }
}

struct OpenEntry {
    disk: MemoryFiles,
    entry: Entry,
    path: String,
}

impl OpenHostFile for OpenEntry {
    fn facts(&self) -> Result<FileFacts, RemoteError> {
        Ok(facts_of(&self.entry))
    }

    fn read(&mut self, offset: u64, length: usize) -> Result<Vec<u8>, RemoteError> {
        self.disk.called("read", &self.path)?;
        let offset = usize::try_from(offset).unwrap_or(usize::MAX);
        Ok(self
            .entry
            .bytes()
            .into_iter()
            .skip(offset)
            .take(length)
            .collect())
    }
}

impl HostFiles for MemoryFiles {
    fn now_ms(&self) -> f64 {
        START_MS + self.started.elapsed().as_secs_f64() * 1000.0
    }

    fn facts(&self, path: &str) -> Result<FileFacts, RemoteError> {
        self.called("stat", path)?;
        Ok(facts_of(&self.state().follow("stat", path)?.1))
    }

    fn link_facts(&self, path: &str) -> Result<FileFacts, RemoteError> {
        self.called("lstat", path)?;
        let state = self.state();
        let entry = state.entries.get(path);
        entry
            .map(facts_of)
            .ok_or_else(|| failure("ENOENT", "lstat", path))
    }

    fn access(&self, path: &str) -> Result<(), RemoteError> {
        self.called("access", path)?;
        self.state().follow("access", path).map(drop)
    }

    fn real_path(&self, path: &str) -> Result<String, RemoteError> {
        self.called("realpath", path)?;
        Ok(self.state().follow("realpath", path)?.0)
    }

    fn read(&self, path: &str) -> Result<Vec<u8>, RemoteError> {
        self.called("readFile", path)?;
        let (_, entry) = self.state().follow("open", path)?;
        if entry.kind == FileKind::Folder {
            // Node names no path here, because it reads what it has opened.
            let error = RemoteError::new("EISDIR: illegal operation on a directory, read");
            return Err(error.with_code("EISDIR"));
        }
        Ok(entry.bytes())
    }

    fn open(&self, path: &str) -> Result<Box<dyn OpenHostFile>, RemoteError> {
        self.called("open", path)?;
        let (_, entry) = self.state().follow("open", path)?;
        Ok(Box::new(OpenEntry {
            disk: self.clone(),
            entry,
            path: path.to_owned(),
        }))
    }

    fn read_folder(&self, path: &str) -> Result<Vec<FolderEntry>, RemoteError> {
        self.called("readdir", path)?;
        let state = self.state();
        if state.follow("scandir", path)?.1.kind != FileKind::Folder {
            return Err(failure("ENOTDIR", "scandir", path));
        }
        let start = format!("{path}/");
        Ok(state
            .entries
            .iter()
            .filter_map(|(other, entry)| {
                let name = other.strip_prefix(&start)?;
                (!name.contains('/')).then(|| FolderEntry {
                    name: name.to_owned(),
                    kind: entry.kind,
                })
            })
            .collect())
    }

    fn write(&self, path: &str, bytes: &[u8], mode: u32) -> Result<(), RemoteError> {
        self.called("writeFile", path)?;
        let mut state = self.state();
        state.note(&format!("write {path} {mode:o}"));
        state.put(self.now_ms(), path, bytes, Some(mode));
        Ok(())
    }

    fn set_mode(&self, path: &str, mode: u32) -> Result<(), RemoteError> {
        self.called("chmod", path)?;
        let mut state = self.state();
        state.note(&format!("chmod {path} {mode:o}"));
        let entry = state.entries.get_mut(path);
        entry.ok_or_else(|| failure("ENOENT", "chmod", path))?.mode = mode;
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<(), RemoteError> {
        self.called("rename", to)?;
        let mut state = self.state();
        let entry = state
            .entries
            .shift_remove(from)
            .ok_or_else(|| failure("ENOENT", "rename", from))?;
        state.note(&format!("rename {from} {to}"));
        state.entries.insert(to.to_owned(), entry);
        Ok(())
    }

    fn hard_link(&self, from: &str, to: &str) -> Result<(), RemoteError> {
        self.called("link", to)?;
        let mut state = self.state();
        if state.entries.contains_key(to) {
            return Err(failure("EEXIST", "link", from));
        }
        let (_, entry) = state.follow("link", from)?;
        state.note(&format!("link {from} {to}"));
        state.entries.insert(to.to_owned(), entry);
        Ok(())
    }

    fn make_folder(&self, path: &str) -> Result<(), RemoteError> {
        self.called("mkdir", path)?;
        let mut state = self.state();
        if state.entries.contains_key(path) {
            return Err(failure("EEXIST", "mkdir", path));
        }
        state.note(&format!("mkdir {path}"));
        state.add(self.now_ms(), path, FileKind::Folder, &[], 0o755);
        Ok(())
    }

    fn make_folders(&self, path: &str) -> Result<(), RemoteError> {
        self.called("mkdir", path)?;
        self.state().add_folders(self.now_ms(), path);
        Ok(())
    }

    fn remove_folder(&self, path: &str) -> Result<(), RemoteError> {
        self.called("rmdir", path)?;
        let mut state = self.state();
        let inside = format!("{path}/");
        if state.entries.keys().any(|other| other.starts_with(&inside)) {
            return Err(failure("ENOTEMPTY", "rmdir", path));
        }
        if state.entries.shift_remove(path).is_none() {
            return Err(failure("ENOENT", "rmdir", path));
        }
        state.note(&format!("rmdir {path}"));
        Ok(())
    }

    fn remove_file(&self, path: &str) -> Result<(), RemoteError> {
        self.called("unlink", path)?;
        let mut state = self.state();
        let entry = state.entries.get(path);
        if entry.is_some_and(|entry| entry.kind == FileKind::Folder) {
            return Err(failure("EISDIR", "unlink", path));
        }
        if state.entries.shift_remove(path).is_none() {
            return Err(failure("ENOENT", "unlink", path));
        }
        // The original removes a staged file with `rm`.
        let call = if path.ends_with(".tmp") {
            "rm"
        } else {
            "unlink"
        };
        state.note(&format!("{call} {path}"));
        Ok(())
    }

    fn remove_all(&self, path: &str) -> Result<(), RemoteError> {
        self.called("rm", path)?;
        let mut state = self.state();
        if state.entries.contains_key(path) {
            state.note(&format!("rm {path}"));
        }
        state.remove(path);
        Ok(())
    }
}
