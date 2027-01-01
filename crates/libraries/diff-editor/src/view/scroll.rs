//! Where a text is scrolled to, its scrollbars, and how far to scroll for a place to be seen. A port of `scrollable.js`,
//! `scrollbarState.js`, the wheel of `scrollableElement.js`, and the revealing of `viewLines.js`.

use super::text::wrap::as_float;

/// The smallest part of a scrollbar one can still take hold of.
const SMALLEST_SLIDER: f64 = 20.0;
/// How far one notch of the wheel goes.
const WHEEL_STEP: f64 = 50.0;
/// How much faster it goes with Alt.
const FAST: f64 = 5.0;
/// What is kept free to the left of a place that is scrolled to.
const LEFT_ROOM: i64 = 30;
/// The most lines that can stand still at the top. A place scrolled to stays clear of them.
pub const STICKY_LINES: usize = 5;

/// `Math.round`
pub(crate) fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

/// Whole pixels, as `| 0` makes them.
#[expect(clippy::cast_possible_truncation, reason = "a page is not that large")]
pub(crate) fn whole(value: f64) -> i64 {
    value as i64
}

#[expect(clippy::cast_precision_loss, reason = "a page is not that large")]
pub(crate) fn float(value: i64) -> f64 {
    value as f64
}

/// One direction of a scrolled area, in whole pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Axis {
    /// How much is seen.
    size: i64,
    /// How much there is.
    content: i64,
    /// Where it was scrolled to, even when that is past an end. It counts again once there is more.
    wanted: i64,
}

impl Axis {
    #[must_use]
    pub fn size(self) -> i64 {
        self.size
    }

    #[must_use]
    pub fn content(self) -> i64 {
        self.content
    }

    #[must_use]
    pub fn position(self) -> i64 {
        self.valid(self.wanted)
    }

    /// The nearest position to one that can be scrolled to.
    #[must_use]
    pub fn valid(self, position: i64) -> i64 {
        position.min(self.content - self.size).max(0)
    }

    pub fn resize(&mut self, size: i64, content: i64) {
        self.size = size.max(0);
        self.content = content;
    }

    /// Scrolls, and says whether that moved anything.
    pub fn scroll_to(&mut self, position: i64) -> bool {
        let before = self.position();
        self.wanted = position;
        self.position() != before
    }
}

/// A scrollbar along one direction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bar {
    /// How long the bar is.
    pub length: f64,
    pub is_needed: bool,
    pub slider: f64,
    pub slider_at: f64,
    ratio: f64,
}

impl Bar {
    /// `opposite` is how wide the other bar is, where this one makes room for it.
    #[must_use]
    pub fn new(axis: Axis, opposite: i64) -> Self {
        Self::of(axis, axis.size, opposite)
    }

    /// The slider beside the whole diff. It takes the height of the diff, also where a banner leaves the text less.
    #[must_use]
    pub fn beside(axis: Axis, height: i64) -> Self {
        Self::of(axis, height, 0)
    }

    fn of(axis: Axis, seen: i64, opposite: i64) -> Self {
        let size = float(seen);
        let content = float(axis.content);
        let length = float((seen - opposite).max(0));
        if axis.content <= 0 || axis.content <= seen {
            return Self {
                length,
                is_needed: false,
                slider: length,
                slider_at: 0.0,
                ratio: 0.0,
            };
        }
        let slider = (size * length / content).floor().max(SMALLEST_SLIDER);
        let ratio = (length - slider) / (content - size);
        Self {
            length,
            is_needed: true,
            slider,
            slider_at: round(float(axis.position()) * ratio),
            ratio,
        }
    }

    /// Where to scroll to for the middle of the slider to be at a place of the bar.
    #[must_use]
    pub fn position_at(&self, place: f64) -> i64 {
        self.position_for(place - self.slider / 2.0)
    }

    /// Where to scroll to for the slider to move that far.
    #[must_use]
    pub fn position_after(&self, distance: f64) -> i64 {
        self.position_for(self.slider_at + distance)
    }

    fn position_for(&self, slider_at: f64) -> i64 {
        if self.is_needed {
            whole(round(slider_at / self.ratio))
        } else {
            0
        }
    }
}

/// A turn of the wheel, in notches. Up and left are positive, as in `StandardWheelEvent`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wheel {
    pub across: f64,
    pub down: f64,
    pub shift: bool,
    pub alt: bool,
}

