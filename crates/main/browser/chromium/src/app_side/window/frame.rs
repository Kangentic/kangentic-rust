//! Where a window without the system's frame is resized and moved: its edges, and what the page calls its title bar.

use kangentic_browser_pane::Rect;

use super::rest_of;

/// How far an edge reaches into the window, and how far a corner goes along it. Electron has the same two.
const EDGE: f64 = 5.0;
const CORNER: f64 = 16.0;

/// How soon and how near the second click of a double click is, as in Chromium.
const CLICK_MS: u32 = 500;
const CLICK_DISTANCE: i32 = 4;

/// Which edge the mouse is on, as the window manager counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Edge {
    TopLeft = 0,
    Top = 1,
    TopRight = 2,
    Right = 3,
    BottomRight = 4,
    Bottom = 5,
    BottomLeft = 6,
    Left = 7,
}

#[cfg(target_os = "linux")]
impl Edge {
    pub(super) const ALL: [Self; 8] = [
        Self::TopLeft,
        Self::Top,
        Self::TopRight,
        Self::Right,
        Self::BottomRight,
        Self::Bottom,
        Self::BottomLeft,
        Self::Left,
    ];

    /// The name of its mouse pointer.
    pub(super) const fn pointer(self) -> &'static str {
        match self {
            Self::TopLeft => "nw-resize",
            Self::Top => "n-resize",
            Self::TopRight => "ne-resize",
            Self::Right => "e-resize",
            Self::BottomRight => "se-resize",
            Self::Bottom => "s-resize",
            Self::BottomLeft => "sw-resize",
            Self::Left => "w-resize",
        }
    }
}

/// The parts of a window that belong to its frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Parts {
    pub(super) size: (i32, i32),
    /// How many pixels of the screen one of the page's is.
    pub(super) scale: f64,
    /// It fills the screen, so its edges are the page's.
    pub(super) is_large: bool,
    /// What moves the window, and does not overlap what the page takes back.
    title: Vec<Rect>,
}

impl Parts {
    pub(super) fn new(size: (i32, i32)) -> Self {
        Self {
            size,
            scale: 1.0,
            ..Self::default()
        }
    }

    /// Takes the page's areas in the page's own pixels and in their order. One that does not move the window is cut out
    /// of all before it.
    pub(super) fn set_areas(&mut self, areas: &[(bool, Rect)], scale: f64) {
        self.scale = scale;
        #[expect(clippy::cast_possible_truncation, reason = "a screen is far smaller")]
        let pixels = |length: i32| (f64::from(length) * scale).round() as i32;
        self.title.clear();
        for (moves, area) in areas {
            let (left, top) = (pixels(area.x), pixels(area.y));
            let (right, bottom) = (pixels(area.x + area.width), pixels(area.y + area.height));
            let area = Rect::new(left, top, right - left, bottom - top);
            if *moves {
                self.title.push(area);
            } else {
                let title = std::mem::take(&mut self.title).into_iter();
                self.title = title.flat_map(|part| rest_of(part, area)).collect();
            }
        }
        self.title.retain(|part| !part.is_empty());
    }

    #[expect(clippy::cast_possible_truncation, reason = "it is a few pixels")]
    fn thickness(&self) -> i32 {
        (EDGE * self.scale).round() as i32
    }

    /// All of them. They may overlap.
    pub(super) fn areas(&self) -> Vec<Rect> {
        let mut areas = self.title.clone();
        if !self.is_large {
            let ((width, height), edge) = (self.size, self.thickness());
            areas.extend([
                Rect::new(0, 0, width, edge),
                Rect::new(0, height - edge, width, edge),
                Rect::new(0, 0, edge, height),
                Rect::new(width - edge, 0, edge, height),
            ]);
        }
        areas
    }

