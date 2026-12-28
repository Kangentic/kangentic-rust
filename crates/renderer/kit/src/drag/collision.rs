//! Which drop target a dragged item is over. The four rules the app uses, with `@dnd-kit/core`'s answers.

use std::rc::Rc;

use kangentic_shared_domain::js;

use super::geometry::{Point, Rect};

/// The id of a drag source or a drop target: a task id, `column:<id>`, a project id.
pub type DragId = Rc<str>;

/// A drop target and where it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct Target {
    pub id: DragId,
    pub rect: Rect,
}

/// What a collision rule decides on.
#[derive(Debug, Clone, PartialEq)]
pub struct CollisionInput {
    pub active: DragId,
    /// The dragged item where it is drawn now.
    pub dragged: Rect,
    pub targets: Vec<Target>,
    /// `None` during a keyboard drag.
    pub pointer: Option<Point>,
}

impl CollisionInput {
    /// The same question with fewer targets.
    #[must_use]
    pub fn only(&self, keep: impl Fn(&str) -> bool) -> CollisionInput {
        CollisionInput {
            active: self.active.clone(),
            dragged: self.dragged,
            pointer: self.pointer,
            targets: self
                .targets
                .iter()
                .filter(|target| keep(&target.id))
                .cloned()
                .collect(),
        }
    }
}

/// One answer. The first in the list is the target the item is over.
#[derive(Debug, Clone, PartialEq)]
pub struct Collision {
    pub id: DragId,
    pub value: f64,
    pub rect: Rect,
}

/// `Number(value.toFixed(4))`.
fn four_decimals(value: f64) -> f64 {
    js::to_fixed(value, 4).parse().unwrap_or(value)
}

fn collisions(input: &CollisionInput, value: impl Fn(&Rect) -> Option<f64>) -> Vec<Collision> {
    input
        .targets
        .iter()
        .filter_map(|target| {
            Some(Collision {
                id: target.id.clone(),
                value: value(&target.rect)?,
                rect: target.rect,
            })
        })
        .collect()
}

/// Smallest first. The sort is stable, as `Array.sort` is, so equal targets stay in the order they came in.
fn nearest_first(mut found: Vec<Collision>) -> Vec<Collision> {
    found.sort_by(|left, right| left.value.total_cmp(&right.value));
    found
}

#[must_use]
pub fn closest_center(input: &CollisionInput) -> Vec<Collision> {
    let center = input.dragged.center();
    nearest_first(collisions(input, |rect| {
        Some(rect.center().distance(center))
    }))
}

#[must_use]
pub fn closest_corners(input: &CollisionInput) -> Vec<Collision> {
    let corners = input.dragged.corners();
    nearest_first(collisions(input, |rect| {
        let total: f64 = corners
            .iter()
            .zip(rect.corners())
            .fold(0.0, |sum, (corner, other)| sum + other.distance(*corner));
        Some(four_decimals(total / 4.0))
    }))
}

/// Targets under the pointer. None during a keyboard drag.
#[must_use]
pub fn pointer_within(input: &CollisionInput) -> Vec<Collision> {
    let Some(pointer) = input.pointer else {
        return Vec::new();
    };
    nearest_first(collisions(input, |rect| {
        let total: f64 = rect
            .corners()
            .iter()
            .fold(0.0, |sum, corner| sum + pointer.distance(*corner));
        rect.contains(pointer).then(|| four_decimals(total / 4.0))
    }))
}

/// Targets the item covers, the largest share first.
#[must_use]
pub fn rect_intersection(input: &CollisionInput) -> Vec<Collision> {
    let dragged = &input.dragged;
    let mut found = collisions(input, |rect| {
        let width = dragged.right().min(rect.right()) - dragged.left.max(rect.left);
        let height = dragged.bottom().min(rect.bottom()) - dragged.top.max(rect.top);
        if width <= 0.0 || height <= 0.0 {
            return None;
        }
        let shared = width * height;
        let share = four_decimals(
            shared / (dragged.width * dragged.height + rect.width * rect.height - shared),
        );
        (share > 0.0).then_some(share)
    });
    found.sort_by(|left, right| right.value.total_cmp(&left.value));
    found
}
