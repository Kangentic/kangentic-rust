//! `src/main/remote/remote-session-relay.ts`: keeps the session folder of an agent on a host in step with the
//! one on this computer.
//!
//! What the agent is started with goes to the host. What its hooks write, its status and its MCP requests come
//! back ([`hooks`]), and so does its transcript, piece by piece ([`tails`]) or as an export ([`exports`]).

use std::collections::HashMap;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures_util::FutureExt;
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli::cli_target::{
    SshCliPlace, local_path_to_host, root_path_to_host,
};
use kangentic_agent_common::agent::hooks::wsl_hook_transport::{WslHookPaths, wsl_hook_paths};
use kangentic_agent_common::shared::paths::to_forward_slash;
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_agent_launch::launch::is_plain_relative_path;
use kangentic_pty_lifecycle::remote_sessions::RemoteLauncher;
use kangentic_remote_link::Later;
use kangentic_remote_link::protocol::messages::{
    HostCommandRequest, HostCommandResult, HostFileSearch, HostFileWrite, HostWriteResult,
    RemoveFilesResult, WatchedFile,
};
use kangentic_shared_domain::js::{length, trim};
use kangentic_shared_domain::missing_file::is_not_found;
use kangentic_shared_types::{RemoteResumeSeed, RemoteTranscriptFile};
use tokio::sync::watch;

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::files::host_transfer::command;
use crate::hosting::remote_host_service::{RemoteHostService, WatchFilesAnswer};
use crate::report::{ReportSource, Reporter};
use crate::timers::Timers;
use crate::{Clock, Log, begin, blocking, lock, share, short_id, start};

mod exports;
mod hooks;
mod tails;

pub use exports::{
    ProgramAnswer, RemoteProgramRunner, RemoteTranscriptIndex, RemoteTranscriptSource,
    SnapshotAnswer, TranscriptParser, TranscriptRequest, next_snapshot_delay_ms,
    read_snapshot_answer, remote_transcript_source,
};
pub use hooks::{HookFileEvent, HookFolder};
pub use tails::FileChunkEvent;

use exports::SnapshotState;
use tails::{Tail, TailKind, TailRequest, Tails};

const SNAPSHOT_TIMEOUT_MS: f64 = 12_000.0;
const SNAPSHOT_FIRST_DELAY: Duration = Duration::from_millis(5_000);
/// How long a reader waits for the last export of a session that is ending.
const SETTLE_WAIT: Duration = Duration::from_millis(30_000);
const HOOK_FOLDERS: [&str; 3] = ["inbox", "requests", "responses"];

/// Copies the folder an earlier session left on the host, when the new one is not there yet.
const RESUME_SEED_SCRIPT: &str = r#"source=$1; target=$2
[ -e "$target" ] && exit 0
[ -d "$source" ] || { echo "the earlier session's folder is not on the host" >&2; exit 71; }
mkdir -p "${target%/*}" || exit 70
staged="${target%/*}.seed-$$"
if cp -R "$source" "$staged" && mv "$staged" "$target"; then exit 0; fi
rm -rf "$staged"
exit 72"#;

/// The file jobs of a host the relay asks for.
pub trait RemoteSessionFiles: Send + Sync {
    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
        directories: Option<Vec<String>>,
    ) -> Later<Result<HostWriteResult>>;
    fn write_file_raw(
        &self,
        host_id: &str,
        path: &str,
        content: String,
        mode: u32,
    ) -> Later<Result<()>>;
    fn watch_hooks(
        &self,
        host_id: &str,
        session_id: &str,
        directory: &str,
        status_file: &str,
    ) -> Later<Result<()>>;
    fn unwatch_hooks(&self, host_id: &str, session_id: &str) -> Later<Result<()>>;
    fn watch_files(
        &self,
        host_id: &str,
        session_id: &str,
        files: Vec<WatchedFile>,
        searches: Vec<HostFileSearch>,
    ) -> Later<Result<WatchFilesAnswer>>;
    fn unwatch_files(&self, host_id: &str, session_id: &str) -> Later<Result<()>>;
    /// With `expect`, only a file that still holds that text.
    fn remove_files(
        &self,
        host_id: &str,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>>;
    fn remove_empty_directories(&self, host_id: &str, paths: Vec<String>) -> Later<Result<()>>;
    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>>;
}

