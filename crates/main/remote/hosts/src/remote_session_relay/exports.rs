//! Where a session's transcript comes from, the exports of a conversation a CLI keeps in a database, and the
//! index a CLI lists its sessions in.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use kangentic_agent_common::SharedAnswer;
use kangentic_agent_common::js_regex::JsRegex;
use kangentic_remote_link::Later;
use kangentic_shared_types::{
    Number, RemoteTranscriptFile, RemoteTranscriptSnapshot, StoredCliTarget,
};
use serde::Serialize;

use super::tails::staged_path;
use super::{Entry, EntryState, Relay, SNAPSHOT, failure_of, host_command};
use crate::error::{HostError, Result};
use crate::{blocking, lock, share};

const SNAPSHOT_MIN_INTERVAL_MS: f64 = 30_000.0;
const SNAPSHOT_BYTES_PER_SECOND: f64 = 200_000.0;

/// Writes what a program prints to a file, and swaps it in when it is another text.
pub(super) const SNAPSHOT_SCRIPT: &str = r#"target=$1; shift
mask=$(umask); umask 077
mkdir -p "${target%/*}" || exit 70
staged="$target.$$.tmp"
: > "$staged" && : > "$staged.err" || exit 70
umask "$mask"
"$@" > "$staged" 2> "$staged.err"
status=$?
if [ "$status" -eq 0 ] && [ ! -s "$staged" ]; then status=71; fi
if [ "$status" -ne 0 ]; then head -c 400 "$staged.err" >&2; rm -f "$staged" "$staged.err"; exit "$status"; fi
rm -f "$staged.err"
if cmp -s "$staged" "$target"; then rm -f "$staged"; printf 'unchanged %s\n' "$(wc -c < "$target")"; exit 0; fi
mv -f "$staged" "$target" || { rm -f "$staged"; exit 72; }
printf 'replaced %s\n' "$(wc -c < "$target")""#;

/// From lines of an index to the ids they name.
pub type SessionIdsIn = Arc<dyn Fn(&str) -> Vec<String> + Send + Sync>;

/// From an agent's session to its transcript files.
pub type FilesOfSession = Arc<dyn Fn(&str) -> Vec<RemoteTranscriptFile> + Send + Sync>;

/// A file a CLI on a host lists its sessions in.
#[derive(Clone)]
pub struct RemoteTranscriptIndex {
    /// In this computer's mirror of the host's home.
    pub path: String,
    /// The folder on the host the session runs in.
    pub folder: String,
    /// The ids of the live sessions in `folder` that lines of the file name.
    pub session_ids_in: SessionIdsIn,
}

/// How a program on the host ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramAnswer {
    pub code: Option<i64>,
    pub stdout: String,
}

/// Runs a program on the host to its end: the program, then its arguments.
pub type RemoteProgramRunner =
    Arc<dyn Fn(String, Vec<String>) -> Later<Result<ProgramAnswer>> + Send + Sync>;

/// From an agent's session to its export, asking the host with a program where that takes one.
pub type SnapshotOf = Arc<
    dyn Fn(String, RemoteProgramRunner) -> Later<Result<Option<RemoteTranscriptSnapshot>>>
        + Send
        + Sync,
>;

/// Where the transcript of a session is on its host.
#[derive(Clone)]
pub struct RemoteTranscriptSource {
    /// The files of an agent's session, by its id.
    pub files: FilesOfSession,
    pub index: Option<RemoteTranscriptIndex>,
    /// How to export a conversation. `None` from it when there is nothing to export yet.
    pub snapshot: Option<SnapshotOf>,
}

/// What an agent's parser is told of the session.
#[derive(Debug, Clone, PartialEq)]
pub struct TranscriptRequest {
    pub cwd: String,
    pub cli_target: StoredCliTarget,
    pub session_directory: String,
}

/// The part of an agent's parser that knows where a CLI on a host keeps its transcripts.
pub trait TranscriptParser: Send + Sync {
    fn remote_transcript_files(
        &self,
        _agent_session_id: &str,
        _request: &TranscriptRequest,
    ) -> Vec<RemoteTranscriptFile> {
        Vec::new()
    }

    fn remote_transcript_index(
        &self,
        _request: &TranscriptRequest,
    ) -> Option<RemoteTranscriptIndex> {
        None
    }

    /// Whether the agent's conversations have to be exported.
    fn exports_transcripts(&self) -> bool {
        false
    }

