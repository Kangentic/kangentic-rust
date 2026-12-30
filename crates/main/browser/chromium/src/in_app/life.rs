//! Chromium starts once in a process, and never again after it ended. So a browser that ends here only closes its
//! pages, and the next one uses the Chromium that is there. That one keeps the data folder it began with.

use std::path::{Path, PathBuf};

use crate::link::{ToApp, ToHelper};

/// What a new browser has to do.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Start {
    /// The first one loads Chromium and starts it.
    Load,
    /// Chromium is there.
    Reuse,
}

#[derive(Default)]
enum State {
    #[default]
    Never,
    /// Somebody wants it, and it is not loaded yet.
    Starting,
    Running,
    /// Chromium is there, and no browser uses it.
    Resting,
    /// It did not start, and there is no second try.
    Failed(String),
    /// The app ends.
    Over,
}

/// Which browser runs, counted from 1. What belongs to an earlier one says nothing any more.
pub(crate) type Run = u64;

#[derive(Default)]
pub(crate) struct Life {
    state: State,
    run: Run,
    /// Chromium takes its data folder at its start, and no other one later.
    data_dir: Option<PathBuf>,
}

impl Life {
    pub(crate) const fn new() -> Self {
        Self {
            state: State::Never,
            run: 0,
            data_dir: None,
        }
    }

    /// Whether a new browser can start, and how.
    pub(crate) fn start(&mut self, data_dir: &Path) -> Result<(Run, Start), String> {
        let start = match &self.state {
            State::Never => Start::Load,
            State::Resting => Start::Reuse,
            State::Starting | State::Running => {
                return Err("a browser runs in this app already".to_owned());
            }
            State::Failed(why) => {
                return Err(format!(
                    "the browser cannot start before the app does: {why}"
                ));
            }
            State::Over => return Err("the app ends".to_owned()),
        };
        if self
            .data_dir
            .as_ref()
            .is_some_and(|known| known != data_dir)
        {
            return Err("the browser of this app has another data folder".to_owned());
        }
        self.data_dir = Some(data_dir.to_owned());
        self.state = match start {
            Start::Load => State::Starting,
            Start::Reuse => State::Running,
        };
        self.run += 1;
        Ok((self.run, start))
    }

    /// The browser that runs, or the last one that did.
    pub(crate) const fn run(&self) -> Run {
        self.run
    }

    /// Whether the start still waits for its turn. It does not once the app ends.
    pub(crate) const fn is_starting(&self) -> bool {
        matches!(self.state, State::Starting)
    }

    /// Chromium is there. Nothing of it may be called before this.
    pub(crate) fn loaded(&mut self) {
        if self.is_starting() {
            self.state = State::Running;
        }
    }

    /// The first start did not work.
    pub(crate) fn failed(&mut self, why: String) {
        self.state = State::Failed(why);
    }

    const fn is_running(&self, run: Run) -> bool {
        matches!(self.state, State::Starting | State::Running) && self.run == run
    }

    /// Whether what the app says to this browser still goes to it.
    pub(crate) const fn hears(&self, run: Run, message: &ToHelper) -> bool {
        match message {
            // It knows its data folder already.
            ToHelper::Start { .. } => false,
            ToHelper::Answer { .. } => self.takes_answers(run),
            _ => self.is_running(run),
        }
    }

    /// Whether a page may still wait for what the app answers. It does while its browser closes with the app too.
    const fn takes_answers(&self, run: Run) -> bool {
        matches!(self.state, State::Starting | State::Running | State::Over) && self.run == run
    }

    /// The pages of this browser are closed. Answers no when it was not running any more.
    pub(crate) fn rest(&mut self, run: Run) -> bool {
        let is_running = self.is_running(run);
        if is_running {
            self.state = State::Resting;
        }
        is_running
    }

    /// Whether Chromium may hold the files of a profile, now or once it had its turn to load.
    pub(crate) const fn keeps_files(&self) -> bool {
        self.is_starting() || self.is_loaded()
    }

    /// Whether Chromium is there.
    pub(crate) const fn is_loaded(&self) -> bool {
        matches!(self.state, State::Running | State::Resting)
    }

    /// The app ends. Answers whether Chromium has to end first.
    pub(crate) fn end(&mut self) -> bool {
        let was_loaded = self.is_loaded();
        self.state = State::Over;
        was_loaded
    }
}

/// What the app says to a browser. It waits until Chromium is ready, and comes in its order then.
pub(crate) enum Inbox<T> {
    Waiting(Vec<T>),
    Open,
}

impl<T> Default for Inbox<T> {
    fn default() -> Self {
        Self::Waiting(Vec::new())
    }
}

impl<T> Inbox<T> {
    /// Gives the message back when it can go on at once.
    pub(crate) fn take(&mut self, message: T) -> Option<T> {
        match self {
            Self::Open => Some(message),
            Self::Waiting(waiting) => {
                waiting.push(message);
                None
            }
        }
    }

    /// Chromium is ready. Answers what waited.
    pub(crate) fn open(&mut self) -> Vec<T> {
        match std::mem::replace(self, Self::Open) {
            Self::Waiting(waiting) => waiting,
            Self::Open => Vec::new(),
        }
    }
}

