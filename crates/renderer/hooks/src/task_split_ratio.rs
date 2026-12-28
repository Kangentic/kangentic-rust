//! Where the divider of a task's window stands, as the left part's share of the width.

pub const MIN_SPLIT_RATIO: f64 = 0.25;
pub const MAX_SPLIT_RATIO: f64 = 0.75;
pub const DEFAULT_SPLIT_RATIO: f64 = 0.5;

#[must_use]
pub fn clamp_split_ratio(value: f64) -> f64 {
    value.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
}

/// The share for a pointer over a container. `None` for one with no width, where a move changes nothing.
#[must_use]
pub fn split_ratio_from_pointer(
    pointer_x: f64,
    container_left: f64,
    container_width: f64,
) -> Option<f64> {
    (container_width != 0.0)
        .then(|| clamp_split_ratio((pointer_x - container_left) / container_width))
}

/// The share to draw. A drag shows its own, so nothing that is saved meanwhile moves the divider.
#[must_use]
pub fn displayed_split_ratio(is_resizing: bool, live_ratio: f64, stored_ratio: f64) -> f64 {
    if is_resizing {
        live_ratio
    } else {
        stored_ratio
    }
}
