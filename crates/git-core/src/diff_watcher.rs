//! `diff-watcher.ts`: says that the diff of a folder may have changed.
//!
//! A folder here is watched, and so is what git writes when a commit or a stage happens. A watch that is lost
//! is opened again, and a folder that cannot be watched is looked at every ten seconds. A folder on another
//! computer is asked for its fingerprint every two seconds.

pub mod folder_watches;

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_common::Platform;
use kangentic_agent_common::process::NodeError;
use kangentic_agent_common::shared::paths::replace_path_prefix;
use kangentic_analytics_push::analytics::handled_report::{ChokepointReporter, ReportLevel};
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
    /// `gitDirCache`
    git_directories: IndexMap<String, String>,
}

/// A watched folder.
struct Entry {
    path: String,
    callbacks: Mutex<BTreeMap<u64, OnDiffChange>>,
    /// It is locked while a watch opens, so that whoever closes the entry finds that watch.
    opened: Mutex<Opened>,
    tell: UnboundedSender<Told>,
}

#[derive(Default)]
struct Opened {
    is_closed: bool,
    watches: HashMap<WatchKind, Box<dyn OpenWatch>>,
    tasks: Vec<AbortHandle>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Entry {
    /// Keeps a task until the entry closes. One that is closed ends it now.
    fn keep(opened: &mut Opened, task: AbortHandle) {
        if opened.is_closed {
            task.abort();
        } else {
            opened.tasks.push(task);
        }
    }

    /// `for (const callback of entry.callbacks) callback()`. One that a callback before it took away is not
    /// called, and one that it added is.
    fn dispatch(&self) {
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
        lock(&self.callbacks).clear();
        let mut opened = lock(&self.opened);
        opened.is_closed = true;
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
        let (entry, told) = {
            let mut known = self.known();
            if let Some(entry) = known.entries.get(worktree_path) {
                lock(&entry.callbacks).insert(number, callback);
                (Arc::clone(entry), None)
            } else {
                let (tell, told) = unbounded_channel();
                let entry = Arc::new(Entry {
                    path: worktree_path.to_owned(),
                    callbacks: Mutex::new(BTreeMap::from([(number, callback)])),
                    opened: Mutex::default(),
                    tell,
                });
                known.entries.insert(worktree_path.to_owned(), Arc::clone(&entry));
                (entry, Some(told))
            }
        };
        match told {
            Some(told) => self.start(&entry, told),
            // Another subscriber may still be opening the watch.
            None => drop(lock(&entry.opened)),
        }
        let (watcher, path) = (self.clone(), worktree_path.to_owned());
        Box::new(move || watcher.remove_callback(&path, number))
    }

    fn start(&self, entry: &Arc<Entry>, told: UnboundedReceiver<Told>) {
        let remote = self.inner.git.remote_git_runner_for(&entry.path);
        let mut opened = lock(&entry.opened);
        let mut driver = Driver::new(self.clone(), Arc::clone(entry));
        if let Some(remote) = remote {
            Entry::keep(&mut opened, tokio::spawn(driver.run(told, None)).abort_handle());
            let polling = poll_host(remote, entry.tell.clone());
            Entry::keep(&mut opened, tokio::spawn(polling).abort_handle());
            return;
        }
        if opened.is_closed {
            return;
        }
        let first = driver.open_now(WatchKind::Tree, &mut opened);
        Entry::keep(
            &mut opened,
            tokio::spawn(driver.run(told, Some(first))).abort_handle(),
        );
    }

    fn remove_callback(&self, worktree_path: &str, number: u64) {
        let entry = {
            let mut known = self.known();
            let Some(entry) = known.entries.get(worktree_path) else {
                return;
            };
            let mut callbacks = lock(&entry.callbacks);
            callbacks.remove(&number);
            if !callbacks.is_empty() {
                return;
            }
            drop(callbacks);
            known.entries.shift_remove(worktree_path)
        };
        if let Some(entry) = entry {
            entry.close();
        }
    }

    /// `unsubscribe(worktreePath)`: closes the watch of a folder, whoever subscribed. It blocks as a teardown
    /// does.
    pub fn unsubscribe(&self, worktree_path: &str) {
        let entry = self.known().entries.shift_remove(worktree_path);
        if let Some(entry) = entry {
            entry.close();
        }
    }

    /// `releaseUnder(pathPrefix)`: closes the watch of every folder at or below this path and forgets what is
    /// known of it, so that it can be removed or moved. It blocks as a teardown does.
    pub fn release_under(&self, path_prefix: &str) {
        let platform = self.platform();
        let is_under = |path: &str| replace_path_prefix(path, path_prefix, path_prefix, platform).is_some();
        let released: Vec<Arc<Entry>> = {
            let mut known = self.known();
            known.git_directories.retain(|path, _| !is_under(path));
            let paths: Vec<String> = known
                .entries
                .keys()
                .filter(|path| is_under(path))
                .cloned()
                .collect();
            paths
                .iter()
                .filter_map(|path| known.entries.shift_remove(path))
                .collect()
        };
        for entry in released {
            entry.close();
        }
    }

    /// `closeAll()`
    pub fn close_all(&self) {
        let entries = std::mem::take(&mut self.known().entries);
        for entry in entries.values() {
            entry.close();
        }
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
            armed: HashMap::new(),
            rearm_attempts: HashMap::new(),
            failed: Vec::new(),
        }
    }

