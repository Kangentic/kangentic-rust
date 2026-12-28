//! How the items of a list make room for the one being dragged, with `@dnd-kit/sortable`'s answers.

use super::geometry::{Point, Rect};

/// Which way a list runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Vertical,
    Horizontal,
}

/// The items with one moved to another place.
#[must_use]
pub fn array_move<T: Clone>(items: &[T], from: usize, to: usize) -> Vec<T> {
    let mut moved = items.to_vec();
    if from < moved.len() {
        let item = moved.remove(from);
        moved.insert(to.min(moved.len()), item);
    }
    moved
}

/// One side or one length of a box.
type Measure = fn(&Rect) -> f64;

/// How far item `index` steps aside while item `active` is over item `over`. `None` when a place it
/// needs is unknown.
#[must_use]
pub fn displacement(
    direction: Direction,
    rects: &[Option<Rect>],
    dragged: Option<Rect>,
    active: usize,
    over: usize,
    index: usize,
) -> Option<Point> {
    let (start, size): (Measure, Measure) = match direction {
        Direction::Vertical => (|rect| rect.top, |rect| rect.height),
        Direction::Horizontal => (|rect| rect.left, |rect| rect.width),
    };
    let along = |by: f64| match direction {
        Direction::Vertical => Point::new(0.0, by),
        Direction::Horizontal => Point::new(by, 0.0),
    };
    let rect_at = |place: usize| rects.get(place).copied().flatten();
    let active_rect = rect_at(active).or(dragged)?;
    if index == active {
        let target = rect_at(over)?;
        return Some(along(if active < over {
            start(&target) + size(&target) - (start(&active_rect) + size(&active_rect))
        } else {
            start(&target) - start(&active_rect)
        }));
    }
    let gap = item_gap(
        rect_at(index),
        index.checked_sub(1).and_then(rect_at),
        rect_at(index + 1),
        active < index,
        start,
        size,
    );
    Some(if index > active && index <= over {
        along(-size(&active_rect) - gap)
    } else if index < active && index >= over {
        along(size(&active_rect) + gap)
    } else {
        Point::default()
    })
}

fn item_gap(
    current: Option<Rect>,
    previous: Option<Rect>,
    next: Option<Rect>,
    after_active: bool,
    start: Measure,
    size: Measure,
) -> f64 {
    let Some(current) = current else {
        return 0.0;
    };
    let before = previous.map(|previous| start(&current) - (start(&previous) + size(&previous)));
    let after = next.map(|next| start(&next) - (start(&current) + size(&current)));
    let (first, second) = if after_active {
        (before, after)
    } else {
        (after, before)
    };
    first.or(second).unwrap_or(0.0)
}
