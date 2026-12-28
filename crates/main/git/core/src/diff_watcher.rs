//! `diff-watcher.ts`: says that the diff of a folder may have changed.
//!
//! A folder here is watched, and so is what git writes when a commit or a stage happens. A watch that is lost
//! is opened again, and a folder that cannot be watched is looked at every ten seconds. A folder on another
//! computer is asked for its fingerprint every two seconds.

pub mod folder_watches;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_analytics::analytics::handled_report::{ChokepointReporter, ReportLevel};
use kangentic_shared_domain::js;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::git::Git;
use crate::git_worktree_report::report;
use crate::remote_git::RemoteGitRunner;
use folder_watches::{FolderWatches, OpenWatch, TellWatch, WatchEvent, WatchScope};

/// `DEBOUNCE_MS`
const DEBOUNCE: Duration = Duration::from_millis(500);

/// `MAX_DEBOUNCE_WAIT_MS`: a stream of changes is told of at least this often.
const MAX_DEBOUNCE_WAIT: Duration = Duration::from_millis(2000);

/// How long the first change after some quiet waits. 0.74.0 lets it wait as long as every other. A save touches its
/// file two or three times within a few milliseconds, so it is not told of at once.
const FIRST_NOTICE: Duration = Duration::from_millis(100);

/// The quiet it takes. A folder that somebody works in without a pause is told of as in 0.74.0.
const QUIET: Duration = MAX_DEBOUNCE_WAIT;

/// `REARM_DELAYS_MS`: how long after a loss a watch is opened again, each time it is lost.
const REARM_DELAYS: [Duration; 3] = [
    Duration::from_millis(1000),
    Duration::from_millis(3000),
    Duration::from_millis(10_000),
];

/// `REARM_BUDGET_RESET_MS`: a watch that held this long starts over.
const REARM_BUDGET_RESET: Duration = Duration::from_millis(60_000);

/// `FALLBACK_POLL_MS`
const FALLBACK_POLL: Duration = Duration::from_millis(10_000);

/// `REMOTE_POLL_MS`
const REMOTE_POLL: Duration = Duration::from_millis(2000);

const IGNORED_SEGMENTS: [&str; 3] = [".git", "node_modules", ".kangentic"];

const GIT_META_FILES: [&str; 5] = ["index", "HEAD", "ORIG_HEAD", "MERGE_HEAD", "packed-refs"];

/// `isIgnoredWatchPath(filename)`
fn is_ignored_watch_path(platform: Platform, name: &str) -> bool {
    name.split(platform.separator())
        .any(|segment| IGNORED_SEGMENTS.contains(&segment))
}

/// `isExpectedWatchFailure(error)`: the system has no watch to give, or cannot watch such a folder.
fn is_expected_watch_failure(platform: Platform, error: &NodeError) -> bool {
    match error.code.as_deref() {
        Some("ENOSPC" | "EMFILE" | "ENFILE") => true,
        Some("EISDIR") => platform.is_windows(),
        _ => false,
    }
}

/// Ends a subscription.
pub type Teardown = Box<dyn FnOnce() + Send>;

/// Who hears that a diff may have changed. It is called on a task of the runtime's, so it must not block.
pub type OnDiffChange = Arc<dyn Fn() + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum WatchKind {
    Tree,
    GitMeta,
    GitLogs,
}

impl WatchKind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::GitMeta => "git_meta",
            Self::GitLogs => "git_logs",
        }
    }
}

/// What the driver of an entry hears.
enum Told {
    /// Something may have changed.
    Fire,
    /// From the watch with this number.
    Watch(WatchKind, u64, WatchEvent),
    /// Where git keeps the data of the folder.
    GitDirectory(String),
}

/// `DiffWatcher`. A clone is the same watcher. It has to be used inside a tokio runtime.
#[derive(Clone)]
pub struct DiffWatcher {
    inner: Arc<Inner>,
}

struct Inner {
    git: Git,
    watches: Arc<dyn FolderWatches>,
    /// `diffWatchReporter`
    lost: ChokepointReporter,
    known: Mutex<Known>,
    /// The number of the last subscription or watch.
    last_number: AtomicU64,
}