fn done<T: Send + 'static>(answer: Later<Result<T>>) -> Later<Result<()>> {
    Box::pin(async move { answer.await.map(drop) })
}

impl RemoteSessionFiles for RemoteHostService {
    fn write_files(
        &self,
        host_id: &str,
        files: Vec<HostFileWrite>,
        directories: Option<Vec<String>>,
    ) -> Later<Result<HostWriteResult>> {
        Self::write_files(self, host_id, files, directories)
    }

    fn write_file_raw(
        &self,
        host_id: &str,
        path: &str,
        content: String,
        mode: u32,
    ) -> Later<Result<()>> {
        done(Self::write_file_raw(
            self,
            host_id,
            path,
            &content,
            Some(mode),
        ))
    }

    fn watch_hooks(
        &self,
        host_id: &str,
        session_id: &str,
        directory: &str,
        status_file: &str,
    ) -> Later<Result<()>> {
        done(Self::watch_hooks(
            self,
            host_id,
            session_id,
            directory,
            Some(status_file),
        ))
    }

    fn unwatch_hooks(&self, host_id: &str, session_id: &str) -> Later<Result<()>> {
        done(Self::unwatch_hooks(self, host_id, session_id))
    }

    fn watch_files(
        &self,
        host_id: &str,
        session_id: &str,
        files: Vec<WatchedFile>,
        searches: Vec<HostFileSearch>,
    ) -> Later<Result<WatchFilesAnswer>> {
        Self::watch_files(self, host_id, session_id, files, searches)
    }

    fn unwatch_files(&self, host_id: &str, session_id: &str) -> Later<Result<()>> {
        done(Self::unwatch_files(self, host_id, session_id))
    }

    fn remove_files(
        &self,
        host_id: &str,
        paths: Vec<String>,
        expect: Option<IndexMap<String, String>>,
    ) -> Later<Result<RemoveFilesResult>> {
        Self::remove_files(self, host_id, paths, expect)
    }

    fn remove_empty_directories(&self, host_id: &str, paths: Vec<String>) -> Later<Result<()>> {
        done(Self::remove_empty_directories(self, host_id, paths))
    }

    fn run_command(
        &self,
        host_id: &str,
        request: HostCommandRequest,
    ) -> Later<Result<HostCommandResult>> {
        Self::run_command(self, host_id, request)
    }
}

/// A session whose agent runs on a host.
#[derive(Clone)]
pub struct RemoteSessionRegistration {
    pub host_id: String,
    pub session_id: String,
    pub place: SshCliPlace,
    pub local_session_directory: String,
    pub status_output_path: String,
    /// More files of the session folder the agent reads, with `/` between their folders.
    pub extra_files: Vec<String>,
    /// A file with a secret the agent is started from, which only its launch may read.
    pub launcher: Option<RemoteLauncher>,
    pub transcript_files: Vec<RemoteTranscriptFile>,
    pub agent_session_id: Option<String>,
    pub transcripts: Option<RemoteTranscriptSource>,
    pub resume_seed: Option<RemoteResumeSeed>,
    /// The agent runs already, so nothing it was started with is sent again.
    pub reattach: bool,
}

/// What the relay takes from the rest of the app.
pub struct RemoteSessionRelayDeps {
    pub files: Arc<dyn RemoteSessionFiles>,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub clock: Clock,
    pub reporter: Arc<dyn Reporter>,
    pub log: Log,
    /// Whether a rename failed because another program holds the target open, which is no defect.
    pub is_rename_onto_held_file: fn(&HostError) -> bool,
}

type SessionIdListener = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// Something that happens once, which any number can wait for.
struct Once(watch::Sender<bool>);

impl Default for Once {
    fn default() -> Self {
        Self(watch::Sender::new(false))
    }
}

impl Once {
    fn happened(&self) {
        self.0.send_replace(true);
    }

    fn wait(&self) -> impl Future<Output = ()> + Send + 'static {
        let mut seen = self.0.subscribe();
        async move {
            // An error means nobody can say it any more, which ends the wait as well.
            let _ = seen.wait_for(|happened| *happened).await;
        }
    }
}