    fn remote_transcript_snapshot(
        &self,
        _agent_session_id: String,
        _request: &TranscriptRequest,
        _run_program: RemoteProgramRunner,
    ) -> Later<Result<Option<RemoteTranscriptSnapshot>>> {
        Box::pin(std::future::ready(Ok(None)))
    }
}

/// What a parser knows, for one session.
#[must_use]
pub fn remote_transcript_source(
    parser: Option<Arc<dyn TranscriptParser>>,
    request: TranscriptRequest,
) -> RemoteTranscriptSource {
    let Some(parser) = parser else {
        return RemoteTranscriptSource {
            files: Arc::new(|_| Vec::new()),
            index: None,
            snapshot: None,
        };
    };
    let index = parser.remote_transcript_index(&request);
    let (files_of, asked) = (parser.clone(), request.clone());
    let snapshot = parser.exports_transcripts().then(|| -> SnapshotOf {
        Arc::new(move |id, run_program| {
            parser.remote_transcript_snapshot(id, &request, run_program)
        })
    });
    RemoteTranscriptSource {
        files: Arc::new(move |id| files_of.remote_transcript_files(id, &asked)),
        index,
        snapshot,
    }
}

/// What the export script said.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SnapshotAnswer {
    pub replaced: bool,
    pub bytes: Number,
}

#[must_use]
pub fn read_snapshot_answer(stdout: &str) -> Option<SnapshotAnswer> {
    static ANSWER: LazyLock<JsRegex> =
        LazyLock::new(|| JsRegex::new(r"^(replaced|unchanged) +(\d+)\s*$", "m"));
    let said = ANSWER.group(stdout, 1)?;
    let bytes = ANSWER.group(stdout, 2)?.parse().ok()?;
    Some(SnapshotAnswer {
        replaced: said == "replaced",
        bytes: Number::new(bytes),
    })
}

/// How long after an export of this size the next one starts, so that exports never fill the link.
#[must_use]
pub fn next_snapshot_delay_ms(last_bytes: f64) -> f64 {
    SNAPSHOT_MIN_INTERVAL_MS.max(last_bytes / SNAPSHOT_BYTES_PER_SECOND * 1000.0)
}

/// The export a session has now.
#[derive(Clone)]
pub(super) struct SnapshotState {
    pub spec: RemoteTranscriptSnapshot,
    /// It is whole, and could not be put in its place yet.
    pending_promotion: bool,
}

impl Relay {
    /// Starts an export after `delay`, in place of one that waits to start.
    pub(super) fn schedule_snapshot(self: &Arc<Self>, entry: &Arc<Entry>, delay: Duration) {
        let source = entry.registration.transcripts.as_ref();
        if source.is_none_or(|source| source.snapshot.is_none()) {
            return;
        }
        let (relay, exported) = (Arc::downgrade(self), Arc::downgrade(entry));
        // Held, so that a release that begins now cancels the timer this sets.
        let state = lock(&entry.state);
        if state.closed {
            return;
        }
        entry.timers.arm(SNAPSHOT, delay, move || {
            if let (Some(relay), Some(entry)) = (relay.upgrade(), exported.upgrade()) {
                tokio::spawn(async move { relay.snapshot_tick(&entry).await });
            }
        });
    }

    async fn snapshot_tick(self: Arc<Self>, entry: &Arc<Entry>) {
        let running = {
            let mut state = lock(&entry.state);
            let is_due = !state.closed
                && state.agent_session_id.is_some()
                && state.snapshot_running.is_none();
            is_due.then(|| self.start_snapshot(entry, &mut state))
        };
        let bytes = match running {
            Some(running) => running.await,
            None => None,
        };
        let delay_ms = bytes.map_or(SNAPSHOT_MIN_INTERVAL_MS, next_snapshot_delay_ms);
        let delay = Duration::try_from_secs_f64(delay_ms.trunc() / 1000.0).unwrap_or(Duration::MAX);
        self.schedule_snapshot(entry, delay);
    }

    /// Exports the conversation, and gives the size of the export.
    pub(super) fn run_snapshot(self: &Arc<Self>, entry: &Arc<Entry>) -> SharedAnswer<Option<f64>> {
        self.start_snapshot(entry, &mut lock(&entry.state))
    }

    /// `state` is the entry's own, so that no two exports of it start in the same moment.
    fn start_snapshot(
        self: &Arc<Self>,
        entry: &Arc<Entry>,
        state: &mut EntryState,
    ) -> SharedAnswer<Option<f64>> {
        let (relay, exported) = (self.clone(), entry.clone());
        let running = share(async move {
            let bytes = match relay.export_and_tail(&exported).await {
                Ok(bytes) => bytes,
                Err(error) => {
                    relay.note_snapshot_failure(&exported, error.message());
                    None
                }
            };
            let retried = (relay.clone(), exported.clone());
            blocking(move || retried.0.retry_promotion(&retried.1)).await;
            lock(&exported.state).snapshot_running = None;
            bytes
        });
        state.snapshot_running = Some(running.clone());
        running
    }

