//! Everything that a save sets off while the window of a preview is open, and what is known about it.
//!
//! The supervisor calls [`Updates::look`] again and again. It sorts what was saved into the page and the program, starts what
//! has to be built, and writes the one state that `preview --status` and the tools read.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

use super::core_updates::{Build, CoreUpdates, Found};
use super::kept_page::READ_AT_THE_START;
use super::page_builder::{InPage, PageBuilder, Pages, words_since};
use super::saves::Saves;
use crate::error::AppError;
use kangentic_preview::files::{Files, now_iso};
use kangentic_preview::parts::{RunBy, run_by, shows_in_page};
use kangentic_preview::state::{Report, Screen, State};

/// How long the system may take to tell of a save. Whoever asks for the state has saved just before.
const TOLD_WITHIN: Duration = Duration::from_millis(400);
/// How long the builders wait for the window that opens with a page that is there.
const OPENS_WITHIN: Duration = Duration::from_secs(10);
/// How long the app may take to close its window for a restart.
const CLOSES_WITHIN: Duration = Duration::from_secs(20);
/// Whoever asks looks for the answer ten times a second, so none waits for one of so long ago.
const LAST_ANSWERS: usize = 16;

/// What the supervisor has to do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    Nothing,
    /// The program is another one, and the core has to be too.
    NewCore,
    /// The program is another one, and is started when the app starts again.
    Ready,
    /// Somebody asked for a restart, and the program is built.
    Restart,
}

/// How the supervisor builds the program and says something.
pub struct Ways<'a> {
    pub build: &'a dyn Fn() -> Result<Box<dyn Build>, AppError>,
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
    /// It waits for the program, and for the window when that is still to come.
    Asked(Instant),
    /// The app was told to close its window.
    Closing(Instant),
    /// The window is closed, and the next one is still to come.
    Opening,
}

pub struct Updates<P = PageBuilder> {
    checkout: PathBuf,
    files: Files,
    /// `None` when the system watches nothing for us. Then every change needs a new preview.
    saves: Option<Saves>,
    pub core: CoreUpdates,
    pub pages: P,
    pub screen: Screen,
    has_window: bool,
    /// The window is closed, and the next one opens once the program is built. So that does not wait for the page.
    waits_for_program: bool,
    /// Somebody works in the window, so nothing takes a new core or a whole new page before they start the app again.
    waits_for_restart: bool,
    /// Nobody knows what the program was built from that the preview was opened with.
    is_unknown: bool,
    /// Was saved while nobody knew what the page is made from, and whether the program has it.
    not_sorted: BTreeMap<String, bool>,
    /// All that the program is due for is in the page too. The page is what somebody looks at, so it is built first, and has
    /// the processor for itself.
    page_first: bool,
    /// All that the program is due for shows in the page.
    shows_in_page: bool,
    /// More than one can ask at once.
    questions: Vec<Question>,
    answers: Vec<String>,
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
    /// Somebody still finds out what a restart would bring.
    pub is_looked_at: bool,
    /// Since when nobody knows that.
    unknown_since: Option<String>,
    written: Option<Report>,
}

/// A window that opens gets what was saved since its page was built, as soon as it has said that it is there.
const GETS_CHANGES_WITHIN: Duration = Duration::from_millis(300);

