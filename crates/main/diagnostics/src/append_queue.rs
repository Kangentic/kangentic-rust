//! Adds lines to log files without making the caller wait for the disk.
//!
//! A line goes into a queue of its file and a thread of the runtime writes it. Lines that wait together are
//! written together. One write per file runs at a time, so the order is kept. A write that fails loses its
//! lines and nothing else.
//!
//! A file can have a limit. The next lines that would pass it first turn the file over to `<file>.1`, so one
//! log never takes more than twice its limit.
//!
//! An app that ends right after it logged calls [`AppendQueue::drain`], which writes what still waits.

use std::collections::{HashMap, HashSet};
use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, PoisonError};

use kangentic_agent_common::files::{Files, SystemFiles};
use kangentic_shared_domain::js;
use tokio::runtime::Handle;

use crate::lock;

/// The ending of a file that was turned over.
pub const ROTATED_FILE_SUFFIX: &str = ".1";

/// Files that text can be added to.
pub trait AppendFiles: Files {
    /// `fs.appendFile(path, text)`, which makes a file that is not there.
    fn append(&self, path: &str, text: &str) -> io::Result<()>;
}

impl AppendFiles for SystemFiles {
    fn append(&self, path: &str, text: &str) -> io::Result<()> {
        let mut file = OpenOptions::new().append(true).create(true).open(path)?;
        file.write_all(text.as_bytes())
    }
}

/// Lines a write took off the queue and has not finished with.
struct InFlight {
    id: u64,
    text: Arc<str>,
}

#[derive(Default)]
struct State {
    waiting: HashMap<String, Vec<String>>,
    /// The files a write runs for now.
    writing: HashSet<String>,
    in_flight: HashMap<String, InFlight>,
    next_id: u64,
    made_directories: HashSet<String>,
    max_bytes: HashMap<String, u64>,
    /// How long a file with a limit is. The original starts from its size in bytes and then adds the length
    /// of the text in UTF-16 units, so text that is not ASCII counts for less than it takes.
    lengths: HashMap<String, u64>,
}

impl State {
    /// Whether [`AppendQueue::drain`] wrote the lines in the meantime.
    fn is_drained(&self, path: &str, id: u64) -> bool {
        self.in_flight.get(path).is_none_or(|batch| batch.id != id)
    }
}

struct Shared {
    files: Arc<dyn AppendFiles>,
    state: Mutex<State>,
    idle: Condvar,
}

/// The queue. The app makes one, and every log goes through it.
#[derive(Clone)]
pub struct AppendQueue {
    shared: Arc<Shared>,
    runtime: Handle,
}

impl AppendQueue {
    /// Writes run on the threads `runtime` keeps for work that blocks.
    #[must_use]
    pub fn new(files: Arc<dyn AppendFiles>, runtime: Handle) -> Self {
        Self {
            shared: Arc::new(Shared {
                files,
                state: Mutex::default(),
                idle: Condvar::new(),
            }),
            runtime,
        }
    }

    pub(crate) fn files(&self) -> &Arc<dyn AppendFiles> {
        &self.shared.files
    }

    pub(crate) fn runtime(&self) -> &Handle {
        &self.runtime
    }

    /// `queueAppend(filePath, line)`: adds `line`, which brings its own line end. Never waits for the disk.
    pub fn append(&self, path: &str, line: String) {
        self.enqueue(&mut lock(&self.shared.state), path, line);
    }

    /// `queueAppendWithRotation(filePath, line, maxBytes)`: [`Self::append`] to a file with a limit. The
    /// limit is looked at once per write, so lines that wait together can pass it together.
    pub fn append_with_rotation(&self, path: &str, line: String, max_bytes: u64) {
        let mut state = lock(&self.shared.state);
        state.max_bytes.insert(path.to_owned(), max_bytes);
        self.enqueue(&mut state, path, line);
    }

    fn enqueue(&self, state: &mut State, path: &str, line: String) {
        if let Some(waiting) = state.waiting.get_mut(path) {
            waiting.push(line);
        } else {
            state.waiting.insert(path.to_owned(), vec![line]);
        }
        if state.writing.insert(path.to_owned()) {
            let (shared, path) = (Arc::clone(&self.shared), path.to_owned());
            self.runtime
                .spawn_blocking(move || shared.write_waiting(&path));
        }
    }

    /// `resetRotationState(filePath)`: forgets how long the file is. Call it after the file was deleted or
    /// emptied.
    pub fn reset_rotation(&self, path: &str) {
        lock(&self.shared.state).lengths.remove(path);
    }

