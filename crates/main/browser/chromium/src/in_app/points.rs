//! Places on the screen. The app counts physical pixels from the top left corner of its window. macOS counts points,
//! which are two pixels wide on most screens, and most views count them from the bottom left.

use kangentic_browser_pane::Rect;

/// A place inside a view, in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Area {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

/// The view a place is in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Around {
    /// In points.
    pub(crate) height: f64,
    /// It counts from its top.
    pub(crate) is_flipped: bool,
    /// How many pixels a point is wide.
    pub(crate) scale: f64,
}

impl Around {
    /// The pixels of the app in the points of this view.
    pub(crate) fn area(&self, pixels: Rect) -> Area {
        // A window that is on no screen can have none.
        let scale = if self.scale > 0.0 { self.scale } else { 1.0 };
        let points = |pixels: i32| f64::from(pixels) / scale;
        let (top, height) = (points(pixels.y), points(pixels.height.max(0)));
        Area {
            x: points(pixels.x),
            y: if self.is_flipped {
                top
            } else {
                self.height - top - height
            },
            width: points(pixels.width.max(0)),
            height,
        }
    }
}

impl Area {
    pub(crate) fn has(&self, x: f64, y: f64) -> bool {
        (self.x..self.x + self.width).contains(&x) && (self.y..self.y + self.height).contains(&y)
    }
}

/// Whether a press there moves the window. The page draws the title bar and names these areas in its own order, each with
/// whether it moves. The last one at the point counts. A point here is one of the page's own pixels.
pub(crate) fn moves_window(areas: &[(bool, Rect)], x: f64, y: f64) -> bool {
    let is_in = |start: i32, length: i32, at: f64| {
        (f64::from(start)..f64::from(start) + f64::from(length)).contains(&at)
    };
    let has = |area: &Rect| is_in(area.x, area.width, x) && is_in(area.y, area.height, y);
    let last = areas.iter().rev().find(|(_, area)| has(area));
    last.is_some_and(|(moves, _)| *moves)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_bar_moves_the_window_and_a_button_in_it_does_not() {
        let bar = (true, Rect::new(0, 0, 500, 20));
        let button = (false, Rect::new(100, 0, 50, 20));
        let name = (true, Rect::new(110, 5, 10, 5));
        let at = |x, y| moves_window(&[bar, button, name], x, y);
        assert!(at(0.0, 0.0) && at(99.5, 19.5) && at(150.0, 10.0));
        assert!(!at(100.0, 1.0) && !at(10.0, 20.0) && !at(500.0, 1.0));
        assert!(at(115.0, 6.0), "a later area counts again");
        assert!(!moves_window(&[], 1.0, 1.0));
    }

    const fn area(x: f64, y: f64, width: f64, height: f64) -> Area {
        Area {
            x,
            y,
            width,
            height,
        }
    }

    const fn around(is_flipped: bool, scale: f64) -> Around {
        Around {
            height: 600.0,
            is_flipped,
            scale,
        }
    }

    #[test]
    fn a_place_is_turned_and_scaled() {
        let pane = Rect::new(100, 60, 400, 300);
        assert_eq!(
            around(false, 1.0).area(pane),
            area(100.0, 240.0, 400.0, 300.0)
        );
        assert_eq!(
            around(true, 1.0).area(pane),
            area(100.0, 60.0, 400.0, 300.0)
        );
        assert_eq!(
            around(false, 2.0).area(pane),
            area(50.0, 420.0, 200.0, 150.0)
        );
        assert_eq!(around(true, 2.0).area(pane), area(50.0, 30.0, 200.0, 150.0));
    }

    #[test]
    fn the_whole_window_is_the_same_both_ways() {
        let all = Rect::new(0, 0, 1600, 1200);
        assert_eq!(around(false, 2.0).area(all), area(0.0, 0.0, 800.0, 600.0));
        assert_eq!(around(true, 2.0).area(all), area(0.0, 0.0, 800.0, 600.0));
    }

    #[test]
    fn a_place_may_stand_out_of_the_window_and_have_no_size() {
        let above = Rect::new(-20, -40, 100, 80);
        assert_eq!(
            around(false, 1.0).area(above),
            area(-20.0, 560.0, 100.0, 80.0)
        );
        let nothing = around(false, 2.0).area(Rect::new(10, 10, -4, 0));
        assert_eq!((nothing.width, nothing.height), (0.0, 0.0));
        assert_eq!(
            around(true, 0.0).area(above),
            area(-20.0, -40.0, 100.0, 80.0)
        );
    }

    #[test]
    fn a_point_is_in_a_hole_or_beside_it() {
        // A hole at the top left of a pane 300 points high, whose view counts from the bottom.
        let pane = Around {
            height: 300.0,
            is_flipped: false,
            scale: 2.0,
        };
        let hole = pane.area(Rect::new(0, 0, 200, 100));
        assert!(hole.has(0.0, 299.0) && hole.has(99.0, 250.0));
        assert!(!hole.has(100.0, 299.0) && !hole.has(50.0, 249.0) && !hole.has(50.0, 0.0));
    }
}
