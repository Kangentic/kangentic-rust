//! Copies files on the host to the app as they grow: a session's transcript, byte for byte.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value};
use tokio::time::{Instant, sleep};

use super::host_files::{FileFacts, FileKind, HostFiles, OpenHostFile, on_disk};
use super::{EventSink, OneAtATime, Repeating};
use crate::error::RemoteError;
use crate::host_path::join;
use crate::lock;
use crate::protocol::messages::{HostFileSearch, PtyEvent, WatchedFile};
use kangentic_shared_domain::js::{compare_units, first_units};

/// The bytes `from..to` of the stream to the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamRange {
    pub from: u64,
    pub to: u64,
}

#[derive(Debug, Clone, Copy)]
pub struct FileTailLimits {
    pub interval: Duration,
    pub chunk_bytes: usize,
    pub chunks_per_scan: usize,
    /// How many chunks the last pass of a session may send.
    pub final_chunks: usize,
    /// How long the last pass waits for room on the link.
    pub final_wait: Duration,
    /// How long a search that found nothing waits, doubling up to the maximum.
    pub search_delay: Duration,
    pub search_max_delay: Duration,
}

/// Shorter than the link waits for its answer.
pub const DEFAULT_FINAL_WAIT: Duration = Duration::from_millis(20_000);

const ROOM_POLL: Duration = Duration::from_millis(50);

impl Default for FileTailLimits {
    fn default() -> Self {
        Self {
            interval: Duration::from_millis(250),
            // Its base64 is a 200,000 byte text, which a frame's JSON body holds.
            chunk_bytes: 150_000,
            chunks_per_scan: 2,
            final_chunks: 64,
            final_wait: DEFAULT_FINAL_WAIT,
            search_delay: Duration::from_millis(1_000),
            search_max_delay: Duration::from_millis(15_000),
        }
    }
}

struct Search {
    request: HostFileSearch,
    pattern: Regex,
    next_at: Option<Instant>,
    delay: Option<Duration>,
}

/// How far the copy of one file has got.
struct TailedFile {
    key: String,
    /// `None` while a search has not found it.
    path: Option<String>,
    search: Option<Search>,
    sent: u64,
    /// The furthest `sent` has been. A file shorter than this was cut or replaced.
    reached: u64,
    /// Where on the stream the last `reset` went out.
    reset_sent_at: Option<u64>,
    identity: Option<(u64, u64)>,
    pending_reset: bool,
}

type SharedFile = Arc<Mutex<TailedFile>>;

impl TailedFile {
    fn new(key: &str, path: Option<&str>, search: Option<Search>) -> SharedFile {
        Arc::new(Mutex::new(Self {
            key: key.to_owned(),
            path: path.map(str::to_owned),
            search,
            sent: 0,
            reached: 0,
            reset_sent_at: None,
            identity: None,
            pending_reset: false,
        }))
    }

    fn searching(request: &HostFileSearch) -> Result<SharedFile, RemoteError> {
        let pattern = Regex::new(&request.file_name).map_err(|error| {
            let message = format!(
                "Invalid regular expression: /{}/: {error}",
                request.file_name
            );
            RemoteError::named("SyntaxError", message)
        })?;
        let search = Search {
            request: request.clone(),
            pattern,
            next_at: None,
            delay: None,
        };
        Ok(Self::new(&request.key, None, Some(search)))
    }
}

#[derive(Default)]
struct SessionState {
    files: Vec<SharedFile>,
    closing: bool,
    /// The app that asked is gone, so nothing is sent until it is back or another one asks.
    stale: bool,
    /// Reads of the sizes under way. Nothing is sent meanwhile, so their answer goes first.
    size_reads: usize,
    /// A drop lost part of the stream, so every file is being sent again.
    restarted: bool,
}

#[derive(Default)]
struct Tailing {
    state: Mutex<SessionState>,
    scan: OneAtATime,
}