    async fn export_and_tail(self: &Arc<Self>, entry: &Arc<Entry>) -> Result<Option<f64>> {
        let registration = &entry.registration;
        let source = registration.transcripts.as_ref();
        let Some(snapshot_of) = source.and_then(|source| source.snapshot.as_ref()) else {
            return Ok(None);
        };
        let agent_session_id = lock(&entry.state).agent_session_id.clone();
        let Some(agent_session_id) = agent_session_id.filter(|id| !id.is_empty()) else {
            return Ok(None);
        };
        self.earlier_releases(entry, &agent_session_id).await;
        let (files, host_id) = (self.deps.files.clone(), registration.host_id.clone());
        let run_program: RemoteProgramRunner = Arc::new(move |file, args| {
            let ran = files.run_command(&host_id, host_command(file, args, None));
            Box::pin(async move {
                let result = ran.await?;
                Ok(ProgramAnswer {
                    code: result.code,
                    stdout: result.stdout,
                })
            })
        });
        let Some(spec) = snapshot_of(agent_session_id, run_program).await? else {
            return Ok(None);
        };
        let Some(host_path) = self.host_path_of(registration, &spec.local_path) else {
            return Ok(None);
        };
        let (superseded, is_tailed) = {
            let mut state = lock(&entry.state);
            let held = state.snapshot.as_ref();
            let superseded = if held.is_some_and(|held| held.spec.local_path == spec.local_path) {
                None
            } else {
                if !state.pushed_paths.contains(&host_path) {
                    state.pushed_paths.push(host_path.clone());
                }
                state.snapshot.replace(SnapshotState {
                    spec: spec.clone(),
                    pending_promotion: false,
                })
            };
            let is_tailed = state
                .tails
                .values()
                .any(|tail| tail.local_path == spec.local_path);
            (superseded, is_tailed)
        };
        if !is_tailed {
            self.refresh_tails(entry).await;
        }
        if let Some(superseded) = superseded {
            let (relay, exported) = (self.clone(), entry.clone());
            blocking(move || {
                let local_path = &superseded.spec.local_path;
                if !superseded.pending_promotion || relay.promote_snapshot(&exported, local_path) {
                    relay.drop_staged_snapshot(&superseded);
                }
            })
            .await;
        }
        let script = ["-c", SNAPSHOT_SCRIPT, "sh", &host_path, &spec.file].map(str::to_owned);
        let args = script.into_iter().chain(spec.args).collect();
        let request = host_command("sh".to_owned(), args, Some(spec.cwd));
        let result = self
            .deps
            .files
            .run_command(&registration.host_id, request)
            .await?;
        let answer = if result.code == Some(0) {
            read_snapshot_answer(&result.stdout)
        } else {
            None
        };
        let Some(answer) = answer else {
            self.note_snapshot_failure(entry, &failure_of(&result, "export"));
            return Ok(None);
        };
        lock(&entry.state).last_snapshot_failure = None;
        Ok(Some(answer.bytes.get()))
    }

    /// Waits for the releases of sessions before this one that exported the same conversation: they remove
    /// the file this one follows.
    async fn earlier_releases(&self, entry: &Arc<Entry>, agent_session_id: &str) {
        // Kept bug: the look stops at this session, so one that was registered later and is released first is
        // not waited for.
        let earlier: Vec<_> = {
            let sessions = lock(&self.sessions);
            let others = sessions
                .held
                .values()
                .take_while(|other| !Arc::ptr_eq(other, entry));
            others.cloned().collect()
        };
        for other in earlier {
            let is_in_the_way = {
                let state = lock(&other.state);
                state.release_done.is_some()
                    && state.agent_session_id.as_deref() == Some(agent_session_id)
            };
            if is_in_the_way && other.host_id() == entry.host_id() {
                other.released.wait().await;
            }
        }
    }

    /// Logs a reason once, until it is another.
    fn note_snapshot_failure(&self, entry: &Entry, message: &str) {
        let before = lock(&entry.state)
            .last_snapshot_failure
            .replace(message.to_owned());
        if before.as_deref() != Some(message) {
            self.log(&format!(
                "could not export the transcript for {}: {message}",
                entry.short_id()
            ));
        }
    }