/// Chromium did not start. What the app hears for everything it asked of it by then.
pub(crate) fn refusals(waiting: Vec<(ToHelper, Vec<u8>)>, why: &str) -> Vec<ToApp> {
    let refusal = |message| match message {
        ToHelper::Create(page) => Some(ToApp::NotCreated {
            pane: page.pane,
            message: why.to_owned(),
        }),
        ToHelper::ClearProfile { clear, .. } => Some(ToApp::Cleared {
            clear,
            error: Some(why.to_owned()),
        }),
        _ => None,
    };
    waiting
        .into_iter()
        .filter_map(|(message, _)| refusal(message))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::{Answer, NewPage};

    fn here() -> &'static Path {
        Path::new("/data/panes")
    }

    fn running() -> Life {
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        life.loaded();
        life
    }

    #[test]
    fn a_browser_with_another_data_folder_is_refused() {
        let mut life = running();
        assert!(life.rest(1));
        assert!(
            life.start(Path::new("/data/others"))
                .unwrap_err()
                .contains("folder")
        );
        assert_eq!(
            life.start(here()),
            Ok((2, Start::Reuse)),
            "the refused one changed nothing"
        );
    }

    #[test]
    fn chromium_starts_once_and_every_later_browser_uses_it() {
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        assert!(
            life.is_running(1) && !life.is_loaded(),
            "it only waits for its turn"
        );
        assert!(life.start(here()).is_err(), "one at a time");
        assert!(
            life.keeps_files(),
            "it will hold them by the time they would go"
        );
        life.loaded();
        assert!(life.is_loaded() && !life.is_starting());
        assert!(life.start(here()).is_err(), "one at a time");
        assert!(life.rest(1));
        assert!(
            life.is_loaded() && life.keeps_files(),
            "it still holds its files"
        );
        assert_eq!(life.start(here()), Ok((2, Start::Reuse)));
        assert!(life.is_running(2) && !life.is_running(1));
        assert_eq!(life.run(), 2);
    }

    #[test]
    fn what_is_left_of_an_earlier_browser_does_not_end_the_next() {
        let mut life = running();
        assert!(life.rest(1));
        assert!(!life.rest(1));
        assert_eq!(life.start(here()), Ok((2, Start::Reuse)));
        assert!(!life.rest(1));
        assert!(life.is_running(2));
    }

    #[test]
    fn a_failed_start_is_the_only_one() {
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        life.failed("no such file".to_owned());
        assert!(!life.is_loaded() && !life.keeps_files());
        assert!(!life.end(), "there is nothing to end");
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        life.failed("no such file".to_owned());
        assert!(life.start(here()).unwrap_err().contains("no such file"));
        assert!(life.start(here()).unwrap_err().contains("no such file"));
    }

    #[test]
    fn nothing_starts_once_the_app_ends() {
        let mut life = Life::new();
        assert!(!life.end());
        assert!(life.start(here()).is_err());
        let mut life = running();
        assert!(life.end());
        assert!(!life.end(), "it ends once");
        assert!(!life.rest(1));
        assert!(life.start(here()).is_err());
    }

    #[test]
    fn an_app_that_ends_before_chromium_had_its_turn_has_nothing_to_end() {
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        assert!(life.is_starting());
        assert!(!life.end());
        assert!(!life.is_starting(), "its turn comes too late");
        life.loaded();
        assert!(!life.is_loaded(), "a late word changes nothing");
    }

    #[test]
    fn a_page_that_waits_while_the_app_ends_still_gets_its_answer() {
        let answer = ToHelper::Answer {
            ask: 1,
            answer: Answer::Yes,
        };
        let mut life = running();
        assert!(life.hears(1, &answer) && !life.hears(2, &answer));
        assert!(life.end());
        assert!(
            life.hears(1, &answer) && !life.hears(1, &ToHelper::Quit),
            "answers, and nothing else"
        );
        let mut life = running();
        assert!(life.rest(1));
        assert!(!life.hears(1, &answer));
    }

    #[test]
    fn a_browser_hears_what_is_meant_for_it_and_not_for_the_last_one() {
        let start = ToHelper::Start {
            data_dir: here().to_owned(),
        };
        let mut life = Life::new();
        assert_eq!(life.start(here()), Ok((1, Start::Load)));
        assert!(
            life.hears(1, &ToHelper::Quit),
            "it waits in the inbox while Chromium loads"
        );
        assert!(!life.hears(1, &start));
        life.loaded();
        assert!(life.rest(1));
        assert!(!life.hears(1, &ToHelper::Quit));
        assert_eq!(life.start(here()), Ok((2, Start::Reuse)));
        assert!(life.hears(2, &ToHelper::Quit) && !life.hears(1, &ToHelper::Quit));
    }

    #[test]
    fn a_failed_start_says_why_to_all_that_waited_for_it() {
        let page = NewPage {
            pane: 4,
            folder: "one".to_owned(),
            window: 1,
            width: 1,
            height: 1,
            url: None,
            user_agent: None,
            start_scripts: Vec::new(),
            own: None,
        };
        let clear = ToHelper::ClearProfile {
            clear: 5,
            folder: "two".to_owned(),
            window: 2,
        };
        let waiting = [ToHelper::Create(page), ToHelper::Focus { pane: 4 }, clear];
        let refused = refusals(waiting.map(|message| (message, Vec::new())).into(), "no");
        let expected = [
            ToApp::NotCreated {
                pane: 4,
                message: "no".to_owned(),
            },
            ToApp::Cleared {
                clear: 5,
                error: Some("no".to_owned()),
            },
        ];
        assert_eq!(refused, expected);
    }

    #[test]
    fn what_the_app_says_early_waits_and_keeps_its_order() {
        let mut inbox = Inbox::default();
        assert_eq!(inbox.take(1), None);
        assert_eq!(inbox.take(2), None);
        assert_eq!(inbox.open(), [1, 2]);
        assert_eq!(inbox.take(3), Some(3));
        assert!(inbox.open().is_empty());
    }
}