struct Shared {
    files: Arc<dyn HostFiles>,
    sink: Arc<dyn EventSink>,
    limits: FileTailLimits,
    sessions: Mutex<IndexMap<String, Arc<Tailing>>>,
    timer: Mutex<Option<Repeating>>,
    disposed: AtomicBool,
}

/// Tails the files of every session that asked. It needs a Tokio runtime.
///
/// Locks are taken in this order, and only by code with no `.await` in it: the sessions, one session, one
/// file, then whatever the sink takes.
pub struct FileTail {
    shared: Arc<Shared>,
}

impl FileTail {
    #[must_use]
    pub fn new(
        files: Arc<dyn HostFiles>,
        sink: Arc<dyn EventSink>,
        limits: FileTailLimits,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                files,
                sink,
                limits,
                sessions: Mutex::default(),
                timer: Mutex::default(),
                disposed: AtomicBool::new(false),
            }),
        }
    }

    /// Send these files from now on. One the session already sends keeps its place, and one that is no longer
    /// named stops.
    ///
    /// # Errors
    /// When a search's name is no regular expression. Nothing changes then.
    pub fn watch(
        &self,
        session_id: &str,
        files: &[WatchedFile],
        searches: &[HostFileSearch],
    ) -> Result<(), RemoteError> {
        let mut sessions = lock(&self.shared.sessions);
        let existing = sessions.get(session_id).cloned();
        let mut state = existing.as_ref().map(|existing| lock(&existing.state));
        let held: &[SharedFile] = match &state {
            Some(state) if !state.closing && !state.stale => &state.files,
            _ => &[],
        };
        let kept = |matches: &dyn Fn(&TailedFile) -> bool| {
            held.iter().find(|file| matches(&lock(file))).cloned()
        };
        let mut named = Vec::with_capacity(files.len() + searches.len());
        for file in files {
            let same = kept(&|kept| {
                kept.search.is_none()
                    && kept.key == file.key
                    && kept.path.as_ref() == Some(&file.path)
            });
            named.push(same.unwrap_or_else(|| TailedFile::new(&file.key, Some(&file.path), None)));
        }
        for search in searches {
            let same = kept(&|kept| {
                kept.search
                    .as_ref()
                    .is_some_and(|kept| kept.request == *search)
            });
            named.push(match same {
                Some(same) => same,
                None => TailedFile::searching(search)?,
            });
        }
        match &mut state {
            Some(state) if !state.closing => {
                for file in &named {
                    let mut file = lock(file);
                    file.pending_reset |= state.stale;
                    if state.restarted {
                        file.sent = 0;
                    }
                }
                state.files = named;
                state.stale = false;
                state.restarted = false;
            }
            _ => {
                let tailing = Tailing::default();
                lock(&tailing.state).files = named;
                sessions.insert(session_id.to_owned(), Arc::new(tailing));
            }
        }
        drop(state);
        let mut timer = lock(&self.shared.timer);
        if timer.is_none() {
            let shared = Arc::downgrade(&self.shared);
            *timer = Some(Repeating::start(self.shared.limits.interval, move || {
                scan_all(&shared);
            }));
        }
        Ok(())
    }

    /// The app is gone. A different one starts every file over, with `reset`.
    pub fn mark_detached(&self) {
        for tailing in lock(&self.shared.sessions).values() {
            let mut state = lock(&tailing.state);
            state.stale |= !state.closing;
        }
    }

    /// The same app is back. `lost` is what it never got of what was sent.
    pub fn resume_detached(&self, lost: Option<StreamRange>) {
        for tailing in lock(&self.shared.sessions).values() {
            let mut state = lock(&tailing.state);
            state.stale = false;
            let Some(lost) = lost else { continue };
            state.restarted = true;
            for file in &state.files {
                let mut file = lock(file);
                file.sent = 0;
                let reset_was_lost = file
                    .reset_sent_at
                    .is_some_and(|sent_at| (lost.from..lost.to).contains(&sent_at));
                file.pending_reset |= reset_was_lost;
            }
        }
    }

    /// Send what is left of a session's files, then stop.
    pub fn unwatch(&self, session_id: &str) -> impl Future<Output = ()> + Send + use<> {
        let shared = Arc::clone(&self.shared);
        let session_id = session_id.to_owned();
        let tailing = lock(&shared.sessions).get(&session_id).cloned();
        if let Some(tailing) = &tailing {
            lock(&tailing.state).closing = true;
        }
        async move {
            let Some(tailing) = tailing else { return };
            tailing.scan.finished().await;
            let chunks = shared.limits.final_chunks;
            let last_pass = {
                let state = lock(&tailing.state);
                start_scan(
                    &shared,
                    &session_id,
                    &tailing.scan,
                    &state.files,
                    chunks,
                    true,
                )
            };
            last_pass.await;
            warn_when_behind(&shared, &session_id, &tailing).await;
            let mut sessions = lock(&shared.sessions);
            // A watch during the last pass put a new entry there, which goes on.
            let is_same = sessions
                .get(&session_id)
                .is_some_and(|now| Arc::ptr_eq(now, &tailing));
            if !is_same {
                return;
            }
            sessions.shift_remove(&session_id);
            if sessions.is_empty() {
                lock(&shared.timer).take();
            }
        }
    }

    /// How large each of a session's files is, by key. One that is not there is left out.
    ///
    /// The session sends nothing from this call until the answer is dropped.
    pub fn sizes(&self, session_id: &str) -> impl Future<Output = HeldSizes> + Send + use<> {
        let shared = Arc::clone(&self.shared);
        let reading = lock(&shared.sessions)
            .get(session_id)
            .cloned()
            .map(|tailing| {
                let mut state = lock(&tailing.state);
                state.size_reads += 1;
                let files = state.files.clone();
                drop(state);
                (files, SizeRead(tailing))
            });
        async move {
            let mut sizes = IndexMap::new();
            let Some((files, reading)) = reading else {
                return HeldSizes {
                    sizes,
                    _reading: None,
                };
            };
            for file in files {
                let (key, path) = {
                    let file = lock(&file);
                    (file.key.clone(), file.path.clone())
                };
                let Some(path) = path else { continue };
                if let Some(facts) = facts_of_file(&shared.files, path).await {
                    sizes.insert(key, facts.size);
                }
            }
            HeldSizes {
                sizes,
                _reading: Some(reading),
            }
        }
    }

    pub fn dispose(&self) {
        self.shared.disposed.store(true, Ordering::Relaxed);
        lock(&self.shared.timer).take();
        lock(&self.shared.sessions).clear();
    }

    #[must_use]
    pub fn is_watching(&self, session_id: &str) -> bool {
        lock(&self.shared.sessions).contains_key(session_id)
    }
}