impl Wheel {
    /// How far to scroll across and down. Only the direction it turned most in counts.
    #[must_use]
    pub fn distances(self, is_mac: bool) -> (i64, i64) {
        let (mut across, mut down) = if self.down.abs() >= self.across.abs() {
            (0.0, self.down)
        } else {
            (self.across, 0.0)
        };
        // On a Mac the system does this itself.
        if self.shift && !is_mac && across == 0.0 {
            (across, down) = (down, 0.0);
        }
        let speed = if self.alt {
            FAST * WHEEL_STEP
        } else {
            WHEEL_STEP
        };
        let distance = |notches: f64| {
            // Less than a pixel still moves it by one.
            let distance = notches * speed;
            -whole(if distance < 0.0 {
                distance.floor()
            } else {
                distance.ceil()
            })
        };
        (distance(across), distance(down))
    }
}

/// What is kept free around a place that is scrolled to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Room {
    /// The lines that stand still at the top, and more below and beside it.
    Usual,
    /// One row, for a block of columns that is selected with the mouse.
    Row,
    /// It was pressed or dragged to, and may be at the edge.
    Nothing,
}

/// Where a place is wanted that has to be seen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reveal {
    /// As near as it is, for the cursor.
    Near,
    Center,
    /// In the center, or where it is when that can be seen.
    CenterIfOutside,
}

fn with_room_down(
    axis: Axis,
    row_height: i64,
    top: i64,
    bottom: i64,
    how: Reveal,
    free: Option<usize>,
) -> (f64, f64) {
    let row = float(row_height);
    let (above, mut below) = if let Some(free_rows) = free {
        let lines = (float(axis.size) / row / 2.0).min(as_float(free_rows));
        (lines * row, (lines - 1.0).max(0.0) * row)
    } else {
        (0.0, 0.0)
    };
    if how == Reveal::Near && free.is_some() {
        below += row;
    }
    (float(top) - above, float(bottom) + below)
}

/// Whether the rows between two heights can all be seen at once, near where they are. Several cursors are not scrolled to
/// when they cannot.
#[must_use]
pub fn fits_down(axis: Axis, row_height: i64, top: i64, bottom: i64, free: Option<usize>) -> bool {
    let (top, bottom) = with_room_down(axis, row_height, top, bottom, Reveal::Near, free);
    bottom - top <= float(axis.size)
}

/// Where to scroll down to for the rows between two heights to be seen. `free` is how many rows
/// at the top may be covered. Without it the place is one someone clicked or drags to, which may be at the edge.
#[must_use]
pub fn reveal_down(
    axis: Axis,
    row_height: i64,
    top: i64,
    bottom: i64,
    how: Reveal,
    free: Option<usize>,
) -> f64 {
    let (size, start) = (float(axis.size), float(axis.position()));
    let (top, bottom) = with_room_down(axis, row_height, top, bottom, how, free);
    if bottom - top > size {
        return top;
    }
    match how {
        Reveal::Near => float(nearest(start, start + size, top, bottom)),
        Reveal::CenterIfOutside if start <= top && bottom <= start + size => start,
        Reveal::CenterIfOutside | Reveal::Center => f64::midpoint(top, bottom - size).max(0.0),
    }
}

fn with_room_across(room: i64, left: f64, right: f64, by_mouse: bool) -> (f64, f64) {
    let (left_room, room) = if by_mouse { (0, 0) } else { (LEFT_ROOM, room) };
    let left = float((whole(round(left)) - left_room).max(0));
    (left, float(whole(round(right)) + room))
}

/// Whether pieces of several rows can all be seen at once, as [`fits_down`].
#[must_use]
pub fn fits_across(axis: Axis, room: i64, left: f64, right: f64) -> bool {
    let (left, right) = with_room_across(room, left, right, false);
    right - left <= float(axis.size)
}

/// Where to scroll across to for a piece of a row to be seen. `covered` is the bar over the right end, and `room` what is
/// kept free to the right of the piece. A place that is pressed gets no room.
#[must_use]
pub fn reveal_across(
    axis: Axis,
    covered: i64,
    room: i64,
    left: f64,
    right: f64,
    by_mouse: bool,
) -> i64 {
    let start = float(axis.position());
    let (left, right) = with_room_across(room, left, right, by_mouse);
    nearest(start, start + float(axis.size - covered), left, right)
}

/// `_computeMinimumScrolling`
fn nearest(start: f64, end: f64, box_start: f64, box_end: f64) -> i64 {
    let [start, end, box_start, box_end] = [start, end, box_start, box_end].map(whole);
    let length = end - start;
    if box_end - box_start >= length || box_start < start {
        box_start
    } else if box_end > end {
        (box_end - length).max(0)
    } else {
        start
    }
}
