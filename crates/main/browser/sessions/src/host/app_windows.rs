//! The app's windows on the screen, as far as sizing a page needs them.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::registry::guest_stores::ViewportSize;
use crate::registry::guests::Guest;

/// A place on the desktop, which is one space for all displays.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScreenRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl ScreenRect {
    #[must_use]
    pub const fn size(self) -> ViewportSize {
        ViewportSize {
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    /// Without the taskbar.
    pub work_area: ScreenRect,
    pub scale_factor: f64,
}

/// One window. A question about a window that is gone answers with what it was last, and a change does nothing.
/// A question after a change has the change in it.
pub trait AppWindow: Send + Sync {
    fn is_destroyed(&self) -> bool;
    fn is_minimized(&self) -> bool;
    fn is_full_screen(&self) -> bool;
    fn leave_full_screen(&self);
    fn is_maximized(&self) -> bool;
    fn unmaximize(&self);
    /// With its frame.
    fn bounds(&self) -> ScreenRect;
    /// Where it goes back to when it is restored.
    fn normal_bounds(&self) -> ScreenRect;
    /// Without its frame.
    fn content_size(&self) -> ViewportSize;
    fn set_content_size(&self, size: ViewportSize);
    /// The top left corner of its frame.
    fn set_position(&self, x: f64, y: f64);
    /// The display most of it is on. `None` when the system does not say.
    fn display(&self) -> Option<Display>;
}

/// Ends with the size of a pane, or `None` when its window cannot say.
pub type PaneSizeReply = Pin<Box<dyn Future<Output = Option<ViewportSize>> + Send>>;

/// Where each page is.
pub trait PanePlaces: Send + Sync {
    /// The window around a pane, or a hidden page's own.
    fn window_of(&self, guest: &Guest) -> Option<Arc<dyn AppWindow>>;

    fn primary_display(&self) -> Option<Display>;

    /// The zoom of the app's own window around the pane. 1 for a page with no window around it.
    fn host_zoom(&self, guest: &Guest) -> f64;

    /// Measures the pane now, before the window's own zoom. The app's last report can be older.
    fn measure_pane(&self, guest: &Guest) -> PaneSizeReply;
}