#[derive(Default)]
struct Known {
    entries: IndexMap<String, Arc<Entry>>,
    /// Entries that are out of the way and may still hold their folder.
    closing: Vec<Arc<Entry>>,
    /// `gitDirCache`
    git_directories: IndexMap<String, String>,
}

impl Known {
    /// Takes the entries of these folders out of the way. It gives them, and those of the same folders that
    /// another call is closing.
    fn release(&mut self, is_released: impl Fn(&str) -> bool) -> Vec<Arc<Entry>> {
        let entries = std::mem::take(&mut self.entries);
        let (released, kept): (IndexMap<_, _>, IndexMap<_, _>) =
            entries.into_iter().partition(|(path, _)| is_released(path));
        self.entries = kept;
        self.closing.extend(released.into_values());
        let closing = self.closing.iter().filter(|entry| is_released(&entry.path));
        closing.cloned().collect()
    }
}

/// A watched folder.
struct Entry {
    path: String,
    callbacks: Mutex<BTreeMap<u64, OnDiffChange>>,
    is_closed: AtomicBool,
    /// It is locked while a watch opens, so that whoever closes the entry finds that watch. Nobody asks for
    /// [`Known`] while it is locked.
    opened: Mutex<Opened>,
    tell: UnboundedSender<Told>,
}

#[derive(Default)]
struct Opened {
    watches: HashMap<WatchKind, Box<dyn OpenWatch>>,
    tasks: Vec<AbortHandle>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Entry {
    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }

    /// Keeps a task until the entry closes. One that is closed ends it now.
    fn keep(&self, opened: &mut Opened, task: AbortHandle) {
        if self.is_closed() {
            task.abort();
        } else {
            opened.tasks.push(task);
        }
    }

    /// `for (const callback of entry.callbacks) callback()`. One that a callback before it took away is not
    /// called, and one that it added is. When a callback closes the entry, those after it are still called.
    fn dispatch(&self) {
        if self.is_closed() {
            return;
        }
        let mut last = 0;
        loop {
            let next = lock(&self.callbacks)
                .range(last + 1..)
                .next()
                .map(|(number, callback)| (*number, Arc::clone(callback)));
            let Some((number, callback)) = next else {
                return;
            };
            last = number;
            callback();
        }
    }

    /// Closes every watch, and waits for one that is opening. The folder can be removed after that.
    fn close(&self) {
        self.is_closed.store(true, Ordering::SeqCst);
        let mut opened = lock(&self.opened);
        for task in opened.tasks.drain(..) {
            task.abort();
        }
        opened.watches.clear();
    }
}

impl DiffWatcher {
    /// A watcher of these folders.
    #[must_use]
    pub fn new(git: Git, watches: Arc<dyn FolderWatches>) -> Self {
        let lost = ChokepointReporter::new("diff_watch_lost", Arc::clone(&git.parts().reports));
        Self {
            inner: Arc::new(Inner {
                git,
                watches,
                lost,
                known: Mutex::default(),
                last_number: AtomicU64::new(0),
            }),
        }
    }

