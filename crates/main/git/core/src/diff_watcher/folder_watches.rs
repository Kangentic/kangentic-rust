//! What the diff watcher needs of the system: to hear of changes in a folder. `fs.watch` of the original.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;

use kangentic_agent_common::process::NodeError;
use notify::event::{EventKindMask, ModifyKind, RemoveKind};
use notify::{
    Config, ErrorKind, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher,
    WindowsPathSeparatorStyle,
};

use crate::git::node_error;

/// Whether a path inside the watched folder is left out.
pub type Ignore = Arc<dyn Fn(&str) -> bool + Send + Sync>;

/// How much of a folder is watched.
#[derive(Clone)]
pub enum WatchScope {
    /// What lies right inside it.
    Folder,
    /// Everything below it, except what this leaves out. A system that watches a whole tree at once may
    /// tell of those paths too.
    Tree(Ignore),
}

/// What an open watch tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    /// Something changed at this path inside the folder. Nothing is told when the system names no path.
    Changed(String),
    /// The watch is lost.
    Failed(NodeError),
}

/// Who hears of the events. It is called on a thread of the system's and must not wait for anything, least
/// of all for a watch to open or close.
pub type TellWatch = Arc<dyn Fn(WatchEvent) + Send + Sync>;

/// An open watch. Dropping it closes it, and waits until the folder is free again.
pub trait OpenWatch: Send {}

/// `fs.watch`
pub trait FolderWatches: Send + Sync {
    /// Opens a watch. It blocks: on Linux it reads the whole tree.
    fn open(
        &self,
        path: &str,
        scope: &WatchScope,
        tell: TellWatch,
    ) -> Result<Box<dyn OpenWatch>, NodeError>;
}

/// The watches of this computer.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemFolderWatches;

impl FolderWatches for SystemFolderWatches {
    fn open(
        &self,
        path: &str,
        scope: &WatchScope,
        tell: TellWatch,
    ) -> Result<Box<dyn OpenWatch>, NodeError> {
        let opened = match scope {
            // Linux has no watch of a tree, and a watch of each folder is a cost that `ignore` saves.
            WatchScope::Tree(ignore) if cfg!(target_os = "linux") => {
                open_each_folder(path, Arc::clone(ignore), tell)
            }
            WatchScope::Tree(_) => open_one(path, RecursiveMode::Recursive, tell),
            WatchScope::Folder => open_one(path, RecursiveMode::NonRecursive, tell),
        };
        opened.map_err(|error| node_error_of(error, path))
    }
}

/// Reads are no changes, so nothing tells of them. Windows names a path with `\\`, however the folder was named.
fn config() -> Config {
    Config::default()
        .with_event_kinds(EventKindMask::CORE)
        .with_windows_path_separator_style(WindowsPathSeparatorStyle::Backslash)
}

fn node_error_of(error: notify::Error, path: &str) -> NodeError {
    let error = match error.kind {
        ErrorKind::Io(error) => error,
        ErrorKind::PathNotFound => io::ErrorKind::NotFound.into(),
        ErrorKind::MaxFilesWatch => {
            // Node words the end of the watches in its own way.
            let message =
                format!("ENOSPC: System limit for number of file watchers reached, watch '{path}'");
            return NodeError {
                message,
                code: Some("ENOSPC".to_owned()),
            };
        }
        _ => io::Error::other(error),
    };
    node_error(&error, "watch", path)
}

/// Turns what the library tells into what [`FolderWatches`] tells.
struct Translator {
    path: String,
    /// The folder as it was named and as the system names it, which differ behind a link.
    roots: Vec<PathBuf>,
    tell: TellWatch,
}

impl Translator {
    fn new(path: &str, tell: TellWatch) -> Self {
        let mut roots = vec![PathBuf::from(path)];
        roots.extend(fs::canonicalize(path));
        Self {
            path: path.to_owned(),
            roots,
            tell,
        }
    }

