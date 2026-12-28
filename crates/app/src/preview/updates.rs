//! Everything that a save sets off while the window of a preview is open, and what is known about it.
//!
//! The supervisor calls [`Updates::look`] again and again. It sorts what was saved into the page and the program, starts what
//! has to be built, and writes the one state that `preview --status` and the tools read.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use super::children::Builder;
use super::core_updates::{CoreUpdates, Found};
use super::files::{Files, now_iso};
use super::page_builder::{PageBuilder, words_since};
use super::parts::{run_by, shows_in_page};
use super::saves::Saves;
use super::state::{Report, Screen, State};
use crate::error::AppError;

/// How long the system may take to tell of a save. Whoever asks for the state has saved just before.
const TOLD_WITHIN: Duration = Duration::from_millis(400);
/// How long the builders wait for the window that opens with a page that is there.
const OPENS_WITHIN: Duration = Duration::from_secs(10);
/// How long the app may take to close its window for a restart.
const CLOSES_WITHIN: Duration = Duration::from_secs(20);

/// What the supervisor has to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Nothing,
    /// The program is another one, and the core has to be too.
    NewCore,
    /// Somebody asked for a restart, and the program is built.
    Restart,
}

/// How the supervisor builds the program and says something.
pub struct Ways<'a> {
    pub build: &'a dyn Fn() -> Result<Builder, AppError>,
    pub say: &'a dyn Fn(&str),
}

/// A question that waits until all is known that was saved before it.
struct Question {
    id: String,
    from: Instant,
}

/// How far a restart is that somebody asked for from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Restart {
    /// It waits for the program.
    Asked,
    /// The app was told.
    Underway(Instant),
}

pub struct Updates {
    checkout: PathBuf,
    files: Files,
    /// `None` when the system watches nothing for us. Then every change needs a restart.
    saves: Option<Saves>,
    pub core: CoreUpdates,
    pub pages: PageBuilder,
    pub screen: Screen,
    /// All that the program is due for is in the page too. The page is what somebody looks at, so it is built first, and has
    /// the processor for itself.
    page_first: bool,
    /// All that the program is due for shows in the page.
    shows_in_page: bool,
    question: Option<Question>,
    answers: Option<String>,
    restart: Option<Restart>,
    /// Tells whether the core that was started last answers.
    new_core: Option<Receiver<bool>>,
    /// Since when the builders wait, because the window needs the disk and the processors itself.
    window_first: Option<Instant>,
    /// Since when no window runs the page.
    opens: Option<String>,
    /// Since when one does.
    open_since: Option<Instant>,
    said_before: u64,
    building_since: Option<SystemTime>,
    /// Since when the last build ran that Cargo has finished, until somebody has kept its program.
    pub built: Option<SystemTime>,
    written: Option<Report>,
}

/// A window that opens gets what was saved since its page was built, as soon as it has said that it is there.
const GETS_CHANGES_WITHIN: Duration = Duration::from_millis(300);

impl Updates {
    pub fn new(
        checkout: &Path,
        files: &Files,
        core: CoreUpdates,
        pages: PageBuilder,
        say: &dyn Fn(&str),
    ) -> Self {
        let saves = Saves::watch(checkout)
            .inspect_err(|error| {
                say(&format!(
                    "a change needs a restart, because nobody tells of it: {error}"
                ))
            })
            .ok();
        let mut screen = Screen::new(true);
        if let Some(why) = pages.why_earlier() {
            screen.page_starts_again(why);
        }
        Self {
            checkout: checkout.to_owned(),
            files: files.clone(),
            saves,
            core,
            pages,
            screen,
            page_first: false,
            shows_in_page: false,
            question: None,
            answers: None,
            restart: None,
            new_core: None,
            window_first: None,
            opens: None,
            open_since: None,
            said_before: 0,
            building_since: None,
            built: None,
            written: None,
        }
    }

    /// Starts the builder of the page, after the window when that has a page to open with.
    pub fn start(&mut self) {
        if self.pages.has_page() {
            self.window_first = Some(Instant::now());
        } else {
            self.pages.start();
        }
    }

