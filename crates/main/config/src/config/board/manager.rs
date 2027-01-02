//! Keeps a project's database and its board's files the same (`board-config-manager.ts`).
//!
//! The original does everything on one thread, and hands work to it with timers and promises. Here each such
//! piece of work is a [`Turn`]: it has the open databases and the manager's state to itself, in that order, so
//! that no other thread can hold one and wait for the other. What the rest of the app is told comes after the
//! turn, in the order it was said, because that code can come back here. The files are read before a turn and written
//! after it (`files.rs`), because every message of the app may wait for one.
//!
//! Every function that is not `async` can wait for the disk and for other threads. Call it from
//! `spawn_blocking`, never from a task.

mod apply;
mod copy;
mod files;
mod host_file;
mod later;
mod load;
mod save;

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};
use std::time::Duration;

use kangentic_db_repositories::{FailureLog, RepositoryError};
use kangentic_error_reporting::handled_error_copy::CaughtError;
use kangentic_i18n::Text;
use kangentic_shared_content::board::profile_references::DeletedColumn;
use kangentic_shared_types::{BoardServeConfig, ShortcutConfig};
use parking_lot::{Condvar, Mutex, MutexGuard};
use tokio::runtime::Handle;

pub use self::copy::{BoardCopyError, CopiedColumn};
use self::files::{Ahead, Files, PendingWrite, Writer};
use self::host_file::HostFile;
use self::later::{Urgent, WorkQueue};
use self::save::write_back_failed;
use super::automations::UniqueName;
use super::file::{BoardFileError, board_fingerprint};
use super::format::{LOCAL_FILE, TEAM_FILE};
use super::host::HostTeamFiles;
use super::priorities::{PriorityLevel, PriorityLevelLookup, board_priority_levels};
use super::prune::{PrunedReferences, REPORT_SOURCE, prune_deleted_columns, tell_not_pruned};
use crate::config::Values;
use crate::databases::Databases;
use crate::disk::Disk;
use crate::outside::{ErrorReports, Later, ReportLevel, ReportTags};

/// How long changes of the board are collected before they are written.
const WRITE_BACK_AFTER: Duration = Duration::from_millis(500);

/// How often a file that is held by another program is tried again, and after how long.
const WRITE_BACK_RETRIES: u32 = 3;
const WRITE_BACK_RETRY_AFTER: Duration = Duration::from_millis(500);

/// How long after a write a change of the team's file still counts as that write.
const WRITE_SUPPRESSION: Duration = Duration::from_secs(1);

/// How long a file has to be left alone before a change of it counts.
const WATCH_DEBOUNCE: Duration = Duration::from_millis(300);

/// Watches files (`FileWatcher` of `src/main/pty/readers/file-watcher.ts`).
pub trait FileWatching: Send + Sync {
    /// Calls `on_change` once a change of the file is `debounce` old, until the answer is dropped. The file
    /// need not be there yet. The call can come from any thread, and does not wait.
    fn watch(
        &self,
        file: &Path,
        debounce: Duration,
        on_change: Box<dyn Fn() + Send + Sync>,
    ) -> Box<dyn Send + Sync>;
}

/// The window that shows the board. It drops what it is told once it is closed.
pub trait BoardWindow: Send + Sync {
    /// The team's file changed, so the user is asked whether to take it over.
    fn config_changed(&self, project_id: &str);

    /// The user's own file changed, and the board follows it already.
    fn local_config_applied(&self, project_id: &str);

    /// What the board's banner says of the files. No line takes it away.
    fn config_warnings(&self, project_id: &str, warnings: &[String]);
}

/// What the manager needs of the rest of the app.
pub struct BoardConfigOutside {
    pub databases: Arc<Databases>,
    pub disk: Arc<dyn Disk>,
    /// Told of the automations in the database that cannot be read.
    pub log: Arc<dyn FailureLog + Send + Sync>,
    pub reports: Arc<dyn ErrorReports>,
    pub hosts: Arc<dyn HostTeamFiles>,
    pub watcher: Arc<dyn FileWatching>,
    pub priority_levels: Option<PriorityLevelLookup>,
    pub unique_name: Arc<UniqueName>,
    /// This computer and its user. The files get a mark made of both, which names neither. The user is the
    /// environment's `USERNAME`, or else its `USER`, or else `unknown`.
    pub host_name: String,
    pub user_name: String,
    /// A throwaway window, which reads the files and never writes them back.
    pub is_ephemeral: bool,
    /// Where the timers run, and the work with hosts.
    pub runtime: Handle,
}

/// How an apply went.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardApplied {
    pub warnings: Vec<String>,
    /// False when there was no file to apply, or none that can be.
    pub is_applied: bool,
}

/// The same for a text that is not in a project's folder yet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardContentApplied {
    pub applied: BoardApplied,
    pub default_base_branch: Option<String>,
}