/// A registration whose files are still on their way.
#[derive(Default)]
struct Pending {
    state: Mutex<PendingState>,
    settled: Once,
}

#[derive(Default)]
struct PendingState {
    released: bool,
    agent_session_id: Option<String>,
}

/// A registered session.
struct Entry {
    registration: RemoteSessionRegistration,
    local_hooks: WslHookPaths,
    host_hooks_directory: String,
    launcher_path: Option<String>,
    timers: Timers,
    /// Everything of the session is off the host.
    released: Once,
    /// Held while an export is put in its place. The state is locked after it, never before.
    promoting: Mutex<()>,
    state: Mutex<EntryState>,
}

struct EntryState {
    /// The release began, or the relay ended: no timer starts any more.
    closed: bool,
    release_done: Option<SharedAnswer<()>>,
    pushed_paths: Vec<String>,
    agent_session_id: Option<String>,
    // The hook files.
    forwarding: bool,
    last_failure: Option<String>,
    stored_records: IndexSet<String>,
    claim_queue: IndexSet<String>,
    // The tails.
    tails: Tails,
    next_tail_key: u64,
    tail_update: Option<SharedAnswer<()>>,
    tails_closed: bool,
    warned_no_size: bool,
    warned_no_search: bool,
    // The index.
    index_baseline: Option<u64>,
    index_reading: bool,
    index_read_again: bool,
    // The exports.
    snapshot: Option<SnapshotState>,
    snapshot_running: Option<SharedAnswer<Option<f64>>>,
    last_snapshot_failure: Option<String>,
}

impl Entry {
    fn session_id(&self) -> &str {
        &self.registration.session_id
    }

    fn host_id(&self) -> &str {
        &self.registration.host_id
    }

    /// The start of the id, for the log.
    fn short_id(&self) -> &str {
        short_id(self.session_id())
    }
}

#[derive(Default)]
struct Sessions {
    /// In the order they were registered.
    held: IndexMap<String, Arc<Entry>>,
    registering: HashMap<String, Arc<Pending>>,
}

struct Relay {
    deps: RemoteSessionRelayDeps,
    sessions: Mutex<Sessions>,
    session_id_found: Mutex<Option<SessionIdListener>>,
    staged: AtomicU64,
}

/// The relay. Its clones are one and the same.
#[derive(Clone)]
pub struct RemoteSessionRelay(Arc<Relay>);

/// What a registration put on the host so far.
#[derive(Default)]
struct Pushed {
    hooks_directory: String,
    paths: Vec<String>,
    launcher_path: Option<String>,
    tails: Tails,
    next_tail_key: u64,
    index_baseline: Option<u64>,
    warned_no_search: bool,
}

impl RemoteSessionRelay {
    #[must_use]
    pub fn new(deps: RemoteSessionRelayDeps) -> Self {
        Self(Arc::new(Relay {
            deps,
            sessions: Mutex::default(),
            session_id_found: Mutex::default(),
            staged: AtomicU64::new(0),
        }))
    }

    #[must_use]
    pub fn has(&self, session_id: &str) -> bool {
        lock(&self.0.sessions).held.contains_key(session_id)
    }

    /// Who hears of the agent's id once an index on the host names it: the session, then the agent's id.
    pub fn on_session_id_found(&self, listener: SessionIdListener) {
        *lock(&self.0.session_id_found) = Some(listener);
    }

    pub fn set_agent_session_id(&self, session_id: &str, agent_session_id: &str) {
        let entry = {
            let sessions = lock(&self.0.sessions);
            if let Some(pending) = sessions.registering.get(session_id) {
                lock(&pending.state).agent_session_id = Some(agent_session_id.to_owned());
            }
            sessions.held.get(session_id).cloned()
        };
        let Some(entry) = entry else {
            return;
        };
        {
            let mut state = lock(&entry.state);
            if state.release_done.is_some()
                || state.agent_session_id.as_deref() == Some(agent_session_id)
            {
                return;
            }
            state.agent_session_id = Some(agent_session_id.to_owned());
        }
        drop(self.0.refresh_tails(&entry));
        self.0.schedule_snapshot(&entry, SNAPSHOT_FIRST_DELAY);
    }

