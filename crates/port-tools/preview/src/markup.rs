//! Markup that the page shows, and that no build of it has.
//!
//! `dx` 0.7.10 sends a change of markup to the page and compiles nothing. That holds only for a while, and only for what is on
//! the screen:
//!
//! - The next patch can be for a file of another crate. The page then drops all markup that it was sent, `dx` forgets it too, and the
//!   patch does not have it.
//! - A window that opens gets the last patch together with the markup, and drops the markup.
//! - A dialog that was not open yet has no place for it, and opens as it was.
//!
//! So `dx` is asked to compile the crates of the markup as soon as it was sent. A patch has all that was compiled since the
//! page. One that was begun without the markup is left out, and the one right after it brings both. Markup that comes between
//! those two can be of a crate that nobody has asked for yet, so it is asked for all of it again.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use tokio::time::Instant;

use super::front::Heard;

/// To `dx`, whatever happens in the public folder of the app needs a build. The app has no such folder.
const BUILDS: &str = "crates/app/public";
/// Something in the folder of a crate, for the build to compile that crate. `dx` watches what is in that folder when it starts,
/// and not the folder itself.
const COMPILES: &str = "src/.compile-again";

/// `dx` begins right after the patch before. After this long it has missed what it was asked.
const ASKS_AGAIN: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// Nothing is built, or something is that no markup is in danger from.
    Rest,
    /// A patch without the markup is built, and `dx` knows what comes after it.
    Asked,
    /// The patch with all of it is built.
    Compiles,
}

pub struct Uncompiled {
    checkout: PathBuf,
    /// Where the markup is, by its paths in the checkout.
    files: BTreeSet<String>,
    step: Step,
    /// When it is asked once more.
    again: Option<Instant>,
}

impl Uncompiled {
    pub fn new(checkout: PathBuf) -> Self {
        Self {
            checkout,
            files: BTreeSet::new(),
            step: Step::Rest,
            again: None,
        }
    }

    /// Goes on with what `dx` says, and `files` are those of its markup. False for a patch that no window may get.
    pub fn hears(&mut self, heard: &Heard, files: Vec<String>) -> bool {
        self.files.extend(files);
        match (heard, self.step) {
            // `dx` may take this in more than one bite, so the build that begins asks once more.
            (Heard::Markup, Step::Rest) => self.ask_again(),
            (Heard::Markup, Step::Asked) if self.again.is_some() => self.ask_again(),
            (Heard::Building, Step::Rest) if !self.files.is_empty() => {
                self.step = Step::Asked;
                self.again = None;
                self.ask();
            }
            (Heard::Building, Step::Asked) => {
                self.step = Step::Compiles;
                self.again = None;
            }
            (Heard::Patch, Step::Asked) => {
                self.again = Some(Instant::now() + ASKS_AGAIN);
                return false;
            }
            (Heard::Patch, Step::Compiles) | (Heard::Built, _) => {
                self.files.clear();
                self.rest();
            }
            // What it was asked can be lost with the build, so the next one is asked again.
            (Heard::Failed, _) => self.rest(),
            _ => {}
        }
        true
    }

    /// Whether a patch that comes now is without the markup.
    pub fn leaves_out(&self) -> bool {
        self.step == Step::Asked
    }

    pub fn asks_again_at(&self) -> Option<Instant> {
        self.again
    }

    /// Nothing is built that would bring the markup.
    pub fn ask_again(&mut self) {
        self.step = Step::Rest;
        self.again = Some(Instant::now() + ASKS_AGAIN);
        self.ask();
    }

    fn rest(&mut self) {
        self.step = Step::Rest;
        self.again = None;
    }

    /// Whatever goes wrong here is asked again later.
    fn ask(&self) {
        let crates: BTreeSet<&Path> = self
            .files
            .iter()
            .filter_map(|file| {
                let mut folders = Path::new(file).ancestors().skip(1);
                folders.find(|folder| self.checkout.join(folder).join("Cargo.toml").is_file())
            })
            .collect();
        for folder in crates {
            come_and_go(&self.checkout.join(folder).join(COMPILES));
        }
        come_and_go(&self.checkout.join(BUILDS));
    }
}