/// Which of the two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BoardFile {
    Team,
    Local,
}

impl BoardFile {
    fn name(self) -> &'static str {
        match self {
            Self::Team => TEAM_FILE,
            Self::Local => LOCAL_FILE,
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Team => "team",
            Self::Local => "local",
        }
    }
}

/// The `prompts` of each file.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BoardPromptLists {
    pub team: Vec<Values>,
    /// None when the file has no such key.
    pub local: Option<Vec<Values>>,
}

/// The board's files. A copy is the same manager.
#[derive(Clone)]
pub struct BoardConfigManager {
    inner: Arc<Inner>,
    queue: Arc<WorkQueue>,
    urgent: Urgent,
    /// The project that was open when this work was asked, in [`BoardConfigManager::later`].
    asked: Option<Option<Open>>,
}

/// The open project's id and folder.
type Open = (String, PathBuf);

struct Inner {
    outside: BoardConfigOutside,
    fingerprint: String,
    /// One write at a time. Who needs the state too takes this one first.
    writing: Mutex<()>,
    state: Mutex<State>,
    /// Told with `state` after each write of a file.
    written: Condvar,
    /// The same as `active` of the state, for who cannot wait for a turn to end.
    open: Mutex<Option<Open>>,
}

type Notice = Box<dyn FnOnce() + Send>;

/// Hears of an apply, with the project's id.
type AppliedListener = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Default)]
struct State {
    active: Option<Active>,
    /// It stays after a detach.
    window: Option<Arc<dyn BoardWindow>>,
    /// The number of the last timer or attached project. Each has its own.
    last_number: u64,
    /// While true, a change of the team's file is taken for the app's own.
    is_writing_back: bool,
    /// The write-back that waits. One with another number does nothing.
    write_back: Option<u64>,
    /// The last text of each file that was seen or written.
    team_hash: Option<String>,
    local_hash: Option<String>,
    /// The active project's files, once read. `Some(None)` is a file that is not there or cannot be read.
    team: Option<Option<Arc<Values>>>,
    local: Option<Option<Arc<Values>>>,
    /// The last text of each file, and what was read from it, by the project's folder.
    parsed: HashMap<PathBuf, ParsedFiles>,
    warnings: HashMap<String, Vec<String>>,
    /// What was applied for the first board, until the project is opened.
    applied_early: Option<AppliedEarly>,
    /// The local file as it was last applied, by the project's id.
    applied_local: HashMap<String, Option<Values>>,
    on_applied: Vec<AppliedListener>,
    host_files: HashMap<PathBuf, HostFile>,
    files: Files,
    notices: VecDeque<Notice>,
    is_telling: bool,
}

/// The files that were applied before their project was opened.
struct AppliedEarly {
    project_id: String,
    team_hash: Option<String>,
    local_hash: Option<String>,
    warnings: Vec<String>,
}

/// What one project's files held when they were last read. A text that is still the same is not read again.
#[derive(Default)]
struct ParsedFiles {
    team: Option<ParsedFile>,
    local: Option<ParsedFile>,
    /// The two files, and the one over the other.
    merged: Option<[Arc<Values>; 3]>,
}

struct ParsedFile {
    raw: String,
    /// As the file has it.
    config: Arc<Values>,
    /// With the columns' fields as this version names them.
    migrated: Option<Arc<Values>>,
}

/// How often a turn reads its files again because of a write that ended meanwhile. After that it reads them itself.
const READS_AGAIN: usize = 5;

type Watches = Vec<Box<dyn Send + Sync>>;

/// The project whose board is open.
struct Active {
    number: u64,
    id: String,
    project: PathBuf,
    is_team_local: bool,
    /// Whether its files were applied, so that the state has the hashes of what was read.
    is_applied: bool,
    /// Kept only to be dropped. None until they are there.
    watches: Option<Watches>,
}

/// The files of a project that was just opened.
struct ToWatch {
    /// That of its [`Active`].
    number: u64,
    project: PathBuf,
    files: Vec<BoardFile>,
}

/// One piece of work, which nothing else gets between.
struct Turn<'inner> {
    inner: &'inner Arc<Inner>,
    state: MutexGuard<'inner, State>,
    /// Which project is meant by the open one, when that is not the one of the state.
    asked: Option<Option<Open>>,
    /// What was read before the turn.
    ahead: Option<Ahead>,
    /// What is written after it.
    writes: Vec<PendingWrite>,
    writer: Writer,
}