    fn known(&self) -> MutexGuard<'_, Known> {
        lock(&self.inner.known)
    }

    fn next_number(&self) -> u64 {
        self.inner.last_number.fetch_add(1, Ordering::Relaxed) + 1
    }

    fn platform(&self) -> Platform {
        self.inner.git.platform()
    }

    fn is_current(&self, entry: &Arc<Entry>) -> bool {
        let known = self.known();
        let current = known.entries.get(&entry.path);
        current.is_some_and(|current| Arc::ptr_eq(current, entry))
    }

    /// `subscribe(worktreePath, callback)`: calls back after each change until the teardown runs. It returns
    /// once the folder is watched, so it blocks as [`FolderWatches::open`] does. So does the teardown of the
    /// last subscription, which waits until the folder is free.
    #[must_use = "the folder is watched until the teardown runs"]
    pub fn subscribe(&self, worktree_path: &str, callback: OnDiffChange) -> Teardown {
        let number = self.next_number();
        self.add_callback(worktree_path, number, callback);
        let (watcher, path) = (self.clone(), worktree_path.to_owned());
        Box::new(move || watcher.remove_callback(&path, number))
    }

    fn add_callback(&self, worktree_path: &str, number: u64, callback: OnDiffChange) {
        let remote = self.inner.git.remote_git_runner_for(worktree_path);
        let mut known = self.known();
        if let Some(entry) = known.entries.get(worktree_path) {
            let entry = Arc::clone(entry);
            lock(&entry.callbacks).insert(number, callback);
            drop(known);
            // Another subscriber may still be opening the watch.
            drop(lock(&entry.opened));
            return;
        }
        let (tell, told) = unbounded_channel();
        let entry = Arc::new(Entry {
            path: worktree_path.to_owned(),
            callbacks: Mutex::new(BTreeMap::from([(number, callback)])),
            is_closed: AtomicBool::new(false),
            opened: Mutex::default(),
            tell,
        });
        // Locked before anyone can find the entry, so that the next subscriber waits for the watch.
        let mut opened = lock(&entry.opened);
        known
            .entries
            .insert(worktree_path.to_owned(), Arc::clone(&entry));
        let git_directory = known.git_directories.get(worktree_path).cloned();
        drop(known);

        let mut driver = Driver::new(self.clone(), Arc::clone(&entry));
        if let Some(remote) = remote {
            let running = tokio::spawn(driver.run(told, Vec::new()));
            entry.keep(&mut opened, running.abort_handle());
            let polling = tokio::spawn(poll_host(remote, entry.tell.clone()));
            entry.keep(&mut opened, polling.abort_handle());
            return;
        }
        let first = driver.open_first(git_directory, &mut opened);
        let running = tokio::spawn(driver.run(told, first));
        entry.keep(&mut opened, running.abort_handle());
    }

    fn remove_callback(&self, worktree_path: &str, number: u64) {
        let is_last = self.known().entries.get(worktree_path).is_none_or(|entry| {
            let mut callbacks = lock(&entry.callbacks);
            callbacks.remove(&number);
            callbacks.is_empty()
        });
        if is_last {
            self.unsubscribe(worktree_path);
        }
    }

    /// Closes what [`Known::release`] gave, and waits for what another call closes.
    fn close(&self, entries: &[Arc<Entry>]) {
        for entry in entries {
            entry.close();
        }
        let is_done =
            |closing: &Arc<Entry>| entries.iter().any(|entry| Arc::ptr_eq(entry, closing));
        self.known().closing.retain(|closing| !is_done(closing));
    }

    /// `unsubscribe(worktreePath)`: closes the watch of a folder, whoever subscribed. It blocks as a teardown
    /// does.
    pub fn unsubscribe(&self, worktree_path: &str) {
        let released = self.known().release(|path| path == worktree_path);
        self.close(&released);
    }

    /// `releaseUnder(pathPrefix)`: closes the watch of every folder at or below this path and forgets what is
    /// known of it, so that it can be removed or moved. It blocks as a teardown does.
    pub fn release_under(&self, path_prefix: &str) {
        let platform = self.platform();
        let is_under =
            |path: &str| replace_path_prefix(path, path_prefix, path_prefix, platform).is_some();
        let released = {
            let mut known = self.known();
            known.git_directories.retain(|path, _| !is_under(path));
            known.release(is_under)
        };
        self.close(&released);
    }

    /// `closeAll()`
    pub fn close_all(&self) {
        let released = self.known().release(|_| true);
        self.close(&released);
    }
}

/// `pollHost(...)`: asks another computer whether the folder changed. A question that takes longer than the
/// time between two is not asked twice.
async fn poll_host(remote: Arc<dyn RemoteGitRunner>, tell: UnboundedSender<Told>) {
    let mut last: Option<String> = None;
    let mut has_failed = false;
    let mut next = Instant::now();
    loop {
        if let Ok(current) = remote.fingerprint().await {
            if has_failed || last.as_ref().is_some_and(|last| *last != current) {
                // The driver ends with this task.
                let _ = tell.send(Told::Fire);
            }
            has_failed = false;
            last = Some(current);
        } else {
            has_failed = true;
        }
        while next <= Instant::now() {
            next += REMOTE_POLL;
        }
        tokio::time::sleep_until(next).await;
    }
}

enum Timer {
    Debounce,
    Rearm(WatchKind, NodeError),
    FallbackPoll,
}