    /// Returns at once.
    pub fn look(&mut self, ways: &Ways<'_>) -> Next {
        let saved = self.saves.as_mut().map(Saves::look).unwrap_or_default();
        self.sort(&saved, ways.say);
        let is_open = self.pages.is_on_screen();
        let may_go_on = |since: &mut Instant| is_open || since.elapsed() > OPENS_WITHIN;
        if self.window_first.take_if(may_go_on).is_some() {
            self.pages.start();
        }
        self.pages.look(&mut self.screen, ways.say);
        // Before the program, or all would look done between the two.
        let now = Instant::now();
        if self.pages.is_on_screen() {
            self.open_since.get_or_insert(now);
            self.screen.look(now);
        } else {
            self.open_since = None;
            self.screen.waits_for_window(now);
        }
        let next = self.look_at_program(ways);
        self.hear_question();
        self.write(ways.say);
        next
    }

    fn sort(&mut self, saved: &[String], say: &dyn Fn(&str)) {
        let mut starts_again = None;
        for name in saved {
            let was_due = self.core.is_due();
            let in_program = self.core.saved(&self.checkout.join(name), name);
            if in_program {
                self.screen.is_old(run_by(name), name);
            }
            let in_page = self.pages.concerns(name, in_program);
            if in_program {
                let is_in_both = in_page != Some(false);
                self.page_first = is_in_both && (self.page_first || !was_due);
                let shows = is_in_both && shows_in_page(name);
                self.shows_in_page = shows && (self.shows_in_page || !was_due);
                if !self.shows_in_page {
                    self.screen.program_is_due(name);
                }
            }
            match in_page {
                Some(true) if self.pages.takes_updates() => {
                    let saved = std::fs::metadata(self.checkout.join(name))
                        .and_then(|about| about.modified());
                    if !saved.is_ok_and(|saved| self.screen.has_already(name, saved)) {
                        self.screen.page_saved(name, Instant::now());
                    }
                }
                Some(true) => self.screen.page_saved_early(name),
                Some(false) => {}
                None => starts_again = Some(name),
            }
        }
        if let Some(name) = starts_again {
            say(&format!(
                "Building the whole page, because {name} was saved."
            ));
            self.screen.page_starts_again(&format!("{name} was saved"));
            self.window_first = None;
            self.pages.start();
        }
    }

    /// The window was told to start this core, and `answers` says once whether it does.
    pub fn core_starts(&mut self, answers: Receiver<bool>) {
        self.new_core = Some(answers);
    }

    /// The program is there, and the window goes on with what it had.
    pub fn core_failed(&mut self, words: String) {
        self.new_core = None;
        self.screen.program_failed(words);
    }

