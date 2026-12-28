//! Live updates for what is behind the page. `dx` has the page itself.
//!
//! When a source of the program is saved, the program is built, as `cargo build` does it. Then the window is told, and it
//! puts a core of the new build in the place of the old one. The page stays as it is, and asks for its lists again. What
//! the window does by itself changes with the next restart of the app.
//!
//! Only a build of its own counts. Any other command of the app writes the same file, and can be built with other features.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};

use super::children::Builder;
use crate::core::build_of;
use crate::error::AppError;
use crate::live::beside;
use crate::place::comparable;

/// An editor writes a file in more than one step, and an agent writes more than one file.
const SETTLES: Duration = Duration::from_millis(300);

/// What a look at the sources found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// This file was saved, so the program is built.
    Building(PathBuf),
    /// The compiler has said why, and the last program stays.
    Failed,
    /// The build has another program than the one that is shown.
    NewProgram,
}

pub struct CoreUpdates {
    program: PathBuf,
    /// The build that the core was started from.
    shown: String,
    sources: HashSet<PathBuf>,
    /// The list is of the last build that worked. After one that did not, a file that it does not name can be what was missing.
    has_failed: bool,
    crates: PathBuf,
    /// `None` when the system could not say what was saved.
    saved: Receiver<Option<PathBuf>>,
    /// Tells `saved` for as long as it lives.
    _watcher: RecommendedWatcher,
    /// What was saved last, and when to build.
    due: Option<(PathBuf, Instant)>,
    build: Option<Builder>,
}

impl CoreUpdates {
    /// `program` is the one that Cargo writes, and the core runs from a copy of it.
    pub fn watch(checkout: &Path, program: PathBuf) -> io::Result<Self> {
        let (tell, saved) = channel();
        let heard = move |event: notify::Result<Event>| {
            // Fails once the other end is gone, and then nobody has to know.
            let tell = |path| drop(tell.send(path));
            match event {
                Ok(event) if !event.need_rescan() => {
                    event.paths.into_iter().map(Some).for_each(tell)
                }
                _ => tell(None),
            }
        };
        // Cargo reads the sources, and that is no change.
        let config = Config::default().with_event_kinds(EventKindMask::CORE);
        let mut watcher = RecommendedWatcher::new(heard, config).map_err(io::Error::other)?;
        let crates = checkout.join("crates");
        watcher
            .watch(&crates, RecursiveMode::Recursive)
            .map_err(io::Error::other)?;
        Ok(Self {
            // While somebody else's build writes it, there is none.
            shown: build_of(&program).unwrap_or_default(),
            sources: sources_of_all(&program),
            has_failed: false,
            crates,
            program,
            saved,
            _watcher: watcher,
            due: None,
            build: None,
        })
    }

    /// Returns at once. Called again and again while the window is open.
    pub fn look(
        &mut self,
        start: impl FnOnce() -> Result<Builder, AppError>,
    ) -> Result<Found, AppError> {
        let saved = self.saved.try_iter().filter_map(|path| match path {
            Some(path) => Some(comparable(&path)).filter(|path| self.concerns(path)),
            None => Some(self.crates.clone()),
        });
        if let Some(path) = saved.last() {
            self.due = Some((path, Instant::now() + SETTLES));
        }
        if let Some(build) = &mut self.build {
            let ended = build
                .ended()
                .map_err(AppError::io("cannot wait for a builder"));
            if matches!(ended, Ok(None)) {
                return Ok(Found::Nothing);
            }
            self.build = None;
            return Ok(self.built(ended?.is_some_and(|ended| ended.success())));
        }
        if let Some((path, _)) = self.due.take_if(|(_, when)| *when <= Instant::now()) {
            self.has_failed = true;
            self.build = Some(start()?);
            return Ok(Found::Building(path));
        }
        Ok(Found::Nothing)
    }

    /// Whether the program can be another one after this was saved.
    fn concerns(&self, path: &Path) -> bool {
        let is_new_source = || {
            path.extension().is_some_and(|end| end == "rs")
                || path
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("Cargo.toml"))
        };
        self.sources.contains(path) || (self.has_failed && is_new_source())
    }

    /// The program that Cargo has written last is the one that opens now.
    pub fn is_shown(&mut self) {
        self.has_failed = false;
        self.sources = sources_of_all(&self.program);
        self.shown = build_of(&self.program).unwrap_or_default();
    }

    fn built(&mut self, succeeded: bool) -> Found {
        self.has_failed = !succeeded;
        if !succeeded {
            return Found::Failed;
        }
        self.sources = sources_of_all(&self.program);
        // While somebody else's build writes the program, there is none.
        let newest = build_of(&self.program)
            .ok()
            .filter(|newest| *newest != self.shown);
        match newest {
            // With one more build to come, that one is shown.
            Some(newest) if self.due.is_none() => {
                self.shown = newest;
                Found::NewProgram
            }
            _ => Found::Nothing,
        }
    }
}