/// Which watch is open, and since when.
struct Armed {
    number: u64,
    at: Instant,
}

/// What `subscribe` keeps in its closures: it hears of an entry's changes and losses, and owns its timers.
struct Driver {
    watcher: DiffWatcher,
    entry: Arc<Entry>,
    git_directory: String,
    timers: Vec<(Instant, Timer)>,
    pending_since: Instant,
    last_change: Option<Instant>,
    /// Whether the notice that waits is one of [`FIRST_NOTICE`].
    is_first_notice: bool,
    armed: HashMap<WatchKind, Armed>,
    rearm_attempts: HashMap<WatchKind, usize>,
    /// `failedWatches`, in the order they failed.
    failed: Vec<WatchKind>,
}

/// The number of a watch that opened, or why it did not.
type Opening = Result<u64, NodeError>;

impl Driver {
    fn new(watcher: DiffWatcher, entry: Arc<Entry>) -> Self {
        Self {
            watcher,
            entry,
            git_directory: String::new(),
            timers: Vec::new(),
            pending_since: Instant::now(),
            last_change: None,
            is_first_notice: false,
            armed: HashMap::new(),
            rearm_attempts: HashMap::new(),
            failed: Vec::new(),
        }
    }

    /// Opens the first watches: the tree, and what git writes when it is known where that is.
    fn open_first(
        &mut self,
        git_directory: Option<String>,
        opened: &mut Opened,
    ) -> Vec<(WatchKind, Opening)> {
        let mut first = vec![(WatchKind::Tree, self.opener(WatchKind::Tree)(opened))];
        if let Some(git_directory) = git_directory {
            self.git_directory = git_directory;
            first.push((WatchKind::GitMeta, self.opener(WatchKind::GitMeta)(opened)));
            let logs = self.path_of(WatchKind::GitLogs);
            if self.watcher.inner.git.parts().files.exists(&logs) {
                first.push((WatchKind::GitLogs, self.opener(WatchKind::GitLogs)(opened)));
            }
        }
        first
    }

