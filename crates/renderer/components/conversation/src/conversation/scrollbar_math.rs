//! Where the scrollbar's thumb is, and what a place on its rail means: `scrollbar-math.ts`.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThumbGeometry {
    pub thumb_top: f64,
    pub thumb_size: f64,
}

pub const MIN_THUMB_SIZE_PX: f64 = 48.0;
/// Further from the end than this, the way back jumps and does not glide.
pub const FAR_FROM_BOTTOM_PX: f64 = 4000.0;
pub const BOTTOM_EPSILON_PX: f64 = 4.0;

/// How far an element is scrolled, how high its content is, and how high it is itself.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScrollGeometry {
    pub scroll_top: f64,
    pub scroll_height: f64,
    pub client_height: f64,
}

/// Whether the scrollbar has something to show. It always has while history is not loaded.
#[must_use]
pub fn shows_rail(geometry: ScrollGeometry, is_paging: bool) -> bool {
    geometry.client_height > 0.0 && (is_paging || geometry.scroll_height > geometry.client_height)
}

#[must_use]
pub fn is_scrolled_to_bottom(geometry: ScrollGeometry, epsilon_px: f64) -> bool {
    geometry.scroll_height - (geometry.scroll_top + geometry.client_height) <= epsilon_px
}

fn clamp01(value: f64) -> f64 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The thumb for a place in a content of `total_size`.
#[must_use]
pub fn compute_thumb_geometry(
    scroll_offset: f64,
    total_size: f64,
    viewport_size: f64,
    rail_size: f64,
) -> ThumbGeometry {
    if total_size <= 0.0 || viewport_size <= 0.0 || rail_size <= 0.0 {
        return ThumbGeometry {
            thumb_top: 0.0,
            thumb_size: rail_size.max(0.0),
        };
    }
    let proportional = (viewport_size / total_size) * rail_size;
    let thumb_size = proportional.max(MIN_THUMB_SIZE_PX).min(rail_size);
    let scrollable = (total_size - viewport_size).max(0.0);
    let progress = if scrollable > 0.0 {
        clamp01(scroll_offset / scrollable)
    } else {
        0.0
    };
    ThumbGeometry {
        thumb_top: progress * (rail_size - thumb_size).max(0.0),
        thumb_size,
    }
}

/// The scrollbar of one drawing, or of one that is not drawn yet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarLook {
    pub geometry: ScrollGeometry,
    pub thumb: ThumbGeometry,
}

impl ScrollbarLook {
    #[must_use]
    pub fn is_far_from_end(&self) -> bool {
        let ScrollGeometry {
            scroll_top,
            scroll_height,
            client_height,
        } = self.geometry;
        scroll_height - (scroll_top + client_height) > FAR_FROM_BOTTOM_PX
    }

    /// Whether both are the same picture. A browser paints a box from one whole pixel of the screen to another, so
    /// a thumb that moves by less stays where it is. `rail_top` is where the rail starts in the window.
    #[must_use]
    pub fn is_painted_as(&self, other: &Self, rail_top: f64, device_pixel_ratio: f64) -> bool {
        let edges = |thumb: ThumbGeometry| {
            // Chromium lays out in parts of a pixel this large, and drops what is smaller.
            let laid_out = |length: f64| (length * device_pixel_ratio * 64.0).floor() / 64.0;
            let top = rail_top * device_pixel_ratio + laid_out(thumb.thumb_top);
            [top.round(), (top + laid_out(thumb.thumb_size)).round()]
        };
        let rest = |look: &Self| {
            (
                shows_rail(look.geometry, false),
                look.geometry.client_height.to_bits(),
                is_scrolled_to_bottom(look.geometry, BOTTOM_EPSILON_PX),
                look.is_far_from_end(),
            )
        };
        let is_same_edge = |(own, other): (f64, f64)| (own - other).abs() < 0.5;
        rest(self) == rest(other)
            && edges(self.thumb)
                .into_iter()
                .zip(edges(other.thumb))
                .all(is_same_edge)
    }
}

/// A row that was measured, and where it starts in the list.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MeasuredRow {
    pub index: usize,
    pub start: f64,
    pub size: f64,
}

