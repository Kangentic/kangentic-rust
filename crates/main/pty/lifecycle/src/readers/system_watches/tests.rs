//! The real watches on a folder of the test: the cases of `file-watcher-recovery.test.ts`, and that one
//! watcher serves many files.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use kangentic_activity_tracking::{SystemClock, Timers};
use kangentic_agent_common::files::SystemFiles;

use super::*;
use crate::main_thread::{MainThread, TokioTasks};
use crate::readers::file_watcher::{FileWatcher, FileWatcherOptions};

/// Runs `body` on a main thread with real time, tasks, files and watches.
fn on_main_thread(body: impl AsyncFnOnce(MainThread, PathBuf)) {
    let folder = tempfile::tempdir().unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let tasks: Rc<dyn Tasks> = Rc::new(TokioTasks);
    let main = MainThread {
        timers: Rc::new(Timers::new(Rc::new(SystemClock::default()))),
        tasks: tasks.clone(),
        files: Arc::new(SystemFiles),
        watches: Rc::new(SystemWatches::new(tasks)),
    };
    let story = body(main, folder.path().to_path_buf());
    tokio::task::LocalSet::new().block_on(&runtime, story);
}

/// Waits until `is_done`, while the timers run.
async fn wait_for(main: &MainThread, what: &str, is_done: impl Fn() -> bool) {
    let start = Instant::now();
    while !is_done() {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "waited too long for {what}"
        );
        main.timers.run_due();
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

type Told = Rc<RefCell<Vec<WatchEvent>>>;

fn listen(main: &MainThread, path: &Path) -> io::Result<(Told, Box<dyn Any>)> {
    let told = Told::default();
    let log = told.clone();
    let handle = main.watches.watch(
        text(path),
        Box::new(move |event| log.borrow_mut().push(event)),
    )?;
    Ok((told, handle))
}

#[test]
fn changes_are_told_after_the_folder_was_deleted_and_made_again() {
    on_main_thread(async |main, folder| {
        let session = folder.join("session");
        let status = session.join("status.json");
        fs::create_dir(&session).unwrap();
        fs::write(&status, "").unwrap();
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        let mut options =
            FileWatcherOptions::new(text(&status), move || count.set(count.get() + 1));
        options.debounce = Duration::from_millis(10);
        options.poll_interval = Duration::from_millis(50);
        let _watcher = FileWatcher::new(main.clone(), options);

        fs::write(&status, r#"{"first":1}"#).unwrap();
        wait_for(&main, "the first write", || changes.get() > 0).await;
        let before = changes.get();
        fs::remove_dir_all(&session).unwrap();
        fs::create_dir(&session).unwrap();
        fs::write(&status, r#"{"second":2}"#).unwrap();
        wait_for(&main, "the write after the delete", || {
            changes.get() > before
        })
        .await;
    });
}

#[test]
fn a_file_that_appears_later_is_told() {
    on_main_thread(async |main, folder| {
        let status = folder.join("status.json");
        let changes = Rc::new(Cell::new(0));
        let count = changes.clone();
        // No poll in the time of the test, so only the watch on the folder can tell.
        let mut options =
            FileWatcherOptions::new(text(&status), move || count.set(count.get() + 1));
        options.poll_interval = Duration::from_mins(10);
        let _watcher = FileWatcher::new(main.clone(), options);
        fs::write(&status, r#"{"late":true}"#).unwrap();
        wait_for(&main, "the new file", || changes.get() > 0).await;
    });
}

#[test]
fn each_watch_hears_of_its_own_file_until_it_is_dropped() {
    on_main_thread(async |main, folder| {
        let (first, second) = (folder.join("first.json"), folder.join("second.json"));
        fs::write(&first, "").unwrap();
        fs::write(&second, "").unwrap();
        let (told_first, first_handle) = listen(&main, &first).unwrap();
        let (told_again, _again) = listen(&main, &first).unwrap();
        let (told_second, _second) = listen(&main, &second).unwrap();

        fs::write(&first, "1").unwrap();
        wait_for(&main, "both watches on one file", || {
            !told_first.borrow().is_empty() && !told_again.borrow().is_empty()
        })
        .await;
        // macOS also tells a new watch of what was written right before it, here that the second file was made.
        let of_the_second = WatchEvent::Changed(Some("second.json".to_owned()));
        assert!(
            told_second
                .borrow()
                .iter()
                .all(|event| *event == of_the_second)
        );
        told_second.borrow_mut().clear();

        drop(first_handle);
        let count = told_first.borrow().len();
        told_again.borrow_mut().clear();
        fs::write(&first, "12").unwrap();
        fs::write(&second, "2").unwrap();
        wait_for(&main, "the watches that are left", || {
            !told_again.borrow().is_empty() && !told_second.borrow().is_empty()
        })
        .await;
        assert_eq!(told_first.borrow().len(), count);
    });
}

#[test]
fn a_folder_watch_names_the_entry() {
    on_main_thread(async |main, folder| {
        let (told, _handle) = listen(&main, &folder).unwrap();
        fs::write(folder.join("new.json"), "1").unwrap();
        let named = WatchEvent::Changed(Some("new.json".to_owned()));
        wait_for(&main, "the entry", || told.borrow().contains(&named)).await;
    });
}

#[test]
fn a_watch_fails_when_there_is_nothing_or_no_longer() {
    on_main_thread(async |main, folder| {
        let file = folder.join("status.json");
        let missing = listen(&main, &file).err().unwrap();
        assert_eq!(missing.kind(), io::ErrorKind::NotFound);
        fs::write(&file, "").unwrap();
        let (told, _handle) = listen(&main, &file).unwrap();
        fs::remove_file(&file).unwrap();
        wait_for(&main, "the end of the watch", || {
            told.borrow().contains(&WatchEvent::Failed)
        })
        .await;
    });
}

/// Waits until nothing more is told, and gives how much was.
async fn quiet_count(told: &Told) -> usize {
    loop {
        let count = told.borrow().len();
        tokio::time::sleep(Duration::from_millis(200)).await;
        if told.borrow().len() == count {
            return count;
        }
    }
}

/// On Windows the original watches the name, so a file that takes the place of another is watched on.
#[cfg(windows)]
#[test]
fn a_file_that_was_replaced_is_still_watched() {
    on_main_thread(async |main, folder| {
        let (file, next) = (folder.join("status.json"), folder.join("next.json"));
        fs::write(&file, "1").unwrap();
        let (told, _handle) = listen(&main, &file).unwrap();
        for round in ["2", "3"] {
            fs::write(&next, round).unwrap();
            fs::rename(&next, &file).unwrap();
            wait_for(&main, "the new file", || !told.borrow().is_empty()).await;
            quiet_count(&told).await;
            assert!(!told.borrow().contains(&WatchEvent::Failed), "{round}");
            told.borrow_mut().clear();
            fs::write(&file, "a later write").unwrap();
            wait_for(&main, "the later write", || !told.borrow().is_empty()).await;
            quiet_count(&told).await;
            told.borrow_mut().clear();
        }
    });
}

/// `notify` takes both for one path, and keeps one watch for it.
#[cfg(windows)]
#[test]
fn one_path_spelled_two_ways_is_told_to_both() {
    on_main_thread(async |main, folder| {
        let file = folder.join("status.json");
        fs::write(&file, "").unwrap();
        let slashes = PathBuf::from(text(&file).replace('\\', "/"));
        let (first, _first) = listen(&main, &file).unwrap();
        let (second, second_handle) = listen(&main, &slashes).unwrap();
        fs::write(&file, "1").unwrap();
        wait_for(&main, "both spellings", || {
            !first.borrow().is_empty() && !second.borrow().is_empty()
        })
        .await;
        drop(second_handle);
        quiet_count(&first).await;
        first.borrow_mut().clear();
        fs::write(&file, "12").unwrap();
        wait_for(&main, "the one that is left", || !first.borrow().is_empty()).await;
    });
}

#[test]
fn reading_a_file_is_no_change() {
    on_main_thread(async |main, folder| {
        let file = folder.join("status.json");
        fs::write(&file, "1").unwrap();
        let (told, _handle) = listen(&main, &file).unwrap();
        for _ in 0..5 {
            assert_eq!(fs::read(&file).unwrap(), b"1");
        }
        // The write comes after the reads, so their events would be here before its own.
        fs::write(&file, "12").unwrap();
        wait_for(&main, "the write", || !told.borrow().is_empty()).await;
        let count = quiet_count(&told).await;
        for _ in 0..5 {
            assert_eq!(fs::read(&file).unwrap(), b"12");
        }
        assert_eq!(quiet_count(&told).await, count);
    });
}

#[test]
fn an_error_of_a_watch_keeps_its_kind() {
    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
    for (error, kind) in [
        (notify::Error::io(denied), io::ErrorKind::PermissionDenied),
        (notify::Error::path_not_found(), io::ErrorKind::NotFound),
        (notify::Error::generic("no more"), io::ErrorKind::Other),
    ] {
        assert_eq!(io_error(error).kind(), kind);
    }
}

/// The system may lose events, and a watch may break. A reader then looks at its file again.
#[test]
fn an_event_that_names_no_file_and_a_broken_watch_are_told() {
    let watches = SystemWatches::new(Rc::new(TokioTasks));
    let told = Told::default();
    let log = told.clone();
    let listener: Rc<dyn Fn(WatchEvent)> = Rc::new(move |event| log.borrow_mut().push(event));
    let watched = WatchedPath {
        number: 1,
        listeners: BTreeMap::from([(2, listener)]),
    };
    watches
        .0
        .paths
        .borrow_mut()
        .insert(PathBuf::from("status.json"), watched);
    watches.0.on_event(Ok(Event::new(notify::EventKind::Other)));
    watches
        .0
        .on_event(Err(notify::Error::generic("it stopped")));
    assert_eq!(
        *told.borrow(),
        [WatchEvent::Changed(None), WatchEvent::Failed]
    );
}

#[test]
fn the_delivery_ends_with_the_watches_and_with_their_events() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    // An event comes when the watches are gone. The sender lives on.
    let (sender, events) = unbounded_channel();
    sender
        .send(Ok(Event::new(notify::EventKind::Other)))
        .unwrap();
    runtime.block_on(deliver(Weak::new(), events));
    // The watcher is gone, and no event comes any more.
    let (sender, events) = unbounded_channel();
    drop(sender);
    runtime.block_on(deliver(Weak::new(), events));
}
