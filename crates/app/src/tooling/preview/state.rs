//! Whether the last save is on the screen of a preview.
//!
//! The supervisor sees every save, hears the builder of the page (`front.rs`) and builds the program itself, so it alone knows.
//! It writes one state into a file, for `preview --status` and for the tools that look at the page.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};

use kangentic_shared_domain::terminal::strip_ansi_control_codes;

use super::files::now_iso;
use super::front::Heard;
use super::parts::RunBy;

/// How long `dx` may take to look at a file that was saved. When it has said nothing by then, the page has nothing new from it:
/// a comment, or a file as it was.
const LOOKS_AT_IT: Duration = Duration::from_secs(5);
/// The same for what was saved while it built the whole page. It has been seen to take 2 s before it comes to that.
const LOOKS_AFTER_A_PAGE: Duration = Duration::from_secs(15);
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
    /// The last questions that this answers (`files.rs`). More than one can ask at once.
    pub answers: Vec<String>,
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
    /// Code was saved, so new styles alone are not all of it.
    is_code: bool,
}

impl Work {
    fn now(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            since: now_iso(),
            is_code: false,
        }
    }

    /// `before` was saved and is not on the screen yet.
    fn of_save(what: String, file: &str, before: Option<&Self>) -> Self {
        let is_code = file.ends_with(".rs") || before.is_some_and(|before| before.is_code);
        Self {
            is_code,
            ..Self::now(what)
        }
    }
}

/// What a compiler could not build, and its words.
type Failure = (String, String);

/// This was saved, and the builder has not said yet what it makes of it.
#[derive(Debug)]
struct Saved {
    work: Work,
    /// When it has said nothing by then, it has nothing to say.
    until: Instant,
    /// What did not compile before. It still does not when the builder says nothing.
    failure: Option<Failure>,
}

/// Where the page is with what was saved.
#[derive(Debug)]
enum Page {
    Shown,
    Saved(Saved),
    Building(Work),
    /// The patch is on its way.
    Sent(Work, Instant),
    Failed(Failure),
}

/// Where the program is.
#[derive(Debug)]
enum Program {
    Shown,
    Building(Work),
    /// For files that show in the page.
    BuildingBehind(Work),
    Failed(Failure),
}

