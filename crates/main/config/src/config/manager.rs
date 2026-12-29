//! The settings of the app, and of each project over them (`config-manager.ts`).
//!
//! Reading a project's settings happens many times for each move of a card. So they are served from memory, and
//! a check in the background picks up a change another program made to the file.
//!
//! A write never keeps a reader waiting: what is saved holds in memory first, and is written without the turn. The core's
//! thread saves with the functions that end in `_later`, which wait for the disk on another thread.

use std::cell::RefCell;
use std::future::Future;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use indexmap::IndexMap;
use kangentic_shared_content::board::older_prompts::normalize_legacy_board_prompt_library;
use kangentic_shared_domain::config::{DeepMergeOptions, deep_merge, deep_merge_config};
use kangentic_shared_domain::js::stringify_pretty;
use kangentic_shared_domain::missing_file::is_not_found;
use parking_lot::{ReentrantMutex, ReentrantMutexGuard};
use serde_json::{Value, json};
use tokio::runtime::Handle;
use tokio::sync::watch;

use super::board::is_truthy;
use super::values::{self, Values, pick_overridable_subset, platform_defaults};
use super::{AppPaths, WriteFailureNotices};
use crate::disk::{Disk, FileStamp};
use crate::outside::{Later, OpenReads, ReportTags, SafeWrite, SyncWorkTimer};

/// Settings that a save replaces whole, so that an entry can be taken out of them.
const DICTIONARY_PATHS: [&str; 15] = [
    "backlog.labelColors",
    "agent.cliPaths",
    "agent.executionServers",
    "agent.execution",
    "agent.launchOptions",
    "hotkeyOverrides",
    "workspaceByProject",
    "collapsedColumnsByProject",
    "commandTerminalWorkspace",
    "commandTerminalPanel",
    "commandTerminalPanelByShape",
    "monitorWorkspace",
    "popOutBounds",
    "terminal.colors",
    "onboardingBaseline",
];

/// Marks of changes 0.74.0 makes to the settings of an older version, once. On its own settings, and on a new
/// install's, all they do is to set the mark, so that is what is left of them here.
const ONE_TIME_MARKS: [&str; 5] = [
    "hasMigratedWindowLightDismissDefault",
    "hasMigratedIdleTimeoutDefault",
    "hasMigratedSkipBoardConfigConfirmDefault",
    "hasPurgedSeededDiscoveredModels",
    "hasMigratedNativeTerminalDefaults",
];

/// Prompts of the board's menu, as a project kept them before they moved to its board files. They never belong
/// to the app's own file.
const BOARD_PROMPTS: &str = "boardPrompts";

/// How long a project's settings are served before the file is looked at again.
const REFRESH_AFTER: Duration = Duration::from_secs(1);

const GLOBAL_SOURCE: &str = "config";
const FOLDERS_SOURCE: &str = "config_dirs";
const PROJECT_SOURCE: &str = "config_project_override";

/// What the settings need of the rest of the app.
#[derive(Clone)]
pub struct SettingsOutside {
    pub disk: Arc<dyn Disk>,
    pub writer: Arc<dyn SafeWrite>,
    pub open_reads: Arc<dyn OpenReads>,
    pub notices: Arc<WriteFailureNotices>,
    pub now: Arc<dyn Fn() -> Instant + Send + Sync>,
    pub timer: SyncWorkTimer,
    /// `win32`, `darwin` or `linux`: [`platform_name`](super::platform_name).
    pub platform: &'static str,
    /// Where the checks in the background run.
    pub runtime: Handle,
}

/// The settings. A copy is the same settings.
#[derive(Clone)]
pub struct ConfigManager {
    inner: Arc<Inner>,
}

struct Inner {
    paths: AppPaths,
    outside: SettingsOutside,
    /// One write of a file at a time, so that the newest settings are written last. Who needs the turn too takes this
    /// one first.
    writing: ReentrantMutex<()>,
    /// One thread at a time, as in the original, which has one. The same thread may ask again, because what a
    /// failed write tells can come back here. So no borrow of the state is kept while something else is called.
    turn: ReentrantMutex<RefCell<State>>,
}

