//! Scrolling a list while an item is held near its edge, and following a keyboard step with a scroll.
//! `@dnd-kit/core`'s numbers.

use super::geometry::{Point, Rect};
use super::keyboard::Arrow;

/// Every 5 ms a held item scrolls its list by up to this many pixels.
const DEFAULT_ACCELERATION: f64 = 10.0;

/// Whether and how a drag area scrolls its lists. The default is the original's.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoScroll {
    pub enabled: bool,
    /// The part of a list's width and height, at each edge, that scrolls it.
    pub edge: Point,
    pub acceleration: f64,
}

impl Default for AutoScroll {
    fn default() -> Self {
        Self {
            enabled: true,
            edge: Point::new(0.2, 0.2),
            acceleration: DEFAULT_ACCELERATION,
        }
    }
}

impl AutoScroll {
    #[must_use]
    pub fn off() -> Self {
        Self {
            enabled: false,
            ..Self::default()
        }
    }
}

/// A scrolling element: where it is, how far it is scrolled, and how far it can go.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroller {
    pub rect: Rect,
    /// Its width and height without its borders and scroll bars.
    pub inner: Point,
    pub offset: Point,
    pub limit: Point,
}

/// The ways the pointer has moved since the drag began. A list scrolls only a way the pointer has gone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Intent {
    left: bool,
    right: bool,
    up: bool,
    down: bool,
}

impl Intent {
    pub fn note(&mut self, before: Point, now: Point) {
        self.left |= now.x < before.x;
        self.right |= now.x > before.x;
        self.up |= now.y < before.y;
        self.down |= now.y > before.y;
    }
}

/// The scroll one step makes, zero when the pointer is not near an edge that can scroll.
#[must_use]
pub fn edge_scroll(
    pointer: Point,
    scroller: &Scroller,
    settings: AutoScroll,
    intent: Intent,
) -> Point {
    let Scroller {
        rect,
        offset,
        limit,
        ..
    } = scroller;
    let edge = Point::new(rect.width * settings.edge.x, rect.height * settings.edge.y);
    let speed = |depth: f64, edge: f64| settings.acceleration * (depth / edge).abs();
    let y = if offset.y > 0.0 && pointer.y <= rect.top + edge.y {
        (-speed(rect.top + edge.y - pointer.y, edge.y), intent.up)
    } else if offset.y < limit.y && pointer.y >= rect.bottom() - edge.y {
        (
            speed(rect.bottom() - edge.y - pointer.y, edge.y),
            intent.down,
        )
    } else {
        (0.0, false)
    };
    let x = if offset.x < limit.x && pointer.x >= rect.right() - edge.x {
        (
            speed(rect.right() - edge.x - pointer.x, edge.x),
            intent.right,
        )
    } else if offset.x > 0.0 && pointer.x <= rect.left + edge.x {
        (-speed(rect.left + edge.x - pointer.x, edge.x), intent.left)
    } else {
        (0.0, false)
    };
    let wanted = |(by, meant): (f64, bool)| if meant { by } else { 0.0 };
    Point::new(wanted(x), wanted(y))
}

/// What a keyboard step does: scroll a list, move the item, or both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum KeyStep {
    /// The scroll alone brings the item over its new place.
    ScrollTo { scroller: usize, offset: Point },
    /// `correction` is what the scroll takes off the item's move.
    Move {
        scroll: Option<(usize, Point)>,
        correction: Point,
    },
}

