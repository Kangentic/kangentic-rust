//! Whether the last save is on the screen of a preview.
//!
//! The supervisor sees every save, hears the builder of the page (`front.rs`) and builds the program itself, so it alone knows.
//! It writes one state into a file, for `preview --status` and for the tools that look at the page.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::files::now_iso;
use super::front::Heard;
use super::parts::RunBy;

/// How long `dx` may take to look at a file that was saved. When it has said nothing by then, the page has nothing new from it:
/// a comment, or a file as it was.
const LOOKS_AT_IT: Duration = Duration::from_secs(5);
/// How long the page may take to say that it runs a patch.
const TAKES_IT: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "camelCase")]
pub enum State {
    /// The last save is on the screen.
    UpToDate,
    /// It is on the screen, and the program is still built, because it has a part of the same code.
    OnScreen {
        what: String,
        since: String,
    },
    Building {
        what: String,
        since: String,
    },
    /// It stays until the next save. The window goes on with what it had.
    Failed {
        what: String,
        /// Those of the compiler.
        words: String,
    },
    /// Something that runs has old code of this file, and only a restart changes that.
    RestartNeeded {
        file: String,
        why: String,
    },
}

/// What the file holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    #[serde(flatten)]
    pub state: State,
    /// The page of the window is not the one of the last save yet, and the tools should not take it for that.
    pub is_page_behind: bool,
    /// The last question that this answers (`files.rs`).
    pub answers: Option<String>,
}

impl Report {
    pub fn read(file: &Path) -> Option<Self> {
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }

    /// Whole or not at all, because others read it meanwhile.
    pub fn write(&self, file: &Path) -> io::Result<()> {
        let part = PathBuf::from(format!("{}.part", file.display()));
        fs::write(&part, serde_json::to_vec(self)?)?;
        fs::rename(&part, file)
    }
}

/// Something that is being built.
#[derive(Debug, Clone)]
struct Work {
    what: String,
    since: String,
}

impl Work {
    fn now(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            since: now_iso(),
        }
    }
}

/// Where the page is with what was saved.
#[derive(Debug)]
enum Page {
    Shown,
    /// This was saved, and the builder has not said yet what it makes of it.
    Saved(Work, Instant),
    Building(Work),
    /// The patch is on its way.
    Sent(Work, Instant),
    Failed(String, String),
}

/// Where the program is.
#[derive(Debug)]
enum Program {
    Shown,
    Building(Work),
    /// For files that show in the page.
    BuildingBehind(Work),
    Failed(String, String),
}

/// All of it together.
#[derive(Debug)]
pub struct Screen {
    page: Page,
    /// Was saved while the builder was at something else. It takes that up afterwards.
    next: Option<Work>,
    program: Program,
    /// Who has to start again, and for which file.
    old: Option<(RunBy, String)>,
}

impl Screen {
    /// The window opens with a page that is the right one, or is still to come.
    pub fn new(page_is_there: bool) -> Self {
        Self {
            page: if page_is_there {
                Page::Shown
            } else {
                Page::Building(Work::now("the page"))
            },
            next: None,
            program: Program::Shown,
            old: None,
        }
    }

    /// A file of the page was saved.
    pub fn page_saved(&mut self, file: &str, now: Instant) {
        let work = Work::now(format!("the page, because {file} was saved"));
        match self.page {
            Page::Building(_) | Page::Sent(..) => self.next = Some(work),
            _ => self.page = Page::Saved(work, now),
        }
    }

    /// A file of the page was saved before its builder is there. It has it in its first page, or in a patch right after that.
    pub fn page_saved_early(&mut self, file: &str) {
        if !matches!(self.page, Page::Building(_)) {
            self.page = Page::Building(Work::now(format!(
                "the page, because {file} was saved while the server of the page starts"
            )));
        }
    }

    /// The page is built from the start, because this changed what it is made with.
    pub fn page_starts_again(&mut self, why: &str) {
        self.next = None;
        self.page = Page::Building(Work::now(format!("the whole page, because {why}")));
    }

    /// The page's builder could not be started.
    pub fn page_failed(&mut self, words: String) {
        self.next = None;
        self.page = Page::Failed("the page".to_owned(), words);
    }

