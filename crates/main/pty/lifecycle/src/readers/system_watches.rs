//! The system's file watches, through `notify`.
//!
//! One `notify` watcher serves the whole app. It has a thread of its own, and on Linux a system allows few of
//! them. Its events come in on that thread and are handed to the listeners on the main thread.

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};

use notify::{
    Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, WatchPathConfig, Watcher,
};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use super::file_watcher::{FileWatches, WatchEvent};
use crate::main_thread::Tasks;

/// All watches on one path, since `notify` keeps one for a path. Its events carry the number.
struct WatchedPath {
    number: u64,
    /// By the order they came in.
    listeners: BTreeMap<u64, Rc<dyn Fn(WatchEvent)>>,
}

struct Watches {
    this: Weak<Self>,
    tasks: Rc<dyn Tasks>,
    watcher: RefCell<Option<RecommendedWatcher>>,
    /// By path and not by its text, because `notify` takes `C:\a` and `C:/a` for one as well.
    paths: RefCell<BTreeMap<PathBuf, WatchedPath>>,
    numbers_so_far: Cell<u64>,
}

/// [`FileWatches`] of this computer.
pub struct SystemWatches(Rc<Watches>);

impl SystemWatches {
    #[must_use]
    pub fn new(tasks: Rc<dyn Tasks>) -> Self {
        Self(Rc::new_cyclic(|this| Watches {
            this: this.clone(),
            tasks,
            watcher: RefCell::default(),
            paths: RefCell::default(),
            numbers_so_far: Cell::new(0),
        }))
    }
}

impl FileWatches for SystemWatches {
    fn watch(&self, path: &str, listener: Box<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        self.0.watch(Path::new(path), listener.into())
    }
}

/// One listener on one path. Dropping it ends the watch.
struct Listening {
    watches: Weak<Watches>,
    path: PathBuf,
    listener: u64,
}

impl Drop for Listening {
    fn drop(&mut self) {
        if let Some(watches) = self.watches.upgrade() {
            watches.stop(&self.path, self.listener);
        }
    }
}

fn io_error(error: notify::Error) -> io::Error {
    match error.kind {
        notify::ErrorKind::Io(error) => error,
        notify::ErrorKind::PathNotFound => io::ErrorKind::NotFound.into(),
        _ => io::Error::other(error),
    }
}

fn watch_path(watcher: &mut RecommendedWatcher, path: &Path, number: u64) -> notify::Result<()> {
    let config = WatchPathConfig::new(RecursiveMode::NonRecursive).with_user_data(number);
    watcher.watch_with(path, config)
}

impl Watches {
    fn next_number(&self) -> u64 {
        let number = self.numbers_so_far.get() + 1;
        self.numbers_so_far.set(number);
        number
    }

