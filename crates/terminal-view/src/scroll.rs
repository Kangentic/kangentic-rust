//! How far the view is scrolled, in pixels, and the bar that shows it.
//!
//! Follows `browser/scrollable/scrollable.ts`, `scrollbarState.ts` and `scrollbarVisibilityController.ts` of
//! xterm.js, which come from Visual Studio Code.
//! Copyright (c) Microsoft Corporation. MIT License.

const SMALLEST_SLIDER: f64 = 20.0;

/// JavaScript's `Math.round`, which rounds a half up.
pub(crate) fn round(value: f64) -> f64 {
    (value + 0.5).floor()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Position {
    height: f64,
    scroll_height: f64,
    /// Where it was asked to go, which can be out of reach.
    wanted: f64,
    pub(crate) top: f64,
}

impl Position {
    fn new(height: f64, scroll_height: f64, wanted: f64) -> Self {
        Self {
            height,
            scroll_height,
            wanted,
            top: wanted.min(scroll_height - height).max(0.0),
        }
    }

    pub(crate) fn sized(self, height: f64, scroll_height: f64) -> Self {
        Self::new(height, scroll_height, self.top)
    }

    pub(crate) fn moved(self, top: f64) -> Self {
        Self::new(self.height, self.scroll_height, top)
    }
}

/// The slider's place and size in pixels, from whole numbers of pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Slider {
    height: f64,
    scroll_height: f64,
    top: f64,
}

impl Slider {
    fn is_needed(self) -> bool {
        self.scroll_height > 0.0 && self.scroll_height > self.height
    }

    fn size(self) -> f64 {
        if self.is_needed() {
            (self.height * self.height / self.scroll_height)
                .floor()
                .max(SMALLEST_SLIDER)
        } else {
            self.height
        }
    }

    /// How far the slider moves for one pixel of scrolling.
    fn ratio(self) -> f64 {
        (self.height - self.size()) / (self.scroll_height - self.height)
    }

    fn offset(self) -> f64 {
        if self.is_needed() {
            round(self.top * self.ratio())
        } else {
            0.0
        }
    }
}

/// How the page shows the scrollbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Scrollbar {
    pub top: f64,
    pub height: f64,
    pub is_shown: bool,
    /// It goes away slowly, not at once.
    pub fades: bool,
}

/// What the bar's timer has to do after a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reveal {
    Soon,
    Cancel,
}

#[derive(Debug, Default)]
pub(crate) struct Bar {
    slider: Slider,
    is_wanted: bool,
    is_needed: bool,
    is_revealed: bool,
    is_shown: bool,
    fades: bool,
    pub(crate) is_mouse_over: bool,
    drag: Option<Drag>,
}

#[derive(Clone, Copy, Debug)]
struct Drag {
    from: Slider,
    x: f64,
    y: f64,
}

/// How far to the side a drag can go on Windows before the slider jumps back.
const LOST_DISTANCE: f64 = 140.0;

impl Bar {
    pub(crate) fn scrollbar(&self) -> Scrollbar {
        Scrollbar {
            top: self.slider.offset(),
            height: self.slider.size(),
            is_shown: self.is_shown,
            fades: self.fades,
        }
    }

    pub(crate) const fn is_dragged(&self) -> bool {
        self.drag.is_some()
    }

    fn update(&mut self) -> Option<Reveal> {
        if self.is_needed && self.is_wanted {
            if self.is_revealed {
                return None;
            }
            self.is_revealed = true;
            return Some(Reveal::Soon);
        }
        if self.is_revealed {
            self.is_revealed = false;
            self.is_shown = false;
            self.fades = self.is_needed;
        }
        Some(Reveal::Cancel)
    }

    fn set_needed(&mut self) -> Option<Reveal> {
        if self.is_needed == self.slider.is_needed() {
            return None;
        }
        self.is_needed = !self.is_needed;
        self.update()
    }

    /// The view scrolled or changed size. The bar takes the numbers in one at a time, so it can come and
    /// go in between.
    pub(crate) fn follow(&mut self, position: &Position) -> [Option<Reveal>; 2] {
        self.slider.scroll_height = round(position.scroll_height);
        let first = self.set_needed();
        self.slider.top = round(position.top);
        self.slider.height = round(position.height);
        [first, self.set_needed()]
    }

    pub(crate) fn want(&mut self, is_wanted: bool) -> Option<Reveal> {
        if self.is_wanted == is_wanted {
            return None;
        }
        self.is_wanted = is_wanted;
        self.update()
    }

    pub(crate) const fn show(&mut self) {
        self.is_shown = true;
        self.fades = false;
    }

    /// A press on the bar. Off the slider, the slider's middle goes to the pointer first. Returns where to
    /// scroll to.
    pub(crate) fn jump_to(&self, y: f64) -> Option<f64> {
        let (start, size) = (self.slider.offset(), self.slider.size());
        if (start..=start + size).contains(&y) {
            return None;
        }
        Some(if self.slider.is_needed() {
            round((y - size / 2.0) / self.slider.ratio())
        } else {
            0.0
        })
    }

    pub(crate) const fn start_drag(&mut self, x: f64, y: f64) {
        self.drag = Some(Drag {
            from: self.slider,
            x,
            y,
        });
    }

    pub(crate) fn drag_to(&self, x: f64, y: f64, is_windows: bool) -> Option<f64> {
        let drag = self.drag?;
        Some(if is_windows && (x - drag.x).abs() > LOST_DISTANCE {
            drag.from.top
        } else if drag.from.is_needed() {
            round((drag.from.offset() + y - drag.y) / drag.from.ratio())
        } else {
            0.0
        })
    }

    pub(crate) const fn end_drag(&mut self) {
        self.drag = None;
    }
}