    /// `words` finds what the compiler said.
    pub fn heard(&mut self, heard: &Heard, now: Instant, words: impl FnOnce() -> String) {
        match heard {
            Heard::Building => {
                let work = match std::mem::replace(&mut self.page, Page::Shown) {
                    Page::Saved(work, _) | Page::Building(work) => work,
                    _ => self.next.take().unwrap_or_else(|| Work::now("the page")),
                };
                self.page = Page::Building(work);
            }
            Heard::Failed => {
                let what = match &self.page {
                    Page::Building(work) | Page::Saved(work, _) | Page::Sent(work, _) => {
                        work.what.clone()
                    }
                    _ => "the page".to_owned(),
                };
                self.page = Page::Failed(what, words());
                self.go_on(now);
            }
            Heard::Patch => {
                let work = match &self.page {
                    Page::Building(work) | Page::Saved(work, _) => work.clone(),
                    // A window that has just opened gets the last patch once more.
                    _ => Work::now("the page"),
                };
                self.page = Page::Sent(work, now);
            }
            Heard::Shown => {
                if matches!(self.page, Page::Sent(..)) {
                    self.page = Page::Shown;
                    self.go_on(now);
                }
            }
            // While a patch is built, the page gets no markup. Right after it comes that of all that was saved meanwhile, or the
            // next patch begins.
            Heard::Markup => match self.page {
                Page::Saved(..) | Page::Failed(..) => self.page = Page::Shown,
                Page::Sent(..) => self.next = None,
                Page::Shown | Page::Building(_) => {}
            },
            Heard::Built => {
                self.page = Page::Shown;
                self.go_on(now);
            }
        }
    }

    /// What was saved meanwhile is the builder's turn now.
    fn go_on(&mut self, now: Instant) {
        if let Some(work) = self.next.take() {
            self.page = Page::Saved(work, now);
        }
    }

    pub fn is_page_behind(&self) -> bool {
        matches!(
            self.page,
            Page::Saved(..) | Page::Building(_) | Page::Sent(..)
        )
    }

    /// Called again and again, for what comes about because nothing happens.
    pub fn look(&mut self, now: Instant) {
        match &self.page {
            Page::Saved(_, when) if now.duration_since(*when) > LOOKS_AT_IT => {
                self.page = Page::Shown
            }
            Page::Sent(work, when) if now.duration_since(*when) > TAKES_IT => {
                let words = format!(
                    "The page has not said within {} s that it runs the new code. Look at its console, and load it again.",
                    TAKES_IT.as_secs()
                );
                self.page = Page::Failed(work.what.clone(), words);
                self.go_on(now);
            }
            _ => {}
        }
    }

    /// The program is built, or is about to be. `shows_in_page` when that is where one sees all that it is built for.
    pub fn program_builds(&mut self, why: &str, shows_in_page: bool) {
        let work = Work::now(format!("the program, because {why}"));
        self.program = if shows_in_page {
            Program::BuildingBehind(work)
        } else {
            Program::Building(work)
        };
    }

    pub fn program_failed(&mut self, words: String) {
        self.program = Program::Failed("the program".to_owned(), words);
    }

    pub fn has_program_failed(&self) -> bool {
        matches!(self.program, Program::Failed(..))
    }

    /// The core is of the newest program.
    pub fn program_shown(&mut self) {
        self.program = Program::Shown;
    }

    /// This file was saved, and who runs it goes on with the old one.
    pub fn is_old(&mut self, by: RunBy, file: &str) {
        if by >= RunBy::Window && self.old.as_ref().is_none_or(|(before, _)| by >= *before) {
            self.old = Some((by, file.to_owned()));
        }
    }

    /// The window is a new one, of the newest program.
    pub fn window_is_new(&mut self) {
        self.old.take_if(|(by, _)| *by == RunBy::Window);
        self.program = Program::Shown;
    }

    /// The part that takes longest to mend comes last: as long as something is built, what is wrong can still go away.
    pub fn state(&self) -> State {
        let working = match (&self.page, &self.program) {
            (Page::Saved(work, _) | Page::Building(work) | Page::Sent(work, _), _)
            | (_, Program::Building(work)) => Some(work),
            _ => None,
        };
        if let Some(Work { what, since }) = working {
            return State::Building {
                what: what.clone(),
                since: since.clone(),
            };
        }
        let failed = match (&self.page, &self.program) {
            (Page::Failed(what, words), _) | (_, Program::Failed(what, words)) => {
                Some((what, words))
            }
            _ => None,
        };
        if let Some((what, words)) = failed {
            return State::Failed {
                what: what.clone(),
                words: words.clone(),
            };
        }
        match (&self.old, &self.program) {
            (None, Program::BuildingBehind(Work { what, since })) => State::OnScreen {
                what: what.clone(),
                since: since.clone(),
            },
            (None, _) => State::UpToDate,
            (Some((by, file)), _) => State::RestartNeeded {
                file: file.clone(),
                why: match by {
                    RunBy::Preview => {
                        "It is part of what holds the preview together, so end the preview and open it again."
                    }
                    _ => "The window runs it, and a window keeps the code it was opened with.",
                }
                .to_owned(),
            },
        }
    }
}

