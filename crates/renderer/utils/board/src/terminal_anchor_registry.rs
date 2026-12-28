//! Where each session's terminal is on the screen, so the dictation chip can stand beside it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use crate::page::Element;
use crate::registration::Registration;

type Anchors<PageElement> = Rc<RefCell<HashMap<String, Vec<PageElement>>>>;

/// The elements that hold each session's terminal, oldest first. A clone is the same list.
#[derive(Clone)]
pub struct TerminalAnchors<PageElement> {
    by_session: Anchors<PageElement>,
}

impl<PageElement> Default for TerminalAnchors<PageElement> {
    fn default() -> Self {
        Self {
            by_session: Anchors::default(),
        }
    }
}

impl<PageElement: Element> TerminalAnchors<PageElement> {
    /// Adds an element for a session. Without either, it does nothing.
    pub fn register(&self, session_id: Option<&str>, element: Option<PageElement>) -> Registration {
        let (Some(session_id), Some(element)) = (session_id.filter(|id| !id.is_empty()), element)
        else {
            return Registration::default();
        };
        let session_id = session_id.to_owned();
        self.by_session
            .borrow_mut()
            .entry(session_id.clone())
            .or_default()
            .push(element.clone());
        let by_session = Rc::clone(&self.by_session);
        Registration::new(move || {
            let mut by_session = by_session.borrow_mut();
            let Some(elements) = by_session.get_mut(&session_id) else {
                return;
            };
            if let Some(place) = elements.iter().position(|other| *other == element) {
                elements.remove(place);
            }
            if elements.is_empty() {
                by_session.remove(&session_id);
            }
        })
    }

    /// The newest of the session's elements that is on the page and takes up room.
    #[must_use]
    pub fn resolve(&self, session_id: Option<&str>) -> Option<PageElement> {
        let by_session = self.by_session.borrow();
        let elements = by_session.get(session_id?)?;
        let mut newest_first = elements.iter().rev();
        newest_first
            .find(|element| element.is_connected() && element.rect().has_area())
            .cloned()
    }
}
