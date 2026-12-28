//! The files on a host a session copies while they grow.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use indexmap::IndexMap;
use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::agent::cli_target::{mirror_path_to_host, root_path_to_host};
use kangentic_remote_link::protocol::messages::{HostFileSearch, PtyEvent, WatchedFile};
use kangentic_shared_types::{RemoteTranscriptFile, RemoteTranscriptSearch};

use super::{Entry, Relay, RemoteSessionRegistration, RemoteSessionRelay};
use crate::error::{HostError, Result};
use crate::remote_host_service::WatchFilesAnswer;
use crate::script_answer::from_base64;
use crate::{lock, share, short_id};

/// `Number.MAX_SAFE_INTEGER`
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// A piece of a tailed file: the pty host's `fileChunk` event.
#[derive(Debug, Clone, PartialEq)]
pub struct FileChunkEvent {
    pub session_id: String,
    pub key: String,
    /// As the host sent it, which can be no offset at all.
    pub offset: f64,
    /// The host's file was replaced, so the copy starts over.
    pub reset: bool,
    /// The size of the whole file. A program from before it was sent leaves it out.
    pub size: Option<f64>,
    pub data: String,
}

impl FileChunkEvent {
    /// `None` for an event that is no whole `fileChunk`.
    #[must_use]
    pub fn read(event: &PtyEvent) -> Option<Self> {
        let number = |key| event.get(key).and_then(serde_json::Value::as_f64);
        (event.kind() == "fileChunk").then_some(())?;
        Some(Self {
            session_id: event.text("sessionId")?.to_owned(),
            key: event.text("key")?.to_owned(),
            // No number is no offset, which the relay logs.
            offset: number("offset").unwrap_or(f64::NAN),
            reset: event
                .get("reset")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(false),
            size: number("size"),
            data: event.text("data")?.to_owned(),
        })
    }

