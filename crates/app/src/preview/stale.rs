//! What an app that somebody works in would get from a restart: `scripts/main-bundle-staleness.js`.
//!
//! The newest program is built and copied by the time it is told of here, so the restart waits for nothing. The original compares
//! what its two builds wrote. Two programs of the same code are never the same bytes here, so this compares the code they were
//! made from (`code.rs`), and only once the build has given another program.

use super::kept_page::MadeFrom;
use super::parts::shows_in_page;

/// The names of the original's lists are those of its bundles. The notice shows neither.
const PROGRAM: &str = "main";
const PAGE: &str = "page";
/// In every list that has the sources of the page that shows an artifact.
const VIEWER: &str = "crates/artifact-viewer/examples/build-page.rs";

/// One program.
#[derive(Debug, Clone)]
struct Program {
    build: String,
    /// `None` when nobody knows, and then any other one counts as new.
    made_from: Option<MadeFrom>,
}

#[derive(Debug)]
pub struct Stale {
    runs: Program,
    newest: Program,
    /// A file whose code is another one in the newest program.
    differs: Option<String>,
}

impl Stale {
    /// The window opens with this program.
    pub fn new(build: String, made_from: Option<MadeFrom>) -> Self {
        let runs = Program { build, made_from };
        Self {
            newest: runs.clone(),
            runs,
            differs: None,
        }
    }

    /// This is the newest program now, and it is ready to be started.
    pub fn is_built(&mut self, build: String, made_from: Option<MadeFrom>) {
        self.newest = Program { build, made_from };
        if self.newest.build == self.runs.build {
            self.runs = self.newest.clone();
        }
        self.differs = self.compare();
    }

    /// A window opens with this program. It can be so new that nobody has said yet what it is made from.
    pub fn window_opens(&mut self, build: &str) {
        if build != self.newest.build {
            self.newest = Program {
                build: build.to_owned(),
                made_from: None,
            };
        }
        self.runs = self.newest.clone();
        self.differs = None;
    }

    /// What shows in the page alone has come there already.
    fn compare(&self) -> Option<String> {
        if self.newest.build == self.runs.build {
            return None;
        }
        let (Some(runs), Some(newest)) = (&self.runs.made_from, &self.newest.made_from) else {
            return Some("a program that nobody knows".to_owned());
        };
        // A checkout can have the page that shows an artifact from another one, and nobody knows its sources until it is built here.
        // What is only in one list is then no change. New code of the program shows in a file that both have.
        let is_only_known_now = |name: &str| {
            runs.has(VIEWER) != newest.has(VIEWER) && runs.has(name) != newest.has(name)
        };
        let mut others = runs.other_code(newest).into_iter();
        others.find(|name| !shows_in_page(name) && !is_only_known_now(name))
    }

    /// The names for the notice, and the file that brought it. `page_waits` when a whole new page is ready too.
    pub fn list(&self, page_waits: bool) -> (Vec<&'static str>, Option<&str>) {
        let named = [(self.differs.is_some(), PROGRAM), (page_waits, PAGE)];
        let named = named.into_iter().filter(|(waits, _)| *waits);
        let named = named.map(|(_, name)| name).collect();
        (named, self.differs.as_deref())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::preview::kept_page::Contents;

    const CORE: &str = "crates/main/git/core/src/one.rs";
    const CARD: &str = "crates/renderer/components/board/src/card.rs";

    struct Checkout(tempfile::TempDir);

    impl Checkout {
        fn new() -> Self {
            let checkout = Self(tempfile::tempdir().unwrap());
            checkout.write(CORE, "fn one() {}");
            checkout.write(CARD, "fn card() {}");
            checkout
        }

        fn write(&self, name: &str, text: &str) {
            let file = self.0.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }

        fn made_from(&self) -> Option<MadeFrom> {
            self.made_from_these(&[CORE, CARD])
        }

        fn made_from_these(&self, names: &[&str]) -> Option<MadeFrom> {
            let sources: Vec<PathBuf> = names.iter().map(|name| self.0.path().join(name)).collect();
            let made_from = MadeFrom::read(&mut Contents::of(self.0.path()), &sources, "");
            Some(made_from.with_code(self.0.path()))
        }
    }

    fn names(stale: &Stale) -> Vec<&'static str> {
        stale.list(false).0
    }

