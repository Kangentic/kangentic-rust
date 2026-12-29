//! The canvas under the mouse or under fingers: one pointer moves it, and two zoom it as well.

use super::geometry::{MAX_ZOOM, MIN_ZOOM, Point, Viewport};
use super::pointers::{Area, Finger, Pointer, has, squared_distance};

/// The mouse or a finger on the canvas, and what of the canvas is under it.
#[derive(Debug)]
struct Grip {
    finger: Finger,
    pointer: Point,
    held: Point,
}

#[derive(Debug)]
struct Pan {
    /// One, or two fingers. A finger that also holds a card stays here when it is lifted, as in the original.
    grips: Vec<Grip>,
    /// The first pointer when this began, and where it was in the window.
    first: Pointer,
    /// Whether the canvas moves. It does not before the pointer has gone some way.
    is_moving: bool,
}

/// Where a move puts the canvas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moved {
    pub viewport: Viewport,
    /// The mouse begins to move it. Fingers do not show it.
    pub starts_with_mouse: bool,
}

/// What holds the canvas now.
#[derive(Debug, Default)]
pub struct Panning(Option<Pan>);

impl Panning {
    pub const fn is_held(&self) -> bool {
        self.0.is_some()
    }

    /// Lets go of the canvas, whoever holds it.
    pub fn end(&mut self) {
        self.0 = None;
    }

    /// Takes hold with every pointer that is `down`, on the canvas or not. `changed` came down now: when that is all
    /// of them, or the mouse, it begins anew. Says whether it began.
    pub fn press(
        &mut self,
        changed: usize,
        down: &[Pointer],
        area: Area,
        viewport: Viewport,
    ) -> bool {
        let begins = self.0.is_none() || changed == down.len();
        let fresh = |first: &Pointer| Pan {
            grips: Vec::with_capacity(2),
            first: *first,
            is_moving: false,
        };
        let held = self.0.take().filter(|_| !begins);
        self.0 = held.or_else(|| down.first().map(fresh)).map(|mut pan| {
            // Every finger on the screen counts, also one that holds a card. A third does nothing.
            for &Pointer { finger, client } in down {
                let is_known = pan.grips.iter().any(|grip| grip.finger == finger);
                if !is_known && pan.grips.len() < 2 {
                    let pointer = area.inside(client);
                    let held = viewport.to_canvas(pointer);
                    pan.grips.push(Grip {
                        finger,
                        pointer,
                        held,
                    });
                }
            }
            pan
        });
        begins
    }

    /// `None` while the pointer has not gone farther than `threshold_px`. A second finger always moves the canvas.
    pub fn go(
        &mut self,
        changed: &[Pointer],
        down: &[Pointer],
        area: Area,
        zoom: f64,
        threshold_px: f64,
    ) -> Option<Moved> {
        let pan = self.0.as_mut()?;
        for grip in &mut pan.grips {
            if let Some(now) = changed.iter().find(|now| now.finger == grip.finger) {
                grip.pointer = area.inside(now.client);
            }
        }
        let first = pan.grips.first()?;
        let starts = !pan.is_moving;
        if starts {
            let now = down.iter().find(|now| now.finger == pan.first.finger);
            let is_near = now.is_some_and(|now| {
                squared_distance(pan.first.client, now.client) <= threshold_px * threshold_px
            });
            if is_near && down.len() < 2 {
                return None;
            }
            pan.is_moving = true;
        }
        let viewport = match pan.grips.get(1) {
            None => Viewport::holding(zoom, first.pointer, first.held),
            Some(second) => {
                let on_screen = squared_distance(first.pointer, second.pointer);
                let on_canvas = squared_distance(first.held, second.held);
                Viewport::holding(
                    (on_screen / on_canvas).sqrt().clamp(MIN_ZOOM, MAX_ZOOM),
                    middle(first.pointer, second.pointer),
                    middle(first.held, second.held),
                )
            }
        };
        Some(Moved {
            viewport,
            starts_with_mouse: starts && first.finger.is_none(),
        })
    }

    /// After something else moved the canvas under the pointers, they hold what is under them now.
    pub fn grip_again(&mut self, viewport: Viewport) {
        for grip in self.0.iter_mut().flat_map(|pan| &mut pan.grips) {
            grip.held = viewport.to_canvas(grip.pointer);
        }
    }

    /// Whether the canvas was moving when the last pointer went. `None` while another one still holds it.
    pub fn lift(&mut self, gone: &[Pointer], viewport: Viewport) -> Option<bool> {
        let pan = self.0.as_mut()?;
        pan.grips.retain(|grip| !has(gone, grip.finger));
        if let Some(left) = pan.grips.first_mut() {
            left.held = viewport.to_canvas(left.pointer);
            return None;
        }
        self.0.take().map(|pan| pan.is_moving)
    }
}

const fn middle(one: Point, other: Point) -> Point {
    Point {
        x: f64::midpoint(one.x, other.x),
        y: f64::midpoint(one.y, other.y),
    }
}

#[cfg(test)]
mod tests {
    use super::{Area, Panning, Point, Pointer, Viewport};
    use crate::geometry::Size;

    const AREA: Area = Area {
        left: 0.0,
        top: 0.0,
        size: Size {
            width: 1000.0,
            height: 600.0,
        },
    };

    fn finger(x: f64) -> [Pointer; 1] {
        [Pointer {
            finger: Some(1),
            client: Point { x, y: 100.0 },
        }]
    }

    /// The library makes a new one for each canvas in the page. Here the canvas can come back with the same one.
    #[test]
    fn a_canvas_that_left_the_page_is_held_by_nobody() {
        let view = Viewport {
            x: 0.0,
            y: 0.0,
            zoom: 1.0,
        };
        let mut panning = Panning::default();
        panning.press(1, &finger(100.0), AREA, view);
        let moved = panning.go(&finger(200.0), &finger(200.0), AREA, 1.0, 4.0);
        assert_eq!(moved.map(|moved| moved.viewport.x), Some(100.0));
        panning.end();
        assert!(!panning.is_held());
        let moved = panning.go(&finger(300.0), &finger(300.0), AREA, 1.0, 4.0);
        assert_eq!(moved, None);
    }
}
