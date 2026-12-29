//! Which bucket or sector of a chart the pointer or the keyboard is on, and where its tooltip stands.
//!
//! After Recharts 3.11 (MIT, Copyright (c) 2015-present recharts): `tooltipSlice.js`,
//! `keyboardEventsMiddleware.js`, `mouseEventsMiddleware.js`, `getRelativeCoordinate.js`,
//! `translate.js`.

use kangentic_shared_domain::js;

use super::shapes::{Area, Point};

/// A point of the page, from the top left of a chart in whole pixels. `shown` is where the page
/// shows the chart, and `laid_out` how large it is without the scale of a page that is drawn
/// larger or smaller.
#[must_use]
pub fn point_in(at: Point, shown: Area, laid_out: (f64, f64)) -> Point {
    let scale = |shown: f64, size: f64| if size > 0.0 { shown / size } else { 1.0 };
    Point {
        x: js::round((at.x - shown.x) / scale(shown.width, laid_out.0)),
        y: js::round((at.y - shown.y) / scale(shown.height, laid_out.1)),
    }
}

/// One bucket or sector, and the point its tooltip belongs to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub index: usize,
    pub at: Point,
}

/// Where a chart with axes can be pointed at.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Field {
    /// The part between the axes.
    pub plot: Area,
    /// The middle of each bucket, from left to right.
    pub buckets: Vec<f64>,
    pub chart_height: f64,
}

impl Field {
    /// The bucket under a point. `None` beside the plot, and in a chart with no bucket.
    #[must_use]
    pub fn at(&self, point: Point) -> Option<Spot> {
        if !self.plot.at_least_nothing().contains(point) {
            return None;
        }
        let index = self
            .buckets
            .windows(2)
            .position(|two| point.x <= f64::midpoint(two[0], two[1]))
            .unwrap_or(self.buckets.len().checked_sub(1)?);
        let at = Point {
            x: self.buckets[index],
            y: point.y,
        };
        Some(Spot { index, at })
    }

    /// Where the keyboard's tooltip of each bucket belongs.
    #[must_use]
    pub fn by_keyboard(&self) -> Vec<Point> {
        // Not the middle of the plot. It is the original's.
        let y = (self.plot.y + self.chart_height) / 2.0;
        self.buckets.iter().map(|x| Point { x: *x, y }).collect()
    }
}

/// A key a chart listens to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartKey {
    Left,
    Right,
    Enter,
}

impl ChartKey {
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ArrowLeft" => Some(Self::Left),
            "ArrowRight" => Some(Self::Right),
            "Enter" => Some(Self::Enter),
            _ => None,
        }
    }
}

/// What the keyboard is on.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Keyed {
    index: usize,
    /// None when the chart had no such bucket at that time.
    at: Option<Point>,
}

/// The spot of the pointer and the one of the keyboard. The pointer's wins.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pointing {
    hovered: Option<Spot>,
    is_hovering: bool,
    keyed: Option<Keyed>,
    is_keying: bool,
    /// Escape hid the tooltip. It stays hidden until its point is another.
    is_dismissed: bool,
}

/// What a chart shows for it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Seen {
    pub index: Option<usize>,
    /// Stays when nothing is pointed at any more, so that the hidden tooltip stays where it was.
    pub at: Option<Point>,
    pub is_dismissed: bool,
}

impl Pointing {
    /// Every change goes through here.
    #[must_use]
    pub fn then(self, change: impl FnOnce(Self) -> Self) -> Self {
        let next = change(self);
        Self {
            is_dismissed: next.is_dismissed && next.place() == self.place(),
            ..next
        }
    }

    #[must_use]
    pub fn escaped(self) -> Self {
        Self {
            is_dismissed: true,
            ..self
        }
    }

    /// The pointer moved. `None` is beside the plot.
    #[must_use]
    pub fn moved_to(self, spot: Option<Spot>) -> Self {
        match spot {
            Some(spot) => Self {
                hovered: Some(spot),
                is_hovering: true,
                is_keying: false,
                ..self
            },
            None => self.left(),
        }
    }

    #[must_use]
    pub fn left(self) -> Self {
        Self {
            is_hovering: false,
            ..self
        }
    }

    /// A click in the plot takes the tooltip away from the keyboard.
    #[must_use]
    pub fn clicked(self, spot: Option<Spot>) -> Self {
        Self {
            is_keying: self.is_keying && spot.is_none(),
            ..self
        }
    }

    /// The chart got the keyboard. Its first bucket shows, but only the first time. A chart with
    /// no bucket shows its first one when it gets some, and its tooltip has no place then.
    #[must_use]
    pub fn focused(self, spots: &[Point]) -> Self {
        if self.keyed.is_none() {
            self.keyed_to(0, spots)
        } else {
            self
        }
    }

    #[must_use]
    pub fn blurred(self) -> Self {
        Self {
            is_keying: false,
            ..self
        }
    }

    fn keyed_to(self, index: usize, spots: &[Point]) -> Self {
        let at = spots.get(index).copied();
        Self {
            keyed: Some(Keyed { index, at }),
            is_keying: true,
            ..self
        }
    }

    /// The arrows go one bucket on and stop at the ends. Enter hides the tooltip and shows it again.
    #[must_use]
    pub fn pressed(self, key: ChartKey, spots: &[Point]) -> Self {
        if key == ChartKey::Enter {
            let Some(keyed) = self.keyed else {
                return self;
            };
            // The original asks for the bucket by its old number, also when there are fewer now.
            // Then the tooltip shows the last bucket and has no place.
            return Self {
                is_keying: !self.is_keying,
                ..self.keyed_to(keyed.index, spots)
            };
        }
        let Some(last) = spots.len().checked_sub(1) else {
            return self;
        };
        let current = self.keyed.map(|keyed| keyed.index.min(last));
        let next = match (key, current) {
            (ChartKey::Left, None) => Some(last),
            (ChartKey::Left, Some(index)) => index.checked_sub(1),
            (_, None) => Some(0),
            (_, Some(index)) => Some(index + 1).filter(|index| *index <= last),
        };
        next.map_or(self, |index| self.keyed_to(index, spots))
    }

    fn active(self) -> Option<Keyed> {
        if self.is_hovering {
            self.hovered.map(|Spot { index, at }| Keyed {
                index,
                at: Some(at),
            })
        } else {
            self.keyed.filter(|_| self.is_keying)
        }
    }

    fn place(self) -> Option<Point> {
        match self.active() {
            Some(active) => active.at,
            None => self.hovered.map(|spot| spot.at),
        }
    }

    /// What shows in a chart of `count` buckets.
    #[must_use]
    pub fn seen(self, count: usize) -> Seen {
        Seen {
            // There may be fewer than when it was pointed at.
            index: self
                .active()
                .and_then(|active| Some(active.index.min(count.checked_sub(1)?))),
            at: self.place(),
            is_dismissed: self.is_dismissed,
        }
    }
}

/// How far the tooltip stands from its point.
const OFFSET: f64 = 10.0;

/// The place of a tooltip's top left, or of its left edge alone: after its point, before it when it would
/// stick out, and never outside.
#[must_use]
pub fn tip_place(at: f64, size: f64, start: f64, length: f64) -> f64 {
    let after = at + OFFSET;
    let place = if after + size > start + length {
        at - size - OFFSET
    } else {
        after
    };
    if size <= length {
        place.min(start + length - size).max(start)
    } else {
        place.max(start)
    }
}
