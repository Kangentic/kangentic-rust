//! The cases of the original's `file-watcher.test.ts` and `file-watcher-storm-guard.test.ts`.

use super::*;
use crate::testing::log::StoryLog;
use crate::testing::main_thread::FakeMain;

const FILE: &str = "/test/dir/status.json";
const FOLDER: &str = "/test/dir";
/// What the flood of a deleted folder names on Windows: the folder itself.
const FLOOD: &str = r"\\?\C:\test\dir";
const THRESHOLD: usize = STORM_EVENT_THRESHOLD as usize;

struct Watched {
    main: FakeMain,
    changes: Rc<Cell<u32>>,
    stale: Rc<Cell<bool>>,
    times_asked: Rc<Cell<u32>>,
    watcher: FileWatcher,
}

struct Setup {
    file_is_missing: bool,
    poll_ms: u64,
    own_stale_check: bool,
}

const SETUP: Setup = Setup {
    file_is_missing: false,
    poll_ms: 1000,
    own_stale_check: true,
};

impl Watched {
    fn new(setup: Setup) -> Self {
        Self::on(FakeMain::new(), setup)
    }

    fn on(main: FakeMain, setup: Setup) -> Self {
        main.watches.refuse_next.set(setup.file_is_missing);
        let (changes, stale, times_asked) = (
            Rc::new(Cell::new(0)),
            Rc::new(Cell::new(false)),
            Rc::new(Cell::new(0)),
        );
        let count = changes.clone();
        let mut options = FileWatcherOptions::new(FILE, move || count.set(count.get() + 1));
        options.poll_interval = Duration::from_millis(setup.poll_ms);
        if setup.own_stale_check {
            let (stale, times_asked) = (stale.clone(), times_asked.clone());
            options.is_stale = Some(Box::new(move || {
                times_asked.set(times_asked.get() + 1);
                Box::pin(std::future::ready(stale.get()))
            }));
        }
        let watcher = FileWatcher::new(main.main(), options);
        Self {
            main,
            changes,
            stale,
            times_asked,
            watcher,
        }
    }

    fn fire(&self, times: usize) {
        for _ in 0..times {
            self.main.watches.fire(WatchEvent::Changed(None));
        }
    }

    fn closed(&self) -> usize {
        self.main.watches.closed.get()
    }

    fn paths(&self) -> Vec<String> {
        self.main.watches.paths.borrow().clone()
    }

    /// Puts the file there, so that a poll can watch it again.
    fn create_file(&self) {
        self.main.disk.append(FILE, "x");
    }
}

/// The end of a watch can still be under way when a poll has set the next one.
#[test]
fn the_end_of_a_replaced_watch_leaves_the_new_one_alone() {
    let watched = Watched::new(SETUP);
    watched.create_file();
    watched.main.watches.fire(WatchEvent::Failed);
    watched.main.advance(1000);
    assert_eq!((watched.paths().len(), watched.closed()), (2, 1));
    watched.main.watches.fire_earlier(0, WatchEvent::Failed);
    watched.main.advance(1000);
    assert_eq!((watched.paths().len(), watched.closed()), (2, 1));
}