    /// Puts a whole export where its readers look.
    pub(super) fn promote_snapshot(&self, entry: &Entry, local_path: &str) -> bool {
        let _one_at_a_time = lock(&entry.promoting);
        self.move_in_place(entry, local_path)
    }

    fn move_in_place(&self, entry: &Entry, local_path: &str) -> bool {
        let staged = staged_path(local_path);
        let renamed = self.deps.disk.rename(&staged, local_path);
        {
            let mut state = lock(&entry.state);
            let current = state.snapshot.as_mut();
            if let Some(current) = current.filter(|current| current.spec.local_path == local_path) {
                current.pending_promotion = renamed.is_err();
            }
        }
        let Err(error) = renamed else {
            return true;
        };
        let error = HostError::rename(&error, &staged, local_path);
        if !(self.deps.is_rename_onto_held_file)(&error) {
            self.report(&error, "transcript_promote");
        }
        self.log(&format!(
            "could not put the transcript in place for {}: {}",
            entry.short_id(),
            error.message()
        ));
        false
    }

    pub(super) fn retry_promotion(&self, entry: &Entry) {
        let _one_at_a_time = lock(&entry.promoting);
        let snapshot = lock(&entry.state).snapshot.clone();
        if let Some(snapshot) = snapshot.filter(|snapshot| snapshot.pending_promotion) {
            self.move_in_place(entry, &snapshot.spec.local_path);
        }
    }

    pub(super) fn drop_staged_snapshot(&self, snapshot: &SnapshotState) {
        // What cannot be removed is written over by the next export.
        let _ = self
            .deps
            .disk
            .remove_file(&staged_path(&snapshot.spec.local_path));
    }

    /// The index has grown: asks for the session's files again, and looks for the session's id in it.
    pub(super) fn read_index(self: &Arc<Self>, entry: &Arc<Entry>) {
        {
            let mut state = lock(&entry.state);
            if state.index_reading {
                state.index_read_again = true;
                return;
            }
            state.index_reading = true;
            state.index_read_again = false;
        }
        let (relay, entry) = (self.clone(), entry.clone());
        tokio::spawn(async move {
            loop {
                relay.refresh_tails(&entry).await;
                relay.find_session_id(&entry).await;
                let mut state = lock(&entry.state);
                if !state.index_read_again || state.release_done.is_some() {
                    state.index_reading = false;
                    return;
                }
                state.index_read_again = false;
            }
        });
    }

    async fn find_session_id(&self, entry: &Arc<Entry>) {
        let index_of = |entry: &Entry| -> Option<RemoteTranscriptIndex> {
            entry.registration.transcripts.as_ref()?.index.clone()
        };
        let baseline_of = |entry: &Entry| {
            let state = lock(&entry.state);
            state
                .index_baseline
                .filter(|_| state.agent_session_id.is_none())
        };
        let (Some(index), Some(_)) = (index_of(entry), baseline_of(entry)) else {
            return;
        };
        let (disk, path) = (self.deps.disk.clone(), index.path.clone());
        let Ok(content) = blocking(move || disk.read(&path)).await else {
            return;
        };
        // The original asks again here, and an index replaced meanwhile then counts as new from its start.
        let baseline = lock(&entry.state).index_baseline.unwrap_or(0);
        let added = usize::try_from(baseline)
            .ok()
            .and_then(|baseline| content.get(baseline..));
        let Some(added) = added.filter(|added| !added.is_empty()) else {
            return;
        };
        let others: Vec<_> = {
            let sessions = lock(&self.sessions);
            let others = sessions
                .held
                .values()
                .filter(|other| !Arc::ptr_eq(other, entry));
            others
                .filter(|other| other.host_id() == entry.host_id())
                .cloned()
                .collect()
        };
        let mut claimed = Vec::new();
        for other in others {
            let Some(other_index) = index_of(&other).filter(|other| other.path == index.path)
            else {
                continue;
            };
            match lock(&other.state).agent_session_id.clone() {
                Some(id) => claimed.push(id),
                // Which of the two the new line is about, nobody can tell.
                None if other_index.folder == index.folder => return,
                None => {}
            }
        }
        let named = (index.session_ids_in)(&String::from_utf8_lossy(added));
        let candidates: Vec<_> = named
            .into_iter()
            .filter(|id| !claimed.contains(id))
            .collect();
        if let [found] = candidates.as_slice()
            && lock(&entry.state).agent_session_id.is_none()
        {
            let listener = lock(&self.session_id_found).clone();
            if let Some(listener) = listener {
                listener(entry.session_id(), found);
            }
        }
    }
}
