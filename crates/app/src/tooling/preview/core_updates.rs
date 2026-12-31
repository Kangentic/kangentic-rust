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

use kangentic_core::{build_of, plain_path};

use super::children::Builder;
use crate::error::AppError;
use crate::place::comparable;
use crate::tooling::live::{beside, browser};

/// A build of the program that was started.
pub trait Build {
    /// Whether it worked, once it has ended.
    fn ended(&mut self) -> io::Result<Option<bool>>;
}

impl Build for Builder {
    fn ended(&mut self) -> io::Result<Option<bool>> {
        Ok(Self::ended(self)?.map(|ended| ended.success()))
    }
}

/// What a look at the program found.
#[derive(Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    /// The program is built, and this is why.
    Building(String),
    /// The compiler has said why, and the last program stays.
    Failed,
    /// It is built, and is the one that is shown already.
    Same,
    /// The build has another program than the one that is shown.
    NewProgram,
}

pub struct CoreUpdates {
    program: PathBuf,
    /// The build that the core was started from. None when that core did not answer.
    shown: Option<String>,
    /// The last one that worked, or the one that the preview was started from.
    newest: String,
    sources: HashSet<PathBuf>,
    /// The list is of the last build that worked. After one that did not, a file that it does not name can be what was missing.
    has_failed: bool,
    /// Why it has to be built.
    due: Option<String>,
    build: Option<Box<dyn Build>>,
}

impl CoreUpdates {
    /// `program` is the one that Cargo writes, and `shown` the build that the core runs. Where Cargo has written none yet,
    /// `sources` says what it is made from.
    pub fn new(program: PathBuf, shown: String, sources: Vec<PathBuf>) -> Self {
        let mut listed = sources_of_all(&program);
        listed.extend(sources.iter().map(|source| comparable(source)));
        Self {
            newest: shown.clone(),
            shown: Some(shown),
            sources: listed,
            has_failed: false,
            program,
            due: None,
            build: None,
        }
    }

    /// Whether the program that Cargo wrote is the one that runs, and none of its sources was saved after it.
    pub fn runs_what_is_saved(&self) -> bool {
        let saved = |file: &Path| fs::metadata(file).and_then(|about| about.modified());
        let is_it = build_of(&self.program).is_ok_and(|built| built == self.newest);
        is_it
            && !self.sources.is_empty()
            && saved(&self.program).is_ok_and(|built| {
                self.sources
                    .iter()
                    .all(|source| saved(source).is_ok_and(|saved| saved <= built))
            })
    }

    /// Whether the program can be another one after this file was saved. The next look builds it then.
    pub fn saved(&mut self, path: &Path, name: &str) -> bool {
        let is_new_source = || name.ends_with(".rs") || name.ends_with("Cargo.toml");
        let is_of_all = ["Cargo.toml", "Cargo.lock"].contains(&name);
        let concerns =
            is_of_all || self.sources.contains(&comparable(path)) || self.is_manifest(path, name);
        if concerns || (self.has_failed && is_new_source()) {
            self.due = Some(format!("{name} was saved"));
        }
        concerns
    }

    /// Cargo names no manifest in its list.
    fn is_manifest(&self, path: &Path, name: &str) -> bool {
        name.ends_with("Cargo.toml")
            && path.parent().is_some_and(|folder| {
                let folder = comparable(folder);
                self.sources
                    .iter()
                    .any(|source| source.starts_with(&folder))
            })
    }

    /// The next look builds it, whether something was saved or not.
    pub fn build_because(&mut self, why: String) {
        self.due = Some(why);
    }

    /// Something was saved that no build has yet.
    pub fn is_due(&self) -> bool {
        self.due.is_some()
    }

    /// A build runs, or is about to.
    pub fn is_at_work(&self) -> bool {
        self.build.is_some() || self.due.is_some()
    }

    /// Returns at once. Called again and again while the window is open. Without `may_start` what is due stays due.
    pub fn look(
        &mut self,
        may_start: bool,
        start: impl FnOnce() -> Result<Box<dyn Build>, AppError>,
    ) -> Result<Found, AppError> {
        if let Some(build) = &mut self.build {
            let ended = build
                .ended()
                .map_err(AppError::io("cannot wait for a builder"));
            if matches!(ended, Ok(None)) {
                return Ok(Found::Nothing);
            }
            self.build = None;
            return Ok(self.built(ended? == Some(true)));
        }
        if may_start && let Some(why) = self.due.take() {
            self.has_failed = true;
            self.build = Some(start()?);
            return Ok(Found::Building(why));
        }
        Ok(Found::Nothing)
    }

    /// The window opens with this build. Cargo can have written another one since, or none yet.
    pub fn is_shown(&mut self, build: String) {
        self.shown = Some(build);
    }

    /// The core of the last build does not answer. So the next build is a new one, whatever is in it.
    pub fn nothing_is_shown(&mut self) {
        self.shown = None;
    }

    pub fn newest(&self) -> &str {
        &self.newest
    }

    /// Whether this build has all that was saved.
    pub fn is_newest(&self, build: &str) -> bool {
        !self.is_at_work() && !self.has_failed && self.newest == build
    }

    /// The last build did not work, or could not even start.
    pub fn has_failed(&self) -> bool {
        self.has_failed && self.build.is_none()
    }

    fn built(&mut self, succeeded: bool) -> Found {
        self.has_failed = !succeeded;
        if !succeeded {
            return Found::Failed;
        }
        self.sources = sources_of_all(&self.program);
        if self.due.is_some() {
            // One more build is to come, and that one is shown.
            return Found::Nothing;
        }
        let Ok(newest) = build_of(&self.program) else {
            // While somebody else's build writes the program, there is none.
            self.due = Some("another build has taken its program away".to_owned());
            return Found::Nothing;
        };
        self.newest.clone_from(&newest);
        if self.shown.as_ref() == Some(&newest) {
            return Found::Same;
        }
        self.shown = Some(newest);
        Found::NewProgram
    }
}