/// The place in the whole transcript that a scroll offset shows. `row_logical` has the place of each row.
#[must_use]
pub fn logical_at_offset(
    offset: f64,
    row_logical: &[f64],
    item_at: impl Fn(usize) -> Option<MeasuredRow>,
    item_for_offset: impl Fn(f64) -> Option<MeasuredRow>,
    logical_end: f64,
) -> f64 {
    let Some(first_logical) = row_logical.first() else {
        return logical_end;
    };
    if item_at(0).is_none_or(|first| offset <= first.start) {
        return *first_logical;
    }
    let Some(item) = item_for_offset(offset) else {
        return logical_end;
    };
    let from = row_logical.get(item.index).copied().unwrap_or(logical_end);
    let to = row_logical
        .get(item.index + 1)
        .copied()
        .unwrap_or(logical_end);
    let fraction = if item.size > 0.0 {
        clamp01((offset - item.start) / item.size)
    } else {
        1.0
    };
    from + fraction * (to - from)
}

/// The rows that are loaded now, for [`offset_at_logical`].
#[derive(Debug, Clone, Copy)]
pub struct LoadedRows<'a> {
    pub row_logical: &'a [f64],
    pub logical_end: f64,
    /// Whether nothing comes before the first row.
    pub start_loaded: bool,
    pub end_loaded: bool,
    pub max_offset: f64,
}

/// The scroll offset that shows a place of the whole transcript. `None` when that place is not loaded.
#[must_use]
pub fn offset_at_logical(
    logical: f64,
    rows: LoadedRows<'_>,
    item_at: impl Fn(usize) -> Option<MeasuredRow>,
) -> Option<f64> {
    let row_logical = rows.row_logical;
    if logical < *row_logical.first()? {
        return rows.start_loaded.then_some(0.0);
    }
    if logical > rows.logical_end {
        return rows.end_loaded.then_some(rows.max_offset);
    }
    let (mut low, mut high) = (0, row_logical.len() - 1);
    while low < high {
        let middle = (low + high).div_ceil(2);
        if row_logical[middle] <= logical {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let item = item_at(low)?;
    let from = row_logical[low];
    let to = row_logical
        .get(low + 1)
        .copied()
        .unwrap_or(rows.logical_end);
    let fraction = if to > from {
        clamp01((logical - from) / (to - from))
    } else {
        0.0
    };
    Some((item.start + fraction * item.size).min(rows.max_offset))
}

/// The scroll offset for a thumb that was dragged somewhere.
#[must_use]
pub fn thumb_position_to_offset(
    thumb: ThumbGeometry,
    total_size: f64,
    viewport_size: f64,
    rail_size: f64,
) -> f64 {
    let travel = (rail_size - thumb.thumb_size).max(0.0);
    let progress = if travel > 0.0 {
        clamp01(thumb.thumb_top / travel)
    } else {
        0.0
    };
    progress * (total_size - viewport_size).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::{ScrollGeometry, ScrollbarLook, compute_thumb_geometry};

    const RAIL_TOP: f64 = 100.25;

    /// A conversation of 200,000 px in a view of 500.
    fn look(scroll_top: f64) -> ScrollbarLook {
        let geometry = ScrollGeometry {
            scroll_top,
            scroll_height: 200_000.0,
            client_height: 500.0,
        };
        ScrollbarLook {
            geometry,
            thumb: compute_thumb_geometry(scroll_top, 200_000.0, 500.0, 500.0),
        }
    }

    /// How often a wheel that turns 100 times changes the picture.
    fn pictures(device_pixel_ratio: f64) -> usize {
        let mut shown = look(100_000.0);
        let mut count = 0;
        for turn in 1..=100 {
            let next = look(100_000.0 - f64::from(turn) * 120.0);
            if !next.is_painted_as(&shown, RAIL_TOP, device_pixel_ratio) {
                shown = next;
                count += 1;
            }
        }
        count
    }

    #[test]
    fn a_thumb_that_stays_on_its_pixel_is_the_same_picture() {
        // The thumb moves 27.2 px in all. Where it starts on its first pixel decides about one more.
        assert!(matches!(pictures(1.0), 27 | 28));
        assert!(matches!(pictures(2.0), 54 | 55));
    }

    #[test]
    fn a_thumb_that_moves_a_whole_pixel_never_is() {
        let pixel = 199_500.0 / 452.0;
        for ratio in [1.0, 1.25, 1.5, 2.0] {
            let (from, to) = (look(100_000.0), look(100_000.0 + pixel * 1.01));
            assert!(!to.is_painted_as(&from, RAIL_TOP, ratio));
        }
    }

    #[test]
    fn the_button_to_the_end_changes_the_picture() {
        let end = 199_500.0;
        // It comes, and further up it says that the end is far.
        assert!(!look(end - 4.5).is_painted_as(&look(end - 3.5), RAIL_TOP, 1.0));
        assert!(!look(end - 4000.5).is_painted_as(&look(end - 3999.5), RAIL_TOP, 1.0));
        assert!(look(end - 4.5).is_painted_as(&look(end - 5.5), RAIL_TOP, 1.0));
    }
}
