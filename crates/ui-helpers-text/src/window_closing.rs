//! Whether this window is on its way out, when screens that go away must not save or stop anything.

use std::cell::Cell;

#[derive(Debug, Default)]
pub struct WindowClosing(Cell<bool>);

page_wide!(WindowClosing);

impl WindowClosing {
    #[must_use]
    pub const fn is_closing(&self) -> bool {
        self.0.get()
    }

    pub fn mark(&self) {
        self.0.set(true);
    }

    /// Closes this window with `close`, which asks the main process.
    pub fn close_this_window(&self, close: impl FnOnce()) {
        self.mark();
        close();
    }
}