type Turn<'inner> = ReentrantMutexGuard<'inner, RefCell<State>>;

#[derive(Default)]
struct State {
    global: Option<Arc<Values>>,
    /// How often the app's settings were saved.
    global_saves: u64,
    /// The last of those saves that was tried on the disk, and whether it got there.
    global_written: Option<(u64, bool)>,
    /// By [`project_key`].
    projects: IndexMap<PathBuf, ProjectSettings>,
    /// Saves that nobody tried to write yet.
    queued: IndexMap<PathBuf, Queued>,
    /// Counts up, so that each entry of `projects` has a number of its own.
    last_entry: u64,
}

#[derive(Clone)]
struct Queued {
    /// Whether it is written, once that was tried.
    answer: watch::Receiver<Option<bool>>,
    /// Whether it waits for a read to end, and not only for its turn.
    waits_for_read: bool,
}

/// What is known of one project's file.
#[derive(Clone)]
struct ProjectSettings {
    /// Which one this is. A check in the background that meets another number came too late.
    entry: u64,
    project: PathBuf,
    values: Option<Arc<Values>>,
    /// The app's settings, and what `values` over them come to.
    effective: Option<(Arc<Values>, Arc<Values>)>,
    /// The text `values` came from. None after a save.
    raw: Option<Arc<[u8]>>,
    stamp: Option<FileStamp>,
    /// A save that is not on disk yet.
    is_unwritten: bool,
    is_checking: bool,
    checked_at: Instant,
}

/// A path as it is compared: whole, and without case on Windows.
fn project_key(project: &Path, platform: &str) -> PathBuf {
    let whole = std::path::absolute(project).unwrap_or_else(|_| project.to_path_buf());
    let mut plain = PathBuf::new();
    for part in whole.components() {
        match part {
            Component::ParentDir => {
                plain.pop();
            }
            part => plain.push(part),
        }
    }
    if platform == "win32" {
        PathBuf::from(plain.to_string_lossy().to_lowercase())
    } else {
        plain
    }
}

/// Takes out of a project's older prompts what is none.
fn clean_older_prompts(settings: &mut Values) {
    if let Some(prompts) = settings.get_mut(BOARD_PROMPTS) {
        *prompts = json!(normalize_legacy_board_prompt_library(prompts));
    }
}

/// The settings in a project's file. None is a text that is no JSON, and `Some(None)` is JSON that holds none.
fn parse_project_settings(raw: &[u8]) -> Option<Option<Values>> {
    let mut settings = values::members(values::parse(raw)?);
    if let Some(settings) = &mut settings {
        clean_older_prompts(settings);
    }
    // The limit is the app's alone. The file keeps what an earlier version wrote.
    let agent = settings
        .as_mut()
        .and_then(|settings| settings.get_mut("agent"))
        .and_then(Value::as_object_mut);
    if let Some(agent) = agent {
        agent.shift_remove("maxConcurrentSessions");
        agent.shift_remove("maxConcurrentSessionsEnabled");
    }
    Some(settings)
}

impl ConfigManager {
    #[must_use]
    pub fn new(paths: AppPaths, outside: SettingsOutside) -> Self {
        Self {
            inner: Arc::new(Inner {
                paths,
                outside,
                writing: ReentrantMutex::default(),
                turn: ReentrantMutex::default(),
            }),
        }
    }

    /// The app's settings, read from the file the first time.
    ///
    /// A file that cannot be read gives the defaults, and is left alone until the next save.
    #[must_use]
    pub fn load(&self) -> Arc<Values> {
        self.inner.load(&self.inner.turn.lock())
    }

    /// Changes the app's settings. False when they did not reach the disk. They hold until a restart then.
    pub fn save(&self, changes: &Values) -> bool {
        let save = self.inner.change(&self.inner.turn.lock(), changes);
        self.inner.write_global(save)
    }