    /// Sends a session's files to its host and follows what the host writes. It goes on when nobody waits for
    /// it. A registration of the same session that is under way gives way to this one.
    pub fn register(&self, registration: RemoteSessionRegistration) -> SharedAnswer<Result<()>> {
        let relay = self.0.clone();
        let session_id = registration.session_id.clone();
        let pending = Arc::new(Pending::default());
        let earlier = {
            let mut sessions = lock(&relay.sessions);
            let earlier = sessions
                .registering
                .insert(session_id.clone(), pending.clone());
            if let Some(earlier) = &earlier {
                lock(&earlier.state).released = true;
            }
            earlier
        };
        share(begin(async move {
            let registered = relay.replace(registration, &pending, earlier).await;
            {
                let mut sessions = lock(&relay.sessions);
                let current = sessions.registering.get(&session_id);
                if current.is_some_and(|current| Arc::ptr_eq(current, &pending)) {
                    sessions.registering.remove(&session_id);
                }
            }
            pending.settled.happened();
            registered
        }))
    }

    /// Takes a session's files off its host, after a last look at what it wrote. It goes on when nobody waits
    /// for it, and two releases of one session share it.
    pub fn release(&self, session_id: &str) -> SharedAnswer<()> {
        let entry = {
            let sessions = lock(&self.0.sessions);
            let entry = sessions.held.get(session_id).cloned();
            if entry.is_none()
                && let Some(pending) = sessions.registering.get(session_id)
            {
                lock(&pending.state).released = true;
            }
            entry
        };
        match entry {
            Some(entry) => self.0.release(&entry),
            None => std::future::ready(()).boxed().shared(),
        }
    }

    /// For a session whose transcript is an export: ends once the last one is here, or after 30 seconds.
    #[must_use]
    pub fn transcript_settled(&self, session_id: &str) -> Option<Later<()>> {
        let entry = lock(&self.0.sessions).held.get(session_id).cloned()?;
        entry.registration.transcripts.as_ref()?.snapshot.as_ref()?;
        let released = entry.released.wait();
        let give_up = tokio::time::sleep(SETTLE_WAIT);
        Some(Box::pin(async move {
            tokio::select! {
                () = released => {}
                () = give_up => {}
            }
        }))
    }

    /// Ends every timer and forgets every session. What is on a host stays there.
    pub fn dispose(&self) {
        let mut sessions = lock(&self.0.sessions);
        for pending in sessions.registering.values() {
            lock(&pending.state).released = true;
        }
        for (_, entry) in sessions.held.drain(..) {
            lock(&entry.state).closed = true;
            // Kept bug: the timer that takes stored records off the host is not cancelled, so it runs once more.
            entry.timers.cancel(RESPONSES);
            entry.timers.cancel(SNAPSHOT);
            entry.released.happened();
        }
    }
}

/// The timers of a session.
const RESPONSES: &str = "responses";
const CLAIMS: &str = "claims";
const SNAPSHOT: &str = "snapshot";

impl Relay {
    fn log(&self, line: &str) {
        (self.deps.log)(line);
    }

    fn report(&self, error: &HostError, stage: &str) {
        self.deps
            .reporter
            .report(ReportSource::SessionRelay, error, stage, None);
    }

    fn is_held(&self, entry: &Arc<Entry>) -> bool {
        let sessions = lock(&self.sessions);
        let held = sessions.held.get(entry.session_id());
        held.is_some_and(|held| Arc::ptr_eq(held, entry))
    }

    fn release(self: &Arc<Self>, entry: &Arc<Entry>) -> SharedAnswer<()> {
        let released = {
            let mut state = lock(&entry.state);
            if let Some(under_way) = &state.release_done {
                return under_way.clone();
            }
            let released = self.clone().finish_release(entry.clone()).boxed().shared();
            state.closed = true;
            state.release_done = Some(released.clone());
            released
        };
        start(&released);
        released
    }

