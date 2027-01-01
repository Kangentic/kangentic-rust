//! When the keyboard may pick up a card: only once Tab or an arrow key put the focus on it. A card that a
//! click left focused would otherwise fly off at the next space the user types.
//!
//! The drag itself is the drag library's. The page hands every key press, focus change and pointer press to
//! [`KeyboardIntent`], in the capture phase, so before anyone else.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::page::{TimerId, Timers};
use crate::registration::Registration;

/// What the page knows of where the focus came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusOrigin<Target> {
    /// Whether a key that moves the focus was pressed just now.
    pub keyboard_move_pending: bool,
    /// What the keyboard put the focus on.
    pub keyboard_focused: Option<Target>,
}

impl<Target> Default for FocusOrigin<Target> {
    fn default() -> Self {
        Self {
            keyboard_move_pending: false,
            keyboard_focused: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FocusOriginEvent<Target> {
    KeyDown { key: String },
    PendingExpired,
    FocusIn { target: Option<Target> },
    PointerDown,
}

#[must_use]
pub fn moves_focus_by_default(key: &str) -> bool {
    key == "Tab" || key.starts_with("Arrow")
}

#[must_use]
pub fn next_focus_origin<Target: PartialEq>(
    mut state: FocusOrigin<Target>,
    event: FocusOriginEvent<Target>,
) -> FocusOrigin<Target> {
    match event {
        FocusOriginEvent::KeyDown { key } => {
            state.keyboard_move_pending |= moves_focus_by_default(&key)
        }
        FocusOriginEvent::PendingExpired => state.keyboard_move_pending = false,
        FocusOriginEvent::FocusIn { target } => {
            if state.keyboard_move_pending {
                state.keyboard_focused = target;
            } else if target != state.keyboard_focused {
                state.keyboard_focused = None;
            }
        }
        FocusOriginEvent::PointerDown => state.keyboard_focused = None,
    }
    state
}

/// An element that can have the focus.
pub trait FocusTarget: Clone + PartialEq {
    /// Whether `other` is this element or inside it.
    fn contains(&self, other: &Self) -> bool;
    fn is_body(&self) -> bool;
}

/// A drag the keyboard began.
pub struct KeyboardDrag<Target> {
    /// The element that is dragged, while it is in the page.
    pub node: Box<dyn Fn() -> Option<Target>>,
    /// The keys that end it (`KeyboardEvent.code`). The original has `Escape` where the drag names none.
    pub cancel_codes: Vec<String>,
    /// Takes the drag library's own listeners off, one it may still be about to add included.
    pub stop_listening: Box<dyn Fn()>,
    pub on_cancel: Box<dyn Fn()>,
}

/// What a key press on a card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyboardActivation {
    /// The drag library decides, by its own keys.
    AskLibrary,
    /// Nothing is picked up.
    Ignore,
    /// Nothing is picked up, and the page does not scroll for the space bar either.
    IgnoreAndPreventDefault,
}

pub struct KeyboardIntent<Target> {
    timers: Rc<dyn Timers>,
    origin: RefCell<FocusOrigin<Target>>,
    users: Cell<u32>,
    expiry: Cell<Option<TimerId>>,
    drag: RefCell<Option<Rc<KeyboardDrag<Target>>>>,
}

impl<Target: FocusTarget + 'static> KeyboardIntent<Target> {
    /// The page has one of these.
    #[must_use]
    pub fn new(timers: Rc<dyn Timers>) -> Rc<Self> {
        Rc::new(Self {
            timers,
            origin: RefCell::default(),
            users: Cell::new(0),
            expiry: Cell::new(None),
            drag: RefCell::default(),
        })
    }

    /// Follows the page's events while one drag area is there. The one that leaves last also forgets where the
    /// focus came from, and each one that leaves ends a drag without a cancel.
    pub fn connect(self: &Rc<Self>) -> Registration {
        self.users.set(self.users.get() + 1);
        let intent = Rc::clone(self);
        Registration::new(move || {
            intent.dispose_drag();
            intent.users.set(intent.users.get() - 1);
            if intent.users.get() == 0 {
                intent.clear_expiry();
                intent.origin.take();
                intent.drag.take();
            }
        })
    }

    const fn is_connected(&self) -> bool {
        self.users.get() > 0
    }

    fn dispatch(&self, event: FocusOriginEvent<Target>) {
        let next = next_focus_origin(self.origin.take(), event);
        self.origin.replace(next);
    }

    fn clear_expiry(&self) {
        if let Some(timer) = self.expiry.take() {
            self.timers.clear_timeout(timer);
        }
    }

    fn arm_expiry(self: &Rc<Self>) {
        self.clear_expiry();
        let intent = Rc::clone(self);
        let expire = move || {
            intent.expiry.set(None);
            intent.dispatch(FocusOriginEvent::PendingExpired);
        };
        self.expiry
            .set(Some(self.timers.set_timeout(0.0, Box::new(expire))));
    }

    /// Follows a key press. True when it ended the drag: the page prevents its default, and nobody else gets
    /// it.
    #[must_use]
    pub fn key_down(self: &Rc<Self>, key: &str, code: &str, target: Option<&Target>) -> bool {
        if !self.is_connected() {
            return false;
        }
        self.dispatch(FocusOriginEvent::KeyDown {
            key: key.to_owned(),
        });
        if self.origin.borrow().keyboard_move_pending {
            self.arm_expiry();
        }
        let drag = self.drag.borrow().clone();
        let is_cancelled = drag.is_some_and(|drag| {
            drag.cancel_codes.iter().any(|cancel| cancel == code) && is_aimed_at(&drag, target)
        });
        if is_cancelled {
            self.cancel_drag();
        }
        is_cancelled
    }

    /// Follows the focus. It ends a drag when it leaves the dragged element.
    pub fn focus_in(&self, target: Option<Target>) {
        if !self.is_connected() {
            return;
        }
        self.dispatch(FocusOriginEvent::FocusIn {
            target: target.clone(),
        });
        let Some(drag) = self.drag.borrow().clone() else {
            return;
        };
        let stays = (drag.node)()
            .zip(target)
            .is_some_and(|(node, target)| node.contains(&target));
        if !stays {
            self.cancel_drag();
        }
    }

    /// Follows a pointer press, which ends a drag.
    pub fn pointer_down(&self) {
        if self.is_connected() {
            self.dispatch(FocusOriginEvent::PointerDown);
            self.cancel_drag();
        }
    }

    /// What a key press on `card` does. `target` is what has the focus, which may be a button inside the card.
    #[must_use]
    pub fn activation(
        &self,
        card: &Target,
        target: Option<&Target>,
        code: &str,
    ) -> KeyboardActivation {
        if target != Some(card) {
            return KeyboardActivation::Ignore;
        }
        if self.origin.borrow().keyboard_focused.as_ref() == Some(card) {
            return KeyboardActivation::AskLibrary;
        }
        if code == "Space" {
            KeyboardActivation::IgnoreAndPreventDefault
        } else {
            KeyboardActivation::Ignore
        }
    }

    /// Tells of a drag the library began. The library drops the answer when the drag ends its own way, before
    /// it tells anyone.
    pub fn begin_drag(self: &Rc<Self>, drag: KeyboardDrag<Target>) -> Registration {
        let drag = Rc::new(drag);
        self.drag.replace(Some(Rc::clone(&drag)));
        let intent = Rc::clone(self);
        Registration::new(move || {
            let is_same =
                matches!(&*intent.drag.borrow(), Some(active) if Rc::ptr_eq(active, &drag));
            if is_same {
                intent.drag.take();
            }
        })
    }

    fn dispose_drag(&self) -> Option<Rc<KeyboardDrag<Target>>> {
        let drag = self.drag.take()?;
        (drag.stop_listening)();
        Some(drag)
    }

    fn cancel_drag(&self) {
        if let Some(drag) = self.dispose_drag() {
            (drag.on_cancel)();
        }
    }
}

/// Whether a key was meant for the drag. Once the dragged element has left the page, the body has the focus.
fn is_aimed_at<Target: FocusTarget>(drag: &KeyboardDrag<Target>, target: Option<&Target>) -> bool {
    match (drag.node)() {
        None => target.is_some_and(Target::is_body),
        Some(node) => target.is_some_and(|target| node.contains(target)),
    }
}