    /// [`ConfigManager::save`] for a thread that others wait for. The change counts when this returns, and the answer comes
    /// once it is on the disk. It is written without anybody waiting for that answer too.
    pub fn save_later(&self, changes: &Values) -> impl Future<Output = bool> + Send + use<> {
        let save = self.inner.change(&self.inner.turn.lock(), changes);
        let inner = Arc::clone(&self.inner);
        let written = self
            .inner
            .outside
            .runtime
            .spawn_blocking(move || inner.write_global(save));
        async move { written.await.unwrap_or(false) }
    }

    /// A project's own settings, read from its file now. None when it has none.
    ///
    /// Nobody waits for the turn while the file is read. A save or another read that ends meanwhile is the answer.
    #[must_use]
    pub fn load_project_overrides(&self, project: &Path) -> Option<Values> {
        self.inner.read_again(project)
    }

    /// The same, read on another thread.
    pub fn load_project_overrides_later(
        &self,
        project: &Path,
    ) -> impl Future<Output = Option<Values>> + Send + use<> {
        let (inner, project) = (Arc::clone(&self.inner), project.to_path_buf());
        async move {
            let read = inner.blocking(move |inner| inner.read_again(&project));
            read.await.flatten()
        }
    }

    /// A project's own settings as they are known, without a look at the disk.
    #[must_use]
    pub fn known_project_overrides(&self, project: &Path) -> Option<Values> {
        let turn = self.inner.turn.lock();
        let state = turn.borrow();
        let known = state.projects.get(&self.inner.key(project))?;
        known.values.as_deref().cloned()
    }

    /// Replaces a project's own settings. They count from here on.
    ///
    /// False when they did not reach the disk. True also when the write waits for a read to end:
    /// [`ConfigManager::project_overrides_written`] says how that went.
    pub fn save_project_overrides(&self, project: &Path, mut settings: Values) -> bool {
        clean_older_prompts(&mut settings);
        let inner = &self.inner;
        let _writing = inner.writing.lock();
        let key = inner.key(project);
        {
            let turn = inner.turn.lock();
            inner.remember(&turn, project, Some(settings), None, None, true);
            if turn.borrow().queued.contains_key(&key) {
                return true;
            }
        }
        match inner
            .outside
            .open_reads
            .blocking_rename(&config_file(project))
        {
            Some(read) => {
                inner.write_after(project, key, Some(read));
                true
            }
            None => inner.write_unwritten(&key),
        }
    }

    /// [`ConfigManager::save_project_overrides`] for a thread that others wait for.
    /// [`ConfigManager::project_overrides_written`] says whether they reached the disk.
    pub fn save_project_overrides_later(&self, project: &Path, mut settings: Values) {
        clean_older_prompts(&mut settings);
        let inner = &self.inner;
        let key = inner.key(project);
        let turn = inner.turn.lock();
        inner.remember(&turn, project, Some(settings), None, None, true);
        if turn.borrow().queued.contains_key(&key) {
            return;
        }
        let read = inner
            .outside
            .open_reads
            .blocking_rename(&config_file(project));
        inner.write_after(project, key, read);
    }

    /// Whether the last save of a project's settings is on disk, once a waiting one is done.
    pub async fn project_overrides_written(&self, project: &Path) -> bool {
        let key = self.inner.key(project);
        let queued = {
            let key = key.clone();
            move |inner: &Inner| {
                let turn = inner.turn.lock();
                let state = turn.borrow();
                state.queued.get(&key).map(|queued| queued.answer.clone())
            }
        };
        if let Some(mut waiting) = self.inner.blocking(queued).await.flatten()
            && let Ok(answer) = waiting.wait_for(Option::is_some).await
        {
            return answer.unwrap_or(false);
        }
        let is_unwritten = move |inner: &Inner| {
            // One that is being written is neither yet.
            let _writing = inner.writing.lock();
            let turn = inner.turn.lock();
            let state = turn.borrow();
            state
                .projects
                .get(&key)
                .is_some_and(|known| known.is_unwritten)
        };
        self.inner.blocking(is_unwritten).await == Some(false)
    }

