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
