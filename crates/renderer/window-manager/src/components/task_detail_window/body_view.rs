//! What picks the face of the window's body, held still while the window closes.

use std::cell::{Cell, RefCell};

use kangentic_ui_utils_board::board::task_progress::SessionDisplayKind;

/// `BodySessionView`
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct BodyView {
    pub(super) session_id: Option<String>,
    pub(super) display_kind: SessionDisplayKind,
    pub(super) is_suspended: bool,
    pub(super) is_toggling: bool,
}

/// The window goes on showing itself while it fades. A pause closes it in the same step in which the session gets
/// suspended, and the body would show its Resume button on the way out. So a request to close holds the view the
/// person last saw.
///
/// It tells nobody of a change: the draw that follows one asks for the view anyway.
#[derive(Debug)]
pub(super) struct ClosingView {
    /// The view of the last draw.
    last: RefCell<BodyView>,
    held: RefCell<Option<BodyView>>,
    was_dormant: Cell<bool>,
}

impl ClosingView {
    pub(super) const fn new(is_dormant: bool) -> Self {
        Self {
            last: RefCell::new(BodyView {
                session_id: None,
                display_kind: SessionDisplayKind::None,
                is_suspended: false,
                is_toggling: false,
            }),
            held: RefCell::new(None),
            was_dormant: Cell::new(is_dormant),
        }
    }

    /// The window is asked to close.
    pub(super) fn hold(&self) {
        self.held.replace(Some(self.last.borrow().clone()));
    }

    /// The view to draw. A window that was only put out of sight shows what is live again when it comes back.
    pub(super) fn show(&self, is_dormant: bool, live: BodyView) -> BodyView {
        if self.was_dormant.replace(is_dormant) && !is_dormant {
            self.held.take();
        }
        self.held.borrow().clone().unwrap_or(live)
    }

    /// Call it after each draw, never during one: a click that pauses and closes has to find what was drawn before it.
    pub(super) fn keep(&self, live: BodyView) {
        if self.held.borrow().is_none() {
            self.last.replace(live);
        }
    }
}
