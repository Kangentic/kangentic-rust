//! The cases of `tests/unit/diff-watcher.test.ts`, `diff-watcher-gitdir-cache-race.test.ts` and
//! `diff-watcher-remote.test.ts`, over watches that a test plays.

use super::*;
use crate::error::PlainError;
use crate::process::remote_git::RemoteGitResult;
use crate::test_support::{
    FakeGit, FakeRemote, Repository, ScriptedFiles, fake_git, fake_git_over, printed, real_git,
};
use folder_watches::SystemFolderWatches;
use std::sync::atomic::AtomicBool;

const PROJECT: &str = "/mock/project";
const GIT_DIRECTORY: &str = "/mock/project/.git";
const LOGS: &str = "/mock/project/.git/logs";
const KINDS: [(&str, &str, &str); 3] = [
    ("tree", PROJECT, "src/file.ts"),
    ("git_meta", GIT_DIRECTORY, "index"),
    ("git_logs", LOGS, "HEAD"),
];

/// A watch a test plays.
struct FakeWatch {
    path: String,
    scope: WatchScope,
    tell: TellWatch,
    is_closed: AtomicBool,
}

impl FakeWatch {
    fn changes(&self, name: &str) {
        (self.tell)(WatchEvent::Changed(name.to_owned()));
    }

    fn fails(&self) {
        (self.tell)(WatchEvent::Failed(watch_error("UNKNOWN")));
    }

    fn is_closed(&self) -> bool {
        self.is_closed.load(Ordering::SeqCst)
    }
}

struct Handle {
    watch: Arc<FakeWatch>,
    door: Door,
}

/// Who holds it keeps every watch from opening and closing.
type Door = Arc<Mutex<()>>;

impl OpenWatch for Handle {}

impl Drop for Handle {
    fn drop(&mut self) {
        drop(lock(&self.door));
        let was_closed = self.watch.is_closed.swap(true, Ordering::SeqCst);
        assert!(!was_closed);
    }
}

fn watch_error(code: &str) -> NodeError {
    NodeError {
        message: format!("{code}: unknown error, watch"),
        code: Some(code.to_owned()),
    }
}

#[derive(Default)]
struct FakeWatches {
    opened: Mutex<Vec<Arc<FakeWatch>>>,
    /// The paths that cannot be watched, and the code each fails with.
    failing: Mutex<HashMap<String, &'static str>>,
    attempts: Mutex<Vec<String>>,
    door: Door,
}

impl FolderWatches for FakeWatches {
    fn open(
        &self,
        path: &str,
        scope: &WatchScope,
        tell: TellWatch,
    ) -> Result<Box<dyn OpenWatch>, NodeError> {
        lock(&self.attempts).push(path.to_owned());
        drop(lock(&self.door));
        if let Some(code) = lock(&self.failing).get(path) {
            return Err(watch_error(code));
        }
        let watch = Arc::new(FakeWatch {
            path: path.to_owned(),
            scope: scope.clone(),
            tell,
            is_closed: AtomicBool::new(false),
        });
        lock(&self.opened).push(Arc::clone(&watch));
        Ok(Box::new(Handle {
            watch,
            door: Arc::clone(&self.door),
        }))
    }
}

struct Setup {
    fake: FakeGit,
    watches: Arc<FakeWatches>,
    watcher: DiffWatcher,
}

/// How often a callback was called.
#[derive(Clone, Default)]
struct Calls(Arc<AtomicU64>);

impl Calls {
    fn count(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }

    fn callback(&self) -> OnDiffChange {
        let calls = self.clone();
        Arc::new(move || {
            calls.0.fetch_add(1, Ordering::SeqCst);
        })
    }
}

impl Setup {
    fn over(fake: FakeGit) -> Self {
        let watches = Arc::new(FakeWatches::default());
        let watcher = DiffWatcher::new(fake.git.clone(), Arc::clone(&watches) as _);
        Self {
            fake,
            watches,
            watcher,
        }
    }

    fn on(platform: Platform) -> Self {
        let start = Arc::new(|| Err(PlainError::new("the test has no worker")));
        let files = Arc::new(ScriptedFiles::holding(0, b""));
        Self::over(fake_git_over(platform, files, start))
    }

    /// No folder here is a repository, unless [`Setup::has_git_directory`] is said first.
    fn new() -> Self {
        Self::on(Platform::Linux)
    }

    fn has_git_directory(&self, directory: &str) {
        self.fake.answer(printed(&format!("{directory}\n")));
    }

    fn with_git() -> Self {
        let setup = Self::new();
        setup.has_git_directory(GIT_DIRECTORY);
        setup
    }

