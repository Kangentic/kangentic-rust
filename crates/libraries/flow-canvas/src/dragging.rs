//! A card under the mouse or under fingers.

use super::geometry::{Point, Viewport, auto_pan};
use super::pointers::{Area, Finger, Pointer, has};

/// What of the card counts while it is held.
#[derive(Debug, Clone, Copy)]
pub struct HeldCard {
    pub position: Point,
    pub draggable: bool,
}

/// What a move of the pointer begins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Went {
    /// The card begins to move.
    pub starts: bool,
    /// From now on the canvas moves along while the card is near its edge. This is its first step, for the place the
    /// pointer had before this move. The card itself goes where the pointer is.
    pub along: Option<Point>,
    /// The pointer in the canvas, on the screen.
    pointer: Point,
    on_canvas: Point,
}

/// How far the canvas moves along with a card at its edge, and where that puts the card.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Along {
    pub movement: Point,
    pub position: Option<Point>,
}

/// How a press ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lifted {
    /// Nobody holds the card any longer.
    pub is_over: bool,
    pub has_moved: bool,
    /// The place the page is told, when the card was dragged and the drag was not given up.
    pub dropped_at: Option<Point>,
    /// The card was fixed or hidden while it was held.
    pub is_loose: bool,
    /// Where the card goes now. Its place may have been read again while it was held.
    pub place: Option<Point>,
}

impl Lifted {
    /// Whether the click that follows belongs to the drag. The library takes a card that was fixed meanwhile for one
    /// the pointer is not on.
    pub const fn takes_click(&self, is_outside: bool) -> bool {
        self.has_moved || self.is_loose || is_outside
    }
}

#[derive(Debug)]
pub struct Dragging {
    /// Who holds the card.
    by: Vec<Finger>,
    area: Area,
    is_moving: bool,
    is_given_up: bool,
    has_moved: bool,
    is_loose: bool,
    is_auto_panning: bool,
    /// The pointer in the canvas, on the screen. It says how fast the canvas moves along.
    pointer: Point,
    start: Point,
    /// The pointer on the canvas.
    last: Point,
    /// From the corner of the card to the pointer.
    grip: Point,
    /// Where a drag put the card, this one or the one before.
    place: Option<Point>,
}

impl Dragging {
    /// A finger that comes to a card that is held already begins anew, so `by` can be more than who came now.
    /// `place` is where the last drag left the card.
    pub fn new(
        by: Vec<Finger>,
        area: Area,
        client: Point,
        viewport: Viewport,
        place: Option<Point>,
    ) -> Self {
        let pointer = area.inside(client);
        Self {
            by,
            area,
            is_moving: false,
            is_given_up: false,
            has_moved: false,
            is_loose: false,
            is_auto_panning: false,
            pointer,
            start: pointer,
            last: viewport.to_canvas(pointer),
            grip: Point::default(),
            place,
        }
    }

    /// Who held the card, and where it was put.
    pub fn into_parts(self) -> (Vec<Finger>, Option<Point>) {
        (self.by, self.place)
    }

    /// Where it left the card, for the next drag. The library forgets it for a card that was fixed meanwhile.
    pub fn rests_at(self) -> Option<Point> {
        self.place.filter(|_| !self.is_loose)
    }

    pub fn is_held_by(&self, pointers: &[Pointer]) -> bool {
        self.by.iter().any(|by| has(pointers, *by))
    }