/// How an item that steps from `from` to `to` moves its lists, innermost first.
#[must_use]
pub fn follow_with_scroll(arrow: Arrow, from: Point, to: Point, scrollers: &[Scroller]) -> KeyStep {
    let step = to - from;
    for (index, scroller) in scrollers.iter().enumerate() {
        let Scroller {
            rect,
            inner,
            offset,
            limit,
        } = scroller;
        let forward = matches!(arrow, Arrow::Right | Arrow::Down);
        let horizontal = matches!(arrow, Arrow::Left | Arrow::Right);
        // Only the far half of the list, on the way the item is going, is left alone.
        let low = Point::new(
            if arrow == Arrow::Right {
                rect.left
            } else {
                rect.left + inner.x / 2.0
            },
            if arrow == Arrow::Down {
                rect.top
            } else {
                rect.top + inner.y / 2.0
            },
        );
        let high = Point::new(
            if arrow == Arrow::Right {
                rect.right() - inner.x / 2.0
            } else {
                rect.right()
            },
            if arrow == Arrow::Down {
                rect.bottom() - inner.y / 2.0
            } else {
                rect.bottom()
            },
        );
        let (target, low, high, offset_now, end, step_along, step_across) = if horizontal {
            (to.x, low.x, high.x, offset.x, limit.x, step.x, step.y)
        } else {
            (to.y, low.y, high.y, offset.y, limit.y, step.y, step.x)
        };
        let can_scroll = if forward {
            offset_now < end
        } else {
            offset_now > 0.0
        };
        // The original's order of min and max, which matters when `low` is above `high`.
        if !can_scroll || high.min(low.max(target)) == target {
            continue;
        }
        let wanted = offset_now + step_along;
        let reachable = if forward {
            wanted <= end
        } else {
            wanted >= 0.0
        };
        let along = |value: f64, rest: f64| {
            if horizontal {
                Point::new(value, rest)
            } else {
                Point::new(rest, value)
            }
        };
        if reachable && step_across == 0.0 {
            let rest = if horizontal { offset.y } else { offset.x };
            return KeyStep::ScrollTo {
                scroller: index,
                offset: along(wanted, rest),
            };
        }
        let correction = if reachable {
            offset_now - wanted
        } else if forward {
            offset_now - end
        } else {
            offset_now
        };
        return KeyStep::Move {
            scroll: (correction != 0.0).then(|| (index, along(-correction, 0.0))),
            correction: along(correction, 0.0),
        };
    }
    KeyStep::Move {
        scroll: None,
        correction: Point::default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: Scroller = Scroller {
        rect: Rect {
            left: 0.0,
            top: 0.0,
            width: 100.0,
            height: 500.0,
        },
        inner: Point { x: 100.0, y: 500.0 },
        offset: Point { x: 0.0, y: 200.0 },
        limit: Point { x: 0.0, y: 1000.0 },
    };

    fn moved(from: (f64, f64), to: (f64, f64)) -> Intent {
        let mut intent = Intent::default();
        intent.note(Point::new(from.0, from.1), Point::new(to.0, to.1));
        intent
    }

    #[test]
    // How fast, and when, is in the recording `edge-scroll`. The original keeps the ways in a React hook.
    fn scrolls_only_the_way_the_pointer_went() {
        let (down, up) = (
            moved((0.0, 0.0), (0.0, 1.0)),
            moved((0.0, 0.0), (0.0, -1.0)),
        );
        let near =
            |y: f64, intent| edge_scroll(Point::new(50.0, y), &LIST, AutoScroll::default(), intent);
        assert!(near(500.0, down).y > 0.0);
        assert_eq!(near(500.0, up), Point::default());
        assert!(near(0.0, up).y < 0.0);
        assert_eq!(near(0.0, down), Point::default());
    }

    /// `useScrollIntent` of `@dnd-kit/core` takes the sign of each step and keeps every way that was gone.
    #[test]
    fn remembers_each_way_the_pointer_went_and_no_other() {
        let start = Point::new(5.0, 5.0);
        let noted = |steps: &[(f64, f64)]| {
            let (mut intent, mut before) = (Intent::default(), start);
            for (x, y) in steps {
                let now = Point::new(*x, *y);
                intent.note(before, now);
                before = now;
            }
            (intent.left, intent.right, intent.up, intent.down)
        };
        assert_eq!(noted(&[(5.0, 5.0)]), (false, false, false, false));
        assert_eq!(noted(&[(4.0, 5.0)]), (true, false, false, false));
        assert_eq!(noted(&[(6.0, 5.0)]), (false, true, false, false));
        assert_eq!(noted(&[(5.0, 4.0)]), (false, false, true, false));
        assert_eq!(noted(&[(5.0, 6.0)]), (false, false, false, true));
        assert_eq!(noted(&[(4.0, 5.0), (4.0, 9.0)]), (true, false, false, true));
    }
}
