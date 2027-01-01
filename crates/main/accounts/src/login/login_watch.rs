//! Watches the files a sign-in writes, so that one made outside the app is noticed.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use indexmap::IndexMap;
use kangentic_agent_launch::accounts::AnyError;
use kangentic_pty_lifecycle::main_thread::MainThread;
use kangentic_pty_lifecycle::readers::file_watcher::{FileWatcher, FileWatcherOptions};
use parking_lot::ReentrantMutex;
use tokio::sync::mpsc;

use crate::report::caught_of;

/// How long a file has to be quiet before the change counts.
pub const LOGIN_FILE_SETTLE: Duration = Duration::from_secs(2);
/// How often a file is looked at when the system does not tell of changes.
pub const LOGIN_FILE_POLL: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchedLoginFile {
    pub account_id: String,
    pub file_path: String,
}

/// Watches a file until it is dropped.
pub type Watching = Box<dyn Send + Sync>;

/// Watches one file. The app has [`watch_on_main`].
pub type WatchLoginFile =
    Box<dyn Fn(&str, Box<dyn Fn() + Send + Sync>) -> Result<Watching, AnyError> + Send + Sync>;

enum Asked {
    Watch { number: u64, options: FileOptions },
    Close(u64),
}

struct FileOptions {
    file_path: String,
    on_change: Box<dyn Fn() + Send + Sync>,
    is_closed: Arc<AtomicBool>,
}

/// Ends a watch of [`watch_on_main`] when it is dropped.
struct OnMain {
    number: u64,
    is_closed: Arc<AtomicBool>,
    ask: mpsc::UnboundedSender<Asked>,
}

impl Drop for OnMain {
    fn drop(&mut self) {
        // From now on no change is told, though the watch itself ends a moment later.
        self.is_closed.store(true, Ordering::Release);
        // With the main thread gone its watches are gone too.
        let _ = self.ask.send(Asked::Close(self.number));
    }
}

/// Watches with a [`FileWatcher`]. Those live on the main thread, and an account's files can change on any.
#[must_use]
pub fn watch_on_main(main: &MainThread) -> WatchLoginFile {
    let (ask, mut asked) = mpsc::unbounded_channel();
    let of_watchers = main.clone();
    main.spawn(async move {
        let mut watchers = IndexMap::new();
        while let Some(asked) = asked.recv().await {
            match asked {
                Asked::Watch { number, options } => {
                    let _none = watchers.insert(number, file_watcher(&of_watchers, options));
                }
                Asked::Close(number) => drop(watchers.swap_remove(&number)),
            }
        }
    });
    let watches_so_far = Mutex::new(0);
    Box::new(move |file_path, on_change| {
        let number = {
            let mut watches_so_far = watches_so_far
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            *watches_so_far += 1;
            *watches_so_far
        };
        let is_closed = Arc::new(AtomicBool::new(false));
        let options = FileOptions {
            file_path: file_path.to_owned(),
            on_change,
            is_closed: Arc::clone(&is_closed),
        };
        ask.send(Asked::Watch { number, options })
            .map_err(|_| "the app is closing")?;
        Ok(Box::new(OnMain {
            number,
            is_closed,
            ask: ask.clone(),
        }))
    })
}

fn file_watcher(main: &MainThread, options: FileOptions) -> FileWatcher {
    let FileOptions {
        file_path,
        on_change,
        is_closed,
    } = options;
    let on_change = move || {
        if !is_closed.load(Ordering::Acquire) {
            on_change();
        }
    };
    let options = FileWatcherOptions {
        debounce: LOGIN_FILE_SETTLE,
        poll_interval: LOGIN_FILE_POLL,
        ..FileWatcherOptions::new(file_path, on_change)
    };
    FileWatcher::new(main.clone(), options)
}

struct Watched {
    account_id: String,
    _watching: Watching,
}

/// `AccountLoginWatch`. The app has one.
pub struct AccountLoginWatch {
    /// Told the account whose file changed.
    on_change: Arc<dyn Fn(&str) + Send + Sync>,
    watch: WatchLoginFile,
    /// Held for a whole change of what is watched. A watch may ask for another change on the same thread.
    change: ReentrantMutex<()>,
    watched: Mutex<IndexMap<String, Watched>>,
}

impl fmt::Debug for AccountLoginWatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountLoginWatch")
            .field("files", &self.watched_files())
            .finish_non_exhaustive()
    }
}

impl AccountLoginWatch {
    #[must_use]
    pub fn new(on_change: Arc<dyn Fn(&str) + Send + Sync>, watch: WatchLoginFile) -> Self {
        Self {
            on_change,
            watch,
            change: ReentrantMutex::default(),
            watched: Mutex::default(),
        }
    }

