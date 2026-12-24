//! `src/main/remote/host-file-sync.ts`: the config files an agent's CLI has on a host, edited here.
//!
//! An adapter edits files of this computer. For a CLI on a host, a pull copies the host's files to where the
//! adapter looks, a push sends what it changed, and a release sends what it took out again. A file that
//! changed on the host meanwhile is left as it is.

use std::collections::{HashMap, HashSet};
use std::io;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use futures_util::FutureExt;
use futures_util::future::{join_all, ready, try_join_all};
use indexmap::{IndexMap, IndexSet};
use kangentic_agent_common::agent::cli_target::{
    CliPlace, SshCliPlace, SshRoot, is_under_local_root, local_path_to_host,
};
use kangentic_agent_common::{Platform, SharedAnswer};
use kangentic_remote_link::protocol::messages::{HostFileWrite, PathPresence};
use kangentic_shared_domain::js::trim;
use serde::Deserialize;
use serde::de::IgnoredAny;

use crate::disk::Disk;
use crate::error::{HostError, Result};
use crate::host_files::{HostFiles, HostFilesOf};
use crate::report::{ReportSource, Reporter};
use crate::{Clock, Log, blocking, lock, share};

#[cfg(test)]
mod tests;

const LOG_TAG: &str = "[HOST_FILES]";
/// As many bytes as the host's program reads of a file.
const HELPER_READ_LIMIT: usize = 1_000_000;
const EXCLUDE_WRITE_ATTEMPTS: usize = 3;
/// A pull that nobody pushed or gave up counts as over after this long.
const EDIT_WINDOW_MS: u64 = 60_000;

pub const HOST_FILE_CHANGED_ERROR_NAME: &str = "HostFileChangedError";
pub const HOST_FILE_TOO_LARGE_ERROR_NAME: &str = "HostFileTooLargeError";
pub const HOST_FILE_UNREADABLE_ERROR_NAME: &str = "HostFileUnreadableError";

fn changed_on_host(host_path: &str) -> HostError {
    HostError::named(
        HOST_FILE_CHANGED_ERROR_NAME,
        format!(
            "{host_path} changed on the host while Kangentic was preparing the session, so it was not overwritten. Start the session again."
        ),
    )
}

fn too_large(host_path: &str) -> HostError {
    HostError::named(
        HOST_FILE_TOO_LARGE_ERROR_NAME,
        format!(
            "{host_path} is larger than Kangentic edits on a host (1 MB), so the agent cannot be set up for it."
        ),
    )
}

fn unreadable(host_path: &str) -> HostError {
    HostError::named(
        HOST_FILE_UNREADABLE_ERROR_NAME,
        format!(
            "{host_path} is not plain JSON (it may hold comments), so Kangentic did not rewrite it. Remove the comments, or move the file aside, and start the session again."
        ),
    )
}

/// `RemoteFileDeclaration`: the files an adapter's code edits, each a path with `/` between its parts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct RemoteFileDeclaration {
    /// From the CLI's home on the host.
    pub home: Vec<String>,
    /// From the folder the agent starts in.
    pub project: Vec<String>,
    /// The ones that hold a secret, which only their owner may read.
    pub private: Vec<String>,
}

/// What a push does about a file that changed on the host meanwhile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum OnConflict {
    #[default]
    Throw,
    /// Leaves the file as it is.
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileKind {
    Home,
    Project,
}

struct TrackedFile {
    /// Which pull's file it is, in the marks of who edits it.
    id: u64,
    kind: FileKind,
    relative: String,
    secret: bool,
    local_path: String,
    host_path: String,
    key: FileKey,
    /// What the host's file held, as this pull knows it. `None` is no file.
    host_content: Mutex<Option<String>>,
}

impl TrackedFile {
    fn host_content(&self) -> Option<String> {
        lock(&self.host_content).clone()
    }