/// `dx` hears of it by its name, and no file of the checkout is touched. A folder that somebody has made stays.
fn come_and_go(folder: &Path) {
    if fs::create_dir(folder).is_ok() {
        drop(fs::remove_dir(folder));
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Receiver, channel};

    use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};

    use super::*;

    const BOARD: &str = "crates/board/src/lane.rs";
    const PANEL: &str = "crates/panel/src/tab.rs";
    /// Nobody has said anything for this long, so nothing more comes of what was just done.
    const SILENCE: Duration = Duration::from_millis(300);

    /// A checkout with two crates for screens, and somebody who hears what `dx` would: the folder of the app, the one above
    /// each other crate, and all that lies in a crate. macOS also tells of folders that were made just before the watch
    /// began, so only those of [`come_and_go`] are passed on.
    fn checkout() -> (
        tempfile::TempDir,
        Uncompiled,
        Receiver<PathBuf>,
        RecommendedWatcher,
    ) {
        let folder = tempfile::tempdir().unwrap();
        // As the system names it when it tells of a file in it.
        let at = kangentic_run_guard::plain_path(&folder.path().canonicalize().unwrap());
        for name in ["crates/app", "crates/board/src", "crates/panel/src"] {
            fs::create_dir_all(at.join(name)).unwrap();
        }
        fs::write(at.join("Cargo.toml"), "").unwrap();
        fs::write(at.join("crates/board/Cargo.toml"), "").unwrap();
        fs::write(at.join("crates/panel/Cargo.toml"), "").unwrap();
        let (tell, heard) = channel();
        let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
            // Windows tells of the folders that go at the end of a test as an error. A word that is missing before that ends the
            // wait of asked_for.
            let Ok(event) = event else { return };
            if matches!(event.kind, EventKind::Create(_) | EventKind::Remove(_)) {
                event
                    .paths
                    .into_iter()
                    .filter(|path| path.ends_with(BUILDS) || path.ends_with(COMPILES))
                    .for_each(|path| drop(tell.send(path)));
            }
        })
        .unwrap();
        for (name, mode) in [
            ("crates/app", RecursiveMode::NonRecursive),
            ("crates", RecursiveMode::NonRecursive),
            ("crates/board/src", RecursiveMode::Recursive),
            ("crates/board/Cargo.toml", RecursiveMode::Recursive),
            ("crates/panel/src", RecursiveMode::Recursive),
        ] {
            watcher.watch(&at.join(name), mode).unwrap();
        }
        let uncompiled = Uncompiled::new(at);
        (folder, uncompiled, heard, watcher)
    }

    /// The one crate that `dx` was told of, and its word to build.
    fn asked(at: &Path, heard: &Receiver<PathBuf>) -> Vec<PathBuf> {
        asked_for(1, at, heard)
    }

    /// The same for so many crates, in the order of their names, because Windows keeps none between the folders that it
    /// watches. macOS tells of one folder more than once when it came and went before. So it listens until each was
    /// named and then until nobody says any more, and counts the folders and not the words.
    fn asked_for(crates: usize, at: &Path, heard: &Receiver<PathBuf>) -> Vec<PathBuf> {
        let mut told = BTreeSet::new();
        while told.len() <= crates {
            let named = heard.recv_timeout(Duration::from_secs(10));
            told.insert(named.unwrap_or_else(|_| panic!("only {told:?} were named")));
        }
        while let Ok(named) = heard.recv_timeout(SILENCE) {
            told.insert(named);
        }
        assert!(!at.join(BUILDS).exists() && !at.join("crates/board").join(COMPILES).exists());
        assert_eq!(told.len(), crates + 1, "{told:?}");
        told.into_iter().collect()
    }

    #[test]
    fn a_patch_without_the_markup_is_left_out_and_the_next_one_has_it() {
        let (_folder, mut uncompiled, heard, _watcher) = checkout();
        let at = uncompiled.checkout.clone();
        let wanted = [at.join(BUILDS), at.join("crates/board").join(COMPILES)];
        assert!(uncompiled.hears(&Heard::Markup, vec![BOARD.to_owned()]));
        assert_eq!(
            asked(&at, &heard),
            wanted,
            "at once, and nobody has to merge more"
        );
        assert!(uncompiled.asks_again_at().is_some() && !uncompiled.leaves_out());
        assert!(uncompiled.hears(&Heard::Building, Vec::new()));
        assert_eq!(
            asked(&at, &heard),
            wanted,
            "and while it builds, when all counts as one"
        );
        assert!(uncompiled.leaves_out() && uncompiled.asks_again_at().is_none());
        assert!(!uncompiled.hears(&Heard::Patch, Vec::new()));
        assert!(uncompiled.asks_again_at().is_some());
        assert!(uncompiled.hears(&Heard::Building, Vec::new()));
        assert!(!uncompiled.leaves_out() && uncompiled.asks_again_at().is_none());
        assert!(uncompiled.hears(&Heard::Patch, Vec::new()));
        // It is compiled now, so a later patch has it.
        assert!(uncompiled.hears(&Heard::Building, Vec::new()));
        assert!(uncompiled.hears(&Heard::Patch, Vec::new()));
        assert!(heard.recv_timeout(SILENCE).is_err());
    }

    /// The patch that is left out is there, and the build that was asked for has not begun.
    #[test]
    fn markup_of_another_crate_between_two_builds_is_compiled_too() {
        let (_folder, mut uncompiled, heard, _watcher) = checkout();
        let at = uncompiled.checkout.clone();
        uncompiled.hears(&Heard::Markup, vec![BOARD.to_owned()]);
        asked(&at, &heard);
        uncompiled.hears(&Heard::Building, Vec::new());
        asked(&at, &heard);
        assert!(!uncompiled.hears(&Heard::Patch, Vec::new()));
        assert!(uncompiled.hears(&Heard::Markup, vec![PANEL.to_owned()]));
        let both = [
            at.join(BUILDS),
            at.join("crates/board").join(COMPILES),
            at.join("crates/panel").join(COMPILES),
        ];
        assert_eq!(asked_for(2, &at, &heard), both);
        // This one was asked for before, and can be without the second crate.
        uncompiled.hears(&Heard::Building, Vec::new());
        assert_eq!(asked_for(2, &at, &heard), both);
        assert!(!uncompiled.hears(&Heard::Patch, Vec::new()));
        uncompiled.hears(&Heard::Building, Vec::new());
        assert!(uncompiled.hears(&Heard::Patch, Vec::new()));
        assert!(uncompiled.files.is_empty());
    }

    #[test]
    fn a_build_that_fails_or_never_begins_loses_no_markup() {
        let (_folder, mut uncompiled, heard, _watcher) = checkout();
        let at = uncompiled.checkout.clone();
        uncompiled.hears(&Heard::Markup, vec![BOARD.to_owned()]);
        assert_eq!(asked(&at, &heard).len(), 2);
        for fails_in_the_second in [false, true] {
            uncompiled.hears(&Heard::Building, Vec::new());
            assert_eq!(asked(&at, &heard).len(), 2);
            if fails_in_the_second {
                assert!(!uncompiled.hears(&Heard::Patch, Vec::new()));
                uncompiled.hears(&Heard::Building, Vec::new());
            }
            uncompiled.hears(&Heard::Failed, Vec::new());
            assert!(!uncompiled.leaves_out());
        }
        // The repair, and `dx` misses what comes after it.
        uncompiled.hears(&Heard::Building, Vec::new());
        assert_eq!(asked(&at, &heard).len(), 2);
        assert!(!uncompiled.hears(&Heard::Patch, Vec::new()));
        uncompiled.ask_again();
        assert_eq!(asked(&at, &heard).len(), 2);
        uncompiled.hears(&Heard::Building, Vec::new());
        assert_eq!(asked(&at, &heard).len(), 2, "and once more while it builds");
        assert!(uncompiled.leaves_out());
    }

    #[test]
    fn a_whole_page_has_all_markup() {
        let (_folder, mut uncompiled, heard, _watcher) = checkout();
        let at = uncompiled.checkout.clone();
        uncompiled.hears(&Heard::Markup, vec![BOARD.to_owned()]);
        assert_eq!(asked(&at, &heard).len(), 2);
        assert!(uncompiled.hears(&Heard::Built, Vec::new()));
        assert!(uncompiled.asks_again_at().is_none());
        assert!(uncompiled.hears(&Heard::Building, Vec::new()));
        assert!(!uncompiled.leaves_out());
        assert!(heard.recv_timeout(SILENCE).is_err());
    }
}
