//! The line of the terminals to their sessions, and what tells it which of them the window shows.

use std::cell::OnceCell;
use std::rc::Rc;

use kangentic_artifact_viewer::bridge::messages::sessions::SetFocused;
use kangentic_core_link::{JoinFrom, Request as _, TerminalId};
use kangentic_ui_app::session_line::HostLine;
use kangentic_ui_kit::link::{
    Answer, CoreLink, Following, Joined, RawAnswer, RawUpdate, TerminalUpdate,
};
use kangentic_ui_stores_board::screen::Screens;
use serde_json::Value;

/// The line, for the way to the core. That is made first.
#[derive(Default)]
pub struct ShownSessions(OnceCell<Rc<HostLine>>);

impl ShownSessions {
    /// The page has one line, for as long as it is there.
    pub fn tell(&self, line: &Rc<HostLine>) {
        self.0.get_or_init(|| Rc::clone(line));
    }

    /// The page tells the core which sessions it shows, from more than one place, and the last word counts.
    pub fn asked(&self, params: &Value) {
        let asked = serde_json::from_value::<SetFocused>(params.clone());
        if let (Some(line), Ok(SetFocused { session_ids })) = (self.0.get(), asked) {
            line.show(&session_ids);
        }
    }
}

/// The way to the core, which also tells the line of the terminals which sessions the page shows.
pub struct InView {
    pub core: Rc<dyn CoreLink>,
    pub shown: Rc<ShownSessions>,
    pub screens: Screens,
}

impl CoreLink for InView {
    fn request(&self, name: &'static str, params: Value) -> Answer {
        if name == SetFocused::NAME {
            self.shown.asked(&params);
        }
        self.core.request(name, params)
    }

    fn request_raw(&self, name: &'static str, params: Value) -> RawAnswer {
        if name == SetFocused::NAME {
            self.shown.asked(&params);
        }
        self.core.request_raw(name, params)
    }

    fn follow(&self, topic: &'static str, hear: Box<dyn FnMut(RawUpdate)>) -> Following {
        self.core.follow(topic, hear)
    }

    /// Output comes from the window, where no screen runs.
    fn join(
        &self,
        terminal: TerminalId,
        from: JoinFrom,
        mut hear: Box<dyn FnMut(TerminalUpdate)>,
    ) -> Joined {
        let screens = self.screens.clone();
        let hear = move |update| {
            let _here = screens.enter();
            hear(update);
        };
        self.core.join(terminal, from, Box::new(hear))
    }
}