/// What a compiler said in this part of the log: from the first error on, without the colors.
pub fn words_of_compiler(log: &str) -> String {
    const MOST: usize = 60;
    let plain = without_colors(log);
    let lines: Vec<&str> = plain.lines().collect();
    let is_error_at = |line: &&str| {
        let line = line.trim_start();
        line.starts_with("error")
            || line.contains(" ERROR ")
            || line.contains("error[E")
            || line.contains("error:")
    };
    let first = lines
        .iter()
        .position(is_error_at)
        .unwrap_or(lines.len().saturating_sub(MOST));
    let words: Vec<&str> = lines.iter().skip(first).take(MOST).copied().collect();
    words.join("\n").trim_end().to_owned()
}

/// Takes out what tells a terminal its colors: an escape, `[`, numbers, and a letter.
fn without_colors(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut letters = text.chars();
    while let Some(letter) = letters.next() {
        if letter != '\u{1b}' {
            plain.push(letter);
        } else if letters.next() == Some('[') {
            letters.by_ref().find(char::is_ascii_alphabetic);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    fn heard(screen: &mut Screen, all: &[Heard]) {
        for heard in all {
            screen.heard(heard, Instant::now(), || "error: no".to_owned());
        }
    }

    fn builds(screen: &Screen) -> bool {
        matches!(screen.state(), State::Building { .. })
    }

    #[test]
    fn a_change_of_logic_is_there_when_the_page_says_so() {
        let mut screen = Screen::new(true);
        assert_eq!(screen.state(), State::UpToDate);
        screen.page_saved("card.rs", Instant::now());
        let State::Building { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert_eq!(what, "the page, because card.rs was saved");
        for next in [Heard::Building, Heard::Patch] {
            heard(&mut screen, &[next]);
            assert!(builds(&screen));
        }
        heard(&mut screen, &[Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn a_change_of_markup_is_there_at_once_and_one_of_nothing_after_a_while() {
        let mut screen = Screen::new(true);
        let now = Instant::now();
        screen.page_saved("card.rs", now);
        heard(&mut screen, &[Heard::Markup]);
        assert_eq!(screen.state(), State::UpToDate);
        screen.page_saved("card.rs", now);
        screen.look(now + LOOKS_AT_IT);
        assert!(builds(&screen));
        screen.look(now + LOOKS_AT_IT + Duration::from_secs(1));
        assert_eq!(screen.state(), State::UpToDate);
    }

    /// The second save has its own patch, and the first one does not count for it.
    #[test]
    fn a_save_during_a_build_is_waited_for_too() {
        let mut screen = Screen::new(true);
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building]);
        screen.page_saved("lane.rs", Instant::now());
        heard(&mut screen, &[Heard::Patch, Heard::Shown]);
        let State::Building { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert!(what.contains("lane.rs"), "{what}");
        heard(&mut screen, &[Heard::Building, Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn a_save_before_the_builder_is_there_waits_for_it() {
        let mut screen = Screen::new(true);
        screen.page_saved_early("card.rs");
        screen.page_saved_early("lane.rs");
        screen.look(Instant::now() + LOOKS_AT_IT * 2);
        let State::Building { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert!(what.contains("card.rs"), "{what}");
        heard(&mut screen, &[Heard::Built]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    /// Tailwind writes the styles right after a save, and those are no patch.
    #[test]
    fn markup_and_styles_of_a_build_are_there_with_its_patch() {
        for after in [[Heard::Markup, Heard::Shown], [Heard::Shown, Heard::Markup]] {
            let mut screen = Screen::new(true);
            screen.page_saved("card.rs", Instant::now());
            heard(&mut screen, &[Heard::Building]);
            screen.page_saved("built.css", Instant::now());
            heard(&mut screen, &[Heard::Patch]);
            assert!(screen.is_page_behind());
            heard(&mut screen, &after);
            assert_eq!(screen.state(), State::UpToDate);
        }
    }

    #[test]
    fn code_that_does_not_compile_says_so_until_it_is_mended() {
        let mut screen = Screen::new(true);
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building, Heard::Failed]);
        let failed = State::Failed {
            what: "the page, because card.rs was saved".to_owned(),
            words: "error: no".to_owned(),
        };
        assert_eq!(screen.state(), failed);
        screen.look(Instant::now() + TAKES_IT * 2);
        assert_eq!(screen.state(), failed, "it does not go away by itself");
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building, Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn a_page_that_never_takes_a_patch_is_no_success() {
        let mut screen = Screen::new(true);
        let now = Instant::now();
        screen.heard(&Heard::Building, now, String::new);
        screen.heard(&Heard::Patch, now, String::new);
        screen.look(now + TAKES_IT);
        assert!(builds(&screen));
        screen.look(now + TAKES_IT + Duration::from_secs(1));
        assert!(matches!(screen.state(), State::Failed { .. }));
    }

    #[test]
    fn the_first_page_takes_with_it_what_was_saved_meanwhile() {
        let mut screen = Screen::new(false);
        assert!(builds(&screen));
        let now = Instant::now();
        screen.page_saved("card.rs", now);
        screen.look(now + LOOKS_AT_IT * 9);
        assert!(builds(&screen), "the builder is still at the page");
        heard(&mut screen, &[Heard::Built]);
        assert!(builds(&screen), "it looks at the save now");
        heard(&mut screen, &[Heard::Building, Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn old_code_of_the_window_goes_with_the_window_and_that_of_the_preview_stays() {
        let mut screen = Screen::new(true);
        screen.is_old(RunBy::Core, "quit.rs");
        assert_eq!(screen.state(), State::UpToDate, "a new core has it");
        screen.program_builds("window.rs was saved", false);
        screen.is_old(RunBy::Window, "window.rs");
        assert!(builds(&screen));
        screen.program_shown();
        let needed = |screen: &Screen| match screen.state() {
            State::RestartNeeded { file, .. } => file,
            other => panic!("{other:?}"),
        };
        assert_eq!(needed(&screen), "window.rs");
        screen.window_is_new();
        assert_eq!(screen.state(), State::UpToDate);
        screen.is_old(RunBy::Preview, "live.rs");
        screen.is_old(RunBy::Window, "window.rs");
        screen.window_is_new();
        assert_eq!(needed(&screen), "live.rs");
    }

    #[test]
    fn a_program_that_does_not_build_is_a_failure_beside_a_good_page() {
        let mut screen = Screen::new(true);
        screen.program_builds("quit.rs was saved", false);
        assert!(builds(&screen));
        screen.program_failed("error: no".to_owned());
        screen.page_saved("card.rs", Instant::now());
        assert!(builds(&screen), "what is built can still change it");
        heard(&mut screen, &[Heard::Markup]);
        assert!(matches!(screen.state(), State::Failed { .. }));
    }

    #[test]
    fn what_shows_in_the_page_does_not_wait_for_the_program() {
        let mut screen = Screen::new(true);
        screen.page_saved("badge.rs", Instant::now());
        heard(&mut screen, &[Heard::Building]);
        screen.program_builds("badge.rs was saved", true);
        assert!(builds(&screen), "the page does not have it yet");
        heard(&mut screen, &[Heard::Patch, Heard::Shown]);
        let State::OnScreen { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert_eq!(what, "the program, because badge.rs was saved");
        screen.program_failed("error: no".to_owned());
        assert!(matches!(screen.state(), State::Failed { .. }));
        screen.program_shown();
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn a_report_is_read_as_it_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("state.json");
        assert_eq!(Report::read(&file), None);
        let report = Report {
            state: State::RestartNeeded {
                file: "window.rs".to_owned(),
                why: "it runs".to_owned(),
            },
            is_page_behind: true,
            answers: Some("7".to_owned()),
        };
        report.write(&file).unwrap();
        assert_eq!(Report::read(&file), Some(report));
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
    }

    #[test]
    fn the_words_begin_with_the_first_error() {
        let log = "\u{1b}[1mCompiling\u{1b}[0m one\n\u{1b}[31merror[E0425]\u{1b}[0m: cannot find `x`\n  --> card.rs:7\n";
        assert_eq!(
            words_of_compiler(log),
            "error[E0425]: cannot find `x`\n  --> card.rs:7"
        );
        assert_eq!(
            words_of_compiler("one\ntwo\n"),
            "one\ntwo",
            "better than nothing"
        );
    }
}