    async fn subscribe(&self, path: &str) -> (Calls, Teardown) {
        let calls = Calls::default();
        let teardown = self.watcher.subscribe(path, calls.callback());
        settle().await;
        (calls, teardown)
    }

    fn opened(&self, path: &str) -> usize {
        let opened = lock(&self.watches.opened);
        opened.iter().filter(|watch| watch.path == path).count()
    }

    fn attempts(&self, path: &str) -> usize {
        let attempts = lock(&self.watches.attempts);
        attempts.iter().filter(|attempt| *attempt == path).count()
    }

    /// The last watch of this path.
    fn watch(&self, path: &str) -> Arc<FakeWatch> {
        let opened = lock(&self.watches.opened);
        let last = opened.iter().rev().find(|watch| watch.path == path);
        Arc::clone(last.unwrap())
    }

    async fn changes(&self, path: &str, name: &str) {
        self.watch(path).changes(name);
        settle().await;
    }

    async fn fails(&self, path: &str) {
        self.watch(path).fails();
        settle().await;
    }

    fn cannot_watch(&self, path: &str, code: &'static str) {
        lock(&self.watches.failing).insert(path.to_owned(), code);
    }

    fn can_watch(&self, path: &str) {
        lock(&self.watches.failing).remove(path);
    }

    fn reports(&self) -> Vec<String> {
        self.fake.reports.all()
    }
}

fn lost_report(kind: &str, rearm: &str) -> String {
    format!(
        "watch={kind} rearm={rearm} source=diff_watch_lost error_name=Error errno=UNKNOWN syscall=watch error"
    )
}

/// Runs a test with a held clock and one thread for work that blocks, so [`settle`] can wait for it.
fn play(test: impl Future<Output = ()>) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .start_paused(true)
        .max_blocking_threads(1)
        .build();
    runtime.unwrap().block_on(test);
}

/// Lets everything run that does not wait for the clock.
async fn settle() {
    for _ in 0..10 {
        for _ in 0..5 {
            tokio::task::yield_now().await;
        }
        tokio::task::spawn_blocking(|| {}).await.unwrap();
    }
}

async fn pass(time: Duration) {
    tokio::time::sleep(time).await;
    settle().await;
}

const MILLISECOND: Duration = Duration::from_millis(1);
const TICK: Duration = Duration::from_millis(400);

#[test]
fn leaves_out_folders_that_are_not_the_users() {
    play(async {
        let setup = Setup::new();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        let watch = setup.watch(PROJECT);
        let WatchScope::Tree(ignore) = &watch.scope else {
            panic!("it watches one folder");
        };
        for ignored in [
            "node_modules/react/index.js",
            ".git/objects/ab/cdef",
            ".kangentic/worktrees/12/src/a.ts",
            "packages/app/node_modules/x.js",
        ] {
            assert!(ignore(ignored), "{ignored}");
            assert!(is_ignored_watch_path(
                Platform::Windows,
                &ignored.replace('/', "\\")
            ));
            watch.changes(ignored);
        }
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), 0);
        assert!(!ignore("src/main/index.ts"));
        assert!(!is_ignored_watch_path(
            Platform::Windows,
            "src\\main\\index.ts"
        ));
    });
}

#[test]
fn shares_a_watch_and_closes_it_with_the_last_subscriber() {
    play(async {
        let setup = Setup::new();
        let (first, leave_first) = setup.subscribe(PROJECT).await;
        let (second, leave_second) = setup.subscribe(PROJECT).await;
        assert_eq!(setup.opened(PROJECT), 1);
        setup.changes(PROJECT, "src/file.ts").await;
        assert_eq!((first.count(), second.count()), (0, 0));
        pass(DEBOUNCE).await;
        assert_eq!((first.count(), second.count()), (1, 1));

        leave_first();
        assert!(!setup.watch(PROJECT).is_closed());
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!((first.count(), second.count()), (1, 2));

        // One that waits to be told is not told any more.
        setup.changes(PROJECT, "src/file.ts").await;
        leave_second();
        assert!(setup.watch(PROJECT).is_closed());
        pass(DEBOUNCE).await;
        assert_eq!(second.count(), 2);
        setup.watcher.unsubscribe("/nonexistent");
    });
}