    /// The first pointer is at `client` now. `None` when the drag was given up, because a second finger came, or the
    /// card is gone or was fixed before it moved.
    pub fn go(
        &mut self,
        client: Point,
        fingers: usize,
        card: Option<HeldCard>,
        viewport: Viewport,
        threshold_px: f64,
    ) -> Option<Went> {
        let card = card.filter(|_| fingers < 2 && !self.is_given_up);
        let Some(card) = card else {
            self.is_given_up = true;
            self.is_auto_panning = false;
            return None;
        };
        let pointer = self.area.inside(client);
        let on_canvas = viewport.to_canvas(pointer);
        let starts_auto_pan = self.is_moving && !self.is_auto_panning;
        let along = starts_auto_pan.then(|| self.pull(viewport.zoom));
        self.is_auto_panning = self.is_moving;
        // The library asks for the length here, and for its square elsewhere. They round differently.
        let way = (pointer.x - self.start.x).hypot(pointer.y - self.start.y);
        let starts = !self.is_moving && way > threshold_px;
        if starts {
            // The library looks for what it drags only now, and finds no card that has become fixed.
            if !card.draggable {
                self.is_given_up = true;
                self.place = None;
                return None;
            }
            self.is_moving = true;
            // The way to here does not count, so the card does not jump.
            self.last = on_canvas;
            self.place = Some(card.position);
            self.grip = Point {
                x: on_canvas.x - card.position.x,
                y: on_canvas.y - card.position.y,
            };
        }
        Some(Went {
            starts,
            along,
            pointer,
            on_canvas,
        })
    }

    /// Takes the card to where the pointer went. `None` when that is where it is.
    pub fn follow(&mut self, went: Went) -> Option<Point> {
        if !self.is_moving {
            return None;
        }
        if self.last != went.on_canvas {
            self.pointer = went.pointer;
            self.last = went.on_canvas;
        } else if went.along.is_none_or(|along| along == Point::default()) {
            return None;
        }
        self.put(self.last)
    }

    /// The next step of the canvas along with the card. `None` when it no longer does. It stands still for a card that
    /// was taken away.
    pub fn auto_pan(&mut self, zoom: f64, is_there: bool) -> Option<Along> {
        if !self.is_auto_panning {
            return None;
        }
        if !is_there {
            return Some(Along::default());
        }
        let movement = self.pull(zoom);
        Some(Along {
            movement,
            position: (movement != Point::default())
                .then(|| self.put(self.last))
                .flatten(),
        })
    }

    /// How far the canvas moves now, which moves the pointer on it.
    fn pull(&mut self, zoom: f64) -> Point {
        let movement = auto_pan(self.pointer, self.area.size);
        self.last.x -= movement.x / zoom;
        self.last.y -= movement.y / zoom;
        movement
    }

    fn put(&mut self, pointer: Point) -> Option<Point> {
        let position = Point {
            x: pointer.x - self.grip.x,
            y: pointer.y - self.grip.y,
        };
        if self.place == Some(position) {
            return None;
        }
        self.place = Some(position);
        self.has_moved = true;
        Some(position)
    }

    /// The card was fixed, hidden or taken away. The library no longer hears the fingers on it then, and the mouse
    /// goes on until it is let go. Says whether anybody still holds the card.
    pub fn loosen(&mut self) -> bool {
        // Only once: a mouse that goes on takes the canvas along again.
        if !self.is_loose {
            self.is_loose = true;
            self.is_auto_panning = false;
            self.by.retain(Option::is_none);
        }
        !self.by.is_empty()
    }

    /// `None` when none of these held the card. A finger that is still on it goes on with nothing begun.
    pub fn lift(&mut self, gone: &[Pointer]) -> Option<Lifted> {
        if !self.is_held_by(gone) {
            return None;
        }
        self.by.retain(|by| !has(gone, *by));
        self.is_auto_panning = false;
        let is_dropped = std::mem::take(&mut self.is_moving) && !self.is_given_up;
        let has_moved = self.has_moved;
        if is_dropped {
            self.has_moved = false;
        }
        // One that was given up goes where its last drag left it, even when it did not move this time. Kept.
        let has_place = self.is_given_up || (is_dropped && has_moved);
        Some(Lifted {
            is_over: self.by.is_empty(),
            has_moved,
            dropped_at: self.place.filter(|_| is_dropped),
            is_loose: self.is_loose,
            place: self.place.filter(|_| has_place),
        })
    }
}