    /// Runs until the entry closes, which ends the task. `first` is empty for a folder on a host.
    async fn run(mut self, mut told: UnboundedReceiver<Told>, first: Vec<(WatchKind, Opening)>) {
        let is_here = !first.is_empty();
        for (kind, opening) in first {
            self.settle_first_arm(kind, opening);
        }
        if is_here && self.git_directory.is_empty() {
            self.ask_for_the_git_directory();
        }
        loop {
            let next = self.timers.iter().map(|(at, _)| *at).min();
            let timer = async {
                match next {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                biased;
                message = told.recv() => match message {
                    Some(message) => self.hear(message).await,
                    None => return,
                },
                () = timer => self.run_due_timer().await,
            }
        }
    }

    async fn hear(&mut self, message: Told) {
        match message {
            Told::Fire => self.fire(),
            Told::GitDirectory(directory) => self.arm_git_metadata(directory).await,
            Told::Watch(kind, number, event) => {
                // A watch that was closed may have said something before.
                if self
                    .armed
                    .get(&kind)
                    .is_none_or(|armed| armed.number != number)
                {
                    return;
                }
                match event {
                    WatchEvent::Changed(_) => self.fire(),
                    WatchEvent::Failed(error) => self.lose(kind, error).await,
                }
            }
        }
    }

    async fn run_due_timer(&mut self) {
        let now = Instant::now();
        let due = self
            .timers
            .iter()
            .enumerate()
            .min_by_key(|(_, (at, _))| *at);
        let Some(index) = due
            .filter(|(_, (at, _))| *at <= now)
            .map(|(index, _)| index)
        else {
            return;
        };
        match self.timers.remove(index).1 {
            Timer::Debounce => self.entry.dispatch(),
            Timer::Rearm(kind, error) => self.rearm(kind, error).await,
            Timer::FallbackPoll => self.poll().await,
        }
    }

    fn after(&mut self, delay: Duration, timer: Timer) {
        self.timers.push((Instant::now() + delay, timer));
    }

    fn fire(&mut self) {
        let now = Instant::now();
        let last_change = self.last_change.replace(now);
        let waiting = self
            .timers
            .iter()
            .position(|(_, timer)| matches!(timer, Timer::Debounce));
        if let Some(waiting) = waiting {
            if self.is_first_notice {
                // It comes after this change, so it tells of both.
                return;
            }
            self.timers.remove(waiting);
            if now - self.pending_since >= MAX_DEBOUNCE_WAIT {
                self.entry.dispatch();
                return;
            }
        } else {
            self.pending_since = now;
            self.is_first_notice = last_change.is_none_or(|last| now - last >= QUIET);
        }
        let delay = if self.is_first_notice {
            FIRST_NOTICE
        } else {
            DEBOUNCE
        };
        self.after(delay, Timer::Debounce);
    }

    fn path_of(&self, kind: WatchKind) -> String {
        match kind {
            WatchKind::Tree => self.entry.path.clone(),
            WatchKind::GitMeta => self.git_directory.clone(),
            WatchKind::GitLogs => self.watcher.platform().join(&[&self.git_directory, "logs"]),
        }
    }

    /// Passes on what a watch says of the paths that count.
    fn listener(&self, kind: WatchKind, number: u64) -> TellWatch {
        let platform = self.watcher.platform();
        let tell = self.entry.tell.clone();
        Arc::new(move |event| {
            let counts = match &event {
                WatchEvent::Failed(_) => true,
                WatchEvent::Changed(name) => match kind {
                    WatchKind::Tree => !is_ignored_watch_path(platform, name),
                    WatchKind::GitMeta => GIT_META_FILES.contains(&platform.basename(name)),
                    WatchKind::GitLogs => platform.basename(name) == "HEAD",
                },
            };
            if counts {
                // Nobody listens once the entry is closed.
                let _ = tell.send(Told::Watch(kind, number, event));
            }
        })
    }

    /// Everything that opening a watch takes. It blocks, and the entry has to be open.
    fn opener(&self, kind: WatchKind) -> impl FnOnce(&mut Opened) -> Opening + Send + 'static {
        let number = self.watcher.next_number();
        let (path, tell) = (self.path_of(kind), self.listener(kind, number));
        let platform = self.watcher.platform();
        let scope = match kind {
            WatchKind::Tree => {
                WatchScope::Tree(Arc::new(move |name| is_ignored_watch_path(platform, name)))
            }
            _ => WatchScope::Folder,
        };
        let watches = Arc::clone(&self.watcher.inner.watches);
        move |opened| {
            let watch = watches.open(&path, &scope, tell)?;
            opened.watches.insert(kind, watch);
            Ok(number)
        }
    }

