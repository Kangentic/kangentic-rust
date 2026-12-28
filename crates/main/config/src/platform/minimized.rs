//! `show-minimized-inactive.ts`: a window that was never shown goes to the taskbar without taking the focus. A
//! development preview opens this way.

use std::sync::Arc;

/// The window, which the app's window library fills in.
pub trait MinimizableWindow: Send + Sync {
    fn is_destroyed(&self) -> bool;
    /// The handle Windows knows the window by. None when there is none.
    fn native_handle(&self) -> Option<isize>;
    /// Minimizes the window, which can give it the focus for a moment.
    fn minimize(&self);
    /// Shows the window without the focus.
    fn show_inactive(&self);
    /// Runs `work` the first time the window is restored.
    fn once_restored(&self, work: Box<dyn FnOnce() + Send>);
}

/// Windows can show a window minimized and leave the focus alone. Elsewhere this is a plain minimize.
pub fn show_minimized_inactive<Window: MinimizableWindow + 'static>(window: &Arc<Window>) {
    #[cfg(windows)]
    show_through(window, Some(super::windows::show_minimized_not_activated));
    #[cfg(not(windows))]
    show_through(window, None);
}

pub(super) fn show_through<Window: MinimizableWindow + 'static>(
    window: &Arc<Window>,
    show_not_activated: Option<fn(isize)>,
) {
    if window.is_destroyed() {
        return;
    }
    let shown = show_not_activated.and_then(|show| window.native_handle().map(show));
    if shown.is_none() {
        window.minimize();
        return;
    }
    // Windows showed it past the window library, and its page would stay blank. Showing it through the library at
    // the first restore turns the drawing on.
    let restored = Arc::downgrade(window);
    window.once_restored(Box::new(move || {
        if let Some(window) = restored.upgrade().filter(|window| !window.is_destroyed()) {
            window.show_inactive();
        }
    }));
}