impl Inner {
    /// Work that hardly ever needs a file.
    fn turn<T>(self: &Arc<Self>, work: impl FnOnce(&mut Turn<'_>) -> T) -> T {
        self.turn_with(None, None, work).0
    }

    /// Work that reads the files again, and may write them. The error is of a write that `work` took for done.
    fn change<T>(
        self: &Arc<Self>,
        project: Option<&Path>,
        work: impl FnOnce(&mut Turn<'_>) -> T,
    ) -> (T, Option<BoardFileError>) {
        self.turn_with(None, self.read_ahead(project, false), work)
    }

    fn turn_with<T>(
        self: &Arc<Self>,
        asked: Option<Option<Open>>,
        mut ahead: Option<Ahead>,
        work: impl FnOnce(&mut Turn<'_>) -> T,
    ) -> (T, Option<BoardFileError>) {
        let mut reads_left = READS_AGAIN;
        let (answer, writes) = {
            let (_databases, state) = loop {
                let databases = self.outside.databases.hold();
                let state = self.state.lock();
                let stale = ahead.take_if(|ahead| reads_left > 0 && ahead.is_stale(&state));
                let Some(stale) = stale else {
                    break (databases, state);
                };
                // A write ended meanwhile. The files are read again with nothing held.
                drop((state, databases));
                reads_left -= 1;
                ahead = self.read_ahead(Some(&stale.project), stale.is_look);
                if let Some(ahead) = &mut ahead {
                    ahead.is_kept = stale.is_kept;
                }
            };
            let mut turn = Turn {
                inner: self,
                state,
                asked,
                ahead,
                writes: Vec::new(),
                writer: Writer::Setting,
            };
            let answer = work(&mut turn);
            turn.keep_known_files();
            (answer, turn.writes)
        };
        let failed = self.write_out(writes);
        self.tell();
        (answer, failed)
    }

    /// Passes on what was said, one at a time. A thread that finds another at it leaves its own to that one.
    fn tell(&self) {
        struct Telling<'inner>(&'inner Inner);
        impl Drop for Telling<'_> {
            fn drop(&mut self) {
                self.0.state.lock().is_telling = false;
            }
        }
        loop {
            let notice = {
                let mut state = self.state.lock();
                if state.is_telling {
                    return;
                }
                let Some(notice) = state.notices.pop_front() else {
                    return;
                };
                state.is_telling = true;
                notice
            };
            let telling = Telling(self);
            notice();
            drop(telling);
        }
    }
}

impl Inner {
    /// Begins to watch, and keeps it for as long as the project is open. It opens the folder, so nobody waits for it.
    fn watch(self: &Arc<Self>, to_watch: ToWatch) {
        let ToWatch {
            number,
            project,
            files,
        } = to_watch;
        let Ok(folder) = self.outside.databases.paths().check_project(&project) else {
            return;
        };
        if !self.turn(|turn| turn.is_current(number)) {
            return;
        }
        let watch = |file: BoardFile| {
            let inner = Arc::downgrade(self);
            let on_change = move || {
                let Some(inner) = inner.upgrade() else { return };
                let runtime = inner.outside.runtime.clone();
                // The watcher's thread must not wait for a turn, because who has one can wait for the watcher.
                runtime.spawn_blocking(move || {
                    // Whoever read the file before this would show, and write back, what was in it before.
                    inner.state.lock().files.outdate();
                    inner.change(None, |turn| turn.file_changed(number, file))
                });
            };
            let watcher = &self.outside.watcher;
            watcher.watch(
                &folder.join(file.name()),
                WATCH_DEBOUNCE,
                Box::new(on_change),
            )
        };
        let mut watches = Some(Watches::from_iter(files.iter().copied().map(watch)));
        let was_read = self.turn(|turn| {
            let active = turn.state.active.as_mut();
            let active = active.filter(|active| active.number == number)?;
            active.watches = watches.take();
            let is_applied = active.is_applied;
            // What was read ahead until now can be older than the watch, so nobody goes by it any more.
            turn.state.files.outdate();
            Some(is_applied || turn.state.team.is_some() || turn.state.local.is_some())
        });
        // Those of a project that was left meanwhile end here, with nothing held.
        drop(watches);
        if was_read == Some(true) {
            self.look_again(number, &project, &files);
        }
    }

    /// The original watches before it reads. Here a file can change after it was read and before the watch is there, and
    /// nobody would hear of that.
    fn look_again(self: &Arc<Self>, number: u64, project: &Path, files: &[BoardFile]) {
        let mut ahead = self.read_ahead(Some(project), false);
        if let Some(ahead) = &mut ahead {
            ahead.is_kept = true;
        }
        self.turn_with(None, ahead, |turn| {
            let active = turn.state.active.as_ref();
            let Some(active) = active.filter(|active| active.number == number) else {
                return;
            };
            if !active.is_applied {
                turn.forget_files();
                return;
            }
            for file in files {
                turn.file_changed(number, *file);
            }
        });
    }
}

/// [`Inner::turn`] for a task. None when the manager is gone.
async fn turn_later<T: Send + 'static>(
    inner: &Weak<Inner>,
    work: impl FnOnce(&mut Turn<'_>) -> T + Send + 'static,
) -> Option<T> {
    let inner = inner.upgrade()?;
    tokio::task::spawn_blocking(move || inner.turn(work))
        .await
        .ok()
}

/// The app is on its way out, or the work broke. A change after that would write over what was not read.
fn not_caught_up() -> RepositoryError {
    RepositoryError::Failed("The board file could not be read, so nothing was changed.".to_owned())
}

/// The projects cannot be read. Taken for one on this computer, a project on a host would be changed without a look at its file.
fn host_not_known(error: CaughtError) -> RepositoryError {
    RepositoryError::Failed(error.message)
}

impl Turn<'_> {
    fn next_number(&mut self) -> u64 {
        self.state.last_number += 1;
        self.state.last_number
    }