/// A callback may end subscriptions, its own too.
#[test]
fn lets_a_callback_leave() {
    play(async {
        let setup = Setup::new();
        let later = Calls::default();
        let teardowns: Arc<Mutex<Vec<Teardown>>> = Arc::default();
        let leave_all = {
            let teardowns = Arc::clone(&teardowns);
            move || {
                for teardown in std::mem::take(&mut *lock(&teardowns)) {
                    teardown();
                }
            }
        };
        let first = setup.watcher.subscribe(PROJECT, Arc::new(leave_all));
        let second = setup.watcher.subscribe(PROJECT, later.callback());
        lock(&teardowns).extend([first, second]);
        settle().await;
        setup.changes(PROJECT, "a.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!(later.count(), 0);
        assert!(setup.watch(PROJECT).is_closed());
    });
}

/// `unsubscribe` takes no callback away, so the ones after it still hear of this change.
#[test]
fn tells_everyone_of_a_change_when_one_of_them_closes_the_watch() {
    play(async {
        let setup = Setup::new();
        let later = Calls::default();
        let watcher = setup.watcher.clone();
        let _first = setup
            .watcher
            .subscribe(PROJECT, Arc::new(move || watcher.unsubscribe(PROJECT)));
        let _second = setup.watcher.subscribe(PROJECT, later.callback());
        settle().await;
        for _ in 0..2 {
            setup.watch(PROJECT).changes("a.ts");
            pass(DEBOUNCE).await;
            assert_eq!(later.count(), 1);
        }
        assert!(setup.watch(PROJECT).is_closed());
    });
}

/// Whoever removes the folder next has to find it free, whoever closes the watch.
#[test]
fn waits_for_a_watch_that_another_thread_closes() {
    play(async {
        let setup = Setup::new();
        let (_calls, teardown) = setup.subscribe(PROJECT).await;
        let door = lock(&setup.watches.door);
        std::thread::scope(|scope| {
            scope.spawn(teardown);
            while setup.watcher.known().closing.is_empty() {
                std::thread::yield_now();
            }
            let releases = [
                scope.spawn(|| setup.watcher.release_under("/mock")),
                scope.spawn(|| setup.watcher.unsubscribe(PROJECT)),
            ];
            std::thread::sleep(MILLISECOND * 50);
            assert!(releases.iter().all(|release| !release.is_finished()));
            drop(door);
        });
        assert!(setup.watch(PROJECT).is_closed());
        assert!(setup.watcher.known().closing.is_empty());
    });
}

#[test]
fn waits_for_a_watch_that_another_subscriber_opens() {
    play(async {
        let setup = Setup::new();
        let runtime = tokio::runtime::Handle::current();
        let subscribe = || {
            let _inside = runtime.enter();
            drop(
                setup
                    .watcher
                    .subscribe(PROJECT, Calls::default().callback()),
            );
        };
        let door = lock(&setup.watches.door);
        std::thread::scope(|scope| {
            scope.spawn(subscribe);
            while setup.attempts(PROJECT) == 0 {
                std::thread::yield_now();
            }
            let second = scope.spawn(subscribe);
            std::thread::sleep(MILLISECOND * 50);
            assert!(!second.is_finished());
            drop(door);
        });
        assert_eq!(setup.opened(PROJECT), 1);
    });
}

/// Right after another change, which is when the waits are those of the original.
#[test]
fn tells_of_a_burst_once_and_of_a_stream_now_and_then() {
    play(async {
        let setup = Setup::new();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        calls.0.store(0, Ordering::SeqCst);
        for name in ["src/a.ts", "src/b.ts", "src/c.ts"] {
            setup.changes(PROJECT, name).await;
            pass(MILLISECOND * 200).await;
        }
        pass(MILLISECOND * 299).await;
        assert_eq!(calls.count(), 0);
        pass(MILLISECOND).await;
        assert_eq!(calls.count(), 1);

        // Changes that never pause are told of after two seconds, and then the wait starts over.
        for tick in 0..6 {
            assert_eq!(calls.count(), 1, "{tick}");
            setup.changes(PROJECT, "src/file.ts").await;
            pass(TICK).await;
        }
        assert_eq!(calls.count(), 2);
        setup.changes(PROJECT, "src/file.ts").await;
        assert_eq!(calls.count(), 2);
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), 3);
    });
}

/// It takes 100 ms, so that the Changes panel shows a save at once. The original waits 500 ms here.
#[test]
fn tells_of_the_first_change_after_some_quiet_soon() {
    play(async {
        let setup = Setup::new();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        for times in 1..=2 {
            // A save touches its file more than once.
            setup.changes(PROJECT, "src/file.ts").await;
            pass(MILLISECOND * 60).await;
            setup.changes(PROJECT, "src/file.ts").await;
            pass(MILLISECOND * 39).await;
            assert_eq!(calls.count(), times - 1);
            pass(MILLISECOND).await;
            assert_eq!(calls.count(), times);
            pass(QUIET).await;
            assert_eq!(calls.count(), times, "one save is told of once");
        }
    });
}

