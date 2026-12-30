//! Which display a window is on.

use crate::window::{Display, Rect};

/// How much of `place` is on this display.
fn shared_area(display: &Display, place: Rect) -> f64 {
    let screen = display.bounds;
    let along = |start: f64, length: f64, from: f64, size: f64| {
        (start + length).min(from + size) - start.max(from)
    };
    let width = along(place.x, place.width, screen.x, screen.width);
    let height = along(place.y, place.height, screen.y, screen.height);
    width.max(0.0) * height.max(0.0)
}

/// `screen.getDisplayMatching`: which display holds most of `place`. The first is the primary one.
#[must_use]
pub fn display_matching(displays: &[Display], place: Rect) -> Option<(usize, &Display)> {
    let mut most: Option<(usize, &Display, f64)> = None;
    for (number, display) in displays.iter().enumerate() {
        let area = shared_area(display, place);
        if most.is_none_or(|(.., best)| area > best) {
            most = Some((number, display, area));
        }
    }
    most.map(|(number, display, _)| (number, display))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn display(x: f64, width: f64) -> Display {
        let bounds = Rect {
            x,
            y: 0.0,
            width,
            height: 1000.0,
        };
        Display {
            bounds,
            work_area: bounds,
        }
    }

    #[test]
    fn a_window_belongs_to_the_display_that_holds_most_of_it() {
        let displays = [display(0.0, 1000.0), display(1000.0, 1000.0)];
        let on = |x| {
            let window = Rect {
                x,
                y: 100.0,
                width: 500.0,
                height: 500.0,
            };
            display_matching(&displays, window).unwrap().0
        };
        assert_eq!([on(0.0), on(700.0), on(800.0), on(5000.0)], [0, 0, 1, 0]);
        assert!(display_matching(&[], displays[0].bounds).is_none());
    }
}
