//! The Browser pane's zoom.

/// What the zoom buttons and keys step through.
pub const ZOOM_STEPS: [f64; 17] = [
    0.25, 0.33, 0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0, 4.0, 5.0,
];
pub const MIN_ZOOM: f64 = 0.25;
pub const MAX_ZOOM: f64 = 5.0;
/// How much one notch of the wheel zooms.
pub const WHEEL_ZOOM_STEP: f64 = 1.1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ZoomDirection {
    In,
    Out,
}

/// The zoom after one notch of the wheel.
#[must_use]
pub fn wheel_zoom_target(current: f64, direction: ZoomDirection) -> f64 {
    let target = match direction {
        ZoomDirection::In => current * WHEEL_ZOOM_STEP,
        ZoomDirection::Out => current / WHEEL_ZOOM_STEP,
    };
    target.clamp(MIN_ZOOM, MAX_ZOOM)
}

/// The step before or after the one nearest to `current`.
#[must_use]
pub fn step_zoom(current: f64, direction: ZoomDirection) -> f64 {
    let mut nearest = 0;
    for (index, step) in ZOOM_STEPS.iter().enumerate() {
        if (step - current).abs() < (ZOOM_STEPS[nearest] - current).abs() {
            nearest = index;
        }
    }
    ZOOM_STEPS[match direction {
        ZoomDirection::In => (nearest + 1).min(ZOOM_STEPS.len() - 1),
        ZoomDirection::Out => nearest.saturating_sub(1),
    }]
}