    pub(super) fn edge_at(&self, (x, y): (i32, i32)) -> Option<Edge> {
        if self.is_large {
            return None;
        }
        let ((width, height), edge) = (self.size, self.thickness());
        let (left, right) = (x < edge, x >= width - edge);
        let (top, bottom) = (y < edge, y >= height - edge);
        if !(left || right || top || bottom) {
            return None;
        }
        #[expect(clippy::cast_possible_truncation, reason = "it is a few pixels")]
        let corner = (CORNER * self.scale).round() as i32;
        let (at_left, at_right) = (x < corner, x >= width - corner);
        let (at_top, at_bottom) = (y < corner, y >= height - corner);
        Some(match () {
            () if at_top && at_left => Edge::TopLeft,
            () if at_top && at_right => Edge::TopRight,
            () if at_bottom && at_left => Edge::BottomLeft,
            () if at_bottom && at_right => Edge::BottomRight,
            () if top => Edge::Top,
            () if bottom => Edge::Bottom,
            () if left => Edge::Left,
            () => Edge::Right,
        })
    }
}

/// A press of the first button: when it was, in ms of the display's clock, and where on the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Press {
    pub(super) time: u32,
    pub(super) at: (i32, i32),
}

impl Press {
    pub(super) fn is_second_of(self, first: Self) -> bool {
        let is_near = |one: i32, other: i32| (one - other).abs() <= CLICK_DISTANCE;
        // The clock starts again after 49 days.
        self.time.wrapping_sub(first.time) <= CLICK_MS
            && is_near(self.at.0, first.at.0)
            && is_near(self.at.1, first.at.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn covers(parts: &Parts, x: i32, y: i32) -> bool {
        parts.areas().iter().any(|area| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        })
    }

    #[test]
    fn the_page_takes_back_what_lies_in_its_title_bar() {
        let mut parts = Parts::new((1000, 700));
        parts.is_large = true;
        let bar = (true, Rect::new(0, 0, 500, 20));
        let button = (false, Rect::new(100, 0, 50, 20));
        let name = (true, Rect::new(110, 5, 10, 5));
        parts.set_areas(&[bar, button, name], 2.0);
        // Twice as many pixels on the screen.
        assert!(covers(&parts, 999, 39) && !covers(&parts, 999, 40));
        assert!(covers(&parts, 199, 10) && !covers(&parts, 200, 0) && covers(&parts, 300, 0));
        assert!(covers(&parts, 220, 10), "a later area counts again");
        parts.set_areas(&[button], 1.0);
        assert_eq!(parts.areas(), []);
    }

    #[test]
    fn an_edge_resizes_and_a_large_window_has_none() {
        let mut parts = Parts::new((1000, 700));
        for (at, edge) in [
            ((0, 0), Edge::TopLeft),
            ((15, 4), Edge::TopLeft),
            ((16, 4), Edge::Top),
            ((999, 10), Edge::TopRight),
            ((995, 300), Edge::Right),
            ((4, 300), Edge::Left),
            ((4, 690), Edge::BottomLeft),
            ((500, 695), Edge::Bottom),
            ((990, 699), Edge::BottomRight),
        ] {
            assert_eq!(parts.edge_at(at), Some(edge), "{at:?}");
            assert!(covers(&parts, at.0, at.1), "{at:?}");
        }
        assert_eq!(parts.edge_at((10, 10)), None);
        assert!(!covers(&parts, 10, 10));
        parts.set_areas(&[], 2.0);
        assert_eq!(parts.edge_at((9, 300)), Some(Edge::Left));
        parts.is_large = true;
        assert_eq!(parts.edge_at((0, 0)), None);
        assert!(!covers(&parts, 0, 0));
    }

    #[test]
    fn a_double_click_is_soon_and_near() {
        let first = Press {
            time: u32::MAX - 100,
            at: (50, 10),
        };
        let then = |time, at| Press { time, at }.is_second_of(first);
        assert!(then(399, (54, 6)));
        assert!(!then(400, (50, 10)));
        assert!(!then(200, (55, 10)));
        assert!(!then(200, (50, 15)));
    }
}