    /// `setTimeout`
    fn after(&self, delay: Duration, work: impl FnOnce(&mut Turn<'_>) + Send + 'static) {
        let inner = Arc::downgrade(self.inner);
        self.inner.outside.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            turn_later(&inner, work).await;
        });
    }

    /// [`Turn::after`] for work that writes the files of a project, or of the open one.
    fn after_reading(
        &self,
        delay: Duration,
        project: Option<PathBuf>,
        work: impl FnOnce(&mut Turn<'_>) + Send + 'static,
    ) {
        let inner = Arc::downgrade(self.inner);
        self.inner.outside.runtime.spawn(async move {
            tokio::time::sleep(delay).await;
            let Some(inner) = inner.upgrade() else { return };
            // It says itself what went wrong.
            let write = move || {
                let mut ahead = inner.read_ahead(project.as_deref(), false);
                if let Some(ahead) = &mut ahead {
                    ahead.is_kept = true;
                }
                drop(inner.turn_with(None, ahead, work));
            };
            // It fails only when the write panicked, which is reported on its own.
            let _ = tokio::task::spawn_blocking(write).await;
        });
    }

    fn say(&mut self, notice: impl FnOnce() + Send + 'static) {
        self.state.notices.push_back(Box::new(notice));
    }

    fn report(&mut self, error: CaughtError, stage: &'static str) {
        let reports = Arc::clone(&self.inner.outside.reports);
        self.say(move || {
            let tags = ReportTags::from([("stage", stage.to_owned())]);
            reports.report(REPORT_SOURCE, &error, tags, ReportLevel::Error);
        });
    }

    fn tell_window(
        &mut self,
        project_id: &str,
        tell: impl FnOnce(&dyn BoardWindow, &str) + Send + 'static,
    ) {
        if let Some(window) = self.state.window.clone() {
            let project_id = project_id.to_owned();
            self.say(move || tell(&*window, &project_id));
        }
    }

    fn active(&self) -> Option<Open> {
        if let Some(asked) = &self.asked {
            return asked.clone();
        }
        let active = self.state.active.as_ref()?;
        Some((active.id.clone(), active.project.clone()))
    }

    fn active_project(&self) -> Option<PathBuf> {
        self.active().map(|(_, project)| project)
    }

    fn is_active_path(&self, project: &Path) -> bool {
        self.state
            .active
            .as_ref()
            .is_some_and(|active| active.project == project)
    }

    /// Whether the project is open now, also for work that was asked while another one was.
    fn is_open(&self, project_id: &str) -> bool {
        let active = self.state.active.as_ref();
        active.is_some_and(|active| active.id == project_id)
    }

    fn is_active(&self, project_id: &str, project: &Path) -> bool {
        self.is_active_path(project)
            && self
                .state
                .active
                .as_ref()
                .is_some_and(|active| active.id == project_id)
    }

    fn is_current(&self, number: u64) -> bool {
        self.state
            .active
            .as_ref()
            .is_some_and(|active| active.number == number)
    }

    fn forget_files(&mut self) {
        self.state.team = None;
        self.state.local = None;
    }

    fn priority_levels(&self, project_id: &str) -> Vec<PriorityLevel> {
        board_priority_levels(self.inner.outside.priority_levels.as_ref(), project_id)
    }

    /// Answers what is to be watched from now on.
    fn attach(
        &mut self,
        project_id: &str,
        project: &Path,
        window: Arc<dyn BoardWindow>,
    ) -> ToWatch {
        self.detach();
        // Its warnings are of a moment before another project was open.
        self.state
            .applied_early
            .take_if(|early| early.project_id != project_id);
        self.state.window = Some(window);
        let number = self.next_number();
        self.state.active = Some(Active {
            number,
            id: project_id.to_owned(),
            project: project.to_path_buf(),
            is_team_local: false,
            is_applied: false,
            watches: None,
        });
        *self.inner.open.lock() = Some((project_id.to_owned(), project.to_path_buf()));
        let mut files = vec![BoardFile::Local];
        let is_team_local = match self.find_host_file(project) {
            Ok(Some(file)) => {
                file.is_applied = false;
                self.poll_host_file(project, number);
                false
            }
            Ok(None) => {
                files.push(BoardFile::Team);
                true
            }
            // The original throws here, and has then settled nothing. A project taken for one of this computer would stay
            // one for as long as it is open.
            Err(error) => {
                tracing::error!(
                    "[BOARD_CONFIG] The projects cannot be read: {}",
                    error.message
                );
                false
            }
        };
        if let Some(active) = &mut self.state.active {
            active.is_team_local = is_team_local;
        }
        ToWatch {
            number,
            project: project.to_path_buf(),
            files,
        }
    }

    /// The timers that end a write's suppression, and those that try a write again, go on as in the original.
    fn detach(&mut self) {
        self.state.write_back = None;
        if let Some(active) = self.state.active.take() {
            // A watch waits for its thread when it ends.
            self.inner
                .outside
                .runtime
                .spawn_blocking(move || drop(active.watches));
        }
        *self.inner.open.lock() = None;
        self.state.is_writing_back = false;
        self.state.team_hash = None;
        self.state.local_hash = None;
        self.forget_files();
    }

    /// Ends the suppression a while from now. One that a second write began meanwhile ends with the first, as in
    /// the original.
    fn release_suppression_soon(&self) {
        self.after(WRITE_SUPPRESSION, |turn| turn.state.is_writing_back = false);
    }

    fn send_changed(&mut self, project_id: &str) {
        self.tell_window(project_id, |window, id| window.config_changed(id));
    }

    fn send_local_applied(&mut self, project_id: &str) {
        self.tell_window(project_id, |window, id| window.local_config_applied(id));
    }

    fn send_warnings(&mut self, project_id: &str, warnings: Vec<String>) {
        let lines = warnings.clone();
        self.state.warnings.insert(project_id.to_owned(), warnings);
        self.tell_window(project_id, move |window, id| {
            window.config_warnings(id, &lines)
        });
    }
}

