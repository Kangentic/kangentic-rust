//! Where to scroll so that a row is in view: `settle-scroll.ts`.

use kangentic_shared_domain::js;

use super::scrollbar_math::MeasuredRow;

pub const ESTIMATED_ROW_HEIGHT: f64 = 96.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettleAlign {
    Center,
    Start,
}

/// Where a row starts when each one before it is as high as estimated. `estimated_height` is `None` past the
/// last row.
#[must_use]
pub fn estimated_offset_for_index(
    estimated_height: impl Fn(usize) -> Option<f64>,
    index: usize,
) -> f64 {
    (0..index).map_while(estimated_height).sum()
}

/// `measured` is the row as the list has it now. Without it the estimates count.
#[must_use]
pub fn compute_settle_scroll_top(
    align: SettleAlign,
    index: usize,
    estimated_height: impl Fn(usize) -> Option<f64>,
    measured: Option<MeasuredRow>,
    client_height: f64,
) -> f64 {
    let (offset, height) = measured.map_or_else(
        || {
            let height = estimated_height(index).unwrap_or(ESTIMATED_ROW_HEIGHT);
            (estimated_offset_for_index(&estimated_height, index), height)
        },
        |row| (row.start, row.size),
    );
    let target = match align {
        SettleAlign::Center => offset - ((client_height - height) / 2.0).max(0.0),
        SettleAlign::Start => offset,
    };
    js::round(target).max(0.0)
}
