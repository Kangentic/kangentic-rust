//! What is saved in the checkout while a preview runs.
//!
//! One watcher for the page and the program, so both hear of a save at the same moment. It goes by what is in a file: a
//! formatter, a rebase or an agent often writes one as it was, and that changes nothing on the screen.

use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant, SystemTime};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use super::kept_page::{MADE_BY_A_TOOL, OF_ALL, add_all_in, name_in, read_contents};

/// An editor writes a file in more than one step, and an agent writes more than one file.
pub const SETTLES: Duration = Duration::from_millis(300);
/// Git writes the files of a merge one after the other.
pub const MERGE_SETTLES: Duration = Duration::from_secs(2);

/// The system can tell of a save this long after it. It takes some milliseconds.
pub(super) const TOLD_LATE: Duration = Duration::from_secs(1);

const CRATES: &str = "crates";
/// Holds one file of `OF_ALL`. Not every checkout has it.
const SETTINGS: &str = ".cargo";

/// Folders of a crate that no program and no page is built from.
const NOT_WATCHED: [&str; 5] = ["fixtures", "tests", "examples", "benches", "target"];
/// Holds a whole page.
const BUILT_PAGE: &str = "crates/app/screens";

pub struct Saves {
    checkout: PathBuf,
    /// What is in each file, by its path in the checkout.
    known: BTreeMap<String, Option<String>>,
    /// What was saved, and when that was heard. `None` when the system could not say what it was.
    heard: Receiver<(Option<PathBuf>, Instant)>,
    /// Tells `heard` for as long as it lives.
    _watcher: RecommendedWatcher,
    due: BTreeSet<String>,
    /// Since when all is heard, and until when a file that was heard can be from before `known` was read. Such a one counts as
    /// changed whatever is in it.
    from: SystemTime,
    early_until: Instant,
    early: BTreeSet<String>,
    misses_early: bool,
    misses_some: bool,
    settled: Option<Instant>,
    settles: Duration,
    /// The last look had one file that was written, and no other one that somebody wrote as it was.
    is_alone: bool,
}

impl Saves {
    /// Hears every save from now on. [`Self::begin`] comes before the first look.
    pub fn watch(checkout: &Path, settles: Duration) -> io::Result<Self> {
        let from = SystemTime::now();
        // As the system names it when it tells of a file in it.
        let checkout = kangentic_core::plain_path(&checkout.canonicalize()?);
        let (tell, heard) = channel();
        let tell_all = move |event: notify::Result<Event>| {
            // Fails once the other end is gone, and then nobody has to know.
            let tell = |path| drop(tell.send((path, Instant::now())));
            match event {
                Ok(event) if !event.need_rescan() => {
                    event.paths.into_iter().map(Some).for_each(tell)
                }
                _ => tell(None),
            }
        };
        // Cargo reads the sources, and that is no change.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(tell_all, config).map_err(io::Error::other)?;
        let folders = [
            (checkout.join(CRATES), RecursiveMode::Recursive),
            (checkout.clone(), RecursiveMode::NonRecursive),
        ];
        for (folder, mode) in folders {
            watcher.watch(&folder, mode).map_err(io::Error::other)?;
        }
        let settings = checkout.join(SETTINGS);
        if settings.is_dir() {
            watcher
                .watch(&settings, RecursiveMode::NonRecursive)
                .map_err(io::Error::other)?;
        }
        Ok(Self {
            checkout,
            known: BTreeMap::new(),
            heard,
            _watcher: watcher,
            due: BTreeSet::new(),
            from,
            early_until: Instant::now(),
            early: BTreeSet::new(),
            misses_early: false,
            misses_some: false,
            settled: None,
            settles,
            is_alone: false,
        })
    }

    /// What is in all files of the checkout now, for [`Self::begin`].
    pub fn contents_of(checkout: &Path) -> BTreeMap<String, Option<String>> {
        read_contents(checkout, all_in(checkout))
    }

    /// A save counts from here on when it changes one of these. What was saved while they were read, or while others read the
    /// sources beside that, counts too.
    pub fn begin(&mut self, known: BTreeMap<String, Option<String>>) {
        self.known = known;
        self.early_until = Instant::now() + TOLD_LATE;
    }