    /// Work on the open watches, off the threads that must not wait for it.
    async fn on_opened<T: Send + 'static>(
        &self,
        work: impl FnOnce(&mut Opened) -> T + Send + 'static,
    ) -> T {
        let entry = Arc::clone(&self.entry);
        let done = tokio::task::spawn_blocking(move || {
            let mut opened = lock(&entry.opened);
            (!entry.is_closed()).then(|| work(&mut opened))
        });
        match done.await {
            Ok(Some(done)) => done,
            // The entry closed, which ends this task, or the app is ending.
            _ => std::future::pending().await,
        }
    }

    async fn open(&mut self, kind: WatchKind) -> Opening {
        let opener = self.opener(kind);
        self.on_opened(opener).await
    }

    /// `tryArmWatch(...)`: whether the watch is open.
    async fn try_arm(&mut self, kind: WatchKind) -> bool {
        match self.open(kind).await {
            Ok(number) => {
                self.note_armed(kind, number);
                true
            }
            Err(_) => false,
        }
    }

    fn note_armed(&mut self, kind: WatchKind, number: u64) {
        let at = Instant::now();
        self.armed.insert(kind, Armed { number, at });
    }

    /// `failFirstArm(...)`, when it failed.
    fn settle_first_arm(&mut self, kind: WatchKind, opening: Opening) {
        let error = match opening {
            Ok(number) => return self.note_armed(kind, number),
            Err(error) => error,
        };
        if error.code.as_deref() == Some("ENOENT") {
            return;
        }
        self.leave_to_the_poll(kind);
        if !is_expected_watch_failure(self.watcher.platform(), &error) {
            let reporter = self.watcher.inner.git.worktree_reporter();
            report(
                reporter,
                &error,
                &[("stage", "diff_watch")],
                ReportLevel::Warning,
            );
        }
    }

    /// `watchGitMetadata(...)`, for a folder that is new. The question to git runs beside the driver.
    fn ask_for_the_git_directory(&self) {
        let path = self.entry.path.clone();
        let (watcher, entry) = (self.watcher.clone(), Arc::clone(&self.entry));
        let asking = tokio::spawn(async move {
            // A folder that is no repository has no such watch.
            let Ok(git) = watcher.inner.git.git_at(&path).await else {
                return;
            };
            let Ok(output) = git.raw(&["rev-parse", "--absolute-git-dir"]).await else {
                return;
            };
            let directory = js::trim(&output).to_owned();
            if directory.is_empty() || !watcher.is_current(&entry) {
                return;
            }
            let _ = entry.tell.send(Told::GitDirectory(directory));
        });
        self.entry
            .keep(&mut lock(&self.entry.opened), asking.abort_handle());
    }

    /// `armGitMetadataWatches(...)`
    async fn arm_git_metadata(&mut self, directory: String) {
        {
            let mut known = self.watcher.known();
            let current = known.entries.get(&self.entry.path);
            // One that was released while git answered leaves nothing behind.
            if !current.is_some_and(|current| Arc::ptr_eq(current, &self.entry)) {
                return;
            }
            known
                .git_directories
                .insert(self.entry.path.clone(), directory.clone());
        }
        self.git_directory = directory;
        let opening = self.open(WatchKind::GitMeta).await;
        self.settle_first_arm(WatchKind::GitMeta, opening);
        let logs = self.path_of(WatchKind::GitLogs);
        let has_logs = self
            .watcher
            .inner
            .git
            .on_disk(move |files| files.exists(&logs));
        if has_logs.await {
            let opening = self.open(WatchKind::GitLogs).await;
            self.settle_first_arm(WatchKind::GitLogs, opening);
        }
    }

    /// `watcher.on('error')`
    async fn lose(&mut self, kind: WatchKind, error: NodeError) {
        let armed = self.armed.remove(&kind);
        self.on_opened(move |opened| drop(opened.watches.remove(&kind)))
            .await;
        if armed.is_some_and(|armed| armed.at.elapsed() >= REARM_BUDGET_RESET) {
            self.rearm_attempts.remove(&kind);
        }
        self.schedule_rearm(kind, error);
    }

    fn report_lost(&self, kind: WatchKind, error: &NodeError, rearm: &'static str) {
        let tags = [("watch", kind.as_str()), ("rearm", rearm)];
        report(&self.watcher.inner.lost, error, &tags, ReportLevel::Error);
    }

    /// `scheduleRearm(...)`
    fn schedule_rearm(&mut self, kind: WatchKind, error: NodeError) {
        let attempts = self.rearm_attempts.entry(kind).or_default();
        let Some(delay) = REARM_DELAYS.get(*attempts) else {
            self.leave_to_the_poll(kind);
            self.report_lost(kind, &error, "polling");
            return;
        };
        *attempts += 1;
        self.after(*delay, Timer::Rearm(kind, error));
    }

    async fn rearm(&mut self, kind: WatchKind, error: NodeError) {
        if self.try_arm(kind).await {
            self.fire();
            self.report_lost(kind, &error, "held");
        } else {
            self.schedule_rearm(kind, error);
        }
    }

    /// `failedWatches.set(...)` and `startFallbackPoll(...)`
    fn leave_to_the_poll(&mut self, kind: WatchKind) {
        if self.failed.is_empty() {
            self.after(FALLBACK_POLL, Timer::FallbackPoll);
        }
        if !self.failed.contains(&kind) {
            self.failed.push(kind);
        }
    }

    async fn poll(&mut self) {
        let next = Instant::now() + FALLBACK_POLL;
        self.fire();
        for kind in self.failed.clone() {
            if self.try_arm(kind).await {
                self.failed.retain(|failed| *failed != kind);
            }
        }
        if !self.failed.is_empty() {
            self.timers.push((next, Timer::FallbackPoll));
        }
    }
}

#[cfg(test)]
#[path = "diff_watcher_tests.rs"]
mod tests;