    async fn finish_release(self: Arc<Self>, entry: Arc<Entry>) {
        let (host_id, session_id) = (entry.host_id(), entry.session_id());
        entry.timers.cancel(RESPONSES);
        entry.timers.cancel(SNAPSHOT);
        if let Err(error) = self.deps.files.unwatch_hooks(host_id, session_id).await {
            self.log(&format!(
                "could not stop the host watching {}: {}",
                entry.short_id(),
                error.message()
            ));
        }
        entry.timers.cancel(CLAIMS);
        self.flush_claims(&entry).await;
        let exports = entry.registration.transcripts.as_ref();
        if exports.is_some_and(|source| source.snapshot.is_some())
            && lock(&entry.state).agent_session_id.is_some()
        {
            let running = lock(&entry.state).snapshot_running.clone();
            if let Some(running) = running {
                running.await;
            }
            self.run_snapshot(&entry).await;
        }
        let update = lock(&entry.state).tail_update.clone();
        if let Some(update) = update {
            update.await;
        }
        let has_tails = {
            let mut state = lock(&entry.state);
            state.tails_closed = true;
            !state.tails.is_empty()
        };
        if has_tails && let Err(error) = self.deps.files.unwatch_files(host_id, session_id).await {
            self.log(&format!(
                "could not stop the host tailing {}: {}",
                entry.short_id(),
                error.message()
            ));
        }
        let (relay, ending) = (self.clone(), entry.clone());
        blocking(move || {
            relay.retry_promotion(&ending);
            let snapshot = lock(&ending.state).snapshot.clone();
            if let Some(snapshot) = snapshot {
                relay.drop_staged_snapshot(&snapshot);
            }
        })
        .await;
        let paths = lock(&entry.state).pushed_paths.clone();
        let (hooks, launcher) = (&entry.host_hooks_directory, entry.launcher_path.as_deref());
        self.remove_pushed_files(host_id, session_id, paths, hooks, launcher)
            .await;
        {
            let mut sessions = lock(&self.sessions);
            let held = sessions.held.get(session_id);
            if held.is_some_and(|held| Arc::ptr_eq(held, &entry)) {
                sessions.held.shift_remove(session_id);
            }
        }
        entry.released.happened();
    }

    /// Ends what the session id stands for now, then registers it.
    async fn replace(
        self: &Arc<Self>,
        registration: RemoteSessionRegistration,
        pending: &Pending,
        earlier: Option<Arc<Pending>>,
    ) -> Result<()> {
        if let Some(earlier) = earlier {
            earlier.settled.wait().await;
        }
        let held = lock(&self.sessions)
            .held
            .get(&registration.session_id)
            .cloned();
        if let Some(held) = held {
            self.release(&held).await;
        }
        // A newer registration made in the same moment takes over before this one has sent anything.
        tokio::task::yield_now().await;
        if lock(&pending.state).released {
            return Ok(());
        }
        self.push_session(registration, pending).await
    }

    async fn push_session(
        self: &Arc<Self>,
        registration: RemoteSessionRegistration,
        pending: &Pending,
    ) -> Result<()> {
        let mut pushed = Pushed {
            // A program that kept running may still send under a key of the app before this one.
            next_tail_key: if registration.reattach {
                (self.deps.clock)()
            } else {
                0
            },
            ..Pushed::default()
        };
        let local_hooks = wsl_hook_paths(&registration.local_session_directory, self.deps.platform);
        if let Err(error) = self.push(&registration, &local_hooks, &mut pushed).await {
            self.take_back(&registration, pushed, false).await;
            return Err(error);
        }
        let known_id = registration.agent_session_id.clone();
        let exports = registration
            .transcripts
            .as_ref()
            .is_some_and(|source| source.snapshot.is_some());
        let entry = match self.hold(registration, local_hooks, pushed, pending) {
            Ok(entry) => entry,
            Err(released) => {
                let (registration, pushed) = *released;
                self.take_back(&registration, pushed, true).await;
                return Ok(());
            }
        };
        self.poll_responses(&entry);
        let has_new_id = lock(&entry.state).agent_session_id != known_id;
        if has_new_id {
            drop(self.refresh_tails(&entry));
        }
        if exports {
            self.schedule_snapshot(&entry, SNAPSHOT_FIRST_DELAY);
        }
        Ok(())
    }

