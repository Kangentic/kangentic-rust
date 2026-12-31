//! What previews have built, for the next one to start with: the page and the program.
//!
//! Each worktree keeps the last one of its own. The last few of all worktrees lie on a shelf that they share, so a new worktree
//! opens its window with what another one has built. What was made from the very same sources is as good as its own. Else the
//! closest is taken, and the preview builds the right one behind the window.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::kept_page::{Contents, Found, Kept, MadeFrom, Part, parts_of};

/// Two worktrees are worked in at once, and `main` moves on beside them. A page and a program have some 250 MB each.
const MOST: usize = 3;

/// How the folder of one that is being written begins.
const UNFINISHED: &str = "part-";
/// Nobody writes that long.
const GIVEN_UP: Duration = Duration::from_secs(60 * 60);

/// One kind of thing, in the worktree's own place and on the shelf of all.
pub struct Shelf {
    own: Kept,
    shared: PathBuf,
    /// The file without which one is none.
    needs: &'static str,
}

impl Shelf {
    pub fn new(own: PathBuf, shared: PathBuf, needs: &'static str) -> Self {
        Self {
            own: Kept::new(own, needs),
            shared,
            needs,
        }
    }

    /// The one that is made from these sources, or else the closest one. It is the worktree's own from then on, so nobody takes it
    /// away while it is used.
    pub fn best(&self, checkout: &Path, tools: &str) -> Option<Found> {
        let mut contents = Contents::of(checkout);
        let own = self.own.find(&mut contents, tools);
        if own.as_ref().is_some_and(Found::is_exact) {
            return own;
        }
        let shared = self.entries().into_iter().filter_map(|(folder, _)| {
            let kept = Kept::new(folder, self.needs);
            kept.find(&mut contents, tools)
        });
        let closest = shared.min_by_key(|found| found.differs.len());
        let Some(closest) = closest.filter(|found| {
            let is_closer = |own: &Found| found.differs.len() < own.differs.len();
            own.as_ref().is_none_or(is_closer)
        }) else {
            return own;
        };
        let taken = self.take(&closest);
        if taken.is_ok() || self.is_whole(&closest) {
            // Without room for it here, it is used from where it is.
            return Some(taken.unwrap_or(closest));
        }
        own
    }

    /// Makes one of the shelf the worktree's own. Another preview can take it off the shelf meanwhile. So it comes beside the own one
    /// first, and in its place only when all of it was there.
    fn take(&self, one: &Found) -> io::Result<Found> {
        let beside = self.unfinished();
        let copy = Kept::new(beside.clone(), self.needs);
        let taken = parts_of(&one.folder, |_| true)
            .and_then(|parts| copy.keep(&one.id, &parts, &one.made_from))
            .and_then(|folder| {
                if !self.is_whole(one) {
                    return Err(io::ErrorKind::NotFound.into());
                }
                self.own
                    .keep(&one.id, &parts_of(&folder, |_| true)?, &one.made_from)
            });
        // A later `make_room` takes what stays, once it is old.
        let _ = fs::remove_dir_all(beside);
        Ok(Found {
            folder: taken?,
            ..one.clone()
        })
    }

    fn unfinished(&self) -> PathBuf {
        self.shared
            .join(format!("{UNFINISHED}{}", uuid::Uuid::new_v4()))
    }

    /// Whoever takes one off the shelf takes its list away first.
    fn is_whole(&self, one: &Found) -> bool {
        let place = one.folder.parent().map(Path::to_owned);
        place.is_some_and(|place| Kept::new(place, self.needs).written().is_some())
    }

    /// Keeps this one, here and for the others.
    pub fn keep(&self, id: &str, parts: &[Part], made_from: &MadeFrom) -> io::Result<()> {
        let folder = self.own.keep(id, parts, made_from)?;
        let place = self.shared.join(id);
        if !place.exists() {
            let unfinished = self.unfinished();
            let kept = parts_of(&folder, |_| true)
                .and_then(|parts| {
                    Kept::new(unfinished.clone(), self.needs).keep(id, &parts, made_from)
                })
                .and_then(|_| fs::rename(&unfinished, &place));
            if kept.is_err() {
                // A later `make_room` takes what stays, once it is old.
                let _ = fs::remove_dir_all(&unfinished);
                // Another worktree can have been first with the same one.
                if !place.exists() {
                    kept?;
                }
            }
        }
        self.make_room();
        Ok(())
    }

    /// From now on this one is none, here and for the others.
    pub fn forget(&self, id: &str) {
        self.own.forget();
        Kept::new(self.shared.join(id), self.needs).forget();
    }

    /// All that are whole, the newest first.
    fn entries(&self) -> Vec<(PathBuf, SystemTime)> {
        let folders = fs::read_dir(&self.shared).into_iter().flatten().flatten();
        let mut entries: Vec<_> = folders
            .filter(|entry| !entry.file_name().to_string_lossy().starts_with(UNFINISHED))
            .filter_map(|entry| {
                let folder = entry.path();
                let written = Kept::new(folder.clone(), self.needs).written()?;
                Some((folder, written))
            })
            .collect();
        entries.sort_by_key(|(_, written)| std::cmp::Reverse(*written));
        entries
    }