/// The sources of the app and of what it starts from beside itself. A change of the second alone brings no new core.
fn sources_of_all(app: &Path) -> HashSet<PathBuf> {
    let others = beside(app).flat_map(|program| sources_of(&program));
    sources_of(app).into_iter().chain(others).collect()
}

/// All that Cargo read to build the program, in every crate, as it wrote it down for `make`. A file that only the page has
/// is not among them.
fn sources_of(program: &Path) -> HashSet<PathBuf> {
    let list = fs::read_to_string(program.with_extension("d")).unwrap_or_default();
    let sources = list.split_once(": ").map_or("", |(_, sources)| sources);
    sources_in(sources)
        .map(|source| comparable(Path::new(&source)))
        .collect()
}

/// A space in a name has a backslash before it.
fn sources_in(list: &str) -> impl Iterator<Item = String> {
    let list = list.replace("\\ ", "\0");
    let names: Vec<String> = list
        .split_whitespace()
        .map(|name| name.replace('\0', " "))
        .collect();
    names.into_iter()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sources_are_read_from_the_list_of_cargo() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder
            .path()
            .join(if cfg!(windows) { "app.exe" } else { "app" });
        assert!(sources_of(&program).is_empty(), "there is no list");
        let list = if cfg!(windows) {
            "C:\\my\\ work\\app.exe: C:\\my\\ work\\one.rs C:\\Work\\two.rs\n"
        } else {
            "/my\\ work/app: /my\\ work/one.rs /Work/two.rs\n"
        };
        fs::write(program.with_extension("d"), list).unwrap();
        let sources = sources_of(&program);
        assert_eq!(sources.len(), 2);
        let two = if cfg!(windows) {
            "c:\\work\\TWO.rs"
        } else {
            "/Work/two.rs"
        };
        assert!(sources.contains(&comparable(Path::new(two))));
    }

    /// Asks until it is another answer than nothing.
    fn next(updates: &mut CoreUpdates) -> Result<Found, AppError> {
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            let found = updates.look(|| Err(AppError::ToolFailed { program: "cargo" }))?;
            if found != Found::Nothing || Instant::now() > end {
                return Ok(found);
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_saved_source_builds_and_only_that_build_brings_a_new_program() {
        let checkout = tempfile::tempdir().unwrap();
        // The system may name the folder by a short name, and Cargo writes the long one.
        let checkout = crate::core::plain_path(&checkout.path().canonicalize().unwrap());
        let source = checkout.join("crates").join("one").join("lib.rs");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, "").unwrap();
        let program = checkout.join("app");
        fs::write(&program, "first").unwrap();
        let list = format!("{}: {}\n", program.display(), source.display()).replace("\\ ", "\\\\ ");
        fs::write(program.with_extension("d"), list).unwrap();

        let mut updates = CoreUpdates::watch(&checkout, program.clone()).unwrap();
        fs::write(source.with_file_name("page.rs"), "of the page").unwrap();
        fs::write(&program, "of another command").unwrap();
        std::thread::sleep(SETTLES * 3);
        let nothing = updates.look(|| Err(AppError::NoCheckout)).unwrap();
        assert_eq!(
            nothing,
            Found::Nothing,
            "neither is a change of the program"
        );

        fs::write(&source, "changed").unwrap();
        assert!(next(&mut updates).is_err(), "it asked for a build");
        assert_eq!(updates.built(false), Found::Failed);
        // The one that the failed build was missing, which no list names yet.
        fs::write(source.with_file_name("missing.rs"), "").unwrap();
        assert!(next(&mut updates).is_err(), "it asked for a build again");
        fs::write(&program, "of its own build").unwrap();
        assert_eq!(updates.built(true), Found::NewProgram);
        assert_eq!(updates.built(true), Found::Nothing, "it is told once");

        // The hook program has a list of its own, and the core stays when only that one changed.
        let hook = source.with_file_name("hook.rs");
        fs::write(&hook, "").unwrap();
        for other in beside(&program) {
            let list = format!("{}: {}\n", other.display(), hook.display()).replace("\\ ", "\\\\ ");
            fs::write(other.with_extension("d"), list).unwrap();
        }
        assert_eq!(updates.built(true), Found::Nothing);
        fs::write(&hook, "changed").unwrap();
        assert!(
            next(&mut updates).is_err(),
            "it asked for a build of the hook program"
        );
        assert_eq!(updates.built(true), Found::Nothing, "the app is the same");

        fs::write(&program, "of its own build, again").unwrap();
        updates.due = Some((source, Instant::now()));
        assert_eq!(updates.built(true), Found::Nothing, "one more is to come");
    }
}