    /// Holds the session from now on. One that was released on its way comes back instead.
    fn hold(
        &self,
        registration: RemoteSessionRegistration,
        local_hooks: WslHookPaths,
        pushed: Pushed,
        pending: &Pending,
    ) -> std::result::Result<Arc<Entry>, Box<(RemoteSessionRegistration, Pushed)>> {
        let mut sessions = lock(&self.sessions);
        let arrived = lock(&pending.state);
        if arrived.released {
            return Err(Box::new((registration, pushed)));
        }
        let agent_session_id = arrived.agent_session_id.clone();
        let entry = Arc::new(Entry {
            local_hooks,
            host_hooks_directory: pushed.hooks_directory,
            launcher_path: pushed.launcher_path,
            timers: Timers::default(),
            released: Once::default(),
            promoting: Mutex::default(),
            state: Mutex::new(EntryState {
                closed: false,
                release_done: None,
                pushed_paths: pushed.paths,
                agent_session_id: agent_session_id
                    .or_else(|| registration.agent_session_id.clone()),
                forwarding: false,
                last_failure: None,
                stored_records: IndexSet::new(),
                claim_queue: IndexSet::new(),
                tails: pushed.tails,
                next_tail_key: pushed.next_tail_key,
                tail_update: None,
                tails_closed: false,
                warned_no_size: false,
                warned_no_search: pushed.warned_no_search,
                index_baseline: pushed.index_baseline,
                index_reading: false,
                index_read_again: false,
                snapshot: None,
                snapshot_running: None,
                last_snapshot_failure: None,
            }),
            registration,
        });
        sessions
            .held
            .insert(entry.session_id().to_owned(), entry.clone());
        Ok(entry)
    }
    /// Undoes a registration that failed, or that was released on its way.
    async fn take_back(
        &self,
        registration: &RemoteSessionRegistration,
        pushed: Pushed,
        was_whole: bool,
    ) {
        let (host_id, session_id) = (&registration.host_id, &registration.session_id);
        // The host may be out of reach, and then there is nothing more to do for it.
        let _ = self.deps.files.unwatch_hooks(host_id, session_id).await;
        if was_whole && !pushed.tails.is_empty() {
            // What a host out of reach sends later is asked for by nobody, and dropped.
            let _ = self.deps.files.unwatch_files(host_id, session_id).await;
        }
        if !registration.reattach {
            let (hooks, launcher) = (&pushed.hooks_directory, pushed.launcher_path.as_deref());
            self.remove_pushed_files(host_id, session_id, pushed.paths, hooks, launcher)
                .await;
        }
    }

    /// The steps of a registration, each noted in `pushed` as it is done.
    async fn push(
        self: &Arc<Self>,
        registration: &RemoteSessionRegistration,
        local_hooks: &WslHookPaths,
        pushed: &mut Pushed,
    ) -> Result<()> {
        let platform = self.deps.platform;
        let (host_id, session_id) = (&registration.host_id, &registration.session_id);
        let folder = &registration.local_session_directory;
        let to_host = |path: &str| local_path_to_host(path, &registration.place.roots, platform);
        pushed.hooks_directory =
            to_forward_slash(&wsl_hook_paths(&to_host(folder), platform).directory);

        let mut files = Vec::new();
        for name in ["settings.json", "mcp.json"] {
            let path = platform.join(&[folder, name]);
            files.extend(self.file_to_send(&path, to_host(&path), 0o600).await?);
        }
        for relative in &registration.extra_files {
            if !is_plain_relative_path(relative) {
                return Err(HostError::new(format!(
                    "{relative} is not a plain path inside the session folder, so it was not sent to the host."
                )));
            }
            let parts: Vec<&str> = std::iter::once(folder.as_str())
                .chain(relative.split('/'))
                .collect();
            let path = platform.join(&parts);
            files.extend(
                self.file_to_send(&path, to_forward_slash(&to_host(&path)), 0o600)
                    .await?,
            );
        }
        let script = to_forward_slash(&to_host(&local_hooks.script));
        files.extend(
            self.file_to_send(&local_hooks.script, script, 0o755)
                .await?,
        );
        pushed
            .paths
            .extend(files.iter().map(|file| file.path.clone()));
        let folders = HOOK_FOLDERS.map(|name| format!("{}/{name}", pushed.hooks_directory));
        let sent = if registration.reattach {
            Vec::new()
        } else {
            files
        };
        self.deps
            .files
            .write_files(host_id, sent, Some(folders.to_vec()))
            .await?;

        if let Some(launcher) = &registration.launcher {
            if registration.reattach {
                pushed.launcher_path = Some(launcher.file_path.clone());
            } else if let Some(contents) = &launcher.contents {
                self.stage_launcher(host_id, &launcher.file_path, contents)
                    .await?;
                pushed.launcher_path = Some(launcher.file_path.clone());
            }
        }
        let status_file = to_forward_slash(&to_host(&registration.status_output_path));
        let watched =
            self.deps
                .files
                .watch_hooks(host_id, session_id, &pushed.hooks_directory, &status_file);
        watched.await?;
        if let Some(seed) = &registration.resume_seed {
            self.copy_resume_seed(registration, seed).await;
        }
        self.follow_first_files(registration, pushed).await;
        Ok(())
    }

