use kangentic_shared_types::{PopOutDescriptor, PopOutKind, StringEnum as _};

use super::page::PopOutPage;

/// Which pop-out this window is. `None` for the main window, and for one built ahead that no open took yet.
///
/// In a plain browser the address `#stats` is the Usage window.
#[must_use]
pub fn read_pop_out_descriptor(page: &dyn PopOutPage) -> Option<PopOutDescriptor> {
    let start = page.window_start();
    if start.pop_out.is_some() || read_warm_pop_out_kind(page).is_some() {
        return start.pop_out;
    }
    (page.address_hash() == "#stats").then_some(PopOutDescriptor::Stats {})
}

/// The kind a window built ahead of its open is for.
#[must_use]
pub fn read_warm_pop_out_kind(page: &dyn PopOutPage) -> Option<PopOutKind> {
    PopOutKind::from_text(&page.window_start().warm_kind?)
}

#[must_use]
pub fn is_pop_out_window(page: &dyn PopOutPage) -> bool {
    read_pop_out_descriptor(page).is_some() || read_warm_pop_out_kind(page).is_some()
}