impl BoardConfigManager {
    #[must_use]
    pub fn new(outside: BoardConfigOutside) -> Self {
        Self {
            queue: Arc::default(),
            urgent: Urgent::default(),
            asked: None,
            inner: Arc::new(Inner {
                fingerprint: board_fingerprint(&outside.host_name, &outside.user_name),
                outside,
                writing: Mutex::default(),
                state: Mutex::default(),
                written: Condvar::new(),
                open: Mutex::default(),
            }),
        }
    }

    /// Work that looks at the files of a project, or of the open one.
    fn look<T>(&self, project: Option<&Path>, work: impl FnOnce(&mut Turn<'_>) -> T) -> T {
        self.turn(project, true, work).0
    }

    /// Work that reads the files again, and may write them. The error is of a write that `work` took for done.
    fn change<T>(
        &self,
        project: Option<&Path>,
        work: impl FnOnce(&mut Turn<'_>) -> T,
    ) -> (T, Option<BoardFileError>) {
        self.turn(project, false, work)
    }

    fn turn<T>(
        &self,
        project: Option<&Path>,
        is_look: bool,
        work: impl FnOnce(&mut Turn<'_>) -> T,
    ) -> (T, Option<BoardFileError>) {
        let ahead = match (project, &self.asked) {
            (None, Some(None)) => None,
            (None, Some(Some((_, asked)))) => self.inner.read_ahead(Some(asked), is_look),
            _ => self.inner.read_ahead(project, is_look),
        };
        self.inner.turn_with(self.asked.clone(), ahead, work)
    }

    /// [`Self::change`] of a setting. The outer error is of the file as it stands, the inner one of its write.
    fn set(
        &self,
        project: Option<&Path>,
        work: impl FnOnce(&mut Turn<'_>) -> Result<(), BoardFileError>,
    ) -> Result<Result<(), BoardFileError>, BoardFileError> {
        let (answer, failed) = self.change(project, work);
        answer.map(|()| failed.map_or(Ok(()), Err))
    }

    /// Adds one that hears of every apply, with the id of the project it was for. Its columns and their limits may
    /// have changed, so a queued agent may start.
    pub fn on_applied(&self, listener: Arc<dyn Fn(&str) + Send + Sync>) {
        self.inner.turn(|turn| turn.state.on_applied.push(listener));
    }

    /// Makes a project the open one, and watches its files. The watch begins without a wait for it.
    pub fn attach(&self, project_id: &str, project: &Path, window: Arc<dyn BoardWindow>) {
        let to_watch = self
            .inner
            .turn(|turn| turn.attach(project_id, project, window));
        let inner = Arc::clone(&self.inner);
        self.inner
            .outside
            .runtime
            .spawn_blocking(move || inner.watch(to_watch));
    }

    /// Leaves the open project. A write-back that waits is dropped.
    pub fn detach(&self) {
        self.inner.turn(|turn| turn.detach());
    }

    /// Applies a project's files to its database. The warnings are in the user's language.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_config(
        &self,
        project_id: &str,
        project: &Path,
    ) -> Result<BoardApplied, RepositoryError> {
        self.change(Some(project), |turn| {
            turn.apply_config(project_id, project, Text::show)
        })
        .0
    }

    /// The same for an agent, with the warnings in English.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_config_for_agent(
        &self,
        project_id: &str,
        project: &Path,
    ) -> Result<BoardApplied, RepositoryError> {
        self.change(Some(project), |turn| {
            turn.apply_config(project_id, project, Text::english)
        })
        .0
    }

    /// Applies the text of a team's file, for a project that was just made. Warnings are in English.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_config_from_content(
        &self,
        project_id: &str,
        content: Option<&str>,
    ) -> Result<BoardContentApplied, RepositoryError> {
        self.inner
            .turn(|turn| turn.apply_config_from_content(project_id, content))
    }

    /// Applies the open project's files, and answers the warnings.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_config_on_open(&self) -> Result<Vec<String>, RepositoryError> {
        self.change(None, |turn| turn.apply_config_on_open()).0
    }