    fn set_host_content(&self, content: Option<String>) {
        *lock(&self.host_content) = content;
    }

    fn mode(&self) -> u32 {
        if self.relative.ends_with(".sh") {
            0o755
        } else if self.secret || self.kind == FileKind::Home {
            0o600
        } else {
            0o644
        }
    }

    /// Whether the host's file is one a rewrite would lose something of, such as its comments.
    fn is_unreadable_json(&self) -> bool {
        let content = self.host_content().filter(|_| self.relative.ends_with(".json"));
        content.is_some_and(|content| {
            let text = content.strip_prefix('\u{feff}').unwrap_or(&content);
            !trim(text).is_empty() && serde_json::from_str::<IgnoredAny>(text).is_err()
        })
    }
}

/// The host's id and the path there.
type FileKey = (String, String);

/// Done once the push that made it has ended.
type Turn = SharedAnswer<()>;

pub struct HostFileSyncDeps {
    pub files: HostFilesOf,
    pub disk: Arc<dyn Disk>,
    pub platform: Platform,
    pub clock: Clock,
    pub log: Log,
    pub reporter: Arc<dyn Reporter>,
    /// `isPlainRelativePath`: whether a path stays inside the folder it is joined to.
    pub is_plain_relative_path: fn(&str) -> bool,
}

#[derive(Default)]
struct SyncState {
    /// What each host file held when this app last read or wrote it. Every session on the host shares it.
    known: HashMap<FileKey, Option<String>>,
    /// Which pulls are being edited, by file, and since when.
    being_edited: HashMap<FileKey, HashMap<u64, u64>>,
    by_session: HashMap<String, HostFileSync>,
    /// The last push in line for each file.
    turns: HashMap<FileKey, (u64, Turn)>,
}

struct Syncs {
    deps: HostFileSyncDeps,
    state: Mutex<SyncState>,
    last_id: AtomicU64,
}

/// Every pull of this app, and what they know together. The original keeps this in module variables.
#[derive(Clone)]
pub struct HostFileSyncs(Arc<Syncs>);

/// A push's place in the lines of its files. It ends when this is dropped.
struct LineTurn {
    syncs: HostFileSyncs,
    keys: IndexSet<FileKey>,
    id: u64,
    _end: tokio::sync::oneshot::Sender<()>,
}

impl Drop for LineTurn {
    fn drop(&mut self) {
        let mut state = lock(&self.syncs.0.state);
        for key in &self.keys {
            if state.turns.get(key).is_some_and(|(id, _)| *id == self.id) {
                state.turns.remove(key);
            }
        }
    }
}

struct Pulled {
    files: Arc<dyn HostFiles>,
    host_id: String,
    roots: Vec<SshRoot>,
    working_directory: String,
    tracked: Vec<TrackedFile>,
}

/// The host files of one start, pulled to be edited here.
#[derive(Clone)]
pub struct HostFileSync {
    syncs: HostFileSyncs,
    pulled: Arc<Pulled>,
}

impl HostFileSyncs {
    #[must_use]
    pub fn new(deps: HostFileSyncDeps) -> Self {
        Self(Arc::new(Syncs {
            deps,
            state: Mutex::default(),
            last_id: AtomicU64::new(0),
        }))
    }

    fn next_id(&self) -> u64 {
        self.0.last_id.fetch_add(1, Ordering::Relaxed)
    }

    /// `HostFileSync.pull(declaration, workingDirectory, place)`. It goes on when nobody waits for it.
    pub fn pull(
        &self,
        declaration: &RemoteFileDeclaration,
        working_directory: &str,
        place: &SshCliPlace,
    ) -> SharedAnswer<Result<HostFileSync>> {
        let sync = match self.track(declaration, working_directory, place) {
            Ok(sync) => sync,
            Err(error) => return ready(Err(error)).boxed().shared(),
        };
        let ahead = self.turns_ahead(&sync.keys());
        share(async move {
            join_all(ahead).await;
            let tracked = 0..sync.pulled.tracked.len();
            let reads = join_all(tracked.map(|index| sync.pull_file(index))).await;
            if let Some(failed) = reads.into_iter().find_map(Result::err) {
                sync.abandon();
                return Err(failed);
            }
            Ok(sync)
        })
    }

