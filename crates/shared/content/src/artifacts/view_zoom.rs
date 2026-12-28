//! `src/shared/artifacts/view-zoom.ts`: the pan and zoom of a canvas.

use serde::{Deserialize, Serialize};

use super::viewer_protocol::{ViewerPoint, ViewerViewState};
use crate::js::{exp, max, min};

/// How far out a wheel or a key zooms.
pub const MIN_ZOOM: f64 = 0.1;
/// How far out "fit every board" zooms, for a canvas too large for [`MIN_ZOOM`].
pub const MIN_FIT_VIEW_ZOOM: f64 = 0.01;
pub const MAX_ZOOM: f64 = 4.0;
/// One press of a zoom key or button.
pub const KEYBOARD_ZOOM_STEP: f64 = 1.2;
/// How long a move to a mark takes.
pub const GLIDE_MS: f64 = 300.0;
const WHEEL_LINE_PX: f64 = 16.0;

/// The zoom inside its limits, or 1 for one that is no number. `floor` is [`MIN_ZOOM`] unless a fit went
/// under it.
#[must_use]
pub fn clamp_zoom(zoom: f64, floor: f64) -> f64 {
    if zoom.is_finite() {
        min(MAX_ZOOM, max(floor, zoom))
    } else {
        1.0
    }
}

/// The view at another zoom, with the point under the pointer where it was. It is in no fit after that.
#[must_use]
pub fn zoom_at(
    view: &ViewerViewState,
    next_zoom: f64,
    pointer_x: f64,
    pointer_y: f64,
    floor: f64,
) -> ViewerViewState {
    let zoom = clamp_zoom(next_zoom, floor);
    let ratio = zoom / view.zoom.get();
    ViewerViewState {
        x: (pointer_x - (pointer_x - view.x.get()) * ratio).into(),
        y: (pointer_y - (pointer_y - view.y.get()) * ratio).into(),
        zoom: zoom.into(),
        fit: None,
    }
}

/// One turn of the wheel, as the browser reports it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct WheelTurn {
    /// 0 for pixels, 1 for lines, 2 for pages.
    pub delta_mode: u32,
    pub delta_x: f64,
    pub delta_y: f64,
    pub shift_key: bool,
}

impl WheelTurn {
    fn unit(&self, page_height: f64) -> f64 {
        match self.delta_mode {
            1 => WHEEL_LINE_PX,
            2 => page_height,
            _ => 1.0,
        }
    }
}

/// What a turn of the wheel multiplies the zoom by.
#[must_use]
pub fn wheel_zoom(turn: &WheelTurn, page_height: f64) -> f64 {
    exp(-turn.delta_y * turn.unit(page_height) * 0.0015)
}

/// How far a turn of the wheel moves the view. With Shift, a plain wheel moves it sideways.
#[must_use]
pub fn wheel_pan(turn: &WheelTurn, page_height: f64) -> ViewerPoint {
    let unit = turn.unit(page_height);
    let (x, y) = (turn.delta_x * unit, turn.delta_y * unit);
    let (x, y) = if turn.shift_key && x == 0.0 {
        (y, 0.0)
    } else {
        (x, y)
    };
    ViewerPoint {
        x: x.into(),
        y: y.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kangentic_port_fixtures::load;

    const CRATE: &str = env!("CARGO_MANIFEST_DIR");

    #[test]
    fn has_the_same_limits() {
        for case in load(CRATE, "view-zoom-constants") {
            case.assert_returns(&[
                MIN_ZOOM,
                MIN_FIT_VIEW_ZOOM,
                MAX_ZOOM,
                KEYBOARD_ZOOM_STEP,
                GLIDE_MS,
            ]);
        }
    }

    #[test]
    fn zooms_around_the_pointer() {
        for case in load(CRATE, "zoom-at") {
            let view: ViewerViewState = case.argument(0);
            // A zoom that is no number is recorded as null.
            let next = case.argument::<Option<f64>>(1).unwrap_or(f64::NAN);
            let floor = case.argument::<Option<f64>>(4).unwrap_or(MIN_ZOOM);
            case.assert_returns(&zoom_at(
                &view,
                next,
                case.argument(2),
                case.argument(3),
                floor,
            ));
        }
    }

    #[test]
    fn reads_the_wheel() {
        for case in load(CRATE, "wheel") {
            let turn: WheelTurn = case.argument(0);
            let page_height: f64 = case.argument(1);
            case.assert_returns(&(
                wheel_zoom(&turn, page_height),
                wheel_pan(&turn, page_height),
            ));
        }
    }
}