/// Each notice starts git, so work without a pause may not cost more of them. Right after another change the waits are
/// those of the original, so that counts what it would tell.
#[test]
fn tells_of_a_minute_of_work_at_most_once_more_than_the_original() {
    let count = |pause: u32, is_after_another: bool| {
        let counted = Calls::default();
        let result = counted.clone();
        play(async move {
            let setup = Setup::new();
            let (calls, _teardown) = setup.subscribe(PROJECT).await;
            if is_after_another {
                setup.changes(PROJECT, "src/file.ts").await;
                pass(DEBOUNCE).await;
            }
            let before = calls.count();
            for _ in 0..60_000 / pause {
                setup.changes(PROJECT, "src/file.ts").await;
                pass(MILLISECOND * pause).await;
            }
            pass(DEBOUNCE).await;
            result.0.store(calls.count() - before, Ordering::SeqCst);
        });
        counted.count()
    };
    for pause in [100, 400, 600, 1000] {
        let (now, original) = (count(pause, false), count(pause, true));
        assert!(original > 20, "{pause} ms: {original}");
        assert!(
            (original..=original + 1).contains(&now),
            "{pause} ms: {now} and {original}"
        );
    }
}

#[test]
fn releases_what_lies_under_a_path() {
    play(async {
        let setup = Setup::new();
        let inside = ["/projects/app", "/projects/app/.kangentic/worktrees/feat-x"];
        let outside = ["/projects/app2", "/projects/app-fork", "/other/project"];
        for path in inside.iter().chain(&outside) {
            let _ = setup.subscribe(path).await;
        }
        setup.watcher.release_under("/projects/app");
        assert!(inside.iter().all(|path| setup.watch(path).is_closed()));
        assert!(outside.iter().all(|path| !setup.watch(path).is_closed()));
        setup.watcher.close_all();
        assert!(outside.iter().all(|path| setup.watch(path).is_closed()));
    });
}

#[test]
fn hears_of_a_commit_and_a_stage() {
    play(async {
        let setup = Setup::with_git();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        assert_eq!(setup.fake.lines(), ["git rev-parse --absolute-git-dir"]);
        for (path, name, times) in [
            (GIT_DIRECTORY, "objects", 0),
            (LOGS, "refs", 0),
            (GIT_DIRECTORY, "index", 1),
            (LOGS, "HEAD", 2),
            (GIT_DIRECTORY, "HEAD", 3),
            (GIT_DIRECTORY, "ORIG_HEAD", 4),
            (GIT_DIRECTORY, "MERGE_HEAD", 5),
            (GIT_DIRECTORY, "packed-refs", 6),
        ] {
            assert!(matches!(setup.watch(path).scope, WatchScope::Folder));
            setup.changes(path, name).await;
            pass(DEBOUNCE).await;
            assert_eq!(calls.count(), times, "{path} {name}");
        }
        setup.watcher.unsubscribe(PROJECT);
        for (_, path, _) in KINDS {
            assert!(setup.watch(path).is_closed());
        }
    });
}

#[test]
fn watches_no_log_that_is_not_there_and_a_folder_without_git() {
    play(async {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().to_str().unwrap();
        let setup = Setup::over(fake_git());
        setup.has_git_directory(path);
        let _ = setup.subscribe(path).await;
        // The folder is its own git folder here, so it is watched in both ways.
        assert_eq!(lock(&setup.watches.attempts).as_slice(), [path, path]);

        // Git that says nothing knows of no folder either.
        let setup = Setup::new();
        setup.has_git_directory("");
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        assert!(setup.watcher.known().git_directories.is_empty());
        assert_eq!(lock(&setup.watches.attempts).as_slice(), [PROJECT]);
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), 1);
    });
}

#[test]
fn asks_for_the_git_folder_once_until_the_path_is_released() {
    play(async {
        let setup = Setup::with_git();
        let (_calls, teardown) = setup.subscribe(PROJECT).await;
        teardown();
        let _teardown = setup
            .watcher
            .subscribe(PROJECT, Calls::default().callback());
        // The folder of git is known, so it is watched before anything else can happen.
        assert_eq!((setup.opened(GIT_DIRECTORY), setup.opened(LOGS)), (2, 2));
        settle().await;
        assert_eq!(setup.fake.lines().len(), 1);
        assert_eq!((setup.opened(GIT_DIRECTORY), setup.opened(LOGS)), (2, 2));
        setup.watcher.release_under(PROJECT);
        setup.has_git_directory(GIT_DIRECTORY);
        let _ = setup.subscribe(PROJECT).await;
        assert_eq!(setup.fake.lines().len(), 2);
    });
}