    /// The offset, unless the tail of a host never sends it.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a whole number from 0 to 2^53 fits"
    )]
    fn plausible_offset(&self) -> Option<u64> {
        let is_safe = self.offset.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(&self.offset);
        let starts_over_late = self.reset && self.offset != 0.0;
        let is_past_the_end = self.size.is_some_and(|size| self.offset > size);
        (is_safe && !starts_over_late && !is_past_the_end).then_some(self.offset as u64)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TailKind {
    File,
    Index,
    /// An export, which is another file each time. It is copied beside its place until it is whole.
    Snapshot,
}

/// A file that is followed.
pub(super) struct Tail {
    pub local_path: String,
    pub kind: TailKind,
    search: Option<RemoteTranscriptSearch>,
    /// The host sends the file again from its start when a drop lost a piece.
    restarts: AtomicBool,
    /// Held while a piece is written, so only a thread that may block takes it.
    progress: Mutex<TailProgress>,
}

#[derive(Default)]
struct TailProgress {
    started: bool,
    /// Where the next piece of a staged export goes.
    staged_end: Option<u64>,
    write_failed: bool,
}

/// By the key the host sends their pieces under.
pub(super) type Tails = IndexMap<String, Arc<Tail>>;

impl Tail {
    pub fn new(local_path: String, kind: TailKind) -> Self {
        Self {
            local_path,
            kind,
            search: None,
            restarts: AtomicBool::default(),
            progress: Mutex::default(),
        }
    }

    pub fn of_file(file: &RemoteTranscriptFile) -> Self {
        match file {
            RemoteTranscriptFile::Path(path) => Self::new(path.clone(), TailKind::File),
            RemoteTranscriptFile::RemoteTranscriptSearch(search) => Self {
                search: Some(search.clone()),
                ..Self::new(search.local_path.clone(), TailKind::File)
            },
        }
    }
}

pub(super) fn note_restarts(tails: &Tails, answer: &WatchFilesAnswer) {
    for tail in tails.values() {
        tail.restarts
            .store(answer.restarts == Some(true), Ordering::Relaxed);
    }
}

#[derive(Default)]
pub(super) struct TailRequest {
    pub files: Vec<WatchedFile>,
    pub searches: Vec<HostFileSearch>,
}

/// Where an export is until it is whole.
pub(super) fn staged_path(local_path: &str) -> String {
    format!("{local_path}.part")
}

/// What a piece left behind.
struct Written {
    /// Where the piece ends.
    end: u64,
    size: u64,
}

impl RemoteSessionRelay {
    /// Writes a piece of a file into its copy. It writes before it returns, so what a host sent before it
    /// answered a release is in the copy by the time the release goes on. Call it where a thread may block.
    pub fn deliver_chunk(&self, event: &FileChunkEvent) {
        let relay = &self.0;
        let entry = lock(&relay.sessions).held.get(&event.session_id).cloned();
        let Some(entry) = entry else {
            return;
        };
        let tail = lock(&entry.state).tails.get(&event.key).cloned();
        let Some(tail) = tail else {
            return;
        };
        let Some(offset) = event.plausible_offset() else {
            relay.log(&format!(
                "dropped a transcript chunk with an impossible offset for {}",
                entry.short_id()
            ));
            return;
        };
        let is_snapshot = tail.kind == TailKind::Snapshot;
        let written = {
            let mut progress = lock(&tail.progress);
            let starts_over = event.reset || offset == 0;
            if is_snapshot && !starts_over && progress.staged_end != Some(offset) {
                return;
            }
            let written = relay.write_chunk(&tail, &mut progress, event, offset);
            if written.is_err() {
                progress.staged_end = progress.staged_end.filter(|_| !is_snapshot);
                progress.write_failed = true;
            }
            written
        };
        let written = match written {
            Ok(Some(written)) => written,
            Ok(None) => return,
            Err(error) => {
                relay.report(&error, "transcript_write");
                relay.log(&format!(
                    "could not write the transcript for {}: {}",
                    entry.short_id(),
                    error.message()
                ));
                return;
            }
        };
        match tail.kind {
            TailKind::File => {}
            TailKind::Snapshot => {
                relay.after_snapshot_chunk(&entry, &tail, event.size, written.size)
            }
            TailKind::Index => {
                if event.reset {
                    lock(&entry.state).index_baseline = None;
                }
                if event.size.is_none_or(|size| as_number(written.end) >= size) {
                    relay.read_index(&entry);
                }
            }
        }
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "a file is smaller than 2^53 bytes"
)]
const fn as_number(bytes: u64) -> f64 {
    bytes as f64
}

impl Relay {
    /// `None` for a piece past the end of a copy that the host sends again from its start.
    fn write_chunk(
        &self,
        tail: &Tail,
        progress: &mut TailProgress,
        event: &FileChunkEvent,
        offset: u64,
    ) -> Result<Option<Written>> {
        let disk = &self.deps.disk;
        let is_snapshot = tail.kind == TailKind::Snapshot;
        let starts_over = event.reset || offset == 0;
        let restarts = tail.restarts.load(Ordering::Relaxed);
        if !is_snapshot && restarts && !progress.write_failed && !starts_over {
            let size = match disk.stat(&tail.local_path) {
                Ok(stat) => stat.size,
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                    ) =>
                {
                    0
                }
                Err(error) => return Err(HostError::file(&error, "stat", &tail.local_path)),
            };
            if offset > size {
                return Ok(None);
            }
        }
        let target = if is_snapshot {
            staged_path(&tail.local_path)
        } else {
            tail.local_path.clone()
        };
        let failed =
            |call: &'static str| move |error: io::Error| HostError::open_file(&error, call);
        let folder = self.deps.platform.dirname(&target);
        let made = disk.create_directories(&folder);
        made.map_err(|error| HostError::file(&error, "mkdir", &folder))?;
        let opened = disk.open_to_write(&target, !is_snapshot || starts_over);
        let mut file = opened.map_err(|error| HostError::file(&error, "open", &target))?;
        let is_first = tail.kind == TailKind::File && !progress.started;
        let is_stale = match event.size {
            Some(size) if is_first => as_number(file.size().map_err(failed("fstat"))?) > size,
            _ => false,
        };
        let empties = if is_snapshot {
            starts_over
        } else {
            event.reset || is_stale
        };
        if empties {
            file.empty().map_err(failed("ftruncate"))?;
        }
        progress.started = true;
        let bytes = from_base64(&event.data);
        if !bytes.is_empty() {
            file.write_at(offset, &bytes).map_err(failed("write"))?;
        }
        let end = offset + bytes.len() as u64;
        let mut size = 0;
        if is_snapshot {
            size = file.size().map_err(failed("fstat"))?;
            progress.staged_end = Some(end);
        }
        Ok(Some(Written { end, size }))
    }

    /// Puts a staged export in place once all of it is there.
    fn after_snapshot_chunk(&self, entry: &Entry, tail: &Tail, size: Option<f64>, written: u64) {
        match size {
            None => {
                let had_warned = std::mem::replace(&mut lock(&entry.state).warned_no_size, true);
                if !had_warned {
                    self.log(&format!(
                        "the host's program sends no file size, so the transcript of {} cannot be told whole. Restart the program on the host.",
                        entry.short_id()
                    ));
                }
            }
            Some(size) if size > 0.0 && size == as_number(written) => {
                self.promote_snapshot(entry, &tail.local_path);
            }
            Some(_) => {}
        }
    }

    /// Where the host has the file. `None`, with a line in the log, when no folder that is shared with the
    /// host holds it.
    pub(super) fn host_path_of(
        &self,
        registration: &RemoteSessionRegistration,
        local_path: &str,
    ) -> Option<String> {
        let (place, platform) = (&registration.place, self.deps.platform);
        let on_host = mirror_path_to_host(local_path, place, platform)
            .or_else(|| root_path_to_host(local_path, place, platform));
        if on_host.is_none() {
            self.log(&format!(
                "not tailing {} for {}: it is in neither the mirror of the host's home nor the project's folder",
                platform.basename(local_path),
                short_id(&registration.session_id)
            ));
        }
        on_host
    }

    pub(super) fn add_to_request(
        &self,
        registration: &RemoteSessionRegistration,
        key: &str,
        tail: &Tail,
        request: &mut TailRequest,
    ) -> bool {
        let Some(path) = self.host_path_of(registration, &tail.local_path) else {
            return false;
        };
        let key = key.to_owned();
        let Some(search) = &tail.search else {
            request.files.push(WatchedFile { key, path });
            return true;
        };
        let Some(directory) = self.host_path_of(registration, &search.directory) else {
            return false;
        };
        let depth = search
            .depth
            .as_i64()
            .and_then(|depth| u32::try_from(depth).ok());
        request.searches.push(HostFileSearch {
            key,
            directory,
            depth: depth.unwrap_or_default(),
            file_name: search.file_name.clone(),
        });
        true
    }

    pub(super) fn warn_no_search(&self, session_id: &str) {
        self.log(&format!(
            "the host's program cannot search for a transcript, so the one of {} is not copied. Restart the program on the host.",
            short_id(session_id)
        ));
    }

    /// Asks the host for the files the session has now. One ask waits for the one before it.
    pub(super) fn refresh_tails(self: &Arc<Self>, entry: &Arc<Entry>) -> SharedAnswer<()> {
        let (relay, changing) = (self.clone(), entry.clone());
        let mut state = lock(&entry.state);
        let before = state.tail_update.take();
        let update = share(async move {
            if let Some(before) = before {
                before.await;
            }
            if let Err(error) = relay.apply_tails(&changing).await {
                relay.report(&error, "watch_files");
                relay.log(&format!(
                    "could not change what is tailed for {}: {}",
                    changing.short_id(),
                    error.message()
                ));
            }
        });
        state.tail_update = Some(update.clone());
        update
    }

    /// Every file the session has now, by its path here.
    fn wanted_tails(entry: &Entry) -> IndexMap<String, Tail> {
        let registration = &entry.registration;
        let (agent_session_id, snapshot) = {
            let state = lock(&entry.state);
            (state.agent_session_id.clone(), state.snapshot.clone())
        };
        let files = match (&registration.transcripts, agent_session_id) {
            (Some(source), Some(id)) if !id.is_empty() => (source.files)(&id),
            (Some(_), _) => Vec::new(),
            (None, _) => registration.transcript_files.clone(),
        };
        let index = registration
            .transcripts
            .as_ref()
            .and_then(|source| source.index.as_ref());
        let index = index.map(|index| Tail::new(index.path.clone(), TailKind::Index));
        let snapshot =
            snapshot.map(|snapshot| Tail::new(snapshot.spec.local_path, TailKind::Snapshot));
        let tails = index
            .into_iter()
            .chain(files.iter().map(Tail::of_file))
            .chain(snapshot);
        tails.map(|tail| (tail.local_path.clone(), tail)).collect()
    }

    async fn apply_tails(&self, entry: &Entry) -> Result<()> {
        if lock(&entry.state).tails_closed {
            return Ok(());
        }
        let wanted = Self::wanted_tails(entry);
        let (held, mut next_tail_key) = {
            let state = lock(&entry.state);
            (state.tails.clone(), state.next_tail_key)
        };
        if held.len() == wanted.len()
            && held
                .values()
                .all(|tail| wanted.contains_key(&tail.local_path))
        {
            return Ok(());
        }
        let mut tails = Tails::new();
        let mut request = TailRequest::default();
        for (local_path, tail) in wanted {
            let kept = held.iter().find(|(_, tail)| tail.local_path == local_path);
            let key = kept.map_or_else(|| next_tail_key.to_string(), |(key, _)| key.clone());
            if !self.add_to_request(&entry.registration, &key, &tail, &mut request) {
                continue;
            }
            let tail = match kept {
                Some((_, kept)) => kept.clone(),
                None => {
                    next_tail_key += 1;
                    Arc::new(tail)
                }
            };
            tails.insert(key, tail);
        }
        {
            let mut state = lock(&entry.state);
            state.tails = tails.clone();
            state.next_tail_key = next_tail_key;
        }
        let has_searches = !request.searches.is_empty();
        let (host_id, session_id) = (entry.host_id(), entry.session_id());
        let watched =
            self.deps
                .files
                .watch_files(host_id, session_id, request.files, request.searches);
        let answer = match watched.await {
            Ok(answer) => answer,
            Err(error) => {
                lock(&entry.state).tails = held;
                return Err(error);
            }
        };
        if has_searches && answer.searching != Some(true) {
            let had_warned = std::mem::replace(&mut lock(&entry.state).warned_no_search, true);
            if !had_warned {
                self.warn_no_search(session_id);
            }
        }
        note_restarts(&tails, &answer);
        Ok(())
    }
}
