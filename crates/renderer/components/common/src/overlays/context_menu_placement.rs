//! Where a menu at the pointer goes, so that all of it is in the window.

use serde::{Deserialize, Serialize};

pub const CONTEXT_MENU_VIEWPORT_MARGIN: f64 = 8.0;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Pointer {
    pub x: f64,
    pub y: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct MenuSize {
    pub width: f64,
    pub height: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MenuPlacement {
    pub left: f64,
    pub top: f64,
    /// Only for a menu taller than the window, which then scrolls.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_height: Option<f64>,
}

#[must_use]
pub fn place_context_menu(
    pointer: Pointer,
    menu_size: MenuSize,
    viewport: MenuSize,
) -> MenuPlacement {
    let margin = CONTEXT_MENU_VIEWPORT_MARGIN;
    let available_height = viewport.height - margin * 2.0;
    let height = menu_size.height.min(available_height);
    MenuPlacement {
        left: margin.max(pointer.x.min(viewport.width - menu_size.width - margin)),
        top: margin.max(pointer.y.min(viewport.height - height - margin)),
        max_height: (menu_size.height > available_height).then_some(available_height),
    }
}
