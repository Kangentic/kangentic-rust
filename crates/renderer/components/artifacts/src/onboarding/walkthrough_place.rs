//! Where the hint of a step goes: beside what it points at, or beside the dialog the step opened.

const CALLOUT_OFFSET: f64 = 10.0;
pub const CALLOUT_WIDTH: f64 = 300.0;
const VIEWPORT_MARGIN: f64 = 12.0;
const ESTIMATED_CALLOUT_HEIGHT: f64 = 150.0;

/// A box of the window, in its pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    #[must_use]
    pub const fn right(self) -> f64 {
        self.left + self.width
    }

    #[must_use]
    pub const fn bottom(self) -> f64 {
        self.top + self.height
    }

    /// The same box with this much more on each side.
    #[must_use]
    pub const fn padded(self, by: f64) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            width: self.width + by * 2.0,
            height: self.height + by * 2.0,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        self.left < other.right()
            && self.right() > other.left
            && self.top < other.bottom()
            && self.bottom() > other.top
    }
}

/// The top left corner of the hint.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CalloutPlace {
    pub left: f64,
    pub top: f64,
}

/// The smallest box around all of them.
#[must_use]
pub fn union_rects(rects: &[Rect]) -> Option<Rect> {
    let first = rects.first()?;
    let (mut left, mut top) = (first.left, first.top);
    let (mut right, mut bottom) = (first.right(), first.bottom());
    for rect in rects {
        left = left.min(rect.left);
        top = top.min(rect.top);
        right = right.max(rect.right());
        bottom = bottom.max(rect.bottom());
    }
    Some(Rect {
        left,
        top,
        width: right - left,
        height: bottom - top,
    })
}

fn clamp(value: f64, most: f64) -> f64 {
    value.max(VIEWPORT_MARGIN).min(most.max(VIEWPORT_MARGIN))
}

/// Beside what the hint points at. Above comes first, then the side with more room, then below. It keeps off
/// the dialogs where it can.
#[must_use]
pub fn place_callout(
    cutout: Rect,
    dialogs: &[Rect],
    (view_width, view_height): (f64, f64),
) -> CalloutPlace {
    let most_left = view_width - CALLOUT_WIDTH - VIEWPORT_MARGIN;
    let most_top = view_height - ESTIMATED_CALLOUT_HEIGHT - VIEWPORT_MARGIN;
    let middle_left = clamp(
        cutout.left + cutout.width / 2.0 - CALLOUT_WIDTH / 2.0,
        most_left,
    );
    let middle_top = clamp(
        cutout.top + cutout.height / 2.0 - ESTIMATED_CALLOUT_HEIGHT / 2.0,
        most_top,
    );
    let above = CalloutPlace {
        left: middle_left,
        top: cutout.top - CALLOUT_OFFSET - ESTIMATED_CALLOUT_HEIGHT,
    };
    let to_the_left = CalloutPlace {
        left: cutout.left - CALLOUT_OFFSET - CALLOUT_WIDTH,
        top: middle_top,
    };
    let to_the_right = CalloutPlace {
        left: cutout.right() + CALLOUT_OFFSET,
        top: middle_top,
    };
    let below = CalloutPlace {
        left: middle_left,
        top: cutout.bottom() + CALLOUT_OFFSET,
    };
    let beside = if view_width - cutout.right() > cutout.left {
        [to_the_right, to_the_left]
    } else {
        [to_the_left, to_the_right]
    };
    let candidates = [above, beside[0], beside[1], below];
    let is_on_screen = |place: &&CalloutPlace| {
        place.left >= VIEWPORT_MARGIN
            && place.top >= VIEWPORT_MARGIN
            && place.left + CALLOUT_WIDTH <= view_width - VIEWPORT_MARGIN
            && place.top + ESTIMATED_CALLOUT_HEIGHT <= view_height - VIEWPORT_MARGIN
    };
    let clears_dialogs = |place: &&CalloutPlace| {
        let callout = Rect {
            left: place.left,
            top: place.top,
            width: CALLOUT_WIDTH,
            height: ESTIMATED_CALLOUT_HEIGHT,
        };
        !dialogs.iter().any(|dialog| callout.overlaps(*dialog))
    };
    let best = candidates
        .iter()
        .find(|place| is_on_screen(place) && clears_dialogs(place))
        .or_else(|| candidates.iter().find(is_on_screen));
    best.copied().unwrap_or(CalloutPlace {
        left: clamp(above.left, most_left),
        top: clamp(above.top, most_top),
    })
}

/// Beside the dialogs, on the side with more room, or in the middle of the window when there are none.
#[must_use]
pub fn place_unanchored_callout(
    dialogs: &[Rect],
    (view_width, view_height): (f64, f64),
) -> CalloutPlace {
    let Some(around) = union_rects(dialogs) else {
        return CalloutPlace {
            left: (view_width / 2.0 - CALLOUT_WIDTH / 2.0).max(VIEWPORT_MARGIN),
            top: (view_height / 2.0 - ESTIMATED_CALLOUT_HEIGHT / 2.0).max(VIEWPORT_MARGIN),
        };
    };
    let top = clamp(
        around.top + around.height / 2.0 - ESTIMATED_CALLOUT_HEIGHT / 2.0,
        view_height - ESTIMATED_CALLOUT_HEIGHT - VIEWPORT_MARGIN,
    );
    let left = if around.left >= view_width - around.right() {
        (around.left - CALLOUT_OFFSET - CALLOUT_WIDTH).max(VIEWPORT_MARGIN)
    } else {
        let most = (view_width - CALLOUT_WIDTH - VIEWPORT_MARGIN).max(VIEWPORT_MARGIN);
        (around.right() + CALLOUT_OFFSET).min(most)
    };
    CalloutPlace { left, top }
}