    fn look_at_new_core(&mut self) {
        let answers = match self.new_core.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(answers)) => answers,
            Some(Err(TryRecvError::Disconnected)) => false,
        };
        self.new_core = None;
        // Another one is built already, and that one counts.
        if self.core.is_at_work() {
            return;
        }
        if answers {
            self.screen.program_shown();
        } else {
            self.screen.program_failed(
                "The program is built, and its core does not answer. The log of the preview can say why."
                    .to_owned(),
            );
        }
    }

    fn look_at_program(&mut self, ways: &Ways<'_>) -> Next {
        self.look_at_new_core();
        let log = self.files.log();
        let length = || std::fs::metadata(&log).map_or(0, |about| about.len());
        let before = length();
        let is_its_turn =
            !self.page_first || self.restart.is_some() || !self.screen.is_page_behind();
        let may_start = is_its_turn && self.window_first.is_none();
        self.page_first &= !may_start;
        match self.core.look(may_start, ways.build) {
            Err(error) => {
                (ways.say)(&format!("the core stays as it is: {error}"));
                self.screen.program_failed(error.to_string());
                self.restart = None;
            }
            Ok(Found::Nothing) => {
                let has_failed = self.screen.has_program_failed();
                if self.restart == Some(Restart::Asked) && has_failed {
                    // It says so already, and the window would only come back as it is.
                    self.restart = None;
                } else if self.restart == Some(Restart::Asked)
                    && !self.core.is_at_work()
                    && !self.is_settling()
                {
                    self.restart = Some(Restart::Underway(Instant::now()));
                    return Next::Restart;
                }
            }
            Ok(Found::Building(why)) => {
                self.said_before = before;
                self.building_since = Some(SystemTime::now());
                (ways.say)(&format!("Building the program, because {why}."));
                self.screen.program_builds(&why, self.shows_in_page);
            }
            Ok(Found::Failed) => {
                (ways.say)("The program did not build, so the core stays as it is.");
                // Something was saved meanwhile, which can be the repair, and is built next.
                if !self.core.is_due() {
                    self.screen
                        .program_failed(words_since(&log, self.said_before));
                    self.restart = None;
                }
            }
            Ok(Found::Same) => {
                self.built = self.building_since.take();
                if self.new_core.is_some() {
                    self.screen.core_starts();
                } else {
                    self.screen.program_shown();
                }
            }
            Ok(Found::NewProgram) => {
                self.built = self.building_since.take();
                self.screen.core_starts();
                if self.restart == Some(Restart::Asked) {
                    self.restart = Some(Restart::Underway(Instant::now()));
                    return Next::Restart;
                }
                if let State::RestartNeeded { file, .. } = self.screen.state() {
                    (ways.say)(&format!(
                        "The window goes on with its old code. {file} needs a restart."
                    ));
                }
                return Next::NewCore;
            }
        }
        Next::Nothing
    }

    /// The window opens with a program that was built before these files changed.
    pub fn program_is_earlier(&mut self, differs: &[String]) {
        for name in differs {
            self.screen.is_old(run_by(name), name);
        }
        if let Some(name) = differs.first() {
            self.program_is_due(format!("{name} differs in the one that runs"));
        }
    }

    /// It is built, whether something was saved or not.
    pub fn program_is_due(&mut self, why: String) {
        self.shows_in_page = false;
        self.screen.program_builds(&why, false);
        self.core.build_because(why);
        self.page_first = self.pages.why_earlier().is_some();
    }

    /// Whether anybody tells of a save.
    pub fn hears_saves(&self) -> bool {
        self.saves.is_some()
    }

    /// Without somebody who tells what was saved, it is built to find out.
    pub fn build_program(&mut self) {
        self.program_is_due("the app starts again".to_owned());
    }

    /// The program is built, or may be in a moment.
    pub fn is_building_program(&self) -> bool {
        self.core.is_at_work() || self.is_settling()
    }

    fn is_settling(&self) -> bool {
        self.saves.as_ref().is_some_and(Saves::is_settling)
    }

    fn hear_question(&mut self) {
        if let Some((id, wants_restart)) = self.files.take_question() {
            self.question = Some(Question {
                id,
                from: Instant::now(),
            });
            if wants_restart && self.restart.is_none() {
                self.restart = Some(Restart::Asked);
            }
        }
        if let Some(Restart::Underway(since)) = self.restart
            && since.elapsed() > CLOSES_WITHIN
        {
            self.restart = None;
            self.screen.program_failed(
                "The app was asked to restart, and its window did not close.".to_owned(),
            );
        }
        let is_settling = self.is_settling();
        let is_due =
            |question: &mut Question| question.from.elapsed() > TOLD_WITHIN && !is_settling;
        if self.restart.is_none()
            && let Some(question) = self.question.take_if(is_due)
        {
            self.answers = Some(question.id);
        }
    }

    /// The window is a new one, of this build of the program.
    pub fn window_is_new(&mut self, build: String) {
        self.restart = None;
        self.new_core = None;
        self.screen.window_is_new();
        self.core.is_shown(build);
    }

    /// For whoever asks before a window is there, or after its end.
    pub fn write(&mut self, say: &dyn Fn(&str)) {
        let is_open = self.pages.is_on_screen()
            && self
                .open_since
                .is_some_and(|since| since.elapsed() > GETS_CHANGES_WITHIN);
        let since = match is_open && self.restart.is_none() {
            true => None,
            false => Some(self.opens.take().unwrap_or_else(now_iso)),
        };
        self.opens.clone_from(&since);
        let state = match (self.screen.state(), since) {
            // What is built takes longer, and what failed is not better with a window.
            (
                State::UpToDate | State::OnScreen { .. } | State::RestartNeeded { .. },
                Some(since),
            ) => State::Building {
                what: "the window, which loads its page".to_owned(),
                since,
            },
            (state, _) => state,
        };
        let report = Report {
            state,
            is_page_behind: self.screen.is_page_behind() || !is_open,
            answers: self.answers.clone(),
        };
        if self.written.as_ref() == Some(&report) {
            return;
        }
        match report.write(&self.files.state()) {
            Ok(()) => self.written = Some(report),
            // A reader has it open, and it is written the next time.
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {}
            Err(error) => say(&format!("cannot say how far the preview is: {error}")),
        }
    }
}
