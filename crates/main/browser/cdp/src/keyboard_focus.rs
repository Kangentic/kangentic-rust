//! Whether a key sent to the page right now would land in Kangentic's own window instead.
//!
//! Chromium does not deliver `Input.dispatchKeyEvent` to the page it was sent to. It delivers it to
//! whatever holds the keyboard across the whole window, and a pane shares its window with Kangentic. So
//! with the user's terminal focused, an agent's key goes to the terminal: an Escape once interrupted the
//! very agent that sent it.
//!
//! This only reads the focus. Nothing in the driver may take it.

use crate::page::Page;

/// The frame that holds the keyboard, as the window around the pane sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FocusedFrame {
    /// The frame's id and every frame above it, the root last. A page in a pane is a root of its own.
    pub path: Vec<i64>,
    /// The id of the window's own document.
    pub host_main_frame: i64,
}

/// Whether a key sent to this page now would land in the window around it.
///
/// A page with no window around it cannot leak a key, so the answer is `false`. When the focus cannot be
/// read the answer is `true`: a key held back can be sent again, and one typed into a terminal cannot be
/// taken back.
pub fn keyboard_focus_is_in_host<Target: Page + ?Sized>(page: &Target) -> bool {
    let Some(host) = page.host() else {
        return false;
    };
    if host.is_destroyed() {
        return false;
    }
    match host.focused_frame() {
        Ok(None) => false,
        Ok(Some(focused)) => focused.path.last() == Some(&focused.host_main_frame),
        Err(_) => true,
    }
}