/// The sources of the app and of what it starts from beside itself, its browser too. A change of the others alone brings no new
/// core.
fn sources_of_all(app: &Path) -> HashSet<PathBuf> {
    let others = beside(app).flat_map(|program| sources_of(&program));
    let of_browser = browser::code(app).map(|source| comparable(&source));
    sources_of(app)
        .into_iter()
        .chain(others)
        .chain(of_browser)
        .collect()
}

/// All that Cargo read to build the program, in every crate, as it wrote it down for `make`. A file that only the page has
/// is not among them.
fn sources_of(program: &Path) -> HashSet<PathBuf> {
    named_in(&program.with_extension("d"))
        .map(|source| comparable(&source))
        .collect()
}

/// The files that such a list names, as Cargo wrote them.
pub fn named_in(list: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let list = fs::read_to_string(list).unwrap_or_default();
    let sources = list.split_once(": ").map_or("", |(_, sources)| sources);
    sources_in(sources).map(|source| plain_path(Path::new(&source)))
}

/// A space in a name has a backslash before it.
fn sources_in(list: &str) -> impl Iterator<Item = String> + use<> {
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

    #[test]
    fn a_saved_source_builds_and_only_that_build_brings_a_new_program() {
        let checkout = tempfile::tempdir().unwrap();
        let checkout = checkout.path();
        let source = checkout
            .join("crates")
            .join("one")
            .join("src")
            .join("lib.rs");
        fs::create_dir_all(source.parent().unwrap()).unwrap();
        fs::write(&source, "").unwrap();
        let program = checkout.join("app");
        fs::write(&program, "first").unwrap();
        let list = |of: &Path, source: &Path| {
            let text = format!("{}: {}\n", of.display(), source.display()).replace("\\ ", "\\\\ ");
            fs::write(of.with_extension("d"), text).unwrap();
        };
        list(&program, &source);

        let first = build_of(&program).unwrap();
        let mut updates = CoreUpdates::new(program.clone(), first.clone(), Vec::new());
        assert!(updates.runs_what_is_saved());
        let of_an_earlier = CoreUpdates::new(program.clone(), "earlier".to_owned(), Vec::new());
        assert!(!of_an_earlier.runs_what_is_saved());
        let of_another =
            CoreUpdates::new(checkout.join("not-built-yet"), first, vec![source.clone()])
                .saved(&source, "lib.rs");
        assert!(of_another, "what the kept program was made from counts too");
        let refuses = || Err(AppError::ToolFailed { program: "cargo" });
        fs::write(&program, "of another command").unwrap();
        assert!(!updates.saved(&source.with_file_name("page.rs"), "crates/one/src/page.rs"));
        assert!(!updates.saved(
            &checkout.join("crates/two/Cargo.toml"),
            "crates/two/Cargo.toml"
        ));
        assert_eq!(updates.look(true, refuses).unwrap(), Found::Nothing);
        for (path, name) in [
            (source.clone(), "crates/one/src/lib.rs"),
            (
                checkout.join("crates/one/Cargo.toml"),
                "crates/one/Cargo.toml",
            ),
            (checkout.join("Cargo.lock"), "Cargo.lock"),
        ] {
            assert!(updates.saved(&path, name) && updates.is_at_work(), "{name}");
            assert_eq!(
                updates.look(false, refuses).unwrap(),
                Found::Nothing,
                "the page comes first"
            );
            assert!(updates.is_due());
            assert!(updates.look(true, refuses).is_err(), "it asked for a build");
        }
        assert_eq!(updates.built(false), Found::Failed);
        // The one that the failed build was missing, which no list names yet.
        assert!(!updates.saved(
            &source.with_file_name("missing.rs"),
            "crates/one/src/missing.rs"
        ));
        assert!(
            updates.look(true, refuses).is_err(),
            "it asked for a build again"
        );
        fs::write(&program, "of its own build").unwrap();
        assert_eq!(updates.built(true), Found::NewProgram);
        assert_eq!(updates.built(true), Found::Same, "it is told once");
        updates.nothing_is_shown();
        assert_eq!(
            updates.built(true),
            Found::NewProgram,
            "its core did not answer"
        );
        assert_eq!(updates.newest(), build_of(&program).unwrap());

        // Somebody else's build writes it at this moment.
        fs::remove_file(&program).unwrap();
        assert_eq!(updates.built(true), Found::Nothing);
        assert!(updates.is_due() && !updates.is_newest(updates.newest()));
        assert!(updates.look(true, refuses).is_err() && updates.has_failed());
        // Of another size, because a build goes by that and its millisecond.
        fs::write(&program, "of its own build again").unwrap();
        assert!(!updates.runs_what_is_saved(), "it is a newer one");
        updates.built(true);
        assert!(updates.is_newest(&build_of(&program).unwrap()) && !updates.has_failed());

        // The hook program has a list of its own, and the core stays when only that one changed.
        let hook = source.with_file_name("hook.rs");
        for other in beside(&program) {
            list(&other, &hook);
        }
        // So has the browser, which is built apart from the app.
        let browser = source.with_file_name("browser.rs");
        list(&program.with_file_name("kangentic_chromium_pane"), &browser);
        assert_eq!(updates.built(true), Found::Same);
        assert!(updates.saved(&browser, "crates/one/src/browser.rs"));
        assert!(updates.saved(&hook, "crates/one/src/hook.rs"));
        fs::write(&program, "of its own build, again").unwrap();
        assert_eq!(updates.built(true), Found::Nothing, "one more is to come");
    }
}