/// The sizes of a session's files. The session sends nothing while this lives.
pub struct HeldSizes {
    pub sizes: IndexMap<String, u64>,
    _reading: Option<SizeRead>,
}

/// Holds a session's sending while it lives.
struct SizeRead(Arc<Tailing>);

impl Drop for SizeRead {
    fn drop(&mut self) {
        lock(&self.0.state).size_reads -= 1;
    }
}

fn scan_all(shared: &Weak<Shared>) {
    let Some(shared) = shared.upgrade() else {
        return;
    };
    let sessions: Vec<(String, Arc<Tailing>)> = lock(&shared.sessions)
        .iter()
        .map(|(session_id, tailing)| (session_id.clone(), Arc::clone(tailing)))
        .collect();
    for (session_id, tailing) in sessions {
        // Held until the scan has begun, so a last pass that closes the session meanwhile waits for it.
        let state = lock(&tailing.state);
        if state.stale || state.closing || state.size_reads > 0 {
            continue;
        }
        let chunks = shared.limits.chunks_per_scan;
        // It runs whether or not anyone waits.
        drop(start_scan(
            &shared,
            &session_id,
            &tailing.scan,
            &state.files,
            chunks,
            false,
        ));
    }
}

fn start_scan(
    shared: &Arc<Shared>,
    session_id: &str,
    scan: &OneAtATime,
    files: &[SharedFile],
    max_chunks: usize,
    last_pass: bool,
) -> impl Future<Output = ()> + Send + use<> {
    let pass = Pass {
        shared: Arc::clone(shared),
        session_id: session_id.to_owned(),
        max_chunks,
        wait_until: last_pass.then(|| Instant::now() + shared.limits.final_wait),
    };
    let files = files.to_vec();
    scan.run(async move {
        for file in files {
            if let Err(error) = pass.scan(&file).await
                && !error.has_code("ENOENT")
            {
                tracing::warn!("[file-tail] {}: {}", short(&pass.session_id), error.message);
            }
        }
    })
}