    fn watched(&self) -> MutexGuard<'_, IndexMap<String, Watched>> {
        self.watched.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Watches these files and no others. One that cannot be watched is left out, and tried again the next time.
    pub fn sync(&self, files: &[WatchedLoginFile]) {
        let _change = self.change.lock();
        let wanted: IndexMap<&str, &str> = files
            .iter()
            .map(|file| (file.file_path.as_str(), file.account_id.as_str()))
            .collect();
        let unwanted: Vec<(String, Watched)> = self
            .watched()
            .extract_if(.., |file_path, watched| {
                wanted.get(file_path.as_str()) != Some(&watched.account_id.as_str())
            })
            .collect();
        // With `watched` not locked, because the end of a watch runs code of its own.
        drop(unwanted);
        for (file_path, account_id) in wanted {
            if self.watched().contains_key(file_path) {
                continue;
            }
            let (on_change, changed) = (Arc::clone(&self.on_change), account_id.to_owned());
            match (self.watch)(file_path, Box::new(move || on_change(&changed))) {
                Ok(watching) => {
                    let watched = Watched {
                        account_id: account_id.to_owned(),
                        _watching: watching,
                    };
                    let _replaced = self.watched().insert(file_path.to_owned(), watched);
                }
                Err(error) => {
                    let caught = caught_of(&*error);
                    let name = caught.error().name.as_deref().unwrap_or("unknown");
                    tracing::warn!("[ACCOUNTS] Could not watch an account's login file: {name}");
                }
            }
        }
    }

    #[must_use]
    pub fn watched_files(&self) -> Vec<String> {
        self.watched().keys().cloned().collect()
    }

    pub fn dispose(&self) {
        let _change = self.change.lock();
        let closed = std::mem::take(&mut *self.watched());
        drop(closed);
    }
}

#[cfg(test)]
mod tests {
    use std::any::Any;
    use std::cell::{Cell, RefCell};
    use std::io;
    use std::rc::Rc;
    use std::sync::atomic::AtomicUsize;

    use kangentic_activity_tracking::{Clock, Timers};
    use kangentic_agent_common::files::SystemFiles;
    use kangentic_pty_lifecycle::main_thread::TokioTasks;
    use kangentic_pty_lifecycle::readers::file_watcher::{FileWatches, WatchEvent};

    use super::*;

    #[derive(Default)]
    struct Hours(Cell<Duration>);

    impl Clock for Hours {
        fn now_ms(&self) -> f64 {
            self.0.get().as_secs_f64() * 1000.0
        }

        fn elapsed(&self) -> Duration {
            self.0.get()
        }
    }

    type Listener = Rc<dyn Fn(WatchEvent)>;

    /// The listeners that were not ended, by the number of their watch.
    #[derive(Default)]
    struct Listeners(Rc<RefCell<IndexMap<usize, Listener>>>);

    struct Listening(usize, Rc<RefCell<IndexMap<usize, Listener>>>);

    impl Drop for Listening {
        fn drop(&mut self) {
            drop(self.1.borrow_mut().swap_remove(&self.0));
        }
    }

    impl FileWatches for Listeners {
        fn watch(
            &self,
            _path: &str,
            listener: Box<dyn Fn(WatchEvent)>,
        ) -> io::Result<Box<dyn Any>> {
            let number = self.0.borrow().len();
            let _none = self.0.borrow_mut().insert(number, listener.into());
            Ok(Box::new(Listening(number, Rc::clone(&self.0))))
        }
    }

    async fn settle() {
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
    }

    #[test]
    fn a_watch_on_the_main_thread_tells_of_a_file_that_is_quiet_until_it_is_dropped() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        tokio::task::LocalSet::new().block_on(&runtime, async {
            let folder = tempfile::tempdir().unwrap();
            let file = folder.path().join("auth.json");
            std::fs::write(&file, "{}").unwrap();
            let (clock, listeners) = (Rc::new(Hours::default()), Rc::new(Listeners::default()));
            let main = MainThread {
                timers: Rc::new(Timers::new(Rc::<Hours>::clone(&clock))),
                tasks: Rc::new(TokioTasks),
                files: Arc::new(SystemFiles),
                watches: Rc::<Listeners>::clone(&listeners),
            };
            let pass = |time: Duration| {
                clock.0.set(clock.0.get() + time);
                main.timers.run_due();
            };
            let changes = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&changes);
            let watch = watch_on_main(&main);
            let changed = Box::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
            });
            let watching = watch(file.to_str().unwrap(), changed).unwrap();
            settle().await;
            let listener = Rc::clone(&listeners.0.borrow()[0]);

            listener(WatchEvent::Changed(None));
            pass(LOGIN_FILE_SETTLE / 2);
            assert_eq!(changes.load(Ordering::Relaxed), 0);
            pass(LOGIN_FILE_SETTLE / 2);
            assert_eq!(changes.load(Ordering::Relaxed), 1);

            // A change that waits for the file to be quiet is not told once the watch is dropped.
            listener(WatchEvent::Changed(None));
            drop(watching);
            pass(LOGIN_FILE_SETTLE);
            assert_eq!(changes.load(Ordering::Relaxed), 1);
            settle().await;
            assert!(listeners.0.borrow().is_empty());
            // With nothing left to ask it, the task on the main thread ends and lets go of it.
            let held = Rc::strong_count(&listeners);
            drop(watch);
            settle().await;
            assert!(Rc::strong_count(&listeners) < held);
        });
    }
}