    fn track(
        &self,
        declaration: &RemoteFileDeclaration,
        working_directory: &str,
        place: &SshCliPlace,
    ) -> Result<HostFileSync> {
        let platform = self.0.deps.platform;
        if place.files.is_none() {
            return Err(HostError::refusal(
                "This host has no connection to edit its files through.",
            ));
        }
        let working_directory = platform.resolve(&[working_directory]);
        for relative in &declaration.private {
            if !declaration.home.contains(relative) && !declaration.project.contains(relative) {
                return Err(HostError::refusal(format!(
                    "{relative} is marked private but is not a declared host file."
                )));
            }
        }
        let track = |kind: FileKind, relative: &String| {
            if !(self.0.deps.is_plain_relative_path)(relative) {
                return Err(HostError::refusal(format!(
                    "{relative} is not a plain relative path, so it cannot be declared as a host file."
                )));
            }
            let folder = match kind {
                FileKind::Home => &place.local_home,
                FileKind::Project => &working_directory,
            };
            let parts: Vec<&str> = std::iter::once(folder.as_str())
                .chain(relative.split('/'))
                .collect();
            let local_path = platform.join(&parts);
            let host_path = match kind {
                FileKind::Home => format!("{}/{relative}", place.home),
                FileKind::Project => local_path_to_host(&local_path, &place.roots, platform),
            };
            Ok(TrackedFile {
                id: self.next_id(),
                kind,
                relative: relative.clone(),
                secret: declaration.private.contains(relative),
                local_path,
                key: (place.host_id.clone(), host_path.clone()),
                host_path,
                host_content: Mutex::new(None),
            })
        };
        let home = declaration.home.iter().map(|relative| (FileKind::Home, relative));
        let project = declaration
            .project
            .iter()
            .map(|relative| (FileKind::Project, relative));
        let tracked = home.chain(project).map(|(kind, relative)| track(kind, relative));
        Ok(HostFileSync {
            syncs: self.clone(),
            pulled: Arc::new(Pulled {
                files: (self.0.deps.files)(&place.host_id),
                host_id: place.host_id.clone(),
                roots: place.roots.clone(),
                tracked: tracked.collect::<Result<_>>()?,
                working_directory,
            }),
        })
    }

    fn turns_ahead(&self, keys: &IndexSet<FileKey>) -> Vec<Turn> {
        let state = lock(&self.0.state);
        let turn_of = |key| state.turns.get(key).map(|(_, turn)| turn.clone());
        keys.iter().filter_map(turn_of).collect()
    }

    /// Joins the line of each file. What is ahead has to end first.
    fn join_line(&self, keys: IndexSet<FileKey>) -> (Vec<Turn>, LineTurn) {
        let ahead = self.turns_ahead(&keys);
        let (end, ended) = tokio::sync::oneshot::channel();
        let turn = ended.map(|_| ()).boxed().shared();
        let id = self.next_id();
        let mut state = lock(&self.0.state);
        for key in &keys {
            state.turns.insert(key.clone(), (id, turn.clone()));
        }
        drop(state);
        let turn = LineTurn {
            syncs: self.clone(),
            keys,
            id,
            _end: end,
        };
        (ahead, turn)
    }

    fn is_being_edited(&self, key: &FileKey) -> bool {
        let now = (self.0.deps.clock)();
        let mut state = lock(&self.0.state);
        let Some(holders) = state.being_edited.get_mut(key) else {
            return false;
        };
        holders.retain(|_, since| now.saturating_sub(*since) <= EDIT_WINDOW_MS);
        let is_held = !holders.is_empty();
        if !is_held {
            state.being_edited.remove(key);
        }
        is_held
    }

