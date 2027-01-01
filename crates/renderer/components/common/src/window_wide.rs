//! What the parts of one window share without knowing of each other: the one place a tip can show in, and whether a
//! shortcut is being recorded. They are `GlobalSignal`s, because a live update resets everything else.
//!
//! A component asks for one while it is drawn or in one of its effects, and keeps it. A timer, a listener or a drop can run
//! where no page is, and asking there panics.

use std::rc::Rc;

use dioxus::prelude::*;
use kangentic_ui_utils_text::input::rebind_state::RebindCapture;
use kangentic_ui_utils_text::look::tooltip::TipSlot;

static TIP_SLOT: GlobalSignal<Rc<TipSlot>> = Signal::global(Rc::default);
static REBIND_CAPTURE: GlobalSignal<Rc<RebindCapture>> = Signal::global(Rc::default);

/// The one place a tip of this window shows in, whether a control or a link in a terminal has it.
#[must_use]
pub fn tip_slot() -> Rc<TipSlot> {
    Rc::clone(&TIP_SLOT.peek())
}

/// Whether the Hotkeys tab waits for a new shortcut.
#[must_use]
pub fn rebind_capture() -> Rc<RebindCapture> {
    Rc::clone(&REBIND_CAPTURE.peek())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_part_of_a_window_gets_the_same_one() {
        let dom = VirtualDom::new(|| rsx! {});
        dom.in_scope(ScopeId::ROOT, || {
            assert!(Rc::ptr_eq(&tip_slot(), &tip_slot()));
            rebind_capture().set_active(true);
            assert!(rebind_capture().is_active());
        });
    }
}