fn short(session_id: &str) -> &str {
    first_units(session_id, 8)
}

/// One look at a session's files.
struct Pass {
    shared: Arc<Shared>,
    session_id: String,
    max_chunks: usize,
    /// Set in the last pass, which waits this long for room instead of leaving the rest to the next one.
    wait_until: Option<Instant>,
}

impl Pass {
    async fn scan(&self, file: &SharedFile) -> Result<(), RemoteError> {
        if lock(file).path.is_none() {
            self.search_for(file).await;
        }
        let path = lock(file).path.clone();
        match path {
            Some(path) => self.scan_file(file, path).await,
            None => Ok(()),
        }
    }

    async fn search_for(&self, file: &SharedFile) {
        let (folder, pattern, depth) = {
            let file = lock(file);
            let Some(search) = &file.search else { return };
            let too_soon = search
                .next_at
                .is_some_and(|next_at| Instant::now() < next_at);
            if self.wait_until.is_none() && too_soon {
                return;
            }
            (
                search.request.directory.clone(),
                search.pattern.clone(),
                search.request.depth,
            )
        };
        let found = on_disk(&self.shared.files, move |files| {
            find_file(files, &folder, &pattern, depth)
        })
        .await;
        let mut file = lock(file);
        file.path = found;
        if file.path.is_none()
            && let Some(search) = &mut file.search
        {
            let limits = &self.shared.limits;
            let delay = search.delay.map_or(limits.search_delay, |delay| {
                (delay * 2).min(limits.search_max_delay)
            });
            search.delay = Some(delay);
            search.next_at = Some(Instant::now() + delay);
        }
    }

    async fn scan_file(&self, file: &SharedFile, path: String) -> Result<(), RemoteError> {
        let Some(facts) = facts_of_file(&self.shared.files, path.clone()).await else {
            return Ok(());
        };
        let size = facts.size;
        {
            let mut file = lock(file);
            let is_another = file
                .identity
                .is_some_and(|identity| identity != facts.identity || size < file.reached);
            if is_another {
                file.sent = 0;
                file.reached = 0;
                file.pending_reset = true;
            }
            file.identity = Some(facts.identity);
            if size == 0 && file.pending_reset {
                self.emit(&mut file, 0, 0, &[]);
                drop(file);
                self.shared.sink.settle();
                return Ok(());
            }
            if file.sent >= size {
                return Ok(());
            }
        }
        if self.wait_until.is_none() && !self.shared.sink.may_send() {
            return Ok(());
        }
        let opened = on_disk(&self.shared.files, move |files| {
            let opened = files.open(&path)?;
            let facts = opened.facts()?;
            Ok::<_, RemoteError>((opened, facts))
        });
        let (mut opened, opened_facts) = opened.await?;
        // Swapped between the look and the open: the next scan sees the new file and says so.
        if opened_facts.identity != facts.identity {
            return Ok(());
        }
        for _ in 0..self.max_chunks {
            let offset = lock(file).sent;
            if offset >= size {
                break;
            }
            let left = usize::try_from(size - offset).unwrap_or(usize::MAX);
            let length = self.shared.limits.chunk_bytes.min(left);
            let bytes;
            (opened, bytes) = read_chunk(&self.shared.files, opened, offset, length).await;
            let bytes = bytes?;
            if bytes.is_empty() {
                break;
            }
            while !self.shared.sink.may_send() {
                let gives_up = self.wait_until.is_none_or(|until| Instant::now() >= until);
                if gives_up || self.shared.disposed.load(Ordering::Relaxed) {
                    return Ok(());
                }
                sleep(ROOM_POLL).await;
            }
            {
                let mut file = lock(file);
                // A drop that lost bytes sent the file back to its start meanwhile.
                if file.sent != offset {
                    continue;
                }
                self.emit(&mut file, offset, size, &bytes);
                file.sent += bytes.len() as u64;
                file.reached = file.reached.max(file.sent);
            }
            self.shared.sink.settle();
        }
        Ok(())
    }