    #[test]
    fn only_other_code_behind_the_page_needs_a_restart() {
        let checkout = Checkout::new();
        let mut stale = Stale::new("1".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty());
        // Cargo writes another program for a comment too.
        checkout.write(CORE, "// More.\nfn one() {}");
        stale.is_built("2".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty());
        checkout.write(CARD, "fn card() { 1 }");
        stale.is_built("3".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty(), "the page has it");
        checkout.write(CORE, "fn one() { 1 }");
        stale.is_built("4".to_owned(), checkout.made_from());
        assert_eq!(stale.list(false), (vec![PROGRAM], Some(CORE)));
        // The next merge takes it back.
        checkout.write(CORE, "fn one() {}");
        stale.is_built("5".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty());
        checkout.write(CORE, "fn one() { 2 }");
        stale.is_built("6".to_owned(), checkout.made_from());
        assert_eq!(names(&stale), [PROGRAM]);
        stale.window_opens("6");
        assert!(names(&stale).is_empty());
        // This one opens before anybody has said what it is made from, and that is said later.
        checkout.write(CORE, "fn one() { 3 }");
        stale.window_opens("7");
        stale.is_built("7".to_owned(), checkout.made_from());
        checkout.write(CORE, "fn one() { 3 } // More.");
        stale.is_built("8".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty());
    }

    #[test]
    fn what_shows_an_artifact_is_new_only_when_it_was_known_before() {
        let checkout = Checkout::new();
        checkout.write(VIEWER, "fn main() {}");
        let with_viewer = || checkout.made_from_these(&[CORE, CARD, VIEWER]);
        // It came from another checkout, and is built here for the first time.
        let mut stale = Stale::new("1".to_owned(), checkout.made_from());
        checkout.write(CORE, "fn one() {} // More.");
        stale.is_built("2".to_owned(), with_viewer());
        assert!(names(&stale).is_empty());
        checkout.write(CORE, "fn one() { 1 }");
        stale.is_built("3".to_owned(), with_viewer());
        assert_eq!(stale.list(false), (vec![PROGRAM], Some(CORE)));
        // A restart brings a new one of these too.
        let mut stale = Stale::new("3".to_owned(), with_viewer());
        checkout.write(VIEWER, "fn main() { 1 }");
        stale.is_built("4".to_owned(), with_viewer());
        assert_eq!(stale.list(false), (vec![PROGRAM], Some(VIEWER)));
    }

    #[test]
    fn a_page_that_waits_needs_a_restart_too() {
        let checkout = Checkout::new();
        let mut stale = Stale::new("1".to_owned(), checkout.made_from());
        assert_eq!(stale.list(true), (vec![PAGE], None));
        checkout.write(CORE, "fn one() { 1 }");
        stale.is_built("2".to_owned(), checkout.made_from());
        assert_eq!(stale.list(true).0, [PROGRAM, PAGE]);
    }

    #[test]
    fn a_program_that_nobody_knows_is_compared_by_its_build() {
        let checkout = Checkout::new();
        let mut stale = Stale::new("1".to_owned(), None);
        // Its own build says what it is made from.
        stale.is_built("1".to_owned(), checkout.made_from());
        checkout.write(CORE, "// More.\nfn one() {}");
        stale.is_built("2".to_owned(), checkout.made_from());
        assert!(names(&stale).is_empty());
        let mut stale = Stale::new("1".to_owned(), None);
        stale.is_built("2".to_owned(), checkout.made_from());
        assert_eq!(names(&stale), [PROGRAM]);
        // The program is there, and could not be kept for later.
        let mut stale = Stale::new("1".to_owned(), checkout.made_from());
        stale.is_built("2".to_owned(), None);
        assert_eq!(names(&stale), [PROGRAM]);
    }
}