/// Git's answer comes after the path was released.
#[test]
fn keeps_no_git_folder_of_a_released_path() {
    play(async {
        let setup = Setup::new();
        let _ = setup.subscribe(PROJECT).await;
        let entry = Arc::clone(&setup.watcher.known().entries[PROJECT]);
        setup.watcher.release_under(PROJECT);
        let mut driver = Driver::new(setup.watcher.clone(), entry);
        driver.arm_git_metadata(GIT_DIRECTORY.to_owned()).await;
        assert!(setup.watcher.known().git_directories.is_empty());
        assert_eq!(setup.attempts(GIT_DIRECTORY), 0);
    });
}

#[test]
fn opens_a_lost_watch_again() {
    for (kind, path, name) in KINDS {
        play(async {
            let setup = Setup::with_git();
            let (calls, teardown) = setup.subscribe(PROJECT).await;
            let lost = setup.watch(path);
            setup.fails(path).await;
            assert!(lost.is_closed());
            assert_eq!(setup.opened(path), 1);
            pass(REARM_DELAYS[0]).await;
            assert_eq!(setup.opened(path), 2);
            assert_eq!(setup.reports(), [lost_report(kind, "held")]);
            // What changed meanwhile was not heard, so it tells of that.
            pass(DEBOUNCE).await;
            assert_eq!(calls.count(), 1);
            setup.changes(path, name).await;
            pass(DEBOUNCE).await;
            assert_eq!(calls.count(), 2);
            teardown();
            assert!(setup.watch(path).is_closed());
        });
    }
}

#[test]
fn opens_nothing_for_a_path_that_was_released() {
    play(async {
        let setup = Setup::with_git();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        setup.fails(PROJECT).await;
        setup.watcher.release_under(PROJECT);
        pass(REARM_DELAYS.iter().sum::<Duration>() + FALLBACK_POLL * 3).await;
        assert_eq!((setup.opened(PROJECT), calls.count()), (1, 0));
        assert!(setup.reports().is_empty());
    });
}

#[test]
fn looks_now_and_then_while_no_watch_opens() {
    play(async {
        let setup = Setup::new();
        let (calls, teardown) = setup.subscribe(PROJECT).await;
        setup.cannot_watch(PROJECT, "EMFILE");
        setup.fails(PROJECT).await;
        for delay in REARM_DELAYS {
            pass(delay).await;
        }
        assert_eq!(setup.reports(), [lost_report("tree", "polling")]);
        assert_eq!(calls.count(), 0);
        pass(FALLBACK_POLL + DEBOUNCE).await;
        assert_eq!(calls.count(), 1);
        setup.can_watch(PROJECT);
        pass(FALLBACK_POLL + DEBOUNCE).await;
        assert_eq!((calls.count(), setup.opened(PROJECT)), (2, 2));
        // It is watched again, so it looks no more.
        pass(FALLBACK_POLL * 3).await;
        assert_eq!(calls.count(), 2);
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), 3);

        setup.cannot_watch(PROJECT, "EMFILE");
        setup.fails(PROJECT).await;
        teardown();
        setup.can_watch(PROJECT);
        pass(FALLBACK_POLL * 3).await;
        assert_eq!((calls.count(), setup.opened(PROJECT)), (3, 2));
    });
}

/// Loses the watch until its three tries are spent and it is looked at instead, and then opens it again.
async fn spend_the_budget(setup: &Setup) {
    let _ = setup.subscribe(PROJECT).await;
    for delay in REARM_DELAYS {
        setup.fails(PROJECT).await;
        pass(delay).await;
    }
    assert_eq!(setup.opened(PROJECT), 4);
    setup.fails(PROJECT).await;
    pass(FALLBACK_POLL - MILLISECOND).await;
    assert_eq!(setup.opened(PROJECT), 4);
    let reports = [lost_report("tree", "held"), lost_report("tree", "polling")];
    assert_eq!(setup.reports(), reports);
    pass(MILLISECOND).await;
    assert_eq!(setup.opened(PROJECT), 5);
}