    /// The path inside the folder, which is empty for the folder itself.
    fn name_of(&self, path: &Path) -> Option<String> {
        let name = self
            .roots
            .iter()
            .find_map(|root| path.strip_prefix(root).ok())?;
        Some(name.to_string_lossy().into_owned())
    }

    fn translate(&self, event: notify::Result<Event>) {
        let event = match event {
            Ok(event) => event,
            Err(error) => return (self.tell)(WatchEvent::Failed(node_error_of(error, &self.path))),
        };
        for path in &event.paths {
            match self.name_of(path) {
                Some(name) if !name.is_empty() => (self.tell)(WatchEvent::Changed(name)),
                // Windows says that the folder went away, and Node makes an error of that.
                Some(_) if cfg!(windows) && event.kind == EventKind::Remove(RemoveKind::Folder) => {
                    let denied = io::Error::from(io::ErrorKind::PermissionDenied);
                    let mut lost = node_error(&denied, "watch", &self.path);
                    lost.message = "EPERM: operation not permitted, watch".to_owned();
                    lost.code = Some("EPERM".to_owned());
                    (self.tell)(WatchEvent::Failed(lost));
                }
                _ => {}
            }
        }
    }
}

/// One watch of the system's.
struct OneWatch {
    watcher: RecommendedWatcher,
    path: PathBuf,
}

impl OpenWatch for OneWatch {}

impl Drop for OneWatch {
    fn drop(&mut self) {
        // Dropping the watcher alone does not wait until the folder is free. A folder that is gone has no
        // watch left to end.
        let _ = self.watcher.unwatch(&self.path);
    }
}

fn open_one(
    path: &str,
    mode: RecursiveMode,
    tell: TellWatch,
) -> notify::Result<Box<dyn OpenWatch>> {
    let translator = Translator::new(path, tell);
    let mut watcher = RecommendedWatcher::new(move |event| translator.translate(event), config())?;
    let path = PathBuf::from(path);
    watcher.watch(&path, mode)?;
    Ok(Box::new(OneWatch { watcher, path }))
}

enum Told {
    Event(notify::Result<Event>),
    Stop,
}

/// A watch of each folder in a tree. A thread of its own adds the folders that appear, because the library's
/// thread cannot open a watch while it tells of a change.
struct EachFolder {
    is_closed: Arc<AtomicBool>,
    to_thread: mpsc::Sender<Told>,
    thread: Option<JoinHandle<()>>,
}

impl OpenWatch for EachFolder {}

impl Drop for EachFolder {
    fn drop(&mut self) {
        // It may have a long way to go through the changes, or through a new tree.
        self.is_closed.store(true, Ordering::SeqCst);
        // A thread that is gone needs no telling.
        let _ = self.to_thread.send(Told::Stop);
        if let Some(thread) = self.thread.take() {
            // It fails only when the thread panicked, and the watch ends either way.
            let _ = thread.join();
        }
    }
}

struct Tree<Watches> {
    watcher: Watches,
    translator: Translator,
    ignore: Ignore,
    is_closed: Arc<AtomicBool>,
}

fn open_each_folder(
    path: &str,
    ignore: Ignore,
    tell: TellWatch,
) -> notify::Result<Box<dyn OpenWatch>> {
    let (to_thread, told) = mpsc::channel();
    let from_library = to_thread.clone();
    let pass_on = move |event| {
        // Nobody listens once the watch is closed.
        let _ = from_library.send(Told::Event(event));
    };
    let watcher = RecommendedWatcher::new(pass_on, config())?;
    let is_closed = Arc::new(AtomicBool::new(false));
    let mut tree = Tree {
        watcher,
        translator: Translator::new(path, tell),
        ignore,
        is_closed: Arc::clone(&is_closed),
    };
    tree.watch_folder(Path::new(path))?;
    tree.watch_below(Path::new(path))?;
    let thread = std::thread::Builder::new()
        .name("diff-watch".to_owned())
        .spawn(move || tree.listen(&told))
        .map_err(notify::Error::io)?;
    Ok(Box::new(EachFolder {
        is_closed,
        to_thread,
        thread: Some(thread),
    }))
}