    fn start(&self) -> notify::Result<RecommendedWatcher> {
        let (sender, events) = unbounded_channel();
        // A read of the file is no change, and counting one would make every read start the next.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let watcher = RecommendedWatcher::new(
            move |event| {
                // The other end is gone when the app ends.
                let _ = sender.send(event);
            },
            config,
        )?;
        self.tasks
            .spawn(Box::pin(deliver(self.this.clone(), events)));
        Ok(watcher)
    }

    fn watch(&self, path: &Path, listener: Rc<dyn Fn(WatchEvent)>) -> io::Result<Box<dyn Any>> {
        let mut watcher = self.watcher.borrow_mut();
        if watcher.is_none() {
            *watcher = Some(self.start().map_err(io_error)?);
        }
        let Some(watcher) = watcher.as_mut() else {
            return Err(io::ErrorKind::Unsupported.into());
        };
        let known = self.paths.borrow().get(path).map(|watched| watched.number);
        let number = known.unwrap_or_else(|| self.next_number());
        // Also when the path is watched: that watch can be on a file that was deleted meanwhile.
        watch_path(watcher, path, number).map_err(io_error)?;
        let listening = Listening {
            watches: self.this.clone(),
            path: path.to_path_buf(),
            listener: self.next_number(),
        };
        let mut paths = self.paths.borrow_mut();
        let watched = paths
            .entry(path.to_path_buf())
            .or_insert_with(|| WatchedPath {
                number,
                listeners: BTreeMap::new(),
            });
        watched.listeners.insert(listening.listener, listener);
        Ok(Box::new(listening))
    }

    fn stop(&self, path: &Path, listener: u64) {
        let mut paths = self.paths.borrow_mut();
        let Some(watched) = paths.get_mut(path) else {
            return;
        };
        let removed = watched.listeners.remove(&listener);
        let is_last = watched.listeners.is_empty();
        if is_last {
            paths.remove(path);
        }
        drop(paths);
        // It can hold anything, so it goes once nothing is borrowed.
        drop(removed);
        if is_last && let Some(watcher) = self.watcher.borrow_mut().as_mut() {
            // It fails when the path was deleted, and the watch with it.
            let _ = watcher.unwatch(path);
        }
    }

    /// The listeners an event is for: those of one path, or all when it names none.
    fn listeners(&self, number: Option<u64>) -> Vec<(PathBuf, u64)> {
        let paths = self.paths.borrow();
        let concerned = paths
            .iter()
            .filter(|(_, watched)| number.is_none_or(|number| number == watched.number));
        concerned
            .flat_map(|(path, watched)| {
                watched
                    .listeners
                    .keys()
                    .map(|listener| (path.clone(), *listener))
            })
            .collect()
    }

    fn tell(&self, number: Option<u64>, event: &WatchEvent) {
        for (path, listener) in self.listeners(number) {
            // Looked up one by one, because a listener can end the watch of another.
            let paths = self.paths.borrow();
            let found = paths
                .get(&path)
                .and_then(|watched| watched.listeners.get(&listener).cloned());
            drop(paths);
            if let Some(found) = found {
                found(event.clone());
            }
        }
    }

    /// The watched path and its number, when an event is about that path and not about an entry of a watched
    /// folder.
    fn watched_itself(&self, event: &Event) -> Option<(PathBuf, u64)> {
        let paths = self.paths.borrow();
        let mut watched = paths
            .iter()
            .filter(|(_, watched)| event.user_data() == Some(watched.number));
        let (path, watched) = watched.find(|(path, _)| event.paths.contains(path))?;
        Some((path.clone(), watched.number))
    }

    /// Goes on with the watch of a file that another one took the place of. Whether it does.
    ///
    /// Only on Windows, where the original watches the name. Elsewhere it watches the file, which is gone.
    fn go_on_with(&self, path: &Path, number: u64) -> bool {
        let mut watcher = self.watcher.borrow_mut();
        cfg!(windows)
            && path.is_file()
            && watcher
                .as_mut()
                .is_some_and(|watcher| watch_path(watcher, path, number).is_ok())
    }

    fn on_event(&self, event: notify::Result<Event>) {
        match event {
            Ok(event) if event.paths.is_empty() => {
                // The system lost some events, so anything may have changed.
                self.tell(event.user_data(), &WatchEvent::Changed(None));
            }
            Ok(event) => {
                for path in &event.paths {
                    let entry = path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    self.tell(event.user_data(), &WatchEvent::Changed(entry));
                }
                if event.kind.is_remove()
                    && let Some((path, number)) = self.watched_itself(&event)
                    && !self.go_on_with(&path, number)
                {
                    // Most systems say nothing more after this, also when the path is back.
                    self.tell(Some(number), &WatchEvent::Failed);
                }
            }
            Err(error) => self.tell(error.user_data(), &WatchEvent::Failed),
        }
    }
}

async fn deliver(watches: Weak<Watches>, mut events: UnboundedReceiver<notify::Result<Event>>) {
    while let Some(event) = events.recv().await {
        let Some(watches) = watches.upgrade() else {
            return;
        };
        watches.on_event(event);
    }
}

#[cfg(test)]
mod tests;