#[test]
fn gives_a_watch_that_held_new_tries() {
    play(async {
        let setup = Setup::new();
        spend_the_budget(&setup).await;
        pass(REARM_BUDGET_RESET).await;
        setup.fails(PROJECT).await;
        pass(REARM_DELAYS[0] - MILLISECOND).await;
        assert_eq!(setup.opened(PROJECT), 5);
        pass(MILLISECOND).await;
        assert_eq!(setup.opened(PROJECT), 6);
    });
    play(async {
        let setup = Setup::new();
        spend_the_budget(&setup).await;
        pass(REARM_BUDGET_RESET - MILLISECOND).await;
        setup.fails(PROJECT).await;
        pass(FALLBACK_POLL - MILLISECOND).await;
        assert_eq!(setup.opened(PROJECT), 5);
        pass(MILLISECOND).await;
        assert_eq!(setup.opened(PROJECT), 6);
    });
}

#[test]
fn counts_the_tries_of_each_watch_alone() {
    play(async {
        let setup = Setup::with_git();
        let _ = setup.subscribe(PROJECT).await;
        for delay in &REARM_DELAYS[..2] {
            setup.fails(PROJECT).await;
            pass(*delay).await;
        }
        assert_eq!(setup.opened(PROJECT), 3);
        for (path, delay, before) in [
            (GIT_DIRECTORY, REARM_DELAYS[0], 1),
            (PROJECT, REARM_DELAYS[2], 3),
        ] {
            setup.fails(path).await;
            pass(delay - MILLISECOND).await;
            assert_eq!(setup.opened(path), before);
            pass(MILLISECOND).await;
            assert_eq!(setup.opened(path), before + 1);
        }
    });
}

/// The old handle still talks after its path was subscribed anew.
#[test]
fn ignores_a_watch_of_an_earlier_subscription() {
    play(async {
        let setup = Setup::with_git();
        let (old_calls, _teardown) = setup.subscribe(PROJECT).await;
        let old = setup.watch(PROJECT);
        setup.watcher.unsubscribe(PROJECT);
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        old.fails();
        old.changes("src/file.ts");
        pass(REARM_DELAYS.iter().sum::<Duration>() + FALLBACK_POLL * 3).await;
        assert_eq!(setup.opened(PROJECT), 2);
        assert!(!setup.watch(PROJECT).is_closed());
        assert!(setup.reports().is_empty());
        assert_eq!((old_calls.count(), calls.count()), (0, 0));
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), 1);
    });
}

/// With one of two watches down it goes on looking, and it stops when both are open.
#[test]
fn looks_until_every_watch_is_open() {
    play(async {
        let setup = Setup::on(Platform::Windows);
        for path in [PROJECT, GIT_DIRECTORY] {
            setup.cannot_watch(path, "EISDIR");
        }
        setup.has_git_directory(GIT_DIRECTORY);
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        assert_eq!(calls.count(), 0);
        pass(FALLBACK_POLL + DEBOUNCE).await;
        assert_eq!(calls.count(), 1);
        setup.can_watch(PROJECT);
        pass(FALLBACK_POLL).await;
        assert_eq!(calls.count(), 2);
        assert_eq!((setup.opened(PROJECT), setup.opened(GIT_DIRECTORY)), (1, 0));
        pass(FALLBACK_POLL).await;
        assert_eq!(calls.count(), 3);
        setup.can_watch(GIT_DIRECTORY);
        pass(FALLBACK_POLL).await;
        assert_eq!(calls.count(), 4);
        assert_eq!((setup.opened(PROJECT), setup.opened(GIT_DIRECTORY)), (1, 1));
        pass(FALLBACK_POLL * 4).await;
        assert_eq!(calls.count(), 4);
        // Windows cannot watch every folder, which is nothing to report.
        assert!(setup.reports().is_empty());
    });
}

#[test]
fn says_why_a_first_watch_did_not_open_only_when_that_is_news() {
    let reported = |code: &str| {
        format!(
            "stage=diff_watch source=git_worktree error_name=Error errno={code} syscall=watch warning"
        )
    };
    for (platform, code, reports, looks) in [
        (Platform::Windows, "EISDIR", vec![], 1),
        (Platform::Linux, "EISDIR", vec![reported("EISDIR")], 1),
        (Platform::Linux, "EACCES", vec![reported("EACCES")], 1),
        (Platform::Linux, "ENOSPC", vec![], 1),
        (Platform::MacOs, "ENFILE", vec![], 1),
        // A folder that is not there is left alone.
        (Platform::Linux, "ENOENT", vec![], 0),
    ] {
        let logs = platform.join(&[GIT_DIRECTORY, "logs"]);
        for path in [PROJECT, GIT_DIRECTORY, &logs] {
            play(async {
                let setup = Setup::on(platform);
                setup.has_git_directory(GIT_DIRECTORY);
                setup.cannot_watch(path, code);
                let (calls, _teardown) = setup.subscribe(PROJECT).await;
                assert_eq!(setup.reports(), reports, "{code}");
                assert_eq!(setup.attempts(path), 1);
                pass(FALLBACK_POLL + DEBOUNCE).await;
                assert_eq!(calls.count(), looks, "{code}");
                assert_eq!(setup.attempts(path) as u64, 1 + looks);
            });
        }
    }
}