    async fn follow_first_files(
        self: &Arc<Self>,
        registration: &RemoteSessionRegistration,
        pushed: &mut Pushed,
    ) {
        let index = registration
            .transcripts
            .as_ref()
            .and_then(|source| source.index.as_ref());
        let index = index.map(|index| Tail::new(index.path.clone(), TailKind::Index));
        let files = registration.transcript_files.iter().map(Tail::of_file);
        let mut request = TailRequest::default();
        for tail in index.into_iter().chain(files) {
            let key = pushed.next_tail_key.to_string();
            pushed.next_tail_key += 1;
            if self.add_to_request(registration, &key, &tail, &mut request) {
                pushed.tails.insert(key, Arc::new(tail));
            }
        }
        if pushed.tails.is_empty() {
            return;
        }
        let (host_id, session_id) = (&registration.host_id, &registration.session_id);
        let has_searches = !request.searches.is_empty();
        let watched =
            self.deps
                .files
                .watch_files(host_id, session_id, request.files, request.searches);
        match watched.await {
            Ok(answer) => {
                let mut tails = pushed.tails.iter();
                if let Some((key, _)) = tails.find(|(_, tail)| tail.kind == TailKind::Index) {
                    // A program that names no sizes leaves the start of what is new unknown.
                    let sizes = answer.sizes.as_ref();
                    pushed.index_baseline = sizes.map(|sizes| sizes.get(key).copied().unwrap_or(0));
                }
                if has_searches && answer.searching != Some(true) {
                    pushed.warned_no_search = true;
                    self.warn_no_search(session_id);
                }
                tails::note_restarts(&pushed.tails, &answer);
            }
            Err(error) => {
                self.report(&error, "watch_files");
                pushed.tails.clear();
                self.log(&format!(
                    "could not tail the transcript for {}: {}",
                    short_id(session_id),
                    error.message()
                ));
                // The host may tail after all, when only its answer was lost. It is asked now, before a later
                // watch of the session.
                tokio::spawn(begin(self.deps.files.unwatch_files(host_id, session_id)));
            }
        }
    }

    /// A file of the session folder as it is sent. `None` when it is not there.
    async fn file_to_send(
        &self,
        local_path: &str,
        path: String,
        mode: u32,
    ) -> Result<Option<HostFileWrite>> {
        let (disk, asked) = (self.deps.disk.clone(), local_path.to_owned());
        match blocking(move || disk.read_text(&asked)).await {
            Ok(content) => Ok(Some(HostFileWrite {
                path,
                content,
                mode: Some(mode),
                expect: None,
                keep_existing_mode: None,
            })),
            Err(error) if is_not_found(&error) => Ok(None),
            Err(error) => Err(HostError::file(&error, "open", local_path)),
        }
    }

    async fn stage_launcher(&self, host_id: &str, file_path: &str, contents: &str) -> Result<()> {
        let launcher = HostFileWrite {
            path: file_path.to_owned(),
            content: contents.to_owned(),
            mode: Some(0o600),
            // Only where no file is.
            expect: Some(None),
            keep_existing_mode: None,
        };
        match self
            .deps
            .files
            .write_files(host_id, vec![launcher], None)
            .await
        {
            Ok(result) if result.written == 1 => Ok(()),
            Ok(_) => Err(HostError::new(
                "The SSH agent launcher could not be staged because its file is already present.",
            )),
            Err(error) => {
                // It holds a secret, and the write may have landed though its answer did not.
                let expect = IndexMap::from([(file_path.to_owned(), contents.to_owned())]);
                let removed =
                    self.deps
                        .files
                        .remove_files(host_id, vec![file_path.to_owned()], Some(expect));
                if let Err(error) = removed.await {
                    self.log(&format!(
                        "could not remove the SSH agent launcher: {}",
                        error.message()
                    ));
                }
                Err(error)
            }
        }
    }

