//! Where a window goes when the keys for "snap" move it, as Windows does it.

use serde::{Deserialize, Serialize};

use crate::store::types::FractionalRect;
use crate::store::window_store::DockEdge;

/// The place a window has now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SnapZone {
    Maximized,
    Floating,
    LeftHalf,
    RightHalf,
    TopHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SnapDirection {
    Left,
    Right,
    Up,
    Down,
}

/// A place a window has to itself, beside no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LoneSnapZone {
    TopHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl LoneSnapZone {
    #[must_use]
    pub fn geometry(self) -> FractionalRect {
        match self {
            Self::TopHalf => FractionalRect::new(0.0, 0.0, 1.0, 0.5),
            Self::TopLeft => FractionalRect::new(0.0, 0.0, 0.5, 0.5),
            Self::TopRight => FractionalRect::new(0.5, 0.0, 0.5, 0.5),
            Self::BottomLeft => FractionalRect::new(0.0, 0.5, 0.5, 0.5),
            Self::BottomRight => FractionalRect::new(0.5, 0.5, 0.5, 0.5),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapAction {
    None,
    Maximize,
    Restore,
    Dock(DockEdge),
    Snap(LoneSnapZone),
}

const ZONE_TOLERANCE: f64 = 0.08;

fn near(value: f64, target: f64) -> bool {
    (value - target).abs() <= ZONE_TOLERANCE
}

#[must_use]
pub fn classify_snap_zone(rect: FractionalRect) -> SnapZone {
    let full_width = near(rect.x, 0.0) && near(rect.w, 1.0);
    if full_width && near(rect.y, 0.0) && near(rect.h, 1.0) {
        return SnapZone::Maximized;
    }
    if full_width && near(rect.y, 0.0) && near(rect.h, 0.5) {
        return SnapZone::TopHalf;
    }
    let on_left = near(rect.x, 0.0) && near(rect.w, 0.5);
    let on_right = near(rect.x, 0.5) && near(rect.w, 0.5);
    if near(rect.h, 1.0) {
        if on_left {
            return SnapZone::LeftHalf;
        }
        if on_right {
            return SnapZone::RightHalf;
        }
    }
    if near(rect.h, 0.5) {
        let on_top = near(rect.y, 0.0);
        let on_bottom = near(rect.y, 0.5);
        if on_left && on_top {
            return SnapZone::TopLeft;
        }
        if on_right && on_top {
            return SnapZone::TopRight;
        }
        if on_left && on_bottom {
            return SnapZone::BottomLeft;
        }
        if on_right && on_bottom {
            return SnapZone::BottomRight;
        }
    }
    SnapZone::Floating
}

/// What a key does to a window in a zone.
#[must_use]
pub fn next_snap(zone: SnapZone, direction: SnapDirection) -> SnapAction {
    use SnapAction::{Dock, Maximize, Restore, Snap};
    match direction {
        SnapDirection::Left => match zone {
            SnapZone::Floating | SnapZone::Maximized | SnapZone::RightHalf => Dock(DockEdge::Left),
            SnapZone::TopHalf | SnapZone::TopRight => Snap(LoneSnapZone::TopLeft),
            SnapZone::BottomRight => Snap(LoneSnapZone::BottomLeft),
            _ => SnapAction::None,
        },
        SnapDirection::Right => match zone {
            SnapZone::Floating | SnapZone::Maximized | SnapZone::LeftHalf => Dock(DockEdge::Right),
            SnapZone::TopHalf | SnapZone::TopLeft => Snap(LoneSnapZone::TopRight),
            SnapZone::BottomLeft => Snap(LoneSnapZone::BottomRight),
            _ => SnapAction::None,
        },
        SnapDirection::Up => match zone {
            SnapZone::Floating | SnapZone::TopLeft | SnapZone::TopRight => Maximize,
            SnapZone::Maximized => Snap(LoneSnapZone::TopHalf),
            SnapZone::LeftHalf => Snap(LoneSnapZone::TopLeft),
            SnapZone::RightHalf => Snap(LoneSnapZone::TopRight),
            SnapZone::BottomLeft => Dock(DockEdge::Left),
            SnapZone::BottomRight => Dock(DockEdge::Right),
            SnapZone::TopHalf => SnapAction::None,
        },
        SnapDirection::Down => match zone {
            SnapZone::Maximized => Restore,
            SnapZone::TopHalf => Maximize,
            SnapZone::LeftHalf => Snap(LoneSnapZone::BottomLeft),
            SnapZone::RightHalf => Snap(LoneSnapZone::BottomRight),
            SnapZone::TopLeft => Dock(DockEdge::Left),
            SnapZone::TopRight => Dock(DockEdge::Right),
            _ => SnapAction::None,
        },
    }
}
