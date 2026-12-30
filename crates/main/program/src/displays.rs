//! A place on a display, as the window says it and as the crates that hold the original's logic take it.

use kangentic_app_link::window_messages::{Desks, Place};
use kangentic_pop_out::{Display, Rect};

pub fn rect(place: Place) -> Rect {
    Rect {
        x: place.x,
        y: place.y,
        width: place.width,
        height: place.height,
    }
}

pub fn place(rect: Rect) -> Place {
    Place {
        x: rect.x,
        y: rect.y,
        width: rect.width,
        height: rect.height,
    }
}

/// The displays, as the crates that hold the logic of the original's windows take them.
pub fn as_displays(desks: &Desks) -> Vec<Display> {
    let displays = desks.displays.iter();
    displays
        .map(|display| Display {
            bounds: rect(display.bounds),
            work_area: rect(display.work_area),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_goes_there_and_back_with_each_side_where_it_was() {
        let there = Place {
            x: -1.5,
            y: 2.0,
            width: 300.25,
            height: 40.0,
        };
        let taken = rect(there);
        let sides =
            |x: f64, y: f64, width: f64, height: f64| [x, y, width, height].map(f64::to_bits);
        assert_eq!(
            sides(taken.x, taken.y, taken.width, taken.height),
            sides(-1.5, 2.0, 300.25, 40.0)
        );
        let back = place(taken);
        assert_eq!(
            sides(back.x, back.y, back.width, back.height),
            sides(-1.5, 2.0, 300.25, 40.0)
        );
    }
}