    /// Writes every save that is not on disk, when the app quits. One that a read holds up is written over the
    /// file as it stands. The app's own settings are among them when their last save was not tried yet.
    pub fn flush_unwritten_project_overrides(&self) {
        let inner = &self.inner;
        let _writing = inner.writing.lock();
        let (last_save, queued, unwritten): (u64, _, Vec<(PathBuf, ProjectSettings)>) = {
            let turn = inner.turn.lock();
            let state = turn.borrow();
            let unwritten = state
                .projects
                .iter()
                .filter(|(_, known)| known.is_unwritten);
            let unwritten = unwritten.map(|(key, known)| (key.clone(), known.clone()));
            (
                state.global_saves,
                state.queued.clone(),
                unwritten.collect(),
            )
        };
        if last_save > 0 {
            inner.write_global(last_save);
        }
        for (key, known) in unwritten {
            // The original writes a save that waits for no read at once, and makes the folder for it.
            let is_first_try = queued
                .get(&key)
                .is_some_and(|queued| !queued.waits_for_read);
            if !is_first_try && !inner.outside.disk.exists(&config_folder(&known.project)) {
                continue;
            }
            if inner
                .outside
                .open_reads
                .is_rename_blocked(&config_file(&known.project))
            {
                inner.write_in_place(&key, &known);
            } else {
                inner.write_unwritten(&key);
            }
        }
    }

    /// The app's settings that a project can have for itself.
    #[must_use]
    pub fn project_overridable_defaults(&self) -> Values {
        pick_overridable_subset(&self.load())
    }

    /// The settings that hold in a project, or the app's own when there is none.
    #[must_use]
    pub fn effective_config(&self, project: Option<&Path>) -> Arc<Values> {
        let turn = self.inner.turn.lock();
        let global = self.inner.load(&turn);
        let Some(project) = project else {
            return global;
        };
        let key = self.inner.key(project);
        let Some(settings) = self.inner.project_settings(&turn, project, &key) else {
            return global;
        };
        let mut state = turn.borrow_mut();
        let known = state.projects.get_mut(&key);
        if let Some((merged_over, effective)) =
            known.as_ref().and_then(|known| known.effective.as_ref())
            && Arc::ptr_eq(merged_over, &global)
        {
            return Arc::clone(effective);
        }
        let effective = Arc::new(deep_merge_config((*global).clone(), &settings));
        if let Some(known) = known {
            known.effective = Some((global, Arc::clone(&effective)));
        }
        effective
    }
}

fn config_folder(project: &Path) -> PathBuf {
    project.join(".kangentic")
}

fn config_file(project: &Path) -> PathBuf {
    config_folder(project).join("config.json")
}