    /// The files that have changed since the last call, by their paths in the checkout. Nothing while more are written.
    pub fn look(&mut self) -> Vec<String> {
        for (path, at) in self.heard.try_iter() {
            let is_early = at <= self.early_until;
            match path {
                Some(path) => {
                    let name = name_in(&self.checkout, &path).filter(|name| is_watched(name));
                    let Some(name) = name else { continue };
                    if is_early {
                        self.early.insert(name.clone());
                    }
                    self.due.insert(name);
                }
                None => {
                    self.misses_early |= is_early;
                    self.misses_some = true;
                }
            }
            self.settled = Some(Instant::now() + self.settles);
        }
        if self.settled.is_none_or(|settled| settled > Instant::now()) {
            return Vec::new();
        }
        self.settled = None;
        let mut names = std::mem::take(&mut self.due);
        let is_there = |name: &&String| self.checkout.join(name).is_file();
        self.is_alone = !self.misses_some && names.iter().filter(is_there).count() == 1;
        if std::mem::take(&mut self.misses_some) {
            names = all_in(&self.checkout);
            names.extend(self.known.keys().cloned());
        }
        let mut early = std::mem::take(&mut self.early);
        if std::mem::take(&mut self.misses_early) {
            let saved = |name: &&String| {
                let about = self.checkout.join(name).metadata();
                about.is_ok_and(|about| about.modified().is_ok_and(|saved| saved >= self.from))
            };
            early.extend(names.iter().filter(saved).cloned());
        }
        // Of a new folder the system tells at once, and not always of what was in it by then.
        let folders: Vec<String> = names
            .iter()
            .filter(|name| self.checkout.join(name).is_dir())
            .cloned()
            .collect();
        for folder in folders {
            names.remove(&folder);
            add_all_in(&self.checkout, &self.checkout.join(folder), &mut names);
            names.retain(|name| is_watched(name));
        }
        let mut changed = Vec::new();
        for (name, now) in read_contents(&self.checkout, names) {
            let before = self.known.insert(name.clone(), now.clone());
            if before.flatten() != now || early.contains(&name) {
                changed.push(name);
            }
        }
        changed
    }

    /// Whether what the last look gave is all that was written.
    pub fn is_alone(&self) -> bool {
        self.is_alone
    }

    /// Whether something was saved that the next calls of [`Self::look`] may still give.
    pub fn is_settling(&self) -> bool {
        self.settled.is_some()
    }
}

fn is_watched(name: &str) -> bool {
    if OF_ALL.contains(&name) {
        return true;
    }
    name.starts_with("crates/") && name.split('/').count() > 2 && !is_left_out(name)
}

/// A file or a folder that changes nothing on the screen by itself.
fn is_left_out(name: &str) -> bool {
    let mut of_the_crate = name.split('/').take_while(|part| *part != "src");
    name == MADE_BY_A_TOOL
        || Path::new(name).starts_with(BUILT_PAGE)
        || of_the_crate.any(|part| NOT_WATCHED.contains(&part))
}