    async fn copy_resume_seed(
        &self,
        registration: &RemoteSessionRegistration,
        seed: &RemoteResumeSeed,
    ) {
        if let Err(error) = self.run_resume_seed(registration, seed).await {
            self.report(&error, "resume_seed");
            self.log(&format!(
                "could not bring the earlier conversation over for {}, so it starts empty: {}",
                short_id(&registration.session_id),
                error.message()
            ));
        }
    }

    async fn run_resume_seed(
        &self,
        registration: &RemoteSessionRegistration,
        seed: &RemoteResumeSeed,
    ) -> Result<()> {
        let on_host = |path: &str| root_path_to_host(path, &registration.place, self.deps.platform);
        let (Some(source), Some(target)) = (on_host(&seed.source), on_host(&seed.target)) else {
            return Err(HostError::new("the folder is outside the project"));
        };
        let args = ["-c", RESUME_SEED_SCRIPT, "sh", &source, &target].map(str::to_owned);
        let request = host_command("sh".to_owned(), args.to_vec(), None);
        let result = self
            .deps
            .files
            .run_command(&registration.host_id, request)
            .await?;
        if result.code == Some(0) {
            Ok(())
        } else {
            Err(HostError::new(failure_of(&result, "copy")))
        }
    }

    /// Takes the files of a session off its host, and the folders that are empty then.
    async fn remove_pushed_files(
        &self,
        host_id: &str,
        session_id: &str,
        paths: Vec<String>,
        hooks_directory: &str,
        launcher_path: Option<&str>,
    ) {
        let session_folder = hooks_directory
            .strip_suffix("/wsl-hooks")
            .unwrap_or(hooks_directory);
        let inside = format!("{session_folder}/");
        let file_folders: IndexSet<&str> = paths
            .iter()
            .filter_map(|path| path.rsplit_once('/').map(|(folder, _)| folder))
            .filter(|folder| folder.starts_with(&inside))
            .collect();
        let mut file_folders: Vec<_> = file_folders.into_iter().map(str::to_owned).collect();
        file_folders.sort_by_key(|folder| std::cmp::Reverse(length(folder)));
        let folders = HOOK_FOLDERS
            .iter()
            .map(|name| format!("{hooks_directory}/{name}"))
            .chain(file_folders)
            .chain([hooks_directory.to_owned(), session_folder.to_owned()])
            .collect();
        let signal = format!("{hooks_directory}/signal");
        let files = paths
            .into_iter()
            .chain(launcher_path.map(str::to_owned))
            .chain([signal])
            .collect();
        let removed = async {
            self.deps.files.remove_files(host_id, files, None).await?;
            self.deps
                .files
                .remove_empty_directories(host_id, folders)
                .await
        };
        if let Err(error) = removed.await {
            self.log(&format!(
                "could not remove the session files from the host for {}: {}",
                short_id(session_id),
                error.message()
            ));
        }
    }
}

fn host_command(file: String, args: Vec<String>, cwd: Option<String>) -> HostCommandRequest {
    HostCommandRequest {
        args,
        cwd,
        ..command(&file, &[], SNAPSHOT_TIMEOUT_MS)
    }
}

/// Why a script on the host did not work: `what` is the job it did.
fn failure_of(result: &HostCommandResult, what: &str) -> String {
    if let Some(error) = &result.error {
        return error.clone();
    }
    if result.timed_out {
        return format!("the {what} timed out");
    }
    match trim(trim(&result.stderr).rsplit('\n').next().unwrap_or_default()) {
        "" => {
            let code = result
                .code
                .map_or_else(|| "null".to_owned(), |code| code.to_string());
            format!("the {what} exited {code}")
        }
        line => line.to_owned(),
    }
}

#[cfg(test)]
mod tests;