/// All of it together.
#[derive(Debug)]
pub struct Screen {
    page: Page,
    /// Was saved while the builder was at something else. It takes that up afterwards.
    next: Option<Work>,
    /// When the builder began with what nobody here knew of. It looks at a save at once, and here one counts only when the files are
    /// quiet.
    unexplained: Option<SystemTime>,
    /// The last build of the page did not work. A page that never took its patch was built all the same.
    is_broken: bool,
    program: Program,
    /// When the last markup went out to the page, and the last styles.
    markup: Option<SystemTime>,
    styles: Option<SystemTime>,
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
            unexplained: None,
            is_broken: false,
            program: Program::Shown,
            markup: None,
            styles: None,
            old: None,
        }
    }

    /// Markup or styles went out to an open page.
    pub fn went_out(&mut self, heard: &Heard, at: SystemTime) {
        if *heard == Heard::Markup {
            self.markup = Some(at);
        }
        self.styles = Some(at);
    }

    /// Whether the page got this file before anybody here knew that it was saved. The builder takes 20 ms for markup, and a
    /// save counts only once the files are quiet.
    pub fn has_already(&self, file: &str, saved: SystemTime) -> bool {
        let sent = if file.ends_with(".rs") {
            self.markup
        } else {
            self.styles
        };
        matches!(self.page, Page::Shown) && sent.is_some_and(|sent| sent >= saved)
    }

    /// The builder begins. Comes before [`Self::heard`].
    pub fn began(&mut self, at: SystemTime) {
        let is_known = self.next.is_some() || !matches!(self.page, Page::Shown | Page::Failed(_));
        self.unexplained = (!is_known).then_some(at);
    }

    /// Whether the last build is the one for this file, which is the only one of the page that was saved. With a second file
    /// nobody can tell whether the builder had heard of both.
    pub fn is_built_already(&mut self, file: &str, saved: SystemTime) -> bool {
        if self.unexplained.take().is_none_or(|began| saved > began) {
            return false;
        }
        if let Page::Building(work) | Page::Sent(work, _) = &mut self.page {
            work.what = because_of(file);
            work.is_code = file.ends_with(".rs");
        }
        true
    }

    /// A file of the page was saved.
    pub fn page_saved(&mut self, file: &str, now: Instant) {
        self.saved_until(file, now + LOOKS_AT_IT);
    }

    /// It was saved while the first page was built, and only now somebody knows that it is a file of the page.
    pub fn page_saved_before(&mut self, file: &str, now: Instant) {
        self.saved_until(file, now + LOOKS_AFTER_A_PAGE);
    }

    fn saved_until(&mut self, file: &str, until: Instant) {
        self.unexplained = None;
        let what = because_of(file);
        let (before, failure) = match std::mem::replace(&mut self.page, Page::Shown) {
            page @ (Page::Building(_) | Page::Sent(..)) => {
                self.page = page;
                self.next = Some(Work::of_save(what, file, self.next.as_ref()));
                return;
            }
            Page::Saved(saved) => (Some(saved.work), saved.failure),
            Page::Failed(failure) => (None, Some(failure)),
            Page::Shown => (None, None),
        };
        self.page = Page::Saved(Saved {
            work: Work::of_save(what, file, before.as_ref()),
            until,
            failure,
        });
    }

    /// A file of the page was saved before its builder is there. It has it in its first page, or says right after that what it
    /// makes of it.
    pub fn page_saved_early(&mut self, file: &str) {
        let what =
            format!("the page, because {file} was saved while the server of the page starts");
        let work = Work::of_save(what, file, self.next.as_ref());
        if !matches!(self.page, Page::Building(_)) {
            self.page = Page::Building(work.clone());
        }
        self.next = Some(work);
    }

    /// The page is built from the start, because this changed what it is made with.
    pub fn page_starts_again(&mut self, why: &str) {
        self.next = None;
        self.unexplained = None;
        self.page = Page::Building(Work::now(format!("the whole page, because {why}")));
    }

    /// The page's builder could not be started.
    pub fn page_failed(&mut self, words: String) {
        self.next = None;
        self.is_broken = true;
        self.page = Page::Failed(("the page".to_owned(), words));
    }

    /// `words` finds what the compiler said.
    pub fn heard(&mut self, heard: &Heard, now: Instant, words: impl FnOnce() -> String) {
        match heard {
            Heard::Failed => self.is_broken = true,
            Heard::Patch | Heard::Built => self.is_broken = false,
            _ => {}
        }
        match heard {
            Heard::Building => {
                let work = match std::mem::replace(&mut self.page, Page::Shown) {
                    Page::Saved(Saved { work, .. }) | Page::Building(work) => work,
                    _ => self.next.take().unwrap_or_else(|| Work::now("the page")),
                };
                self.page = Page::Building(work);
            }
            Heard::Failed => {
                let what = match &self.page {
                    Page::Building(work)
                    | Page::Saved(Saved { work, .. })
                    | Page::Sent(work, _) => work.what.clone(),
                    _ => "the page".to_owned(),
                };
                self.page = Page::Failed((what, words()));
                self.go_on(now + LOOKS_AT_IT);
            }
            Heard::Patch => {
                let work = match &self.page {
                    Page::Building(work) | Page::Saved(Saved { work, .. }) => work.clone(),
                    _ => Work::now("the page"),
                };
                self.page = Page::Sent(work, now);
            }
            // It says nothing about what is built or has failed meanwhile.
            Heard::PatchAgain => {
                if matches!(self.page, Page::Shown) {
                    self.page = Page::Sent(Work::now("the page"), now);
                }
            }
            Heard::Shown => {
                if matches!(self.page, Page::Sent(..)) {
                    self.page = Page::Shown;
                    self.go_on(now + LOOKS_AT_IT);
                }
            }
            // While a patch is built, the page gets no markup. Right after it comes that of all that was saved meanwhile, or the
            // next patch begins.
            Heard::Markup | Heard::Styles => {
                let is_all = |work: &Work| *heard == Heard::Markup || !work.is_code;
                match &self.page {
                    // Nothing goes out to a page that waits for its repair, but its styles.
                    Page::Saved(Saved { work, failure, .. })
                        if failure.is_none() && is_all(work) =>
                    {
                        self.page = Page::Shown;
                    }
                    Page::Sent(..) => drop(self.next.take_if(|work| is_all(work))),
                    _ => {}
                }
            }
            Heard::Built => {
                self.page = Page::Shown;
                self.go_on(now + LOOKS_AFTER_A_PAGE);
            }
        }
    }

    /// What was saved meanwhile is the builder's turn now.
    fn go_on(&mut self, until: Instant) {
        let Some(work) = self.next.take() else {
            return;
        };
        let failure = match std::mem::replace(&mut self.page, Page::Shown) {
            Page::Failed(failure) => Some(failure),
            _ => None,
        };
        self.page = Page::Saved(Saved {
            work,
            until,
            failure,
        });
    }

    /// Whether the page of all that was saved is built.
    pub fn is_page_built(&self) -> bool {
        !self.is_broken && !self.is_page_behind()
    }

    pub fn is_page_behind(&self) -> bool {
        matches!(
            self.page,
            Page::Saved(..) | Page::Building(_) | Page::Sent(..)
        )
    }

    /// Called in place of `look` while no window runs the page. What the builder has for it comes once one does.
    pub fn waits_for_window(&mut self, now: Instant) {
        match &mut self.page {
            Page::Saved(saved) => saved.until = saved.until.max(now + LOOKS_AT_IT),
            Page::Sent(_, when) => *when = now,
            _ => {}
        }
    }

    /// Called again and again, for what comes about because nothing happens.
    pub fn look(&mut self, now: Instant) {
        match &mut self.page {
            Page::Saved(saved) if now > saved.until => {
                self.page = saved.failure.take().map_or(Page::Shown, Page::Failed);
            }
            Page::Sent(work, when) if now.duration_since(*when) > TAKES_IT => {
                let words = format!(
                    "The page has not said within {} s that it runs the new code. Look at its console, and load it again.",
                    TAKES_IT.as_secs()
                );
                self.page = Page::Failed((work.what.clone(), words));
                self.go_on(now + LOOKS_AT_IT);
            }
            _ => {}
        }
    }

    /// The program is built, or is about to be. `shows_in_page` when that is where one sees all that it is built for. What it was
    /// due for before, and no core has yet, comes with this build too.
    pub fn program_builds(&mut self, why: &str, shows_in_page: bool) {
        let work = Work::now(format!("the program, because {why}"));
        let has_all_before = matches!(self.program, Program::Shown | Program::BuildingBehind(_));
        self.program = if shows_in_page && has_all_before {
            Program::BuildingBehind(work)
        } else {
            Program::Building(work)
        };
    }

    /// This file was saved, and only a new program has it. The build of an earlier save can still run, and this one comes after it.
    pub fn program_is_due(&mut self, file: &str) {
        if !matches!(self.program, Program::Building(_)) {
            self.program_builds(&format!("{file} was saved"), false);
        }
    }

    pub fn program_failed(&mut self, words: String) {
        self.program = Program::Failed(("the program".to_owned(), words));
    }

    pub fn has_program_failed(&self) -> bool {
        matches!(self.program, Program::Failed(..))
    }

    /// It is built, and its core does not answer yet. What shows in the page does not wait for that either.
    pub fn core_starts(&mut self) {
        let work = Work::now("the core of the new program, which starts");
        self.program = match &self.program {
            Program::BuildingBehind(_) => Program::BuildingBehind(work),
            _ => Program::Building(work),
        };
    }

    /// The core is of the newest program, and answers.
    pub fn program_shown(&mut self) {
        self.program = Program::Shown;
    }

    /// This file was saved, and who runs it goes on with the old one.
    pub fn is_old(&mut self, by: RunBy, file: &str) {
        if by >= RunBy::Window && self.old.as_ref().is_none_or(|(before, _)| by >= *before) {
            self.old = Some((by, file.to_owned()));
        }
    }

    /// The window would get something from a restart, because of this file, or nothing any more.
    pub fn window_would_get(&mut self, file: Option<&str>) {
        match file {
            Some(file) => self.is_old(RunBy::Window, file),
            None => drop(self.old.take_if(|(by, _)| *by == RunBy::Window)),
        }
    }

    /// The window is a new one. Only one of the newest program has what was saved.
    pub fn window_is_new(&mut self, is_newest: bool) {
        if is_newest {
            self.old.take_if(|(by, _)| *by == RunBy::Window);
            self.program = Program::Shown;
        }
    }

    /// The part that takes longest to mend comes last: as long as something is built, what is wrong can still go away.
    pub fn state(&self) -> State {
        let working = match (&self.page, &self.program) {
            (Page::Saved(Saved { work, .. }) | Page::Building(work) | Page::Sent(work, _), _)
            | (_, Program::Building(work)) => Some(work),
            _ => None,
        };
        if let Some(Work { what, since, .. }) = working {
            return State::Building {
                what: what.clone(),
                since: since.clone(),
            };
        }
        let failed = match (&self.page, &self.program) {
            (Page::Failed(failure), _) | (_, Program::Failed(failure)) => Some(failure),
            _ => None,
        };
        if let Some((what, words)) = failed {
            return State::Failed {
                what: what.clone(),
                words: words.clone(),
            };
        }
        match (&self.old, &self.program) {
            (None, Program::BuildingBehind(Work { what, since, .. })) => State::OnScreen {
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

fn because_of(file: &str) -> String {
    format!("the page, because {file} was saved")
}

/// What a compiler said in this part of the log: from the first error on, without the colors.
pub fn words_of_compiler(log: &str) -> String {
    const MOST: usize = 60;
    let plain = strip_ansi_control_codes(log);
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

    /// The program is still built for an edit that is on the screen, and then something is saved that only a new core shows.
    #[test]
    fn a_save_of_the_core_is_not_done_while_an_earlier_build_runs() {
        let mut screen = Screen::new(true);
        screen.program_builds("badge.rs was saved", true);
        assert!(matches!(screen.state(), State::OnScreen { .. }));
        screen.program_is_due("quit.rs");
        let State::Building { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert_eq!(what, "the program, because quit.rs was saved");
        screen.program_is_due("other.rs");
        assert!(matches!(screen.state(), State::Building { what, .. } if what.contains("quit.rs")));
        screen.program_shown();
        assert_eq!(screen.state(), State::UpToDate);
        screen.program_failed("error: no".to_owned());
        screen.program_is_due("quit.rs");
        assert!(builds(&screen), "the repair is still to be built");
    }

    /// The other way round: an edit of a screen does not make the edit of the core before it look done.
    #[test]
    fn a_save_of_a_screen_hides_no_core_that_is_still_to_come() {
        let after_a_screen = |screen: &mut Screen| {
            screen.program_builds("badge.rs was saved", true);
            assert!(builds(screen), "{:?}", screen.state());
            screen.core_starts();
            assert!(builds(screen), "{:?}", screen.state());
            screen.program_shown();
            assert_eq!(screen.state(), State::UpToDate);
        };
        let mut screen = Screen::new(true);
        screen.program_builds("quit.rs was saved", false);
        after_a_screen(&mut screen);
        screen.program_builds("quit.rs was saved", false);
        screen.core_starts();
        after_a_screen(&mut screen);
        screen.program_failed("error: no".to_owned());
        after_a_screen(&mut screen);
        screen.program_builds("badge.rs was saved", true);
        assert!(
            matches!(screen.state(), State::OnScreen { .. }),
            "alone it is on the screen"
        );
    }

    #[test]
    fn a_new_core_counts_once_it_answers() {
        let mut screen = Screen::new(true);
        screen.program_builds("quit.rs was saved", false);
        screen.core_starts();
        assert!(
            matches!(screen.state(), State::Building { what, .. } if what.starts_with("the core"))
        );
        screen.program_shown();
        assert_eq!(screen.state(), State::UpToDate);
        screen.program_builds("badge.rs was saved", true);
        screen.core_starts();
        assert!(
            matches!(screen.state(), State::OnScreen { .. }),
            "the page has it"
        );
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

    #[test]
    fn markup_can_be_there_before_its_save_is_known() {
        let mut screen = Screen::new(true);
        let saved = SystemTime::now();
        let after = saved + Duration::from_millis(20);
        assert!(!screen.has_already("card.rs", saved));
        screen.went_out(&Heard::Styles, after);
        assert!(screen.has_already("app.css", saved));
        assert!(
            !screen.has_already("card.rs", saved),
            "those are of another file"
        );
        screen.went_out(&Heard::Markup, after);
        assert!(screen.has_already("card.rs", saved));
        assert!(
            !screen.has_already("card.rs", after + Duration::from_millis(1)),
            "it was saved again"
        );
        heard(&mut screen, &[Heard::Building]);
        assert!(
            !screen.has_already("card.rs", saved),
            "the page gets nothing meanwhile"
        );
    }

    /// The builder looks at a save at once, and here it counts 300 ms later.
    #[test]
    fn a_build_can_begin_before_its_save_is_known() {
        let began = SystemTime::now();
        let before = began - Duration::from_millis(20);
        let begins = |screen: &mut Screen| {
            screen.began(began);
            heard(screen, &[Heard::Building]);
        };
        let mut screen = Screen::new(true);
        assert!(
            !screen.is_built_already("card.rs", before),
            "nothing was built"
        );
        begins(&mut screen);
        assert!(screen.is_built_already("card.rs", before));
        let State::Building { what, .. } = screen.state() else {
            panic!("{:?}", screen.state());
        };
        assert_eq!(what, "the page, because card.rs was saved");
        assert!(
            !screen.is_built_already("lane.rs", before),
            "it was for one save"
        );
        heard(&mut screen, &[Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate, "at once");

        begins(&mut screen);
        let after = began + Duration::from_millis(1);
        assert!(
            !screen.is_built_already("card.rs", after),
            "it was saved again"
        );

        // The builder goes on with an earlier save, and may not have heard of this one.
        let mut screen = Screen::new(true);
        screen.page_saved("card.rs", Instant::now());
        begins(&mut screen);
        assert!(!screen.is_built_already("lane.rs", before));
        heard(&mut screen, &[Heard::Patch, Heard::Shown]);
        begins(&mut screen);
        screen.page_saved("card.rs", Instant::now());
        assert!(
            !screen.is_built_already("lane.rs", before),
            "another one came first"
        );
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
        // The first page can be from just before the save, and then the builder sends it now.
        heard(&mut screen, &[Heard::Built]);
        let built = Instant::now();
        screen.look(built + LOOKS_AT_IT * 2);
        assert!(builds(&screen), "it has not said what it makes of the save");
        heard(&mut screen, &[Heard::Styles]);
        assert!(builds(&screen), "those are not all of it");
        heard(&mut screen, &[Heard::Markup]);
        assert_eq!(screen.state(), State::UpToDate);
        // The first page had it already, so the builder says nothing.
        screen.page_starts_again("Cargo.toml was saved");
        screen.page_saved_early("card.rs");
        heard(&mut screen, &[Heard::Built]);
        screen.look(built + LOOKS_AFTER_A_PAGE * 2);
        assert_eq!(screen.state(), State::UpToDate);
    }

    #[test]
    fn what_no_window_has_got_is_not_on_the_screen() {
        let mut screen = Screen::new(true);
        let now = Instant::now();
        screen.page_saved("card.rs", now);
        screen.waits_for_window(now + LOOKS_AT_IT * 9);
        screen.look(now + LOOKS_AT_IT * 9);
        assert!(builds(&screen), "the time begins with the window");
        heard(&mut screen, &[Heard::Building, Heard::Patch]);
        screen.waits_for_window(now + TAKES_IT * 9);
        screen.look(now + TAKES_IT * 9);
        assert!(builds(&screen));
        // A window gets an earlier patch again, which says nothing about the one that is built.
        screen.page_saved("lane.rs", now);
        heard(
            &mut screen,
            &[
                Heard::Shown,
                Heard::Building,
                Heard::PatchAgain,
                Heard::Shown,
            ],
        );
        assert!(builds(&screen));
        heard(&mut screen, &[Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
        heard(&mut screen, &[Heard::PatchAgain]);
        assert!(builds(&screen), "the new window has yet to take it");
        heard(&mut screen, &[Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    /// Tailwind writes the styles right after a save, and those are no patch.
    #[test]
    fn markup_and_styles_of_a_build_are_there_with_its_patch() {
        for after in [[Heard::Styles, Heard::Shown], [Heard::Shown, Heard::Styles]] {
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
        heard(
            &mut screen,
            &[Heard::Styles, Heard::PatchAgain, Heard::Shown],
        );
        assert_eq!(
            screen.state(),
            failed,
            "nor with styles or an earlier patch"
        );
        for save in ["card.rs", "built.css"] {
            screen.page_saved(save, Instant::now());
            assert!(builds(&screen));
            heard(&mut screen, &[Heard::Styles]);
            screen.look(Instant::now() + LOOKS_AT_IT * 2);
            assert_eq!(screen.state(), failed, "nor with a save that mends nothing");
        }
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building, Heard::Patch, Heard::Shown]);
        assert_eq!(screen.state(), State::UpToDate);
    }

    /// Saved while the build ran that then failed, and the builder has nothing to say about it.
    #[test]
    fn a_failure_outlasts_a_save_that_came_before_it() {
        let mut screen = Screen::new(true);
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building]);
        screen.page_saved("lane.rs", Instant::now());
        heard(&mut screen, &[Heard::Failed]);
        assert!(builds(&screen), "it can be the repair");
        screen.look(Instant::now() + LOOKS_AT_IT * 2);
        assert!(matches!(screen.state(), State::Failed { .. }));
        screen.page_failed("dx has ended".to_owned());
        screen.look(Instant::now() + TAKES_IT * 2);
        assert!(matches!(screen.state(), State::Failed { words, .. } if words == "dx has ended"));
    }

    /// Styles come right after a save of code, and are not the code.
    #[test]
    fn styles_in_a_patch_do_not_stand_for_code_that_was_saved_meanwhile() {
        let mut screen = Screen::new(true);
        screen.page_saved("card.rs", Instant::now());
        heard(&mut screen, &[Heard::Building]);
        screen.page_saved("lane.rs", Instant::now());
        heard(&mut screen, &[Heard::Patch, Heard::Styles, Heard::Shown]);
        assert!(builds(&screen), "lane.rs is still to come");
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
        screen.window_is_new(false);
        assert_eq!(
            needed(&screen),
            "window.rs",
            "that one is of an earlier program"
        );
        screen.window_is_new(true);
        assert_eq!(screen.state(), State::UpToDate);
        screen.is_old(RunBy::Preview, "live.rs");
        screen.is_old(RunBy::Window, "window.rs");
        screen.window_is_new(true);
        assert_eq!(needed(&screen), "live.rs");
    }

    #[test]
    fn a_restart_that_brings_nothing_any_more_is_not_needed() {
        let mut screen = Screen::new(true);
        screen.window_would_get(Some("window.rs"));
        assert!(matches!(screen.state(), State::RestartNeeded { file, .. } if file == "window.rs"));
        screen.window_would_get(None);
        assert_eq!(screen.state(), State::UpToDate);
        screen.is_old(RunBy::Preview, "live.rs");
        screen.window_would_get(None);
        assert!(matches!(screen.state(), State::RestartNeeded { file, .. } if file == "live.rs"));
    }

    #[test]
    fn a_page_is_broken_until_a_build_of_it_works() {
        for mends in [Heard::Patch, Heard::Built] {
            let mut screen = Screen::new(true);
            assert!(screen.is_page_built());
            heard(&mut screen, &[Heard::Building, Heard::Failed]);
            assert!(!screen.is_page_built());
            heard(&mut screen, &[Heard::Styles, Heard::PatchAgain]);
            assert!(!screen.is_page_built(), "those mend nothing");
            heard(&mut screen, &[Heard::Building, mends, Heard::Shown]);
            assert!(screen.is_page_built());
        }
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
            answers: vec!["7".to_owned()],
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