    fn mark_being_edited(&self, file: &TrackedFile) {
        let now = (self.0.deps.clock)();
        let mut state = lock(&self.0.state);
        let holders = state.being_edited.entry(file.key.clone()).or_default();
        holders.insert(file.id, now);
    }

    fn clear_being_edited(&self, file: &TrackedFile) {
        let mut state = lock(&self.0.state);
        let Some(holders) = state.being_edited.get_mut(&file.key) else {
            return;
        };
        holders.remove(&file.id);
        if holders.is_empty() {
            state.being_edited.remove(&file.key);
        }
    }

    fn remember_content(&self, key: &FileKey, content: Option<String>) {
        lock(&self.0.state).known.insert(key.clone(), content);
    }

    /// `pullHostFilesFor(adapter, workingDirectory, place)`: `None` when nothing is declared or the start is
    /// not on a host. `declaration` is what the adapter's `remoteFiles()` gives, if it has one.
    pub async fn pull_for(
        &self,
        declaration: Option<&RemoteFileDeclaration>,
        working_directory: &str,
        place: Option<&CliPlace>,
    ) -> Result<Option<HostFileSync>> {
        let (Some(CliPlace::Ssh(place)), Some(declaration)) = (place, declaration) else {
            return Ok(None);
        };
        if declaration.home.is_empty() && declaration.project.is_empty() {
            return Ok(None);
        }
        self.pull(declaration, working_directory, place).await.map(Some)
    }

    /// `rememberHostFileSync(sessionId, sync)`
    pub fn remember(&self, session_id: &str, sync: HostFileSync) {
        lock(&self.0.state).by_session.insert(session_id.to_owned(), sync);
    }

    /// `pushHostFilesForSpawn(hostFiles, sessionId, onFailure)`: the last step of a start. It is remembered
    /// before it is pushed, so a release takes back a push that failed halfway.
    pub async fn push_for_spawn(
        &self,
        host_files: Option<&HostFileSync>,
        session_id: &str,
        on_failure: impl FnOnce() + Send,
    ) -> Result<()> {
        let Some(sync) = host_files else {
            return Ok(());
        };
        self.remember(session_id, sync.clone());
        let pushed = sync.push(OnConflict::Throw).await;
        if pushed.is_err() {
            on_failure();
        }
        pushed
    }

    /// `settleHostFiles(sessionId)`: sends what the release of a session changed. It is in line when this
    /// returns, and goes on when nobody waits for it.
    pub fn settle(&self, session_id: &str) -> SharedAnswer<()> {
        let Some(sync) = lock(&self.0.state).by_session.remove(session_id) else {
            return ready(()).boxed().shared();
        };
        let pushed = sync.settle();
        let (syncs, session_id) = (self.clone(), session_id.to_owned());
        share(async move {
            if let Err(error) = pushed.await {
                let deps = &syncs.0.deps;
                deps.reporter
                    .report(ReportSource::Host, &error, "restore_files", None);
                (deps.log)(&format!(
                    "{LOG_TAG} could not restore the host's files for session {}: {}",
                    first_eight(&session_id),
                    error.message()
                ));
            }
        })
    }
}

fn first_eight(id: &str) -> &str {
    kangentic_shared_domain::js::first_units(id, 8)
}

/// Ends a start's pull when the start fails, as `withHostFilePull` does: its edits are nobody's any more.
pub fn abandon_on_error<T>(pulled: Option<&HostFileSync>, started: Result<T>) -> Result<T> {
    if started.is_err()
        && let Some(sync) = pulled
    {
        sync.abandon();
    }
    started
}

/// What a push found out about one file.
struct FileChange {
    index: usize,
    local: Option<String>,
    host_now: Option<String>,
}

struct Removal {
    index: usize,
    expected: String,
}