fn all_in(checkout: &Path) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = OF_ALL.map(str::to_owned).into();
    let mut folders = vec![checkout.join(CRATES)];
    while let Some(folder) = folders.pop() {
        for inside in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let name = name_in(checkout, &inside.path()).filter(|name| !is_left_out(name));
            let Some(name) = name else { continue };
            if inside.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(inside.path());
            } else if is_watched(&name) {
                names.insert(name);
            }
        }
    }
    names
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    /// All that is saved from now on is heard after what is there was read.
    fn watched(checkout: &Path) -> Saves {
        let mut saves = Saves::watch(checkout, SETTLES).unwrap();
        saves.begin(Saves::contents_of(checkout));
        saves.early_until = Instant::now();
        saves
    }

    fn next(saves: &mut Saves) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            let changed = saves.look();
            if !changed.is_empty() {
                return changed;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Vec::new()
    }

    /// For long enough that a change would have been told.
    fn is_quiet(saves: &mut Saves) -> bool {
        let end = Instant::now() + SETTLES * 4;
        while Instant::now() < end {
            if !saves.look().is_empty() {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        !saves.is_settling()
    }

    fn checkout() -> (tempfile::TempDir, impl Fn(&str, &str)) {
        let folder = tempfile::tempdir().unwrap();
        let at = folder.path().to_owned();
        let write = move |name: &str, text: &str| {
            let file = at.join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        };
        write("Cargo.toml", "one");
        write("crates/screen/src/card.rs", "one");
        write("crates/screen/src/lane.rs", "one");
        (folder, write)
    }

    #[test]
    fn tells_what_is_another_and_nothing_of_a_file_as_it_was() {
        let (folder, write) = checkout();
        write(".cargo/config.toml", "one");
        let mut saves = watched(folder.path());
        write("crates/screen/src/card.rs", "one");
        write("crates/screen/tests/one.rs", "a test");
        write("crates/renderer/kit/styles/built.css", "of Tailwind");
        write("notes.txt", "of nobody");
        assert!(is_quiet(&mut saves));
        write("crates/screen/src/card.rs", "two");
        write("crates/screen/src/lane.rs", "two");
        assert_eq!(
            next(&mut saves),
            ["crates/screen/src/card.rs", "crates/screen/src/lane.rs"]
        );
        for name in [
            "Cargo.toml",
            ".cargo/config.toml",
            "rust-toolchain.toml",
            "crates/screen/Cargo.toml",
            "crates/screen/src/new/part.rs",
        ] {
            write(name, "two");
            assert_eq!(next(&mut saves), [name]);
        }
        write("crates/screen/src/card.rs", "three");
        assert_eq!(next(&mut saves), ["crates/screen/src/card.rs"]);
        assert!(saves.is_alone());
        write("crates/screen/src/card.rs", "four");
        write("crates/screen/src/lane.rs", "two");
        assert_eq!(next(&mut saves), ["crates/screen/src/card.rs"]);
        assert!(!saves.is_alone(), "the other one was written as it was");
        fs::remove_file(folder.path().join("crates/screen/src/lane.rs")).unwrap();
        assert_eq!(next(&mut saves), ["crates/screen/src/lane.rs"]);
    }

    /// Git writes them one after the other, and the merge is told once it is whole.
    #[test]
    fn the_files_of_a_merge_come_together() {
        let (folder, write) = checkout();
        let mut saves = watched(folder.path());
        saves.settles = SETTLES * 3;
        let files = ["a", "b", "c"].map(|name| format!("crates/screen/src/{name}.rs"));
        for name in &files {
            write(name, "new");
            // Longer than an editor is given.
            let end = Instant::now() + SETTLES * 3 / 2;
            while Instant::now() < end {
                assert!(saves.look().is_empty(), "it is half there");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        assert_eq!(next(&mut saves), files);
    }

    #[test]
    fn watches_what_the_app_is_built_from_wherever_a_crate_lies() {
        for name in [
            "Cargo.lock",
            "crates/screen/Cargo.toml",
            "crates/screen/src/tests/card.rs",
            "crates/deep/screens/src/card.rs",
            "crates/deep/screens/styles/app.css",
        ] {
            assert!(is_watched(name), "{name}");
        }
        for name in [
            "notes.txt",
            "crates/screen",
            "crates/screen/tests/one.rs",
            "crates/deep/screen/fixtures/src/one.json",
            "crates/app/screens/index.html",
            MADE_BY_A_TOOL,
        ] {
            assert!(!is_watched(name), "{name}");
        }
    }

    /// The sources are read to find the right page and program, and somebody saves one right after that. When `known` is read
    /// it is there already.
    #[test]
    fn a_save_while_the_sources_are_read_counts() {
        let (folder, write) = checkout();
        let mut saves = Saves::watch(folder.path(), SETTLES).unwrap();
        write("crates/screen/src/card.rs", "two");
        fs::remove_file(folder.path().join("crates/screen/src/lane.rs")).unwrap();
        saves.begin(Saves::contents_of(folder.path()));
        // The first look can come much later.
        std::thread::sleep(TOLD_LATE + SETTLES);
        // macOS also tells a new watch of what was written right before it, here the files of the checkout.
        let saved = next(&mut saves);
        for name in ["crates/screen/src/card.rs", "crates/screen/src/lane.rs"] {
            assert!(saved.iter().any(|one| one == name), "{name} in {saved:?}");
        }
        write("crates/screen/src/card.rs", "two");
        assert!(is_quiet(&mut saves), "later on only a change counts");

        // The system told only that there was something.
        let (tell, heard) = channel();
        saves.heard = heard;
        saves.from = SystemTime::now() - SETTLES;
        write("crates/screen/src/card.rs", "two");
        saves.early_until = Instant::now() + SETTLES;
        tell.send((None, Instant::now())).unwrap();
        assert_eq!(next(&mut saves), ["crates/screen/src/card.rs"]);
    }

    /// Windows loses events when many files are written at once, as in a rebase.
    #[test]
    fn finds_by_itself_what_the_system_did_not_tell() {
        let (folder, write) = checkout();
        let mut saves = watched(folder.path());
        let (tell, heard) = channel();
        saves.heard = heard;
        write("crates/screen/src/lane.rs", "two");
        write("crates/screen/src/new.rs", "two");
        fs::remove_file(folder.path().join("crates/screen/src/card.rs")).unwrap();
        tell.send((None, Instant::now())).unwrap();
        assert!(saves.look().is_empty() && saves.is_settling());
        let expected = ["card", "lane", "new"].map(|name| format!("crates/screen/src/{name}.rs"));
        assert_eq!(next(&mut saves), expected);
    }
}