    /// Takes away the oldest. A file of one that is in use stays, and goes the next time.
    fn make_room(&self) {
        let stays: Vec<PathBuf> = self
            .entries()
            .into_iter()
            .take(MOST)
            .map(|(folder, _)| folder)
            .collect();
        for entry in fs::read_dir(&self.shared).into_iter().flatten().flatten() {
            let folder = entry.path();
            let is_young = || {
                let written = entry.metadata().and_then(|about| about.modified());
                written.is_ok_and(|written| written.elapsed().unwrap_or_default() < GIVEN_UP)
            };
            let is_unfinished = entry.file_name().to_string_lossy().starts_with(UNFINISHED);
            if !(stays.contains(&folder) || is_unfinished && is_young()) {
                Kept::new(folder.clone(), self.needs).forget();
                // One that is in use stays, and goes the next time.
                let _ = fs::remove_dir_all(&folder);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    const TOOLS: &str = "a compiler";

    /// Two worktrees with the same sources, and the shelf between them, with how many builds it got.
    struct Port(tempfile::TempDir, Cell<u64>);

    impl Port {
        fn new() -> Self {
            let port = Self(tempfile::tempdir().unwrap(), Cell::new(0));
            for worktree in ["1", "2"] {
                port.write(worktree, "one", "one");
                port.write(worktree, "two", "two");
            }
            port
        }

        fn at(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn write(&self, worktree: &str, name: &str, text: &str) {
            let file = self
                .at(worktree)
                .join("crates")
                .join(name)
                .join("src")
                .join("lib.rs");
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn shelf(&self, worktree: &str) -> Shelf {
            Shelf::new(
                self.at(&format!("{worktree}-kept")),
                self.at("shared"),
                "app",
            )
        }

        fn build(&self, worktree: &str, id: &str) {
            let program = self.at(&format!("{id}.built"));
            fs::write(&program, id).unwrap();
            let checkout = self.at(worktree);
            let sources = ["one", "two"].map(|name| {
                checkout
                    .join("crates")
                    .join(name)
                    .join("src")
                    .join("lib.rs")
            });
            let made_from = MadeFrom::read(&mut Contents::of(&checkout), &sources, TOOLS);
            let part = Part {
                from: program,
                name: "app".into(),
                is_final: false,
            };
            self.shelf(worktree).keep(id, &[part], &made_from).unwrap();
            // Two builds in a row can get one time from Linux.
            self.1.set(self.1.get() + 1);
            let time = SystemTime::UNIX_EPOCH + Duration::from_secs(self.1.get());
            for entry in fs::read_dir(self.at("shared").join(id)).unwrap() {
                let path = entry.unwrap().path();
                if path.is_file() {
                    let file = fs::File::options().write(true).open(path).unwrap();
                    file.set_modified(time).unwrap();
                }
            }
        }

        /// What it holds, and how many files differ.
        fn best(&self, worktree: &str) -> Option<(String, usize)> {
            let found = self.shelf(worktree).best(&self.at(worktree), TOOLS)?;
            assert_eq!(
                fs::read_to_string(found.folder.join("app")).unwrap(),
                found.id
            );
            assert!(
                found
                    .folder
                    .starts_with(self.at(&format!("{worktree}-kept")))
            );
            Some((found.id, found.differs.len()))
        }
    }

    #[test]
    fn a_new_worktree_takes_what_another_one_has_built() {
        let port = Port::new();
        assert_eq!(port.best("2"), None);
        port.build("1", "a");
        assert_eq!(port.best("2"), Some(("a".to_owned(), 0)));
        // It is its own now.
        fs::remove_dir_all(port.at("shared")).unwrap();
        assert_eq!(port.best("2"), Some(("a".to_owned(), 0)));
    }

    #[test]
    fn the_closest_one_is_taken_when_none_is_right() {
        let port = Port::new();
        port.build("1", "a");
        port.write("1", "one", "of the first worktree");
        port.build("1", "b");
        port.write("1", "two", "of the first worktree");
        port.build("1", "c");
        port.write("2", "two", "of the second");
        assert_eq!(port.best("2"), Some(("a".to_owned(), 1)));
        port.write("2", "one", "of the first worktree");
        assert_eq!(
            port.best("2"),
            Some(("c".to_owned(), 1)),
            "closer than its own, and the newest of two"
        );
        port.build("2", "d");
        assert_eq!(port.best("2"), Some(("d".to_owned(), 0)));
    }

    /// It is taken off the shelf while this worktree takes it.
    #[test]
    fn one_that_goes_meanwhile_does_not_cost_the_own_one() {
        let port = Port::new();
        port.build("1", "a");
        let shelf = port.shelf("2");
        let shared = Kept::new(port.at("shared").join("a"), "app");
        let found = shared
            .find(&mut Contents::of(&port.at("2")), TOOLS)
            .unwrap();
        port.write("2", "one", "of the second");
        port.build("2", "b");
        shared.forget();
        assert!(shelf.take(&found).is_err());
        assert_eq!(port.best("2"), Some(("b".to_owned(), 0)));
        assert_eq!(
            fs::read_dir(port.at("shared")).unwrap().count(),
            2,
            "nothing half is left"
        );
    }

    #[test]
    fn one_that_was_forgotten_is_taken_by_nobody() {
        let port = Port::new();
        port.build("1", "a");
        port.shelf("1").forget("a");
        assert_eq!(port.best("1"), None);
        assert_eq!(port.best("2"), None);
    }

    #[test]
    fn the_shelf_holds_only_the_last_ones() {
        let port = Port::new();
        for number in 0..MOST + 2 {
            port.write("1", "one", &format!("change {number}"));
            port.build("1", &number.to_string());
        }
        let mut left: Vec<_> = fs::read_dir(port.at("shared"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        left.sort();
        assert_eq!(left, ["2", "3", "4"]);
    }
}