impl HostFileSync {
    fn deps(&self) -> &HostFileSyncDeps {
        &self.syncs.0.deps
    }

    fn keys(&self) -> IndexSet<FileKey> {
        self.pulled.tracked.iter().map(|file| file.key.clone()).collect()
    }

    fn warn(&self, line: &str) {
        (self.deps().log)(&format!("{LOG_TAG} {line}"));
    }

    async fn pull_file(&self, index: usize) -> Result<()> {
        let file = &self.pulled.tracked[index];
        let answer = self.pulled.files.read_file(&file.host_path).await?;
        let on_host = answer.content.filter(|_| answer.exists);
        if on_host
            .as_ref()
            .is_some_and(|content| content.len() >= HELPER_READ_LIMIT)
        {
            return Err(too_large(&file.host_path));
        }
        self.syncs.remember_content(&file.key, on_host.clone());
        if self.syncs.is_being_edited(&file.key) {
            file.set_host_content(self.read_local(file).await?);
        } else {
            file.set_host_content(on_host.clone());
            self.write_local(file, on_host).await?;
        }
        self.syncs.mark_being_edited(file);
        Ok(())
    }

    fn read_local(&self, file: &TrackedFile) -> impl Future<Output = Result<Option<String>>> + Send + use<> {
        let (disk, path) = (self.deps().disk.clone(), file.local_path.clone());
        blocking(move || read_text(&*disk, &path))
    }

    fn write_local(
        &self,
        file: &TrackedFile,
        content: Option<String>,
    ) -> impl Future<Output = Result<()>> + Send + use<> {
        let (disk, path) = (self.deps().disk.clone(), file.local_path.clone());
        let owner_only = file.kind == FileKind::Home || file.secret;
        let platform = self.deps().platform;
        blocking(move || {
            let Some(content) = content else {
                return match disk.remove_file(&path) {
                    Err(error) if error.kind() != io::ErrorKind::NotFound => {
                        Err(HostError::file(&error, "rm", &path))
                    }
                    _ => Ok(()),
                };
            };
            if read_text(&*disk, &path)?.as_ref() == Some(&content) {
                return Ok(());
            }
            let folder = platform.dirname(&path);
            disk.create_directories(&folder)
                .map_err(|error| HostError::file(&error, "mkdir", &folder))?;
            let written = if owner_only {
                disk.write_with_mode(&path, content.as_bytes(), 0o600)
            } else {
                disk.write(&path, content.as_bytes())
            };
            written.map_err(|error| HostError::file(&error, "open", &path))
        })
    }

    /// `abandon()`: nobody edits these files for this start any more.
    pub fn abandon(&self) {
        for file in &self.pulled.tracked {
            self.syncs.clear_being_edited(file);
        }
    }

    /// `push(options)`: sends what changed here. It is in line when this returns, and goes on when nobody
    /// waits for it.
    pub fn push(&self, on_conflict: OnConflict) -> SharedAnswer<Result<()>> {
        let (ahead, turn) = self.syncs.join_line(self.keys());
        let sync = self.clone();
        share(async move {
            join_all(ahead).await;
            let pushed = sync.push_files(on_conflict).await;
            sync.abandon();
            drop(turn);
            pushed
        })
    }

    /// `settle()`
    pub fn settle(&self) -> SharedAnswer<Result<()>> {
        self.push(OnConflict::Skip)
    }

    /// What this app last knew the host to hold. Another session's push counts too.
    fn expected_on_host(&self, file: &TrackedFile) -> Option<String> {
        let known = lock(&self.syncs.0.state).known.get(&file.key).cloned();
        known.unwrap_or_else(|| file.host_content())
    }

    fn note_on_host(&self, file: &TrackedFile, content: Option<String>) {
        file.set_host_content(content.clone());
        self.syncs.remember_content(&file.key, content);
    }

