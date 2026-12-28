//! Where another window of a kind goes, so that it does not cover the one before it exactly.

use super::Rect;

/// How far each window is from the one before it, to the right and down.
pub const CASCADE_STEP_PX: f64 = 28.0;

/// The top left corner of a window that opens while `live_count_of_kind` others of its kind are open.
#[must_use]
pub fn cascade_pop_out_position(
    base: Rect,
    live_count_of_kind: u32,
    work_area: Rect,
) -> (f64, f64) {
    if live_count_of_kind == 0 {
        return (base.x, base.y);
    }
    let offset = CASCADE_STEP_PX * f64::from(live_count_of_kind);
    (
        cascade_axis(base.x, base.width, offset, work_area.x, work_area.width),
        cascade_axis(base.y, base.height, offset, work_area.y, work_area.height),
    )
}

/// Past the end of the area it starts over near the beginning, and a window that fits nowhere goes to the
/// beginning itself.
fn cascade_axis(base: f64, size: f64, offset: f64, area_start: f64, area_size: f64) -> f64 {
    let area_end = area_start + area_size;
    [base + offset, area_start + CASCADE_STEP_PX]
        .into_iter()
        .find(|start| start + size <= area_end)
        .unwrap_or(area_start)
}