impl Inner {
    /// Runs what waits for the turn or for the disk away from the threads that run everything else. None when
    /// the app is on its way out.
    async fn blocking<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Inner) -> T + Send + 'static,
    ) -> Option<T> {
        let inner = Arc::clone(self);
        let running = self.outside.runtime.spawn_blocking(move || work(&inner));
        running.await.ok()
    }

    fn key(&self, project: &Path) -> PathBuf {
        project_key(project, self.outside.platform)
    }

    fn load(&self, turn: &Turn<'_>) -> Arc<Values> {
        if let Some(global) = &turn.borrow().global {
            return Arc::clone(global);
        }
        if let Err(error) = self.paths.ensure_folders(&*self.outside.disk) {
            let tags = error.failure.tags();
            self.outside
                .notices
                .failed(&error.error, FOLDERS_SOURCE, tags);
        }
        let file = self.paths.config_file();
        let defaults = platform_defaults(self.outside.platform);
        let saved = values::read_json(&*self.outside.disk, &file).and_then(values::members);
        // Saving over a file that cannot be read would lose what a hand can still repair.
        let is_unreadable = saved.is_none() && self.outside.disk.exists(&file);
        let mut global = match saved {
            Some(mut saved) => {
                saved.shift_remove(BOARD_PROMPTS);
                deep_merge_config(defaults, &saved)
            }
            None => defaults,
        };
        let mut is_marked = true;
        for mark in ONE_TIME_MARKS {
            if !is_truthy(global.get(mark)) {
                global.insert(mark.to_owned(), Value::Bool(true));
                is_marked = false;
            }
        }
        let global = Arc::new(global);
        turn.borrow_mut().global = Some(Arc::clone(&global));
        if is_marked || is_unreadable {
            return global;
        }
        // Nobody else can write yet: every save loads the settings first, and has to wait for this turn to do so.
        let save = self.change(turn, &Values::new());
        let marked = self.load(turn);
        let is_written = self.write_settings(&marked);
        turn.borrow_mut().global_written = Some((save, is_written));
        marked
    }

    /// Changes the app's settings in memory. The answer is the number of this save.
    fn change(&self, turn: &Turn<'_>, changes: &Values) -> u64 {
        let current = self.load(turn);
        let mut changes = changes.clone();
        changes.shift_remove(BOARD_PROMPTS);
        let options = DeepMergeOptions {
            replace_flat_maps: false,
            dictionary_paths: &DICTIONARY_PATHS,
        };
        let merged = deep_merge((*current).clone(), &changes, options);
        let mut state = turn.borrow_mut();
        state.global = Some(Arc::new(merged));
        state.global_saves += 1;
        state.global_saves
    }

    /// Writes the app's settings as they are now, unless this save went to the disk with a later one. False when it did not
    /// get there.
    fn write_global(&self, save: u64) -> bool {
        let _writing = self.writing.lock();
        let (newest, settings) = {
            let turn = self.turn.lock();
            let state = turn.borrow();
            if let Some((tried, is_written)) = state.global_written
                && tried >= save
            {
                return is_written;
            }
            (state.global_saves, state.global.clone())
        };
        let is_written = settings.is_some_and(|settings| self.write_settings(&settings));
        self.turn.lock().borrow_mut().global_written = Some((newest, is_written));
        is_written
    }

    fn write_settings(&self, settings: &Values) -> bool {
        let settings = Value::Object(settings.clone());
        let writer = &self.outside.writer;
        writer.write_json(&self.paths.config_file(), &settings, GLOBAL_SOURCE)
    }

    /// Whether the port may use the project's folder. The port's own limit, which the original has no part of.
    fn may_open(&self, project: &Path) -> bool {
        match self.paths.check_project(project) {
            Ok(_) => true,
            Err(refused) => {
                tracing::warn!("[config] A project's settings are left alone: {refused}");
                false
            }
        }
    }

    fn load_project(&self, turn: &Turn<'_>, project: &Path) -> Option<Values> {
        let known = turn.borrow().projects.get(&self.key(project)).cloned();
        if let Some(known) = known.filter(|known| known.is_unwritten) {
            return known.values.map(Arc::unwrap_or_clone);
        }
        let read = self.read_file(project);
        self.take_file(turn, project, read)
    }

    /// The text of a project's file. None when there is none.
    fn read_file(&self, project: &Path) -> Option<(Vec<u8>, Option<FileStamp>)> {
        if !self.may_open(project) {
            return None;
        }
        let file = config_file(project);
        let disk = &self.outside.disk;
        // Before the read, so a write after it shows at the next check.
        let stamp = disk.stamp(&file).ok();
        let started = Instant::now();
        let raw = disk.read(&file);
        (self.outside.timer)("config:project-read", started.elapsed());
        raw.ok().map(|raw| (raw, stamp))
    }

    fn take_file(
        &self,
        turn: &Turn<'_>,
        project: &Path,
        read: Option<(Vec<u8>, Option<FileStamp>)>,
    ) -> Option<Values> {
        let Some((raw, stamp)) = read else {
            self.remember(turn, project, None, None, None, false);
            return None;
        };
        let settings = parse_project_settings(&raw).flatten();
        self.remember(
            turn,
            project,
            settings.clone(),
            Some(raw.into()),
            stamp,
            false,
        );
        settings
    }

    /// [`Inner::load_project`], with the turn free while the disk is asked.
    fn read_again(&self, project: &Path) -> Option<Values> {
        let known = || {
            let turn = self.turn.lock();
            let state = turn.borrow();
            let known = state.projects.get(&self.key(project));
            known.map(|known| (known.entry, known.is_unwritten, known.values.clone()))
        };
        let before = known();
        if let Some((_, true, values)) = before {
            return values.map(Arc::unwrap_or_clone);
        }
        let read = self.read_file(project);
        let turn = self.turn.lock();
        let now = known();
        if let Some((entry, _, values)) = now
            && before.is_none_or(|(before, ..)| before != entry)
        {
            // A save or another read came first, and it knows better.
            return values.map(Arc::unwrap_or_clone);
        }
        self.take_file(&turn, project, read)
    }

    fn remember(
        &self,
        turn: &Turn<'_>,
        project: &Path,
        values: Option<Values>,
        raw: Option<Arc<[u8]>>,
        stamp: Option<FileStamp>,
        is_unwritten: bool,
    ) {
        let checked_at = (self.outside.now)();
        let mut state = turn.borrow_mut();
        state.last_entry += 1;
        let known = ProjectSettings {
            entry: state.last_entry,
            project: project.to_path_buf(),
            values: values.map(Arc::new),
            effective: None,
            raw,
            stamp,
            is_unwritten,
            is_checking: false,
            checked_at,
        };
        state.projects.insert(self.key(project), known);
    }

    /// Writes a project's last save on another thread, once `read` lets go of its file. Until then it is in `queued`, and
    /// a save that comes meanwhile goes with it.
    fn write_after(self: &Arc<Self>, project: &Path, key: PathBuf, read: Option<Later<()>>) {
        let (sender, answer) = watch::channel(None);
        let has_waited = read.is_some();
        let queued = Queued {
            answer,
            waits_for_read: has_waited,
        };
        self.turn
            .lock()
            .borrow_mut()
            .queued
            .insert(key.clone(), queued);
        let inner = Arc::clone(self);
        let folder = config_folder(project);
        self.outside.runtime.spawn(async move {
            if let Some(read) = read {
                read.await;
            }
            let write = move |inner: &Inner| {
                let _writing = inner.writing.lock();
                inner.turn.lock().borrow_mut().queued.shift_remove(&key);
                // A project that was removed meanwhile must not get its folder back.
                let may_write = !has_waited || inner.outside.disk.exists(&folder);
                let written = may_write && inner.write_unwritten(&key);
                let _ = sender.send(Some(written));
            };
            inner.blocking(write).await;
        });
    }

    /// Writes a project's last save, unless that is done.
    fn write_unwritten(&self, key: &Path) -> bool {
        let _writing = self.writing.lock();
        let known = self.turn.lock().borrow().projects.get(key).cloned();
        let Some(known) = known.filter(|known| known.is_unwritten) else {
            return true;
        };
        if !self.may_open(&known.project) {
            return false;
        }
        let file = config_file(&known.project);
        let value = known.values.map_or(Value::Null, |values| {
            Value::Object(Arc::unwrap_or_clone(values))
        });
        if !self
            .outside
            .writer
            .write_json(&file, &value, PROJECT_SOURCE)
        {
            return false;
        }
        let stamp = self.outside.disk.stamp(&file).ok();
        if let Some(now) = current(&mut self.turn.lock().borrow_mut(), key, known.entry) {
            now.is_unwritten = false;
            now.stamp = stamp;
        }
        true
    }

    fn write_in_place(&self, key: &Path, known: &ProjectSettings) {
        if !self.may_open(&known.project) {
            return;
        }
        let file = config_file(&known.project);
        let value = known
            .values
            .as_deref()
            .cloned()
            .map_or(Value::Null, Value::Object);
        let content = format!("{}\n", stringify_pretty(&value));
        match self.outside.disk.write(&file, content.as_bytes()) {
            Ok(()) => {
                if let Some(now) = current(&mut self.turn.lock().borrow_mut(), key, known.entry) {
                    now.is_unwritten = false;
                }
            }
            Err(error) => {
                self.outside
                    .notices
                    .failed(&error, PROJECT_SOURCE, ReportTags::new());
            }
        }
    }

    /// `key` is the project's.
    fn project_settings(
        self: &Arc<Self>,
        turn: &Turn<'_>,
        project: &Path,
        key: &Path,
    ) -> Option<Arc<Values>> {
        let known = turn.borrow().projects.get(key).cloned();
        let Some(known) = known else {
            self.load_project(turn, project);
            return turn.borrow().projects.get(key)?.values.clone();
        };
        let now = (self.outside.now)();
        let is_due = now.saturating_duration_since(known.checked_at) >= REFRESH_AFTER;
        if is_due && !known.is_unwritten && !known.is_checking {
            if let Some(entry) = current(&mut turn.borrow_mut(), key, known.entry) {
                entry.is_checking = true;
                entry.checked_at = now;
            }
            let inner = Arc::clone(self);
            let (project, key) = (known.project, key.to_path_buf());
            let (stamp, entry) = (known.stamp, known.entry);
            self.outside.runtime.spawn(async move {
                inner.check(&project, &key, stamp, entry).await;
                let done = move |inner: &Inner| {
                    if let Some(entry) = current(&mut inner.turn.lock().borrow_mut(), &key, entry) {
                        entry.is_checking = false;
                    }
                };
                inner.blocking(done).await;
            });
        }
        known.values
    }

    /// Looks whether the file changed, and reads it again when it did.
    async fn check(
        self: &Arc<Self>,
        project: &Path,
        key: &Path,
        last_stamp: Option<FileStamp>,
        entry: u64,
    ) {
        let file = config_file(project);
        let look = {
            let (project, key, file) = (project.to_path_buf(), key.to_path_buf(), file.clone());
            move |inner: &Inner| {
                let stamped = inner
                    .may_open(&project)
                    .then(|| inner.outside.disk.stamp(&file))?;
                let is_same = stamped
                    .as_ref()
                    .is_ok_and(|stamp| last_stamp == Some(*stamp));
                (!is_same && inner.is_current(&inner.turn.lock(), &key, entry)).then_some(stamped)
            }
        };
        let Some(stamped) = self.blocking(look).await.flatten() else {
            return;
        };
        let read = match stamped {
            Ok(stamp) => {
                let raw = self.outside.open_reads.read_tracked(&file).await;
                raw.map(|raw| (raw, stamp))
            }
            Err(error) => Err(error),
        };
        let (project, key) = (project.to_path_buf(), key.to_path_buf());
        self.blocking(move |inner| inner.take_read(&project, &key, entry, read))
            .await;
    }

    fn is_current(&self, turn: &Turn<'_>, key: &Path, entry: u64) -> bool {
        current(&mut turn.borrow_mut(), key, entry).is_some()
    }

    /// Takes over what a check read, unless a save or another read came first.
    fn take_read(
        &self,
        project: &Path,
        key: &Path,
        entry: u64,
        read: io::Result<(Vec<u8>, FileStamp)>,
    ) {
        let turn = self.turn.lock();
        if !self.is_current(&turn, key, entry) {
            return;
        }
        match read {
            Ok((raw, stamp)) => {
                let is_same = turn
                    .borrow()
                    .projects
                    .get(key)
                    .is_some_and(|known| known.raw.as_deref() == Some(&*raw));
                if is_same {
                    if let Some(known) = current(&mut turn.borrow_mut(), key, entry) {
                        known.stamp = Some(stamp);
                    }
                } else if let Some(settings) = parse_project_settings(&raw) {
                    // A text that is no JSON is one somebody is still typing. The last good settings stay.
                    self.remember(
                        &turn,
                        project,
                        settings,
                        Some(raw.into()),
                        Some(stamp),
                        false,
                    );
                }
            }
            Err(error) if is_not_found(&error) => {
                self.remember(&turn, project, None, None, None, false);
            }
            // A file the disk does not give now leaves the settings read before.
            Err(_) => {}
        }
    }
}

/// The project's settings, unless others took their place.
fn current<'state>(
    state: &'state mut State,
    key: &Path,
    entry: u64,
) -> Option<&'state mut ProjectSettings> {
    state
        .projects
        .get_mut(key)
        .filter(|known| known.entry == entry)
}

#[cfg(test)]
#[path = "manager_tests.rs"]
mod tests;