/// Whether a folder inside the tree is passed over: it went away, or it may not be read.
fn is_passed_over(error: &notify::Error) -> bool {
    match &error.kind {
        ErrorKind::PathNotFound => true,
        ErrorKind::Io(error) => matches!(
            error.kind(),
            io::ErrorKind::NotFound
                | io::ErrorKind::PermissionDenied
                | io::ErrorKind::NotADirectory
        ),
        _ => false,
    }
}

impl<Watches: Watcher> Tree<Watches> {
    fn watch_folder(&mut self, folder: &Path) -> notify::Result<()> {
        self.watcher.watch(folder, RecursiveMode::NonRecursive)
    }

    fn is_ignored(&self, path: &Path) -> bool {
        self.translator
            .name_of(path)
            .is_none_or(|name| (self.ignore)(&name))
    }

    /// Watches every folder below this one, which has its watch. A link is not followed.
    fn watch_below(&mut self, top: &Path) -> notify::Result<()> {
        let mut waiting = vec![top.to_owned()];
        while let Some(folder) = waiting.pop() {
            if self.is_closed.load(Ordering::SeqCst) {
                return Ok(());
            }
            let entries = match fs::read_dir(&folder).map_err(notify::Error::io) {
                Ok(entries) => entries,
                Err(error) if folder != top && is_passed_over(&error) => continue,
                Err(error) => return Err(error),
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
                if !is_folder || self.is_ignored(&path) {
                    continue;
                }
                match self.watch_folder(&path) {
                    Ok(()) => waiting.push(path),
                    Err(error) if is_passed_over(&error) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(())
    }

    fn listen(mut self, told: &mpsc::Receiver<Told>) {
        while let Ok(Told::Event(event)) = told.recv() {
            if self.is_closed.load(Ordering::SeqCst) {
                return;
            }
            let appeared = match &event {
                Ok(event) if may_add_a_folder(event.kind) => event.paths.clone(),
                _ => Vec::new(),
            };
            self.translator.translate(event);
            for path in appeared {
                if let Err(error) = self.add_new(&path) {
                    let lost = node_error_of(error, &self.translator.path);
                    (self.translator.tell)(WatchEvent::Failed(lost));
                }
            }
        }
    }

    fn add_new(&mut self, path: &Path) -> notify::Result<()> {
        let is_folder = fs::symlink_metadata(path).is_ok_and(|found| found.is_dir());
        if !is_folder || path.file_name() == Some(OsStr::new("")) || self.is_ignored(path) {
            return Ok(());
        }
        match self
            .watch_folder(path)
            .and_then(|()| self.watch_below(path))
        {
            Err(error) if is_passed_over(&error) => Ok(()),
            added => added,
        }
    }
}

fn may_add_a_folder(kind: EventKind) -> bool {
    matches!(
        kind,
        EventKind::Any | EventKind::Create(_) | EventKind::Modify(ModifyKind::Name(_))
    )
}

/// Real folders. `open_each_folder` is what Linux uses, and works everywhere.
#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{Receiver, RecvTimeoutError};
    use std::time::Duration;

    type Open = fn(&str, TellWatch) -> notify::Result<Box<dyn OpenWatch>>;

    const WAYS: [Open; 2] = [
        |path, tell| open_one(path, RecursiveMode::Recursive, tell),
        |path, tell| open_each_folder(path, Arc::new(|name| name.contains("skipped")), tell),
    ];

    fn listener() -> (TellWatch, Receiver<WatchEvent>) {
        let (sender, events) = mpsc::channel();
        let tell = move |event| {
            let _ = sender.send(event);
        };
        (Arc::new(tell), events)
    }

    /// Waits for a change at this path, and leaves out the others.
    fn hears(events: &Receiver<WatchEvent>, name: &str) {
        let name = name.replace('/', std::path::MAIN_SEPARATOR_STR);
        loop {
            let event = events.recv_timeout(Duration::from_secs(10)).unwrap();
            if event == WatchEvent::Changed(name.clone()) {
                return;
            }
        }
    }

    fn folder() -> (tempfile::TempDir, PathBuf) {
        let outside = tempfile::tempdir().unwrap();
        let root = outside.path().join("project");
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::create_dir_all(root.join("skipped/deep")).unwrap();
        fs::write(root.join("src/nested/app.ts"), "one").unwrap();
        (outside, root)
    }

    #[test]
    fn hears_changes_in_a_tree_and_in_folders_that_appear() {
        for open in WAYS {
            let (_outside, root) = folder();
            let (tell, events) = listener();
            let watch = open(root.to_str().unwrap(), tell).unwrap();
            fs::write(root.join("src/nested/app.ts"), "two").unwrap();
            hears(&events, "src/nested/app.ts");
            fs::create_dir(root.join("src/late")).unwrap();
            hears(&events, "src/late");
            // The watch of a new folder comes a moment after the folder.
            let heard = (0..100).any(|round| {
                fs::write(root.join("src/late/new.ts"), round.to_string()).unwrap();
                let name = format!("src{0}late{0}new.ts", std::path::MAIN_SEPARATOR);
                let wait = Duration::from_millis(100);
                std::iter::from_fn(|| events.recv_timeout(wait).ok())
                    .any(|event| event == WatchEvent::Changed(name.clone()))
            });
            assert!(heard);
            fs::remove_file(root.join("src/nested/app.ts")).unwrap();
            hears(&events, "src/nested/app.ts");
            drop(watch);
        }
    }

    #[test]
    fn hears_changes_deep_in_a_folder_that_is_moved_in() {
        for open in WAYS {
            let (outside, root) = folder();
            fs::create_dir_all(outside.path().join("moved/deep")).unwrap();
            let (tell, events) = listener();
            let _watch = open(root.to_str().unwrap(), tell).unwrap();
            fs::rename(outside.path().join("moved"), root.join("src/moved")).unwrap();
            hears(&events, "src/moved");
            let name = ["src", "moved", "deep", "new.ts"].join(std::path::MAIN_SEPARATOR_STR);
            // The watches in it come a moment after the folder.
            let heard = (0..100).any(|round| {
                fs::write(root.join("src/moved/deep/new.ts"), round.to_string()).unwrap();
                std::iter::from_fn(|| events.recv_timeout(Duration::from_millis(100)).ok())
                    .any(|event| event == WatchEvent::Changed(name.clone()))
            });
            assert!(heard);
        }
    }

    /// What is left out is told by the parts of a name, and Windows parts them with `\\`.
    #[test]
    fn names_a_change_as_the_system_does_however_the_folder_is_named() {
        for open in WAYS {
            let (_outside, root) = folder();
            let named = root.to_str().unwrap().replace('\\', "/");
            let (tell, events) = listener();
            let _watch = open(&named, tell).unwrap();
            fs::write(root.join("src/nested/app.ts"), "two").unwrap();
            hears(&events, "src/nested/app.ts");
        }
    }

    #[test]
    fn opens_no_watch_in_what_is_left_out() {
        let (_outside, root) = folder();
        let (tell, events) = listener();
        let _watch = WAYS[1](root.to_str().unwrap(), tell).unwrap();
        fs::write(root.join("skipped/deep/x.ts"), "x").unwrap();
        fs::write(root.join("src/after.ts"), "x").unwrap();
        let mut heard = Vec::new();
        loop {
            match events.recv_timeout(Duration::from_secs(10)).unwrap() {
                WatchEvent::Changed(name) if name.ends_with("after.ts") => break,
                event => heard.push(event),
            }
        }
        let is_deep = |event: &WatchEvent| matches!(event, WatchEvent::Changed(name) if name.contains("deep"));
        assert!(!heard.iter().any(is_deep), "{heard:?}");
    }

    /// Right after it is closed, the folder can go and nothing more is told.
    #[test]
    fn frees_the_folder_when_it_is_closed() {
        for open in WAYS {
            let (_outside, root) = folder();
            let (tell, events) = listener();
            drop(open(root.to_str().unwrap(), tell).unwrap());
            // What it told before it was closed, such as of the folders made a moment ago.
            while events.try_recv().is_ok() {}
            fs::remove_dir_all(&root).unwrap();
            assert!(!root.exists());
            let end = events.recv_timeout(Duration::from_secs(10));
            assert_eq!(end, Err(RecvTimeoutError::Disconnected));
        }
    }

    #[test]
    fn says_that_a_folder_is_not_there() {
        for open in WAYS {
            let (outside, _root) = folder();
            let gone = outside.path().join("none").to_str().unwrap().to_owned();
            let (tell, _events) = listener();
            let error = open(&gone, tell)
                .map(|_| ())
                .map_err(|error| node_error_of(error, &gone));
            let expected = format!("ENOENT: no such file or directory, watch '{gone}'");
            assert_eq!(error.unwrap_err().message, expected);
        }
    }

    #[test]
    #[cfg(windows)]
    fn fails_when_the_folder_goes_away() {
        let (_outside, root) = folder();
        let (tell, events) = listener();
        let _watch = open_one(root.to_str().unwrap(), RecursiveMode::Recursive, tell).unwrap();
        fs::remove_dir_all(&root).unwrap();
        let failed = std::iter::from_fn(|| events.recv_timeout(Duration::from_secs(10)).ok())
            .find_map(|event| match event {
                WatchEvent::Failed(error) => Some(error),
                WatchEvent::Changed(_) => None,
            })
            .unwrap();
        assert_eq!(failed.code.as_deref(), Some("EPERM"));
    }

    /// The cases of `tests/unit/diff-watcher-unreadable-folder.test.ts`.
    #[test]
    #[cfg(target_os = "linux")]
    fn hears_the_rest_of_a_tree_with_a_folder_it_may_not_read() {
        use std::os::unix::fs::PermissionsExt;
        let lock = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap()
        };
        let (outside, root) = folder();
        fs::create_dir(root.join("locked")).unwrap();
        lock(&root.join("locked"), 0o000);
        if fs::read_dir(root.join("locked")).is_ok() {
            // The administrator may read everything.
            return;
        }
        fs::create_dir(outside.path().join("locked")).unwrap();
        lock(&outside.path().join("locked"), 0o000);
        std::os::unix::fs::symlink(outside.path().join("locked"), root.join("link")).unwrap();
        let (tell, events) = listener();
        let ignore: Ignore = Arc::new(|_| false);
        let _watch = open_each_folder(root.to_str().unwrap(), ignore, tell).unwrap();
        fs::create_dir(root.join("late")).unwrap();
        lock(&root.join("late"), 0o000);
        fs::write(root.join("src/nested/app.ts"), "two").unwrap();
        hears(&events, "src/nested/app.ts");
        fs::remove_file(root.join("src/nested/app.ts")).unwrap();
        hears(&events, "src/nested/app.ts");
        for path in [
            root.join("locked"),
            root.join("late"),
            outside.path().join("locked"),
        ] {
            lock(&path, 0o700);
        }
    }

    #[test]
    fn words_the_end_of_the_watches_as_node_does() {
        let error = node_error_of(notify::Error::new(ErrorKind::MaxFilesWatch), "/project");
        assert_eq!(error.code.as_deref(), Some("ENOSPC"));
        assert_eq!(
            error.message,
            "ENOSPC: System limit for number of file watchers reached, watch '/project'"
        );
    }

    #[test]
    fn words_any_other_failure_as_node_does() {
        let shut = io::Error::from(io::ErrorKind::PermissionDenied);
        let error = node_error_of(notify::Error::io(shut), "/project");
        assert_eq!(error.code.as_deref(), Some("EACCES"));
        assert_eq!(error.message, "EACCES: permission denied, watch '/project'");
        let error = node_error_of(notify::Error::generic("no reason"), "/project");
        assert_eq!(error.message, "UNKNOWN: unknown error, watch '/project'");
    }

    /// The end of the system's watch is told, and a change of the folder itself names no path inside it.
    #[test]
    fn tells_of_a_failure_and_of_paths_inside_the_folder_alone() {
        let (_outside, root) = folder();
        let (tell, events) = listener();
        let translator = Translator::new(root.to_str().unwrap(), tell);
        let at = |path: &Path| Event::new(EventKind::Any).add_path(path.to_owned());
        translator.translate(Ok(at(&root)));
        translator.translate(Ok(at(&root.with_file_name("beside"))));
        assert!(events.try_recv().is_err());
        translator.translate(Ok(at(&root.join("src"))));
        assert_eq!(events.try_recv(), Ok(WatchEvent::Changed("src".to_owned())));
        translator.translate(Err(notify::Error::new(ErrorKind::MaxFilesWatch)));
        let Ok(WatchEvent::Failed(error)) = events.try_recv() else {
            panic!("nothing was told");
        };
        assert_eq!(error.code.as_deref(), Some("ENOSPC"));
    }

    /// Windows tells of it once, and Node makes an error of that. Elsewhere the watch goes on without a word.
    #[test]
    fn a_watched_folder_that_goes_away_ends_the_watch_on_windows() {
        let (_outside, root) = folder();
        let (tell, events) = listener();
        let translator = Translator::new(root.to_str().unwrap(), tell);
        let removed = |kind, path: &Path| Event::new(EventKind::Remove(kind)).add_path(path.into());
        translator.translate(Ok(removed(RemoveKind::File, &root)));
        assert!(events.try_recv().is_err());
        translator.translate(Ok(removed(RemoveKind::Folder, &root.join("src"))));
        assert_eq!(events.try_recv(), Ok(WatchEvent::Changed("src".to_owned())));
        translator.translate(Ok(removed(RemoveKind::Folder, &root)));
        let told: Vec<_> = events.try_iter().collect();
        if cfg!(windows) {
            let lost = NodeError {
                message: "EPERM: operation not permitted, watch".to_owned(),
                code: Some("EPERM".to_owned()),
            };
            assert_eq!(told, [WatchEvent::Failed(lost)]);
        } else {
            assert_eq!(told, []);
        }
    }

    /// Notes what is watched. A folder with this name cannot be.
    struct Scripted {
        watched: Vec<String>,
        refused: Option<(&'static str, ErrorKind)>,
    }

    impl Watcher for Scripted {
        fn new<F: notify::EventHandler>(_: F, _: Config) -> notify::Result<Self> {
            Ok(Self {
                watched: Vec::new(),
                refused: None,
            })
        }

        fn watch(&mut self, path: &Path, _: RecursiveMode) -> notify::Result<()> {
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            if let Some((_, kind)) = self.refused.take_if(|(refused, _)| *refused == name) {
                return Err(notify::Error::new(kind));
            }
            self.watched.push(name);
            Ok(())
        }

        fn unwatch(&mut self, _: &Path) -> notify::Result<()> {
            Ok(())
        }

        fn kind() -> notify::WatcherKind {
            notify::WatcherKind::NullWatcher
        }
    }

    fn scripted(root: &Path, ignore: Ignore) -> (Tree<Scripted>, Receiver<WatchEvent>) {
        let (tell, events) = listener();
        let tree = Tree {
            watcher: Scripted::new(|_| {}, config()).unwrap(),
            translator: Translator::new(root.to_str().unwrap(), tell),
            ignore,
            is_closed: Arc::default(),
        };
        (tree, events)
    }

    #[test]
    fn a_folder_that_goes_away_while_the_tree_is_read_is_passed_over() {
        let (_outside, root) = folder();
        // Both folders of the root have their watch, and then the first of them goes.
        let first = std::sync::Mutex::new(None::<PathBuf>);
        let top = root.clone();
        let ignore: Ignore = Arc::new(move |name| {
            let mut first = first.lock().unwrap();
            match &*first {
                None => *first = Some(top.join(name)),
                Some(gone) if gone.exists() => fs::remove_dir_all(gone).unwrap(),
                Some(_) => {}
            }
            false
        });
        let (mut tree, _events) = scripted(&root, ignore);
        tree.watch_below(&root).unwrap();
        for name in ["src", "skipped"] {
            assert!(tree.watcher.watched.iter().any(|watched| watched == name));
        }
        // The tree itself has to be there.
        fs::remove_dir_all(&root).unwrap();
        assert!(tree.watch_below(&root).is_err());
    }

    #[test]
    fn only_a_folder_that_is_gone_or_shut_costs_no_watch_of_the_others() {
        let io_error = |kind: io::ErrorKind| ErrorKind::Io(kind.into());
        for (kind, is_passed_over) in [
            (ErrorKind::PathNotFound, true),
            (io_error(io::ErrorKind::NotFound), true),
            (io_error(io::ErrorKind::PermissionDenied), true),
            (io_error(io::ErrorKind::NotADirectory), true),
            (io_error(io::ErrorKind::StorageFull), false),
            (ErrorKind::MaxFilesWatch, false),
        ] {
            let (_outside, root) = folder();
            let (mut tree, _events) = scripted(&root, Arc::new(|_| false));
            let told = format!("{kind:?}");
            tree.watcher.refused = Some(("nested", kind));
            assert_eq!(tree.watch_below(&root).is_ok(), is_passed_over, "{told}");
            for name in ["src", "skipped"] {
                let is_watched = tree.watcher.watched.iter().any(|watched| watched == name);
                assert!(is_watched || !is_passed_over, "{told}: {name}");
            }
            assert!(
                !tree.watcher.watched.contains(&"nested".to_owned()),
                "{told}"
            );
        }
    }

    #[test]
    fn a_new_folder_that_is_shut_or_gone_already_is_no_failure() {
        for refusal in [
            ErrorKind::Io(io::ErrorKind::PermissionDenied.into()),
            ErrorKind::PathNotFound,
        ] {
            let (_outside, root) = folder();
            let made = Event::new(EventKind::Create(notify::event::CreateKind::Any));
            let (to_tree, told) = mpsc::channel();
            let made = made.add_path(root.join("src"));
            to_tree.send(Told::Event(Ok(made))).unwrap();
            to_tree.send(Told::Stop).unwrap();
            let (mut tree, events) = scripted(&root, Arc::new(|_| false));
            tree.watcher.refused = Some(("src", refusal));
            tree.listen(&told);
            let heard: Vec<_> = events.try_iter().collect();
            assert_eq!(heard, [WatchEvent::Changed("src".to_owned())]);
        }
    }

    #[test]
    fn a_new_folder_the_system_has_no_watch_for_is_told_as_a_failure() {
        let (_outside, root) = folder();
        let made = Event::new(EventKind::Create(notify::event::CreateKind::Any));
        let made = made.add_path(root.join("src"));
        let (to_tree, told) = mpsc::channel();
        to_tree.send(Told::Event(Ok(made.clone()))).unwrap();
        to_tree.send(Told::Stop).unwrap();
        let (mut tree, events) = scripted(&root, Arc::new(|_| false));
        tree.watcher.refused = Some(("nested", ErrorKind::MaxFilesWatch));
        tree.listen(&told);
        assert_eq!(events.try_recv(), Ok(WatchEvent::Changed("src".to_owned())));
        let Ok(WatchEvent::Failed(error)) = events.try_recv() else {
            panic!("nothing was told");
        };
        assert_eq!(error.code.as_deref(), Some("ENOSPC"));

        // Once it is closed, nothing that waited is told and no more folders are read.
        to_tree.send(Told::Event(Ok(made))).unwrap();
        let (mut tree, events) = scripted(&root, Arc::new(|_| false));
        tree.is_closed.store(true, Ordering::SeqCst);
        tree.watch_below(&root).unwrap();
        assert!(tree.watcher.watched.is_empty());
        tree.listen(&told);
        assert!(events.try_recv().is_err());
    }
}