    /// `drainQueuedAppendsSync()`: writes everything that waits, before it returns. For an app that ends now.
    ///
    /// Lines a write already took are written again ahead of the later ones, unless that write has not come
    /// to them yet, and then it leaves them. So no line is lost, and one can be there twice.
    pub fn drain(&self) {
        let paths: HashSet<String> = {
            let state = lock(&self.shared.state);
            let paths = state.in_flight.keys().chain(state.waiting.keys());
            paths.cloned().collect()
        };
        for path in paths {
            let text = {
                let mut state = lock(&self.shared.state);
                let taken = state.in_flight.remove(&path);
                let mut text = taken.map_or_else(String::new, |batch| batch.text.to_string());
                for line in state.waiting.remove(&path).unwrap_or_default() {
                    text.push_str(&line);
                }
                text
            };
            if text.is_empty() {
                continue;
            }
            // A failure loses the lines of this file. There is nobody left to tell.
            if self.shared.make_directory(&path).is_ok() {
                // A failure loses these lines, and there is nobody left to tell.
                let _ = self.shared.files.append(&path, &text);
            }
            lock(&self.shared.state).lengths.remove(&path);
        }
    }

    /// `flushAllForTest()`: waits until nothing waits and no write runs.
    pub fn wait_until_written(&self) {
        let mut state = lock(&self.shared.state);
        while !state.writing.is_empty() {
            state = (self.shared.idle.wait(state)).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

impl Shared {
    fn write_waiting(&self, path: &str) {
        loop {
            let (id, text) = {
                let mut state = lock(&self.state);
                let Some(lines) = state.waiting.remove(path) else {
                    state.writing.remove(path);
                    drop(state);
                    self.idle.notify_all();
                    return;
                };
                state.next_id += 1;
                let (id, text) = (state.next_id, Arc::<str>::from(lines.concat()));
                let batch = InFlight {
                    id,
                    text: Arc::clone(&text),
                };
                state.in_flight.insert(path.to_owned(), batch);
                (id, text)
            };
            // The lines are lost when this fails: a full disk, a locked file. The next ones are tried again.
            let _ = self.write(path, id, &text);
            let mut state = lock(&self.state);
            if !state.is_drained(path, id) {
                state.in_flight.remove(path);
            }
        }
    }

    fn write(&self, path: &str, id: u64, text: &str) -> io::Result<()> {
        self.make_directory(path)?;
        self.learn_length(path);
        let added = js::length(text) as u64;
        if lock(&self.state).is_drained(path, id) {
            return Ok(());
        }
        self.turn_over(path, added);
        if lock(&self.state).is_drained(path, id) {
            return Ok(());
        }
        self.files.append(path, text)?;
        let mut state = lock(&self.state);
        if !state.is_drained(path, id) && state.max_bytes.contains_key(path) {
            *state.lengths.entry(path.to_owned()).or_default() += added;
        }
        Ok(())
    }

    fn make_directory(&self, path: &str) -> io::Result<()> {
        let directory = Path::new(path).parent().unwrap_or(Path::new("."));
        let directory = directory.to_string_lossy();
        if lock(&self.state).made_directories.contains(&*directory) {
            return Ok(());
        }
        self.files.create_directories(&directory)?;
        lock(&self.state)
            .made_directories
            .insert(directory.into_owned());
        Ok(())
    }

    /// Starts from the size on disk, so an app that starts again knows how long the file already is.
    fn learn_length(&self, path: &str) {
        {
            let state = lock(&self.state);
            if !state.max_bytes.contains_key(path) || state.lengths.contains_key(path) {
                return;
            }
        }
        let size = self.files.stat(path).map_or(0, |stat| stat.size);
        lock(&self.state).lengths.insert(path.to_owned(), size);
    }

    fn turn_over(&self, path: &str, added: u64) {
        {
            let state = lock(&self.state);
            let Some(max_bytes) = state.max_bytes.get(path) else {
                return;
            };
            if state.lengths.get(path).copied().unwrap_or(0) + added <= *max_bytes {
                return;
            }
        }
        let rotated = format!("{path}{ROTATED_FILE_SUFFIX}");
        // Deleted first, so a copy somebody has open fails this step and not the next.
        let _ = self.files.remove_file(&rotated);
        // When the file cannot be moved it is still the one written to, so it keeps its length and the next
        // write tries again.
        if self.files.rename(path, &rotated).is_ok() {
            lock(&self.state).lengths.insert(path.to_owned(), 0);
        }
    }
}