    async fn push_files(&self, on_conflict: OnConflict) -> Result<()> {
        let tracked = &self.pulled.tracked;
        let look = async |index: usize| -> Result<Option<FileChange>> {
            let file = &tracked[index];
            let local = self.read_local(file).await?;
            if local == file.host_content() {
                return Ok(None);
            }
            let current = self.pulled.files.read_file(&file.host_path).await?;
            Ok(Some(FileChange {
                index,
                local,
                host_now: current.content.filter(|_| current.exists),
            }))
        };
        let changed = try_join_all((0..tracked.len()).map(look)).await?;
        let mut writes: Vec<(usize, HostFileWrite)> = Vec::new();
        let mut removals: Vec<Removal> = Vec::new();
        let mut created: Vec<usize> = Vec::new();
        for change in changed.into_iter().flatten() {
            let FileChange {
                index,
                local,
                host_now,
            } = change;
            let file = &tracked[index];
            if host_now == local {
                self.note_on_host(file, local);
                continue;
            }
            if file.is_unreadable_json() {
                if on_conflict == OnConflict::Throw {
                    return Err(unreadable(&file.host_path));
                }
                self.warn(&format!(
                    "{} is not plain JSON, so it was left as it is.",
                    file.host_path
                ));
                continue;
            }
            if host_now != self.expected_on_host(file) {
                if on_conflict == OnConflict::Throw {
                    return Err(changed_on_host(&file.host_path));
                }
                self.warn(&format!(
                    "{} changed on the host since it was read, so it was left as it is.",
                    file.host_path
                ));
                continue;
            }
            match (local, host_now) {
                (Some(content), expected) => {
                    if file.kind == FileKind::Project && expected.is_none() {
                        created.push(index);
                    }
                    let write = HostFileWrite {
                        path: file.host_path.clone(),
                        content,
                        mode: Some(file.mode()),
                        keep_existing_mode: (expected.is_some() && !file.secret).then_some(true),
                        expect: Some(expected),
                    };
                    writes.push((index, write));
                }
                (None, Some(expected)) => removals.push(Removal { index, expected }),
                (None, None) => {}
            }
        }
        self.write_on_host(writes, on_conflict).await?;
        self.remove_on_host(removals, on_conflict).await?;
        if !created.is_empty() {
            // With every one of them refused, the original still reads the exclude file.
            created.retain(|index| tracked[*index].host_content().is_some());
            self.exclude_from_git(&created).await;
        }
        Ok(())
    }

    /// The files the host left alone, or an error for the first of them.
    fn refused(
        &self,
        conflicts: Option<Vec<String>>,
        on_conflict: OnConflict,
        as_it_was: &str,
    ) -> Result<IndexSet<String>> {
        let refused: IndexSet<String> = conflicts.unwrap_or_default().into_iter().collect();
        if let Some(first) = refused.first() {
            if on_conflict == OnConflict::Throw {
                return Err(changed_on_host(first));
            }
            let all: Vec<&str> = refused.iter().map(String::as_str).collect();
            self.warn(&format!(
                "{} changed on the host as it was {as_it_was}, so it was left as it is.",
                all.join(", ")
            ));
        }
        Ok(refused)
    }

    async fn write_on_host(
        &self,
        writes: Vec<(usize, HostFileWrite)>,
        on_conflict: OnConflict,
    ) -> Result<()> {
        if writes.is_empty() {
            return Ok(());
        }
        let sent = writes.iter().map(|(_, write)| write.clone()).collect();
        let answer = self.pulled.files.write_files(sent).await?;
        let refused = self.refused(answer.conflicts, on_conflict, "written")?;
        for (index, write) in writes {
            if !refused.contains(&write.path) {
                self.note_on_host(&self.pulled.tracked[index], Some(write.content));
            }
        }
        Ok(())
    }