    /// Runs until the entry closes, which ends the task.
    async fn run(mut self, mut told: UnboundedReceiver<Told>, first: Option<Opening>) {
        if let Some(first) = first {
            self.settle_first_arm(WatchKind::Tree, first);
            self.watch_git_metadata().await;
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
                if self.armed.get(&kind).is_none_or(|armed| armed.number != number) {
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
        let due = self.timers.iter().enumerate().min_by_key(|(_, (at, _))| *at);
        let Some(index) = due.filter(|(_, (at, _))| *at <= now).map(|(index, _)| index) else {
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
        let waiting = self
            .timers
            .iter()
            .position(|(_, timer)| matches!(timer, Timer::Debounce));
        if let Some(waiting) = waiting {
            self.timers.remove(waiting);
            if now - self.pending_since >= MAX_DEBOUNCE_WAIT {
                self.entry.dispatch();
                return;
            }
        } else {
            self.pending_since = now;
        }
        self.after(DEBOUNCE, Timer::Debounce);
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
            WatchKind::Tree => WatchScope::Tree(Arc::new(move |name| is_ignored_watch_path(platform, name))),
            _ => WatchScope::Folder,
        };
        let watches = Arc::clone(&self.watcher.inner.watches);
        move |opened| {
            let watch = watches.open(&path, &scope, tell)?;
            opened.watches.insert(kind, watch);
            Ok(number)
        }
    }

    fn open_now(&mut self, kind: WatchKind, opened: &mut Opened) -> Opening {
        self.opener(kind)(opened)
    }

    /// Work on the open watches, off the threads that must not wait for it.
    async fn on_opened<T: Send + 'static>(&self, work: impl FnOnce(&mut Opened) -> T + Send + 'static) -> T {
        let entry = Arc::clone(&self.entry);
        let done = tokio::task::spawn_blocking(move || {
            let mut opened = lock(&entry.opened);
            (!opened.is_closed).then(|| work(&mut opened))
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
            report(reporter, &error, &[("stage", "diff_watch")], ReportLevel::Warning);
        }
    }

    /// `watchGitMetadata(...)`. The question to git runs beside the driver.
    async fn watch_git_metadata(&mut self) {
        let path = self.entry.path.clone();
        let cached = self.watcher.known().git_directories.get(&path).cloned();
        if let Some(cached) = cached {
            self.arm_git_metadata(cached).await;
            return;
        }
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
        Entry::keep(&mut lock(&self.entry.opened), asking.abort_handle());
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
        let has_logs = self.watcher.inner.git.on_disk(move |files| files.exists(&logs));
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