#[test]
fn a_change_is_told_after_the_debounce() {
    let watched = Watched::new(SETUP);
    watched.fire(1);
    watched.main.advance(49);
    assert_eq!(watched.changes.get(), 0);
    watched.main.advance(1);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn changes_close_together_are_one() {
    let watched = Watched::new(SETUP);
    for pause in [20, 20, 50] {
        watched.fire(1);
        watched.main.advance(pause);
    }
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn a_poll_finds_what_the_watch_did_not_tell() {
    let watched = Watched::new(SETUP);
    watched.main.advance(1050);
    assert_eq!((watched.changes.get(), watched.times_asked.get()), (0, 1));
    watched.stale.set(true);
    watched.main.advance(999);
    assert_eq!(watched.changes.get(), 0);
    watched.main.advance(1);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn a_change_the_watch_told_is_not_told_twice() {
    let watched = Watched::new(SETUP);
    watched.stale.set(true);
    watched.fire(1);
    watched.main.advance(50);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn a_poll_leaves_a_change_that_waits_for_its_debounce_alone() {
    let watched = Watched::new(SETUP);
    watched.main.advance(980);
    watched.fire(1);
    watched.stale.set(true);
    watched.main.advance(50);
    assert_eq!((watched.changes.get(), watched.times_asked.get()), (1, 0));
}

#[test]
fn a_file_is_stale_by_default_when_it_was_written_since_the_last_change() {
    let main = FakeMain::with_files(&[(FILE, "x")]);
    let written_at = main.now_ms();
    main.disk.set_modified_ms(FILE, written_at + 500.0);
    let watched = Watched::on(
        main,
        Setup {
            own_stale_check: false,
            ..SETUP
        },
    );
    watched.main.advance(1050);
    assert_eq!(watched.changes.get(), 1);
    // Its own look at the file counts as the last change, so an old write is told once.
    watched.main.advance(5000);
    assert_eq!(watched.changes.get(), 1);
    // A file that cannot be read is not stale.
    watched
        .main
        .disk
        .set_modified_ms(FILE, written_at + 60_000.0);
    watched
        .main
        .disk
        .set_broken(FILE, Some(io::ErrorKind::PermissionDenied));
    watched.main.advance(3000);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn a_poll_asks_nothing_while_the_watch_works_and_asks_again_once_it_is_quiet() {
    let watched = Watched::new(SETUP);
    watched.main.advance(500);
    watched.fire(1);
    watched.main.advance(500);
    assert_eq!(watched.times_asked.get(), 0);
    watched.stale.set(true);
    watched.main.advance(1050);
    assert_eq!((watched.times_asked.get(), watched.changes.get()), (1, 2));
}

#[test]
fn a_poll_waits_for_the_one_before_it() {
    let main = FakeMain::new();
    let asked = Rc::new(Cell::new(0));
    let count = asked.clone();
    let mut options = FileWatcherOptions::new(FILE, || {});
    options.is_stale = Some(Box::new(move || {
        count.set(count.get() + 1);
        Box::pin(std::future::pending())
    }));
    let _watcher = FileWatcher::new(main.main(), options);
    main.advance(5000);
    assert_eq!(asked.get(), 1);
}

#[test]
fn a_file_that_is_missing_is_awaited_in_its_folder() {
    let watched = Watched::new(Setup {
        file_is_missing: true,
        ..SETUP
    });
    assert_eq!(watched.paths(), [FOLDER]);
    watched.main.watches.fire_changed("status.json", 1);
    watched.main.advance(50);
    assert_eq!(watched.changes.get(), 1);
    watched.main.watches.fire_changed("other.json", 1);
    watched.fire(1);
    watched.main.advance(50);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn nothing_is_told_after_the_close() {
    let watched = Watched::new(SETUP);
    watched.stale.set(true);
    watched.create_file();
    watched.fire(1);
    watched.watcher.close();
    watched.watcher.close();
    watched.fire(1);
    watched.main.advance(5000);
    assert_eq!((watched.changes.get(), watched.closed()), (0, 1));
    assert_eq!(watched.paths(), [FILE]);
    assert!(watched.main.timers.next_deadline().is_none());
}

#[test]
fn a_close_during_a_poll_ends_it() {
    let watched = Watched::new(SETUP);
    watched.main.watches.fire(WatchEvent::Failed);
    watched.create_file();
    watched.stale.set(true);
    watched.main.advance(999);
    // The tick starts the poll, and the poll waits for its look at the disk.
    watched.main.tick_without_disk();
    watched.watcher.close();
    watched.main.advance(3000);
    assert_eq!((watched.changes.get(), watched.times_asked.get()), (0, 0));
    assert_eq!(watched.paths(), [FILE]);
}

#[test]
fn dropping_it_closes_it() {
    let watched = Watched::new(SETUP);
    watched.fire(1);
    let Watched {
        main,
        changes,
        watcher,
        ..
    } = watched;
    drop(watcher);
    main.advance(3000);
    assert_eq!((changes.get(), main.watches.closed.get()), (0, 1));
}

#[test]
fn a_flooding_folder_watch_is_released_and_the_poll_goes_on() {
    let log = StoryLog::default();
    let watched = Watched::new(Setup {
        file_is_missing: true,
        ..SETUP
    });
    log.with_warnings(|| watched.main.watches.fire_changed(FLOOD, THRESHOLD + 1));
    assert_eq!((watched.closed(), watched.changes.get()), (1, 0));
    assert_eq!(
        log.take(),
        [
            "[file-watcher] released a flooding fs.watch handle for /test/dir/status.json - falling back to polling"
        ]
    );
    watched.stale.set(true);
    watched.main.advance(1050);
    assert_eq!(watched.changes.get(), 1);
}

#[test]
fn a_file_watch_floods_at_exactly_the_threshold() {
    let watched = Watched::new(Setup {
        poll_ms: 100_000,
        ..SETUP
    });
    watched.fire(THRESHOLD - 1);
    assert_eq!(watched.closed(), 0);
    watched.fire(1);
    assert_eq!((watched.closed(), watched.changes.get()), (1, 0));
    // The event that ended the watch still says that the file changed.
    watched.main.advance(50);
    assert_eq!(watched.changes.get(), 1);
    watched.watcher.close();
    assert_eq!(watched.closed(), 1);
}

#[test]
fn slow_events_of_other_files_are_no_flood() {
    let watched = Watched::new(Setup {
        file_is_missing: true,
        poll_ms: 100_000,
        ..SETUP
    });
    for _ in 0..5 {
        watched.main.watches.fire_changed("unrelated.log", 500);
        watched.main.advance(1001);
    }
    assert_eq!(watched.closed(), 0);
}

#[test]
fn events_whose_changes_are_told_are_no_flood() {
    let watched = Watched::new(Setup {
        poll_ms: 100_000,
        ..SETUP
    });
    for _ in 0..10 {
        watched.fire(200);
        watched.main.advance(50);
    }
    assert_eq!((watched.changes.get(), watched.closed()), (10, 0));
}

#[test]
fn a_poll_watches_the_file_again_and_never_the_folder() {
    let watched = Watched::new(Setup {
        file_is_missing: true,
        ..SETUP
    });
    watched.main.watches.fire_changed(FLOOD, THRESHOLD);
    watched.main.advance(1000);
    assert_eq!(watched.paths(), [FOLDER]);
    watched.create_file();
    watched.main.advance(1000);
    assert_eq!(watched.paths(), [FOLDER, FILE]);
}

#[test]
fn the_poll_after_a_flood_asks_at_once() {
    let watched = Watched::new(Setup {
        file_is_missing: true,
        ..SETUP
    });
    watched.main.advance(500);
    watched.main.watches.fire_changed("status.json", 1);
    watched.main.advance(100);
    assert_eq!(watched.changes.get(), 1);
    watched
        .main
        .watches
        .fire_changed("unrelated.log", THRESHOLD);
    assert_eq!(watched.closed(), 1);
    watched.main.advance(400);
    assert_eq!(watched.times_asked.get(), 1);
}

#[test]
fn a_watch_that_failed_is_released_and_set_again_by_a_poll() {
    let watched = Watched::new(SETUP);
    watched.main.watches.fire(WatchEvent::Failed);
    assert_eq!(watched.closed(), 1);
    watched.create_file();
    watched.main.advance(1000);
    assert_eq!(watched.paths(), [FILE, FILE]);
}

#[test]
fn many_polls_log_nothing() {
    let log = StoryLog::default();
    let watched = Watched::new(SETUP);
    watched.stale.set(true);
    log.with_warnings(|| watched.main.advance(20 * 1050));
    assert!(log.take().is_empty());
}
