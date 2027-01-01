//! Who has the keyboard: dictation into the notes of a pane, and the user's place while an agent uses the page.
//!
//! The logic of both is in `ui-hooks` and `ui-utils-board`, over a page type that whoever starts the app picks.
//! [`PagePaneKeyboard`] hides that type from the pane.

use std::rc::Rc;

use crate::agent_input_focus_guard::{AgentInputFocusGuard, PendingChecks};
use kangentic_shared_types::Session;
use kangentic_ui_hooks::dictation::use_dictation::{DictationActions, DictationPlace};
use kangentic_ui_utils_board::page::Page;
use kangentic_ui_utils_board::terminal::terminal_arrival_focus::focus_is_in_typing_surface;
use web_sys::Element;

pub trait PaneKeyboard {
    /// `dictationPopupActions.moveToInput`
    fn move_dictation_to(&self, field: Element);
    /// `dictationPopupActions.detachInput`
    fn detach_dictation_from(&self, field: Element) -> bool;
    /// `focusIsInTypingSurface`
    fn focus_is_in_typing_surface(&self) -> bool;
    /// The guard of one pane, which is dropped with it.
    fn guard(&self) -> Rc<dyn PaneGuard>;
}

/// [`AgentInputFocusGuard`] on the app's page. `pane` is the element of the pane.
pub trait PaneGuard {
    fn agent_input_started(&self, pane: Option<Element>, last_focused_session_id: Option<String>);
    fn agent_input_ended(&self) -> PendingChecks;
    fn check(&self, pending: PendingChecks, pane: Option<Element>);
    fn finish(&self, pending: PendingChecks, pane: Option<Element>);
    fn user_key_during_drive(&self, sessions: &[Session], bytes: &str) -> Option<String>;
    fn user_gesture(&self, is_trusted: bool, target: Option<Element>);
}

/// [`PaneKeyboard`] for the page type of the app.
#[derive(Clone)]
pub struct PagePaneKeyboard<P: DictationPlace> {
    pub page: P,
    pub dictation: DictationActions<P>,
    pub to_element: fn(Element) -> P::Element,
}

impl<P: DictationPlace> PaneKeyboard for PagePaneKeyboard<P> {
    fn move_dictation_to(&self, field: Element) {
        self.dictation.move_to_input((self.to_element)(field));
    }

    fn detach_dictation_from(&self, field: Element) -> bool {
        self.dictation.detach_input(&(self.to_element)(field))
    }

    fn focus_is_in_typing_surface(&self) -> bool {
        focus_is_in_typing_surface(&self.page)
    }

    fn guard(&self) -> Rc<dyn PaneGuard> {
        Rc::new(PageGuard {
            page: self.page.clone(),
            to_element: self.to_element,
            guard: AgentInputFocusGuard::default(),
        })
    }
}

struct PageGuard<P: Page> {
    page: P,
    to_element: fn(Element) -> P::Element,
    guard: AgentInputFocusGuard<P::Element>,
}

impl<P: Page> PaneGuard for PageGuard<P> {
    fn agent_input_started(&self, pane: Option<Element>, last_focused_session_id: Option<String>) {
        let pane = pane.map(self.to_element);
        self.guard
            .agent_input_started(&self.page, pane.as_ref(), last_focused_session_id);
    }

    fn agent_input_ended(&self) -> PendingChecks {
        self.guard.agent_input_ended()
    }

    fn check(&self, pending: PendingChecks, pane: Option<Element>) {
        self.guard
            .check(pending, &self.page, pane.map(self.to_element).as_ref());
    }

    fn finish(&self, pending: PendingChecks, pane: Option<Element>) {
        self.guard
            .finish(pending, &self.page, pane.map(self.to_element).as_ref());
    }

    fn user_key_during_drive(&self, sessions: &[Session], bytes: &str) -> Option<String> {
        self.guard
            .user_key_during_drive(&self.page, sessions, bytes)
    }

    fn user_gesture(&self, is_trusted: bool, target: Option<Element>) {
        let target = target.map(self.to_element);
        self.guard.user_gesture(is_trusted, target.as_ref());
    }
}