const REMOTE: &str = "/shell/.kangentic/worktrees/7";

/// A host that says these fingerprints, each once and the last for good. `None` is no answer.
struct FakeHost {
    says: Mutex<Vec<Option<&'static str>>>,
    asked: AtomicU64,
    /// How long an answer takes.
    takes: Duration,
}

impl FakeHost {
    fn new(git: &Git, says: &[Option<&'static str>], takes: Duration) -> Arc<Self> {
        let host = Arc::new(Self {
            says: Mutex::new(says.to_vec()),
            asked: AtomicU64::new(0),
            takes,
        });
        let runner = Arc::clone(&host);
        git.set_remote_git_resolver(Some(Arc::new(move |directory| {
            (directory == REMOTE).then(|| Arc::clone(&runner) as Arc<dyn RemoteGitRunner>)
        })));
        host
    }

    fn asked(&self) -> u64 {
        self.asked.load(Ordering::SeqCst)
    }
}

impl RemoteGitRunner for FakeHost {
    fn fingerprint(&self) -> crate::process::remote_git::RemoteAnswer<'_, String> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        let mut says = lock(&self.says);
        let answer = if says.len() > 1 {
            says.remove(0)
        } else {
            says[0]
        };
        Box::pin(async move {
            tokio::time::sleep(self.takes).await;
            answer
                .map(str::to_owned)
                .ok_or_else(|| PlainError::new("The link to the host is down.").into())
        })
    }

    fn run<'a>(
        &'a self,
        _: &'a [String],
        _: Option<Duration>,
    ) -> crate::process::remote_git::RemoteAnswer<'a, RemoteGitResult> {
        unreachable!("a watcher only asks for the fingerprint")
    }

    fn read_object<'a>(
        &'a self,
        _: &'a str,
        _: &'a crate::history::git_object_reader::GitObjectReadOptions,
    ) -> crate::process::remote_git::RemoteAnswer<
        'a,
        crate::history::git_object_reader::GitObjectRead,
    > {
        unreachable!("a watcher only asks for the fingerprint")
    }

    fn read_working_file<'a>(
        &'a self,
        _: &'a str,
        _: u64,
    ) -> crate::process::remote_git::RemoteAnswer<'a, crate::process::remote_git::RemoteWorkingFile>
    {
        unreachable!("a watcher only asks for the fingerprint")
    }

    fn count_untracked<'a>(
        &'a self,
        _: &'a [String],
    ) -> crate::process::remote_git::RemoteAnswer<
        'a,
        Vec<crate::process::remote_git::RemoteLineCount>,
    > {
        unreachable!("a watcher only asks for the fingerprint")
    }
}

#[test]
fn asks_a_host_for_its_fingerprint() {
    // How often it was called after each poll.
    for (says, expected) in [
        (vec![Some("a")], [0, 0, 0]),
        (vec![Some("a"), Some("b")], [1, 1, 1]),
        // An answer after none is news, whether or not it is another one.
        (vec![None, Some("a")], [1, 1, 1]),
        (vec![Some("a"), None, Some("a")], [0, 1, 1]),
        (vec![None], [0, 0, 0]),
    ] {
        play(async {
            let setup = Setup::new();
            let host = FakeHost::new(&setup.fake.git, &says, Duration::ZERO);
            let (calls, _teardown) = setup.subscribe(REMOTE).await;
            assert_eq!((host.asked(), calls.count()), (1, 0));
            for times in expected {
                pass(REMOTE_POLL).await;
                pass(DEBOUNCE).await;
                assert_eq!(calls.count(), times, "{says:?}");
            }
            assert!(lock(&setup.watches.attempts).is_empty());
        });
    }
}

#[test]
fn shares_one_question_and_stops_with_the_last_subscriber() {
    play(async {
        let setup = Setup::new();
        let host = FakeHost::new(
            &setup.fake.git,
            &[Some("a"), Some("b"), Some("c")],
            Duration::ZERO,
        );
        let (first, leave_first) = setup.subscribe(REMOTE).await;
        let (second, leave_second) = setup.subscribe(REMOTE).await;
        pass(REMOTE_POLL + DEBOUNCE).await;
        assert_eq!((first.count(), second.count(), host.asked()), (1, 1, 2));
        leave_first();
        pass(REMOTE_POLL).await;
        assert_eq!((first.count(), second.count()), (1, 2));
        leave_second();
        let asked = host.asked();
        pass(REMOTE_POLL * 5).await;
        assert_eq!(host.asked(), asked);
    });
}