    async fn remove_on_host(&self, removals: Vec<Removal>, on_conflict: OnConflict) -> Result<()> {
        if removals.is_empty() {
            return Ok(());
        }
        let path_of = |removal: &Removal| self.pulled.tracked[removal.index].host_path.clone();
        let paths = removals.iter().map(path_of).collect();
        let expected: IndexMap<String, String> = removals
            .iter()
            .map(|removal| (path_of(removal), removal.expected.clone()))
            .collect();
        let removed = self.pulled.files.remove_files_as(paths, Some(expected)).await?;
        let refused = self.refused(removed.conflicts, on_conflict, "removed")?;
        for removal in removals {
            let file = &self.pulled.tracked[removal.index];
            if !refused.contains(&file.host_path) {
                self.note_on_host(file, None);
            }
        }
        Ok(())
    }

    /// `excludeFromGit(created)`: the files this app made do not show in the project's `git status`.
    async fn exclude_from_git(&self, created: &[usize]) {
        let platform = self.deps().platform;
        let is_root = |root: &&SshRoot| {
            is_under_local_root(
                &self.pulled.working_directory,
                std::slice::from_ref(*root),
                platform,
            )
        };
        let Some(root) = self.pulled.roots.iter().find(is_root) else {
            return;
        };
        if let Err(error) = self.add_to_exclude_file(root, created).await {
            self.warn(&format!(
                "could not add the new files to the host's git exclude: {}",
                error.message()
            ));
        }
    }

    async fn add_to_exclude_file(&self, root: &SshRoot, created: &[usize]) -> Result<()> {
        let files = &self.pulled.files;
        let root = root.host.trim_end_matches('/');
        let exclude_file = format!("{root}/.git/info/exclude");
        let info_folder = files.presence_of(vec![format!("{root}/.git/info")]).await;
        match info_folder {
            Ok(presence) if presence.first() == Some(&PathPresence::Present) => {}
            Ok(_) => return Ok(()),
            // `.git` is a file in a worktree and in a submodule, so there is no such folder.
            Err(error) if error.code() == Some("ENOTDIR") => return Ok(()),
            Err(error) => return Err(error),
        }
        for _ in 0..EXCLUDE_WRITE_ATTEMPTS {
            let existing = files.read_file(&exclude_file).await?;
            let held = existing.content.filter(|_| existing.exists);
            let current = held.as_deref().unwrap_or_default();
            let have: HashSet<&str> = current.split('\n').map(trim).collect();
            let wanted: Vec<String> = created
                .iter()
                .map(|index| format!("/{}", self.pulled.tracked[*index].relative))
                .filter(|line| !have.contains(line.as_str()))
                .collect();
            if wanted.is_empty() {
                return Ok(());
            }
            let separator = if current.is_empty() || current.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            let marker = if have.iter().any(|line| line.starts_with("# kangentic:")) {
                ""
            } else {
                "# kangentic: agent runtime files (local ignore, safe to remove)\n"
            };
            let write = HostFileWrite {
                path: exclude_file.clone(),
                content: format!("{current}{separator}{marker}{}\n", wanted.join("\n")),
                mode: Some(0o644),
                // A file that is there and could not be read has no text either.
                expect: Some(held.clone()),
                keep_existing_mode: None,
            };
            let written = files.write_files(vec![write]).await?;
            if written.conflicts.is_none_or(|conflicts| conflicts.is_empty()) {
                return Ok(());
            }
        }
        self.warn(&format!(
            "{exclude_file} kept changing, so the new files stay visible in git status."
        ));
        Ok(())
    }

    #[must_use]
    pub fn host_id(&self) -> &str {
        &self.pulled.host_id
    }
}

/// `None` when there is no file.
fn read_text(disk: &dyn Disk, path: &str) -> Result<Option<String>> {
    match disk.read(path) {
        Ok(contents) => Ok(Some(String::from_utf8_lossy(&contents).into_owned())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(HostError::file(&error, "open", path)),
    }
}