    /// [`Self::apply_config_on_open`] when there is a team's file, and then [`Self::export_from_database`], with nothing in
    /// between. It does neither when another project was opened since this was asked: the files of this one wait until it
    /// is opened again, and an export without the apply would write the old board over them.
    ///
    /// # Errors
    /// When the database fails.
    pub fn reconcile(&self) -> Result<Vec<String>, RepositoryError> {
        let reconcile = |turn: &mut Turn<'_>| {
            let open = turn.active();
            let Some((_, project)) = open.filter(|(id, project)| turn.is_active(id, project))
            else {
                return Ok(Vec::new());
            };
            let warnings = if turn.exists(&project) {
                turn.apply_config_on_open()?
            } else {
                Vec::new()
            };
            turn.export();
            Ok(warnings)
        };
        self.change(None, reconcile).0
    }

    /// The same before the project is opened. [`Self::apply_config_on_open`] then answers these warnings, and applies the
    /// files again only when they have changed: a column that was written by hand gets another id each time.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_config_early(&self) -> Result<(), RepositoryError> {
        self.change(None, |turn| turn.apply_config_early()).0
    }

    /// Takes over a change of the files that the user said yes to.
    ///
    /// # Errors
    /// When the database fails.
    pub fn apply_file_change(
        &self,
        project_id: &str,
        project: &Path,
    ) -> Result<Vec<String>, RepositoryError> {
        self.change(Some(project), |turn| {
            turn.apply_file_change(project_id, project)
        })
        .0
    }

    /// Remember a project's warnings, and show them.
    pub fn send_open_warnings(&self, project_id: &str, warnings: Vec<String>) {
        self.inner
            .turn(|turn| turn.send_warnings(project_id, warnings));
    }

    /// The warnings shown last, for a window that opened since.
    #[must_use]
    pub fn last_warnings(&self, project_id: &str) -> Vec<String> {
        self.inner
            .turn(|turn| turn.state.warnings.get(project_id).cloned())
            .unwrap_or_default()
    }

    /// Whether the open project has a team's file.
    #[must_use]
    pub fn exists(&self) -> bool {
        // The disk is asked each time, as in the original, but before the turn.
        self.change(None, |turn| {
            let project = turn.active_project();
            project.is_some_and(|project| turn.exists(&project))
        })
        .0
    }

    #[must_use]
    pub fn exists_for_path(&self, project: &Path) -> bool {
        self.change(Some(project), |turn| turn.exists(project)).0
    }

    /// Applies the files of a project that is not open, before an agent or a save of the page changes its board. The write
    /// after that change puts the database in the file, and the database has not seen what a pull brought since the project
    /// was open last. The open project hears of a pull by itself.
    ///
    /// A file that cannot be read or applied is no error: the write leaves it alone too.
    ///
    /// # Errors
    /// When the database fails, or nobody can say whether the project is on a host.
    pub async fn catch_up_with_files(
        &self,
        project_id: &str,
        project: &Path,
    ) -> Result<(), RepositoryError> {
        if self.inner.outside.is_ephemeral {
            return Ok(());
        }
        let (id, folder) = (project_id.to_owned(), project.to_path_buf());
        let begun = self.later(move |manager| {
            // Nothing here has read the file of a project on a host yet.
            let read = manager.inner.turn(|turn| -> Result<_, RepositoryError> {
                if turn.is_open(&id) {
                    return Ok(None);
                }
                turn.find_host_file(&folder)
                    .map_err(|error| host_not_known(*error))?;
                Ok(turn.read_host_file(&folder))
            })?;
            match read {
                Some(read) => Ok(Some(read)),
                None => manager.apply_unless_open(&id, &folder).map(|()| None),
            }
        });
        let Some(read) = begun.await.unwrap_or_else(|| Err(not_caught_up()))? else {
            return Ok(());
        };
        host_file::until_read(read).await;
        let (id, folder) = (project_id.to_owned(), project.to_path_buf());
        let applied = self.later(move |manager| manager.apply_unless_open(&id, &folder));
        applied.await.unwrap_or_else(|| Err(not_caught_up()))
    }

    /// The project can have been opened while its host answered, and that applied the file. A host's text from before an edit
    /// that never reached it would undo the edit, which the next write sends.
    fn apply_unless_open(&self, project_id: &str, project: &Path) -> Result<(), RepositoryError> {
        let apply = |turn: &mut Turn<'_>| {
            if turn.is_open(project_id) {
                return Ok(());
            }
            let host_file = turn
                .find_host_file(project)
                .map_err(|error| host_not_known(*error))?;
            if host_file.is_some_and(|file| file.has_unsaved_edit) {
                return Ok(());
            }
            turn.apply_config(project_id, project, Text::show).map(drop)
        };
        self.change(Some(project), apply).0
    }

    /// What to wait for before the open project's files are applied. None when they are on this computer.
    #[must_use]
    pub fn ready_for_reconcile(&self) -> Option<Later<()>> {
        let read = self.inner.turn(|turn| {
            let project = turn.active_project()?;
            turn.read_host_file(&project)
        })?;
        Some(Box::pin(host_file::until_read(read)))
    }

    /// Why the team's file cannot be applied now, when it is on a host.
    #[must_use]
    pub fn team_reconcile_blocked_reason(&self) -> Option<Text> {
        self.inner.turn(|turn| {
            let project = turn.active_project()?;
            Some(turn.host_file(&project)?.problem()?.reason())
        })
    }

    /// Takes the text that was read from the host while the project was being made. None is no file.
    pub fn remember_host_team_file(&self, project: &Path, content: Option<String>) {
        self.inner
            .turn(|turn| turn.remember_host_file(project, content));
    }

    /// The open project's team file. Its keys are as the file has them.
    #[must_use]
    pub fn load_team_config(&self) -> Option<Values> {
        self.of_active(|turn, project| turn.load_team(project).map(Arc::unwrap_or_clone))
    }

    /// The open project's local file.
    #[must_use]
    pub fn load_local_overrides(&self) -> Option<Values> {
        self.of_active(|turn, project| turn.load_local(project).map(Arc::unwrap_or_clone))
    }

    /// The open project's team file with the local one over it.
    #[must_use]
    pub fn effective_config(&self) -> Option<Values> {
        self.of_active(|turn, project| turn.effective(project).map(Arc::unwrap_or_clone))
    }

    fn of_active<T>(&self, read: impl FnOnce(&mut Turn<'_>, &Path) -> Option<T>) -> Option<T> {
        self.look(None, |turn| {
            let project = turn.active_project()?;
            read(turn, &project)
        })
    }

    #[must_use]
    pub fn default_base_branch(&self) -> Option<String> {
        self.of_active(|turn, project| turn.default_base_branch(project))
    }

    #[must_use]
    pub fn default_base_branch_for_path(&self, project: &Path) -> Option<String> {
        self.look(Some(project), |turn| turn.default_base_branch(project))
    }

    /// Saves the open project's base branch in the team's file. A write that fails is only logged, as in the
    /// original.
    ///
    /// # Errors
    /// When the file as it stands cannot be read.
    pub fn set_default_base_branch(&self, branch: &str) -> Result<(), BoardFileError> {
        let set = self.set(None, |turn| turn.set_default_base_branch(branch))?;
        if let Err(error) = set {
            tracing::warn!("[BOARD_CONFIG] setDefaultBaseBranch failed: {error}");
        }
        Ok(())
    }

    /// What stops a project's processes, or None.
    #[must_use]
    pub fn stop_script_for_path(&self, project: &Path) -> Option<String> {
        self.look(Some(project), |turn| turn.stop_script(project))
    }

    /// Saves the Stop script in the file that has it already, and else in the team's.
    ///
    /// # Errors
    /// When a file cannot be read or written.
    pub fn set_stop_script(
        &self,
        project: &Path,
        script: Option<&str>,
    ) -> Result<(), BoardFileError> {
        self.set(Some(project), |turn| turn.set_stop_script(project, script))?
            .inspect_err(|error| tracing::warn!("[BOARD_CONFIG] setStopScript failed: {error}"))
    }

    /// How a task's work is served, for its Design agent.
    #[must_use]
    pub fn serve_for_path(&self, project: &Path) -> Option<BoardServeConfig> {
        self.look(Some(project), |turn| turn.serve(project))
    }

    /// The profiles of a project, or of the open one.
    #[must_use]
    pub fn board_profiles(&self, project: Option<&Path>) -> Vec<Values> {
        self.look(project, |turn| turn.board_profiles(project))
    }

    /// Replaces the profiles of a project, or of the open one. One without an id gets one.
    ///
    /// # Errors
    /// When the team's file cannot be read or written.
    pub fn set_board_profiles(
        &self,
        profiles: Vec<Values>,
        project: Option<&Path>,
    ) -> Result<(), BoardFileError> {
        self.set(project, |turn| turn.set_board_profiles(profiles, project))?
            .inspect_err(|error| tracing::warn!("[BOARD_CONFIG] setBoardProfiles failed: {error}"))
    }

    /// Takes deleted columns out of the profiles, in one write. Do it before the write-back, which carries the
    /// profiles over from the file as it stands.
    pub fn prune_deleted_columns(
        &self,
        columns: &[DeletedColumn],
        project: Option<&Path>,
    ) -> PrunedReferences {
        self.try_prune_deleted_columns(columns, project)
            .unwrap_or_default()
    }

    /// [`Self::prune_deleted_columns`] for a caller that tells the user.
    ///
    /// # Errors
    /// When the profiles could not be written. That is logged, and reported when it is a defect.
    pub fn try_prune_deleted_columns(
        &self,
        columns: &[DeletedColumn],
        project: Option<&Path>,
    ) -> Result<PrunedReferences, BoardFileError> {
        let reports = &self.inner.outside.reports;
        let (pruned, failed) = self.change(project, |turn| {
            let profiles = turn.board_profiles(project);
            prune_deleted_columns(profiles, columns, &**reports, |pruned| {
                turn.set_board_profiles(pruned, project)
            })
        });
        match failed {
            Some(error) => {
                tracing::warn!("[BOARD_CONFIG] setBoardProfiles failed: {error}");
                tell_not_pruned(&error, &**reports);
                Err(error)
            }
            None => pruned,
        }
    }

    /// The open project's shortcuts, each with the file it is from as its `source`.
    #[must_use]
    pub fn shortcuts(&self) -> Vec<Values> {
        self.of_active(|turn, project| Some(turn.shortcuts(project)))
            .unwrap_or_default()
    }

    #[must_use]
    pub fn shortcuts_for_path(&self, project: &Path) -> Vec<Values> {
        self.look(Some(project), |turn| turn.shortcuts(project))
    }

    /// Replaces the shortcuts of one of the open project's files. A write that fails is only logged, as in the
    /// original.
    ///
    /// # Errors
    /// When the file as it stands cannot be read.
    pub fn set_shortcuts(
        &self,
        shortcuts: &[ShortcutConfig],
        file: BoardFile,
    ) -> Result<(), BoardFileError> {
        let set = self.set(None, |turn| turn.set_shortcuts(shortcuts, file))?;
        if let Err(error) = set {
            tracing::warn!(
                "[BOARD_CONFIG] setShortcuts({}) failed: {error}",
                file.word()
            );
        }
        Ok(())
    }

    #[must_use]
    pub fn prompt_entries_for_path(&self, project: &Path) -> BoardPromptLists {
        self.look(Some(project), |turn| turn.prompt_entries(project))
    }

    /// Replaces the prompts of one file. Each is saved with its keys in the order they are given.
    ///
    /// # Errors
    /// When the file cannot be read or written.
    pub fn set_prompts(
        &self,
        prompts: Vec<Values>,
        file: BoardFile,
        project: &Path,
    ) -> Result<(), BoardFileError> {
        self.set(Some(project), |turn| {
            turn.set_prompts(prompts, file, project)
        })?
    }

    /// Writes the open project's board to its files, once no change came for a moment.
    pub fn write_back(&self) {
        self.inner.turn(|turn| turn.write_back_soon());
    }

    /// Writes a project's board to its files now. The answer is why it was not saved, in English.
    pub fn write_back_for_project(&self, project_id: &str, project: &Path) -> Option<String> {
        let (reason, failed) = self.change(Some(project), |turn| {
            if turn.inner.outside.is_ephemeral {
                return None;
            }
            turn.write_back(project_id, project, 0)
        });
        reason.or_else(|| failed.map(|_| write_back_failed()))
    }

    /// Writes the open project's board to its files now.
    pub fn export_from_database(&self) {
        self.change(None, |turn| turn.export());
    }

    /// Takes deleted columns out of the local file, in one write.
    pub fn remove_local_columns(&self, project_id: &str, project: &Path, column_ids: Vec<String>) {
        self.change(Some(project), |turn| {
            turn.remove_local_columns(project_id, project, column_ids, 0);
        });
    }
}

#[cfg(test)]
mod tests;