impl<P: Pages> Updates<P> {
    pub fn new(
        checkout: &Path,
        files: &Files,
        core: CoreUpdates,
        pages: P,
        saves: Option<Saves>,
        waits_for_restart: bool,
    ) -> Self {
        let mut screen = Screen::new(true);
        if let Some(why) = pages.why_earlier() {
            screen.page_starts_again(why);
        }
        if saves.is_none() {
            // Nobody could ever say that the last save is on the screen.
            screen.is_old(RunBy::Preview, "whatever is saved from now on");
        }
        Self {
            checkout: checkout.to_owned(),
            files: files.clone(),
            saves,
            core,
            pages,
            screen,
            has_window: false,
            waits_for_program: false,
            waits_for_restart,
            is_unknown: false,
            not_sorted: BTreeMap::new(),
            page_first: false,
            shows_in_page: false,
            questions: Vec::new(),
            answers: Vec::new(),
            restart: None,
            new_core: None,
            window_first: None,
            opens: None,
            open_since: None,
            said_before: 0,
            building_since: None,
            built: None,
            is_looked_at: false,
            unknown_since: None,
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
        self.sort_the_rest(ways.say);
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
        let is_alone = self.saves.as_ref().is_some_and(Saves::is_alone) && saved.len() == 1;
        for name in saved {
            if READ_AT_THE_START.contains(&name.as_str()) {
                self.screen.is_old(RunBy::Preview, name);
                continue;
            }
            let was_due = self.core.is_due();
            let in_program = self.core.saved(&self.checkout.join(name), name);
            if in_program {
                self.runs_old_code_of(name);
            }
            let in_page = self.pages.concerns(name, in_program);
            if in_program {
                let is_in_both = in_page != InPage::No;
                self.page_first = is_in_both && (self.page_first || !was_due);
                let shows = is_in_both && in_page != InPage::NotKnownYet && shows_in_page(name);
                self.shows_in_page = shows && (self.shows_in_page || !was_due);
                if !self.shows_in_page {
                    self.screen.program_is_due(name);
                }
            }
            match in_page {
                InPage::Yes if self.pages.takes_updates() => {
                    let saved = std::fs::metadata(self.checkout.join(name))
                        .and_then(|about| about.modified());
                    let is_there = saved.is_ok_and(|saved| {
                        self.screen.has_already(name, saved)
                            || (is_alone && self.screen.is_built_already(name, saved))
                    });
                    if !is_there {
                        self.screen.page_saved(name, Instant::now());
                    }
                }
                InPage::Yes => self.screen.page_saved_early(name),
                InPage::No => {}
                InPage::StartsAgain => starts_again = Some(name),
                InPage::NotKnownYet => {
                    self.not_sorted.insert(name.clone(), in_program);
                }
            }
        }
        if let Some(name) = starts_again {
            self.start_page_again(name, say);
        }
    }

    /// The program that runs has this file as it was. Where a change waits for the restart, the window is old only when the new
    /// program has other code (`stale.rs`), and a comment is none.
    fn runs_old_code_of(&mut self, name: &str) {
        let by = run_by(name);
        if !self.waits_for_restart || by != RunBy::Window {
            self.screen.is_old(by, name);
        }
    }

    /// Once the first page is there, somebody knows what it is made from.
    fn sort_the_rest(&mut self, say: &dyn Fn(&str)) {
        let mut starts_again = None;
        for (name, in_program) in std::mem::take(&mut self.not_sorted) {
            match self.pages.concerns(&name, in_program) {
                InPage::Yes => self.screen.page_saved_before(&name, Instant::now()),
                InPage::No => {}
                InPage::StartsAgain => starts_again = Some(name),
                InPage::NotKnownYet => {
                    self.not_sorted.insert(name, in_program);
                }
            }
        }
        if let Some(name) = starts_again {
            self.start_page_again(&name, say);
        }
    }

    fn start_page_again(&mut self, name: &str, say: &dyn Fn(&str)) {
        say(&format!(
            "Building the whole page, because {name} was saved."
        ));
        self.screen.page_starts_again(&format!("{name} was saved"));
        self.window_first = None;
        self.pages.start();
    }

    /// The window was told to start this core, and `answers` says once whether it does.
    pub fn core_starts(&mut self, answers: Receiver<bool>) {
        self.new_core = Some(answers);
    }

    /// The program is there, and the window goes on with what it had.
    pub fn core_failed(&mut self, words: String) {
        self.new_core = None;
        self.restart = None;
        self.core.nothing_is_shown();
        self.screen.program_failed(words);
    }

    fn look_at_new_core(&mut self) {
        let answers = match self.new_core.as_ref().map(Receiver::try_recv) {
            None | Some(Err(TryRecvError::Empty)) => return,
            Some(Ok(answers)) => answers,
            Some(Err(TryRecvError::Disconnected)) => false,
        };
        self.new_core = None;
        if !answers {
            // The next build can have the same program, and that is no better.
            self.core.nothing_is_shown();
        }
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
        let is_its_turn = !self.page_first
            || self.waits_for_program
            || self.restart.is_some()
            || !self.screen.is_page_behind();
        let may_start = is_its_turn && self.window_first.is_none();
        self.page_first &= !may_start;
        match self.core.look(may_start, ways.build) {
            Err(error) => {
                (ways.say)(&format!("the core stays as it is: {error}"));
                self.screen.program_failed(error.to_string());
            }
            Ok(Found::Nothing) if !self.is_time_for_restart() => {}
            Ok(Found::Nothing) if self.core.has_failed() => {
                // It says so already, and the window would only come back as it is.
                self.restart = None;
            }
            Ok(Found::Nothing) if self.has_window => {
                self.restart = Some(Restart::Closing(Instant::now()));
                return Next::Restart;
            }
            // The window that is still to come is a new one.
            Ok(Found::Nothing) => {}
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
                }
            }
            Ok(Found::Same) => {
                self.is_unknown = false;
                self.built = self.building_since.take();
                if self.new_core.is_some() {
                    self.screen.core_starts();
                } else {
                    self.screen.program_shown();
                }
            }
            Ok(Found::NewProgram) => {
                self.built = self.building_since.take();
                if self.waits_for_restart {
                    self.screen.program_shown();
                } else {
                    self.screen.core_starts();
                }
                if std::mem::take(&mut self.is_unknown) && !self.waits_for_restart {
                    let program = "the program that the preview was opened with";
                    self.screen.is_old(RunBy::Window, program);
                }
                if self.has_window && self.is_time_for_restart() {
                    self.restart = Some(Restart::Closing(Instant::now()));
                    return Next::Restart;
                }
                if self.waits_for_restart {
                    return Next::Ready;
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

    /// Somebody asked for a restart, and all that was saved before that is built.
    fn is_time_for_restart(&self) -> bool {
        let is_asked =
            |restart| matches!(restart, Restart::Asked(since) if since.elapsed() > TOLD_WITHIN);
        self.restart.is_some_and(is_asked) && !self.is_building_program()
    }

    /// The window opens with a program that was built before these files changed.
    pub fn program_is_earlier(&mut self, differs: &[String]) {
        for name in differs {
            self.runs_old_code_of(name);
        }
        if let Some(name) = differs.first() {
            self.program_is_due(format!("{name} differs in the one that runs"));
        }
    }

    /// The window opens with a program that no earlier preview has kept.
    pub fn program_was_not_kept(&mut self) {
        self.is_unknown = !self.core.runs_what_is_saved();
        self.program_is_due("the one that runs was not kept yet".to_owned());
    }

    /// Somebody else's build has written over it before anybody had a copy.
    pub fn program_was_replaced(&mut self) {
        self.core.nothing_is_shown();
        if matches!(self.restart, Some(Restart::Closing(_))) {
            self.restart = Some(Restart::Asked(Instant::now()));
        }
        self.program_is_due("another command has written it meanwhile".to_owned());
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

    /// Whether a restart may be offered for these, when it was offered for `said` before. A merge can change the page and the
    /// program, which are ready minutes apart, and a click in between would bring half of it. Of one that does not build, neither
    /// is offered.
    pub fn may_offer(&self, names: &[&str], said: &[&str]) -> bool {
        let is_whole = || {
            !self.is_building_program()
                && self.built.is_none()
                && !self.is_looked_at
                && !self.core.has_failed()
                && self.screen.is_page_built()
        };
        names.iter().all(|name| said.contains(name)) || is_whole()
    }

    fn is_settling(&self) -> bool {
        self.saves.as_ref().is_some_and(Saves::is_settling)
    }

    fn hear_question(&mut self) {
        let from = Instant::now();
        for (id, wants_restart) in self.files.take_questions() {
            self.questions.push(Question { id, from });
            if wants_restart && self.restart.is_none() {
                self.restart = Some(Restart::Asked(from));
            }
        }
        if let Some(Restart::Closing(since)) = self.restart
            && since.elapsed() > CLOSES_WITHIN
        {
            self.restart = None;
            self.screen.program_failed(
                "The app was asked to restart, and its window did not close.".to_owned(),
            );
        }
        // A restart can still mend what has failed. Of all else the state says that it is still to come.
        let can_be_mended =
            self.restart.is_some() && matches!(self.screen.state(), State::Failed { .. });
        if can_be_mended || self.is_settling() {
            return;
        }
        let is_due = |question: &mut Question| question.from.elapsed() > TOLD_WITHIN;
        let due = self.questions.extract_if(.., is_due);
        self.answers.extend(due.map(|question| question.id));
        let too_old = self.answers.len().saturating_sub(LAST_ANSWERS);
        self.answers.drain(..too_old);
    }

    /// The window is a new one, of this build of the program.
    pub fn window_is_new(&mut self, build: String) {
        let is_newest = self.core.is_newest(&build);
        // One that was asked for since goes on until the newest program is there.
        self.restart
            .take_if(|restart| is_newest || !matches!(restart, Restart::Asked(_)));
        self.has_window = true;
        self.waits_for_program = false;
        self.is_unknown &= !is_newest;
        self.new_core = None;
        self.screen.window_is_new(is_newest);
        self.core.is_shown(build);
    }

    /// It has closed for a restart, and the next one opens with what is built.
    pub fn window_is_gone(&mut self) {
        self.has_window = false;
        self.waits_for_program = !self.waits_for_restart;
        self.pages.window_is_gone();
        if matches!(self.restart, Some(Restart::Closing(_))) {
            self.restart = Some(Restart::Opening);
        }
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
        let is_unknown = self.waits_for_restart && (self.built.is_some() || self.is_looked_at);
        let unknown = self.unknown_since.take();
        self.unknown_since = is_unknown.then(|| unknown.unwrap_or_else(now_iso));
        let state = match (self.screen.state(), since) {
            // What is built takes longer, and what failed is not better with a window.
            (
                State::UpToDate | State::OnScreen { .. } | State::RestartNeeded { .. },
                Some(since),
            ) => State::Building {
                what: "the window, which loads its page".to_owned(),
                since,
            },
            // The answer can be that a restart is needed.
            (State::UpToDate, None) if self.unknown_since.is_some() => State::Building {
                what: "what a restart would bring".to_owned(),
                since: self.unknown_since.clone().unwrap_or_default(),
            },
            (state, _) => state,
        };
        let report = Report {
            state,
            is_page_behind: self.screen.is_page_behind()
                || !is_open
                || self.is_settling()
                || self.pages.why_earlier().is_some(),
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

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::io;
    use std::rc::Rc;
    use std::sync::mpsc::channel;

    use kangentic_core::build_of;

    use super::*;
    use crate::tooling::preview::saves::{SETTLES, TOLD_LATE};
    use kangentic_preview::front::Heard;

    /// A page and its builder, as a test says they are.
    #[derive(Default)]
    struct FakePages {
        starts: usize,
        windows_gone: usize,
        has_page: bool,
        is_on_screen: bool,
        /// None while nobody knows what the page is made from.
        made_from: Option<Vec<&'static str>>,
        why_earlier: Option<&'static str>,
        heard: Vec<(Heard, SystemTime)>,
    }

    impl Pages for FakePages {
        fn start(&mut self) {
            self.starts += 1;
        }

        fn look(&mut self, screen: &mut Screen, _: &dyn Fn(&str)) {
            for (heard, at) in self.heard.drain(..) {
                if heard == Heard::Building {
                    screen.began(at);
                }
                screen.heard(&heard, Instant::now(), || "error: no".to_owned());
            }
        }

        fn concerns(&self, name: &str, _: bool) -> InPage {
            match &self.made_from {
                None => InPage::NotKnownYet,
                Some(files) if !files.contains(&name) => InPage::No,
                Some(_) if name.ends_with("Cargo.toml") => InPage::StartsAgain,
                Some(_) => InPage::Yes,
            }
        }

        fn takes_updates(&self) -> bool {
            self.why_earlier.is_none()
        }

        fn has_page(&self) -> bool {
            self.has_page
        }

        fn is_on_screen(&self) -> bool {
            self.is_on_screen
        }

        fn why_earlier(&self) -> Option<&str> {
            self.why_earlier
        }

        fn waits_for_the_restart(&self) -> bool {
            false
        }

        fn window_is_gone(&mut self) {
            self.windows_gone += 1;
        }
    }

    /// A build of the program that ends when the test says so.
    struct FakeBuild(Rc<Cell<Option<bool>>>);

    impl Build for FakeBuild {
        fn ended(&mut self) -> io::Result<Option<bool>> {
            Ok(self.0.take())
        }
    }

    const CORE: &str = "crates/core/src/quit.rs";
    const WINDOW: &str = "crates/app/src/window.rs";
    const CARD: &str = "crates/renderer/components/board/src/card.rs";
    const LONG_AGO: Duration = Duration::from_secs(60);

    struct Preview {
        checkout: tempfile::TempDir,
        updates: Updates<FakePages>,
        ended: Rc<Cell<Option<bool>>>,
        said: RefCell<Vec<String>>,
    }

    impl Preview {
        fn program(&self) -> PathBuf {
            self.checkout.path().join("built").join("app")
        }

        /// The window has the newest page and program.
        fn up_to_date() -> Self {
            let mut preview = Self::with(FakePages {
                has_page: true,
                is_on_screen: true,
                made_from: Some(vec![CARD, "crates/renderer/components/board/Cargo.toml"]),
                ..FakePages::default()
            });
            preview.updates.program_is_earlier(&[]);
            preview.opens();
            preview
        }

        fn with(pages: FakePages) -> Self {
            let checkout = tempfile::tempdir().unwrap();
            let write = |name: &str, text: &str| {
                let file = checkout.path().join(name);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::write(file, text).unwrap();
            };
            for name in [CORE, WINDOW, CARD] {
                write(name, "");
            }
            write("built/app", "first");
            let program = checkout.path().join("built").join("app");
            let sources = [CORE, WINDOW, CARD].map(|name| checkout.path().join(name));
            // As Cargo writes it down after each build.
            let list = sources
                .each_ref()
                .map(|source| source.display().to_string());
            let list = format!(
                "app: {}\n",
                list.map(|name| name.replace(' ', "\\ ")).join(" ")
            );
            fs::write(program.with_extension("d"), list).unwrap();
            let files = Files::with_temp(checkout.path(), 5174, checkout.path());
            files.make_folders().unwrap();
            let core =
                CoreUpdates::new(program.clone(), build_of(&program).unwrap(), sources.into());
            let mut saves = Saves::watch(checkout.path(), SETTLES).unwrap();
            saves.begin(Saves::contents_of(checkout.path()));
            // Windows tells late of the folders that were made just now. macOS tells of the files in them too, and what is told
            // that early counts as a save.
            let is_mac = cfg!(target_os = "macos");
            let quiet = Instant::now()
                + if is_mac {
                    TOLD_LATE
                } else {
                    Duration::from_millis(500)
                };
            while Instant::now() < quiet || saves.is_settling() {
                assert!(saves.look().is_empty() || is_mac, "nothing was saved");
                std::thread::sleep(Duration::from_millis(10));
            }
            Self {
                updates: Updates::new(checkout.path(), &files, core, pages, Some(saves), false),
                checkout,
                ended: Rc::default(),
                said: RefCell::default(),
            }
        }

        fn look(&mut self) -> Next {
            let build = || Ok(Box::new(FakeBuild(Rc::clone(&self.ended))) as Box<dyn Build>);
            let say = |line: &str| self.said.borrow_mut().push(line.to_owned());
            self.updates.look(&Ways {
                build: &build,
                say: &say,
            })
        }

        fn saved(&mut self, names: &[&str]) {
            let names: Vec<String> = names.iter().map(|name| (*name).to_owned()).collect();
            self.updates.sort(&names, &|_| {});
        }

        /// The build that runs ends. One that worked has written this.
        fn ends(&mut self, program: Option<&str>) -> Next {
            if let Some(text) = program {
                fs::write(self.program(), text).unwrap();
            }
            self.ended.set(Some(program.is_some()));
            self.look()
        }

        /// A window opens with the program that is there, and shows its page.
        fn opens(&mut self) {
            let build = build_of(&self.program()).unwrap();
            self.updates.window_is_new(build);
            self.updates.pages.is_on_screen = true;
            self.updates.open_since = Instant::now().checked_sub(LONG_AGO);
        }

        fn asks(&mut self, id: &str, wants_restart: bool) {
            self.updates.files.ask(id, wants_restart).unwrap();
            self.updates.hear_question();
            self.time_goes_by();
        }

        /// Whatever was asked, was asked long ago.
        fn time_goes_by(&mut self) {
            let long_ago = Instant::now().checked_sub(LONG_AGO).unwrap();
            for question in &mut self.updates.questions {
                question.from = long_ago;
            }
            if let Some(Restart::Asked(since) | Restart::Closing(since)) = &mut self.updates.restart
            {
                *since = long_ago;
            }
        }

        fn report(&mut self) -> Report {
            self.look();
            Report::read(&self.updates.files.state()).unwrap()
        }

        fn state(&mut self) -> State {
            self.report().state
        }
    }

    fn builds(state: &State) -> bool {
        matches!(state, State::Building { .. })
    }

    /// The app that somebody works in is told that a new program is ready, and never gets it by itself.
    #[test]
    fn a_merge_beside_somebody_who_works_waits_for_the_restart() {
        let mut app = Preview::up_to_date();
        app.updates.waits_for_restart = true;
        app.saved(&[CORE]);
        assert_eq!(app.look(), Next::Nothing);
        // The next merge comes before the first is built, and only the newest counts.
        app.saved(&[WINDOW]);
        assert_eq!(app.ends(Some("second")), Next::Nothing);
        assert_eq!(app.look(), Next::Nothing, "it is built once more");
        assert_eq!(app.ends(Some("the third")), Next::Ready);
        assert!(builds(&app.state()), "nobody knows yet what it brings");
        app.updates.built = None;
        app.updates.is_looked_at = true;
        assert!(builds(&app.state()));
        app.updates.is_looked_at = false;
        assert_eq!(
            app.state(),
            State::UpToDate,
            "whoever compares the code says that the window is old"
        );
        assert_eq!(app.look(), Next::Nothing, "once");
        // One that does not build changes nothing, and the next one is tried.
        app.saved(&[CORE]);
        app.look();
        assert_eq!(app.ends(None), Next::Nothing);
        assert!(matches!(app.state(), State::Failed { .. }));
        app.saved(&[CORE]);
        app.look();
        assert_eq!(app.ends(Some("the fourth one")), Next::Ready);
        app.updates.built = None;
        // The start again takes the page that waited too, and the builds go on beside it.
        assert_eq!(app.updates.pages.windows_gone, 0);
        app.updates.window_is_gone();
        assert_eq!(app.updates.pages.windows_gone, 1);
        assert!(!app.updates.waits_for_program);
        app.opens();
        assert_eq!(app.state(), State::UpToDate);
    }

    /// The page of a merge is ready long before its program, or after it.
    #[test]
    fn a_restart_is_offered_for_the_whole_merge() {
        let mut app = Preview::up_to_date();
        app.updates.waits_for_restart = true;
        let offers = |app: &Preview| app.updates.may_offer(&["page"], &[]);
        assert!(offers(&app));
        app.saved(&["crates/renderer/components/board/Cargo.toml", CORE]);
        app.updates.pages.heard = vec![(Heard::Built, SystemTime::now())];
        app.look();
        app.look();
        assert!(!offers(&app), "the program is still built");
        assert!(app.updates.may_offer(&["page"], &["main", "page"]));
        assert!(app.updates.may_offer(&[], &["page"]), "the window is new");
        assert_eq!(app.ends(Some("second")), Next::Ready);
        assert!(!offers(&app), "nobody knows yet what the program brings");
        app.updates.built = None;
        app.updates.is_looked_at = true;
        assert!(!offers(&app), "somebody still finds that out");
        assert!(app.updates.may_offer(&[], &["main"]), "less than before");
        app.updates.is_looked_at = false;
        assert!(offers(&app));
        // The program is ready, and the page does not build before it is mended.
        app.updates.pages.heard = vec![(Heard::Building, SystemTime::now())];
        app.look();
        assert!(!offers(&app), "the page is still built");
        app.updates.pages.heard = vec![(Heard::Failed, SystemTime::now())];
        app.look();
        assert!(!offers(&app), "the page does not build");
        app.updates.pages.heard = vec![(Heard::Built, SystemTime::now())];
        app.look();
        assert!(offers(&app));
        app.saved(&[CORE]);
        app.look();
        app.ends(None);
        assert!(!offers(&app), "the program does not build");
    }

    /// The window opens with an earlier program, and is no newer because it opens.
    #[test]
    fn a_window_of_an_earlier_program_has_not_what_was_saved() {
        let mut preview = Preview::with(FakePages {
            has_page: true,
            ..FakePages::default()
        });
        preview.updates.program_is_earlier(&[WINDOW.to_owned()]);
        preview.opens();
        assert!(builds(&preview.state()));
        assert_eq!(preview.ends(Some("second")), Next::NewCore);
        let (tell, answers) = channel();
        preview.updates.core_starts(answers);
        assert!(builds(&preview.state()), "its core does not answer yet");
        tell.send(true).unwrap();
        assert!(matches!(preview.state(), State::RestartNeeded { file, .. } if file == WINDOW));
        preview.updates.window_is_gone();
        preview.opens();
        assert_eq!(preview.state(), State::UpToDate);
    }

    #[test]
    fn a_program_that_does_not_build_is_still_a_failure_in_the_next_window() {
        let mut preview = Preview::up_to_date();
        preview.saved(&[CORE]);
        preview.look();
        preview.ends(None);
        assert!(matches!(preview.state(), State::Failed { .. }));
        preview.updates.window_is_gone();
        preview.opens();
        assert!(matches!(preview.state(), State::Failed { .. }));
    }

    /// Nobody can tell which files the window was made from.
    #[test]
    fn a_program_of_unknown_sources_needs_a_restart_when_the_build_is_another_one() {
        for (is_other, text) in [(true, "second"), (false, "first")] {
            let mut preview = Preview::up_to_date();
            let later = SystemTime::now() + LONG_AGO;
            let source = fs::File::options()
                .append(true)
                .open(preview.checkout.path().join(CORE));
            source.unwrap().set_modified(later).unwrap();
            preview.updates.program_was_not_kept();
            preview.look();
            if is_other {
                assert_eq!(preview.ends(Some(text)), Next::NewCore);
            } else {
                preview.ended.set(Some(true));
                assert_eq!(preview.look(), Next::Nothing);
            }
            preview.updates.screen.program_shown();
            let state = preview.state();
            assert_eq!(
                matches!(state, State::RestartNeeded { .. }),
                is_other,
                "{state:?}"
            );
        }
    }

    /// The program waits for the page while a window is open. With none, both would wait for each other.
    #[test]
    fn a_closed_window_waits_for_the_program_and_not_for_the_page() {
        let mut preview = Preview::up_to_date();
        preview.updates.core = {
            let program = preview.program();
            let sources = [CARD].map(|name| preview.checkout.path().join(name));
            CoreUpdates::new(program.clone(), build_of(&program).unwrap(), sources.into())
        };
        preview.saved(&[CARD]);
        preview.look();
        assert!(preview.updates.core.is_due(), "the page comes first");
        preview.updates.window_is_gone();
        preview.updates.pages.is_on_screen = false;
        preview.look();
        assert!(!preview.updates.core.is_due() && preview.updates.is_building_program());
        preview.ends(Some("second"));
        assert!(
            !preview.updates.is_building_program(),
            "the window can open"
        );
    }

    /// The build brings the very program that did not answer.
    #[test]
    fn a_core_that_did_not_answer_is_not_there_because_the_next_build_is_the_same() {
        let mut preview = Preview::up_to_date();
        preview.saved(&[CORE]);
        preview.look();
        assert_eq!(preview.ends(Some("second")), Next::NewCore);
        let (tell, answers) = channel();
        preview.updates.core_starts(answers);
        tell.send(false).unwrap();
        assert!(matches!(preview.state(), State::Failed { .. }));
        preview.saved(&[CORE]);
        preview.look();
        preview.ended.set(Some(true));
        assert_eq!(preview.look(), Next::NewCore, "it is tried once more");
        assert!(builds(&preview.state()));
        preview.updates.core_failed("no room".to_owned());
        assert!(matches!(preview.state(), State::Failed { .. }));
    }

    #[test]
    fn a_restart_waits_for_the_repair_and_not_for_a_program_that_has_failed() {
        let mut preview = Preview::up_to_date();
        preview.saved(&[CORE]);
        preview.look();
        preview.asks("1", true);
        preview.ends(None);
        assert_eq!(preview.look(), Next::Nothing);
        assert_eq!(
            preview.updates.restart, None,
            "the window would come back as it is"
        );
        let report = preview.report();
        assert_eq!(report.answers, ["1"]);
        assert!(matches!(report.state, State::Failed { .. }));

        // This time the repair was saved right before.
        preview.updates.files.ask("2", true).unwrap();
        preview.updates.hear_question();
        assert_eq!(preview.look(), Next::Nothing);
        assert!(
            preview.updates.restart.is_some(),
            "the system can still tell of it"
        );
        preview.saved(&[CORE]);
        preview.time_goes_by();
        assert_eq!(preview.look(), Next::Nothing);
        assert!(!preview.updates.answers.contains(&"2".to_owned()) || builds(&preview.state()));
        assert_eq!(preview.ends(Some("second")), Next::Restart);
        preview.updates.window_is_gone();
        preview.updates.pages.is_on_screen = false;
        assert!(builds(&preview.state()));
        preview.opens();
        assert_eq!(preview.state(), State::UpToDate);
        assert!(preview.report().answers.contains(&"2".to_owned()));
    }

    #[test]
    fn only_a_window_that_stays_open_has_not_closed() {
        let mut preview = Preview::up_to_date();
        preview.asks("1", true);
        assert_eq!(preview.look(), Next::Restart);
        preview.updates.window_is_gone();
        preview.updates.pages.is_on_screen = false;
        preview.time_goes_by();
        assert!(
            builds(&preview.state()),
            "the build can take longer than the window"
        );
        preview.opens();
        assert_eq!(preview.state(), State::UpToDate);

        preview.asks("2", true);
        assert_eq!(preview.look(), Next::Restart);
        preview.time_goes_by();
        assert!(
            matches!(preview.state(), State::Failed { words, .. } if words.contains("did not close"))
        );
    }

    /// The first page is still built, so there is nothing to restart.
    #[test]
    fn a_restart_before_the_first_window_is_there_with_it() {
        let mut preview = Preview::with(FakePages {
            why_earlier: Some("no page was kept"),
            ..FakePages::default()
        });
        preview.updates.program_is_earlier(&[]);
        preview.updates.start();
        assert_eq!(preview.updates.pages.starts, 1);
        preview.asks("1", true);
        assert_eq!(preview.look(), Next::Nothing);
        assert!(builds(&preview.state()));
        preview.updates.pages.why_earlier = None;
        preview.updates.pages.has_page = true;
        let built = (Heard::Built, SystemTime::now());
        preview.updates.pages.heard.push(built);
        assert_eq!(preview.look(), Next::Nothing);
        preview.opens();
        assert_eq!(
            (preview.state(), preview.updates.restart),
            (State::UpToDate, None)
        );
    }

    #[test]
    fn everybody_who_asks_gets_an_answer() {
        let mut preview = Preview::up_to_date();
        preview.updates.files.ask("1", false).unwrap();
        preview.updates.files.ask("2", false).unwrap();
        // Neither is due, unless this computer stood still for as long as a save may take to be told of.
        let asked = Instant::now();
        let early = preview.report().answers;
        assert!(
            early.is_empty() || asked.elapsed() > TOLD_WITHIN,
            "a save can still be told of"
        );
        preview.updates.files.ask("3", false).unwrap();
        preview.look();
        preview.time_goes_by();
        let mut answers = preview.report().answers;
        answers.sort();
        assert_eq!(answers, ["1", "2", "3"]);
        for id in 4..40 {
            preview.asks(&id.to_string(), false);
        }
        let answers = preview.report().answers;
        assert_eq!(answers.len(), LAST_ANSWERS);
        assert_eq!(answers.last().unwrap(), "39");
    }

    /// Until the first page is there, nobody knows whether this file is in it.
    #[test]
    fn a_save_during_the_first_page_is_looked_at_after_it() {
        for (name, is_in_page) in [(CARD, true), (CORE, false)] {
            let mut preview = Preview::with(FakePages {
                why_earlier: Some("no page was kept"),
                ..FakePages::default()
            });
            preview.saved(&[name]);
            assert!(builds(&preview.state()));
            preview.updates.pages.why_earlier = None;
            preview.updates.pages.has_page = true;
            preview.updates.pages.is_on_screen = true;
            preview.updates.pages.made_from = Some(vec![CARD]);
            let built = (Heard::Built, SystemTime::now());
            preview.updates.pages.heard.push(built);
            preview.look();
            assert_eq!(
                preview.updates.screen.is_page_behind(),
                is_in_page,
                "{name}"
            );
            assert!(preview.updates.not_sorted.is_empty());
        }
    }

    #[test]
    fn a_manifest_of_the_page_starts_its_builder_again() {
        let mut preview = Preview::up_to_date();
        preview.saved(&["crates/renderer/components/board/Cargo.toml"]);
        assert_eq!(preview.updates.pages.starts, 1);
        let state = preview.state();
        assert!(
            matches!(&state, State::Building { what, .. } if what.contains("the whole page")),
            "{state:?}"
        );
    }

    #[test]
    fn what_is_read_only_at_the_start_needs_a_new_preview() {
        let mut preview = Preview::up_to_date();
        preview.saved(&[".cargo/config.toml"]);
        let state = preview.state();
        assert!(
            matches!(&state, State::RestartNeeded { why, .. } if why.contains("open it again")),
            "{state:?}"
        );
    }

    #[test]
    fn nothing_is_up_to_date_when_nobody_tells_of_a_save() {
        let mut preview = Preview::up_to_date();
        let core = CoreUpdates::new(
            preview.program(),
            build_of(&preview.program()).unwrap(),
            Vec::new(),
        );
        let pages = FakePages {
            has_page: true,
            is_on_screen: true,
            ..FakePages::default()
        };
        let files = preview.updates.files.clone();
        preview.updates = Updates::new(preview.checkout.path(), &files, core, pages, None, false);
        preview.opens();
        assert!(matches!(preview.state(), State::RestartNeeded { .. }));
    }

    #[test]
    fn the_tools_are_told_of_an_earlier_page_and_of_a_save_that_settles() {
        let mut preview = Preview::up_to_date();
        assert!(!preview.report().is_page_behind);
        preview.updates.pages.why_earlier = Some("card.rs differs in it");
        preview.updates.screen.page_failed("error: no".to_owned());
        let report = preview.report();
        assert!(matches!(report.state, State::Failed { .. }) && report.is_page_behind);
        let mut preview = Preview::up_to_date();
        fs::write(preview.checkout.path().join(CARD), "saved").unwrap();
        let end = Instant::now() + Duration::from_secs(5);
        while !preview.updates.is_settling() && Instant::now() < end {
            preview.look();
        }
        assert!(preview.report().is_page_behind);
    }

    /// Any command of the app writes the same file.
    #[test]
    fn a_program_that_somebody_else_has_replaced_is_built_again() {
        let mut preview = Preview::up_to_date();
        preview.asks("1", true);
        assert_eq!(preview.look(), Next::Restart);
        preview.updates.program_was_replaced();
        preview.look();
        assert!(preview.updates.is_building_program());
        preview.time_goes_by();
        assert_eq!(preview.ends(Some("second")), Next::Restart);
    }
}
