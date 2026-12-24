//! The keys that snap a window: `handleSnapDirection` of the original's `TaskDetailWindow`.

use super::gesture_page::GesturePage;
use super::snap_zones::{SnapAction, SnapDirection, classify_snap_zone, next_snap};
use crate::store::types::{FractionalRect, WindowState};
use crate::store::window_store::WindowManager;

/// Moves a window to the next place in this direction, from where it is drawn now.
///
/// Kept from the original: the place is measured in the board's overlay, whichever layer the window is in. So the
/// keys do nothing in another layer while the board has none.
pub fn snap_window_by_key(
    page: &dyn GesturePage,
    manager: &WindowManager,
    window_id: &str,
    direction: SnapDirection,
) {
    let Some(state) = manager.get().window(window_id).map(|window| window.state) else {
        return;
    };
    let frame = page.by_test_id(&format!("window-frame-{window_id}"));
    let Some((frame, overlay)) = frame.zip(page.by_test_id("window-overlay")) else {
        return;
    };
    let (rect, around) = (frame.rect(), overlay.rect());
    if around.width == 0.0 || around.height == 0.0 {
        return;
    }
    let zone = classify_snap_zone(FractionalRect {
        x: (rect.left - around.left) / around.width,
        y: (rect.top - around.top) / around.height,
        w: rect.width / around.width,
        h: rect.height / around.height,
    });
    let is_tiled = state == WindowState::Tiled;
    if is_tiled && matches!(direction, SnapDirection::Left | SnapDirection::Right) {
        return;
    }
    let (manager, id) = (manager.clone(), window_id.to_owned());
    frame.change_layout(Box::new(move || match next_snap(zone, direction) {
        SnapAction::None => {}
        SnapAction::Maximize => manager.maximize_window(&id),
        SnapAction::Restore => float_window(&manager, &id),
        SnapAction::Dock(edge) => {
            if is_tiled {
                manager.untile_window(&id);
            }
            manager.dock_window(&id, edge);
        }
        SnapAction::Snap(zone) => {
            if is_tiled {
                manager.untile_window(&id);
            }
            manager.snap_window(&id, zone.geometry());
        }
    }));
}

/// Gives a window the place back that it had before it was maximized, snapped or tiled: `popToFloat`.
fn float_window(manager: &WindowManager, id: &str) {
    let state = manager.get();
    let Some(window) = state.window(id) else {
        return;
    };
    match window.state {
        WindowState::Maximized => manager.restore_window(id),
        WindowState::Snapped => {
            manager.set_geometry(id, window.restore_geometry.unwrap_or(window.geometry));
        }
        WindowState::Tiled => manager.untile_window(id),
        WindowState::Floating => {}
    }
}