#[test]
fn asks_a_slow_host_one_question_at_a_time() {
    play(async {
        let setup = Setup::new();
        let host = FakeHost::new(&setup.fake.git, &[Some("a"), Some("b")], REMOTE_POLL * 5);
        let (calls, teardown) = setup.subscribe(REMOTE).await;
        pass(REMOTE_POLL * 5).await;
        assert_eq!(host.asked(), 1);
        pass(REMOTE_POLL).await;
        assert_eq!(host.asked(), 2);
        // An answer that comes after the last subscriber left tells nobody.
        teardown();
        pass(REMOTE_POLL * 6).await;
        assert_eq!(calls.count(), 0);
    });
}

// runs-here: it starts only git, in a repository of its own.
#[tokio::test]
async fn hears_of_changes_in_a_real_repository_and_frees_it() {
    let repository = Repository::new();
    repository.commit_file("initial");
    let watcher = DiffWatcher::new(real_git(), Arc::new(SystemFolderWatches));
    let (changed, mut changes) = unbounded_channel();
    let on_change: OnDiffChange = Arc::new(move || {
        let _ = changed.send(());
    });
    let path = repository.path();
    let teardown = watcher.subscribe(&path, on_change);
    let soon = Duration::from_secs(20);
    repository.write("src/new.ts", b"one\n");
    tokio::time::timeout(soon, changes.recv()).await.unwrap();

    // The watch of git's folder opens a moment later, and hears of a stage.
    let all_open = async {
        while lock(&watcher.known().entries[&path].opened).watches.len() < 3 {
            tokio::time::sleep(MILLISECOND * 10).await;
        }
    };
    tokio::time::timeout(soon, all_open).await.unwrap();
    tokio::time::sleep(DEBOUNCE * 2).await;
    while changes.try_recv().is_ok() {}
    repository.git(&["add", "src/new.ts"]);
    tokio::time::timeout(soon, changes.recv()).await.unwrap();

    teardown();
    for folder in ["src", ".git"] {
        std::fs::remove_dir_all(repository.at(folder)).unwrap();
    }
    assert!(!std::path::Path::new(&repository.at("src")).exists());
}

/// A subscriber on a host's folder has no watch here, whatever the resolver gives.
#[test]
fn watches_a_folder_here_beside_one_on_a_host() {
    play(async {
        let setup = Setup::new();
        let host = FakeRemote::answering_for(&setup.fake.git, "/shell");
        let _ = setup.subscribe(PROJECT).await;
        assert_eq!(setup.opened(PROJECT), 1);
        assert!(host.asked().is_empty());
    });
}

/// The system may tell of a change a moment after its watch was given up.
#[test]
fn a_lost_watch_that_still_speaks_is_not_heard() {
    play(async {
        let setup = Setup::new();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        let lost = setup.watch(PROJECT);
        setup.fails(PROJECT).await;
        pass(REARM_DELAYS[0]).await;
        assert_eq!(setup.opened(PROJECT), 2);
        pass(DEBOUNCE).await;
        let told = calls.count();
        lost.changes("src/file.ts");
        lost.fails();
        settle().await;
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), told);
        assert!(!setup.watch(PROJECT).is_closed());
        setup.changes(PROJECT, "src/file.ts").await;
        pass(DEBOUNCE).await;
        assert_eq!(calls.count(), told + 1);
    });
}

/// Another thread closes the entry while its work goes on.
#[test]
fn a_closed_entry_tells_nobody_opens_nothing_and_keeps_no_task() {
    play(async {
        let setup = Setup::new();
        let (calls, _teardown) = setup.subscribe(PROJECT).await;
        let entry = Arc::clone(&setup.watcher.known().entries[PROJECT]);
        entry.close();
        entry.dispatch();
        assert_eq!(calls.count(), 0);

        let task = tokio::spawn(std::future::pending::<()>());
        entry.keep(&mut lock(&entry.opened), task.abort_handle());
        assert!(task.await.unwrap_err().is_cancelled());
        assert!(lock(&entry.opened).tasks.is_empty());

        let attempts = setup.attempts(PROJECT);
        let mut driver = Driver::new(setup.watcher.clone(), entry);
        let opening = driver.open(WatchKind::Tree);
        assert!(tokio::time::timeout(TICK, opening).await.is_err());
        assert_eq!(setup.attempts(PROJECT), attempts);
    });
}