    fn emit(&self, file: &mut TailedFile, offset: u64, size: u64, bytes: &[u8]) {
        let reset = file.pending_reset;
        let event = Map::from_iter([
            ("type".to_owned(), Value::from("fileChunk")),
            (
                "sessionId".to_owned(),
                Value::from(self.session_id.as_str()),
            ),
            ("key".to_owned(), Value::from(file.key.as_str())),
            ("offset".to_owned(), Value::from(offset)),
            ("reset".to_owned(), Value::from(reset)),
            ("size".to_owned(), Value::from(size)),
            ("data".to_owned(), Value::from(STANDARD.encode(bytes))),
        ]);
        let sent_at = self.shared.sink.emit(PtyEvent(event));
        if reset {
            file.reset_sent_at = Some(sent_at);
        }
        file.pending_reset = false;
    }
}

async fn read_chunk(
    files: &Arc<dyn HostFiles>,
    mut opened: Box<dyn OpenHostFile>,
    offset: u64,
    length: usize,
) -> (Box<dyn OpenHostFile>, Result<Vec<u8>, RemoteError>) {
    on_disk(files, move |_| {
        let bytes = opened.read(offset, length);
        (opened, bytes)
    })
    .await
}

/// The facts of a file, or `None` when there is no file of that name.
async fn facts_of_file(files: &Arc<dyn HostFiles>, path: String) -> Option<FileFacts> {
    on_disk(files, move |files| files.facts(&path).ok())
        .await
        .filter(|facts| facts.kind == FileKind::File)
}

/// Walk a folder for a file, newest name first. A link is neither taken nor followed, so the walk stays inside.
fn find_file(files: &dyn HostFiles, folder: &str, pattern: &Regex, depth: u32) -> Option<String> {
    let mut entries = files.read_folder(folder).unwrap_or_default();
    entries.sort_by(|left, right| compare_units(&right.name, &left.name));
    let named = entries
        .iter()
        .find(|entry| entry.kind == FileKind::File && pattern.is_match(&entry.name));
    if let Some(entry) = named {
        return Some(join(folder, &entry.name));
    }
    let deeper = depth.checked_sub(1)?;
    entries
        .iter()
        .filter(|entry| entry.kind == FileKind::Folder)
        .find_map(|entry| find_file(files, &join(folder, &entry.name), pattern, deeper))
}

async fn warn_when_behind(shared: &Shared, session_id: &str, tailing: &Tailing) {
    let files = lock(&tailing.state).files.clone();
    for file in files {
        let Some(path) = lock(&file).path.clone() else {
            continue;
        };
        let Ok(facts) = on_disk(&shared.files, move |files| files.facts(&path)).await else {
            continue;
        };
        let file = lock(&file);
        if file.sent < facts.size {
            tracing::warn!(
                "[file-tail] {}: stopped {} bytes before the end of file {}",
                short(session_id),
                facts.size - file.sent,
                file.key
            );
        }
    }
}
