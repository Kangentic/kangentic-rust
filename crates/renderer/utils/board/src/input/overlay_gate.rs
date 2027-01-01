//! Which dialogs and menus are open, and which one is on top and gets the Escape key.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use crate::registration::{Registration, Registry};

/// The open overlays of this window. A clone is the same gate.
#[derive(Clone, Default)]
pub struct OverlayGate {
    shared: Rc<Shared>,
}

#[derive(Default)]
struct Shared {
    /// The number each open overlay was opened under. The highest is on top.
    open: RefCell<HashMap<u64, u64>>,
    last_token: Cell<u64>,
    last_sequence: Cell<u64>,
    listeners: Registry<Rc<dyn Fn()>>,
}

impl Shared {
    fn next(counter: &Cell<u64>) -> u64 {
        counter.set(counter.get() + 1);
        counter.get()
    }

    fn notify(&self) {
        self.listeners.for_each_live(|listener| listener());
    }

    fn unregister(&self, token: u64) {
        let was_open = self.open.borrow_mut().remove(&token).is_some();
        if was_open {
            self.notify();
        }
    }
}

impl OverlayGate {
    #[must_use]
    pub fn is_any_overlay_open(&self) -> bool {
        !self.shared.open.borrow().is_empty()
    }

    /// Calls `listener` each time an overlay opens or closes.
    pub fn subscribe(&self, listener: Rc<dyn Fn()>) -> Registration {
        self.shared.listeners.register(listener)
    }

    /// An overlay that is not open yet. It takes its place in the order now, so a dialog is below the menu it
    /// holds even when the menu opens first.
    #[must_use]
    pub fn create_overlay_entry(&self) -> OverlayEntry {
        OverlayEntry {
            token: Shared::next(&self.shared.last_token),
            sequence: Cell::new(Some(Shared::next(&self.shared.last_sequence))),
            shared: Rc::clone(&self.shared),
        }
    }
}

/// One overlay (`useRegisterOpenOverlay`). Its screen calls [`open`](Self::open) when it shows and
/// [`deactivate`](Self::deactivate) when it hides but stays. Dropping it closes it.
pub struct OverlayEntry {
    token: u64,
    /// `None` after [`deactivate`](Self::deactivate), until it opens again.
    sequence: Cell<Option<u64>>,
    shared: Rc<Shared>,
}

impl OverlayEntry {
    pub fn open(&self) {
        let sequence = self
            .sequence
            .get()
            .unwrap_or_else(|| Shared::next(&self.shared.last_sequence));
        self.sequence.set(Some(sequence));
        self.shared.open.borrow_mut().insert(self.token, sequence);
        self.shared.notify();
    }

    /// Closes it. Opened again, it goes back to the place it had.
    pub fn close(&self) {
        self.shared.unregister(self.token);
    }

    /// Closes it. Opened again, it goes on top.
    pub fn deactivate(&self) {
        self.shared.unregister(self.token);
        self.sequence.set(None);
    }

    #[must_use]
    pub fn is_top(&self) -> bool {
        let open = self.shared.open.borrow();
        open.get(&self.token)
            .is_some_and(|own| open.values().all(|other| other <= own))
    }
}

impl Drop for OverlayEntry {
    fn drop(&mut self) {
        self.close();
    }
}
