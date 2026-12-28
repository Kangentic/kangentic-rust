//! Where an arrow key takes an item, with the answers of `sortableKeyboardCoordinates`.

use super::collision::{CollisionInput, DragId, Target, closest_corners};
use super::geometry::{Point, Rect};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// What a key does while an item is held. Codes, not characters, so the layout does not matter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragKey {
    Drop,
    Cancel,
    Step(Arrow),
}

impl DragKey {
    #[must_use]
    pub fn from_code(code: &str) -> Option<DragKey> {
        Some(match code {
            "Space" | "Enter" | "Tab" => DragKey::Drop,
            "Escape" => DragKey::Cancel,
            "ArrowUp" => DragKey::Step(Arrow::Up),
            "ArrowDown" => DragKey::Step(Arrow::Down),
            "ArrowLeft" => DragKey::Step(Arrow::Left),
            "ArrowRight" => DragKey::Step(Arrow::Right),
            _ => return None,
        })
    }

    /// Whether this key picks an item up.
    #[must_use]
    pub fn picks_up(code: &str) -> bool {
        matches!(code, "Space" | "Enter")
    }
}

/// A target's list and its place in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListPlace {
    pub list: usize,
    pub index: usize,
}

/// What the key's answer depends on, beside the targets.
pub struct KeyboardInput<'a> {
    pub active: &'a DragId,
    pub over: Option<&'a DragId>,
    pub dragged: Rect,
    pub targets: &'a [Target],
    pub place_of: &'a dyn Fn(&str) -> Option<ListPlace>,
    /// Whether a target scrolls with other lists than the item does now.
    pub scrolls_apart: &'a dyn Fn(&str) -> bool,
}

/// The top left corner the item goes to, or `None` when nothing is that way.
#[must_use]
pub fn step_to(arrow: Arrow, input: &KeyboardInput) -> Option<Point> {
    let dragged = input.dragged;
    let that_way = |rect: &Rect| match arrow {
        Arrow::Down => dragged.top < rect.top,
        Arrow::Up => dragged.top > rect.top,
        Arrow::Left => dragged.left > rect.left,
        Arrow::Right => dragged.left < rect.left,
    };
    let found = closest_corners(&CollisionInput {
        active: input.active.clone(),
        dragged,
        targets: input
            .targets
            .iter()
            .filter(|target| that_way(&target.rect))
            .cloned()
            .collect(),
        pointer: None,
    });
    let nearest = found.first()?;
    let chosen = match found.get(1) {
        Some(second) if input.over == Some(&nearest.id) => second,
        _ => nearest,
    };
    // The original gives no answer when the dragged item is not a drop target itself.
    input
        .targets
        .iter()
        .find(|target| target.id == *input.active)?;
    let corner = Point::new(chosen.rect.left, chosen.rect.top);
    let (from, to) = ((input.place_of)(input.active), (input.place_of)(&chosen.id));
    let further_in_same_list = matches!((from, to), (Some(from), Some(to)) if from.list == to.list && from.index < to.index);
    if !further_in_same_list || (input.scrolls_apart)(&chosen.id) {
        return Some(corner);
    }
    let offset = Point::new(
        dragged.width - chosen.rect.width,
        dragged.height - chosen.rect.height,
    );
    Some(if offset.x != 0.0 && offset.y != 0.0 {
        corner
    } else {
        corner - offset
    })
}
