//! Dragging by mouse and by keyboard: what the app uses of `@dnd-kit`, with the same answers.
//!
//! Ported from `@dnd-kit`, under the MIT license in LICENSE-dnd-kit.
//!
//! ```ignore
//! DragArea { collision: closest_center, press_distance: DRAG_START_DISTANCE_PX, on_end: move |event| reorder(event),
//!     SortableList { items: ids(), direction: Direction::Vertical,
//!         for row in rows() { Row { key: "{row.id}", row } }
//!     }
//!     DragOverlay { content: move |id| rsx! { Card { id } } }
//! }
//!
//! // In `Row`:
//! let item = use_drag_item(DragItemOptions::sortable(row.id.clone()));
//! rsx! { li { opacity: if item.is_dragging() { "0.4" }, ..item.node(),
//!     button { ..item.handle(), Icon { icon: GRIP_VERTICAL } }
//! } }
//! ```
//!
//! While something is held, the drag writes `transform` and `transition` straight to the elements, so a
//! pointer move draws no component again. A sortable element therefore never sets those two styles
//! itself, and writes its other inline styles one by one (`opacity: ...`), never as one `style: "..."`.

mod area;
pub mod collision;
mod dom;
mod engine;
mod geometry;
mod item;
mod items;
pub mod keyboard;
pub mod scrolling;
pub mod sorting;
mod source;

use std::rc::Rc;

pub use area::{DragArea, DragOverlay, DropMotion, SortableList};
pub use collision::{Collision, CollisionInput, DragId, Target};
pub use geometry::{MoveStyle, Point, Rect, scaled_transform_text, transform_text};
pub use item::{DragItem, DragItemOptions, use_drag_item};
pub use scrolling::AutoScroll;
pub use sorting::Direction;

/// The item that is held.
#[derive(Debug, Clone, PartialEq)]
pub struct Held {
    pub id: DragId,
    pub kind: Option<&'static str>,
    /// Where it was picked up.
    pub picked_up: Rect,
    /// Where it is drawn now.
    pub now: Rect,
}

/// A place in a sortable list. The first is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub index: usize,
    pub total: usize,
}

/// The target the item is over.
#[derive(Debug, Clone, PartialEq)]
pub struct Over {
    pub id: DragId,
    pub kind: Option<&'static str>,
    pub rect: Rect,
    /// `None` for a target that is in no list.
    pub place: Option<Place>,
}

/// What a screen hears about a drag.
#[derive(Debug, Clone, PartialEq)]
pub struct DragEvent {
    pub active: Held,
    pub over: Option<Over>,
    pub collisions: Vec<Collision>,
    /// How far the item went, with what its lists scrolled.
    pub by: Point,
}

/// What a screen may hold the item back by, such as an axis or an edge.
#[derive(Debug, Clone, PartialEq)]
pub struct ModifierInput {
    pub by: Point,
    pub active: DragId,
    /// Where the item was picked up.
    pub dragged: Rect,
    /// The item's parent element.
    pub container: Option<Rect>,
    /// The lists the item scrolls with, innermost first.
    pub scrollers: Vec<Rect>,
    pub window: Rect,
}

/// What a screen reader is told.
#[derive(Debug, Clone, PartialEq)]
pub enum DragNews {
    PickedUp,
    /// `None` when it is over nothing any more.
    Over(Option<Over>),
    Dropped(Option<Over>),
    Cancelled,
}

/// The app's own part of every drag: its texts, and whether a key may pick an item up. The app gives it
/// once, with [`provide_drag_help`].
pub trait DragHelp {
    /// How to drag by keyboard. A screen reader says it for each item.
    fn instructions(&self) -> String;
    /// What a screen reader calls an item: `sortable_role_description` of `ui-helpers-board`.
    fn role_description(&self) -> String;
    fn announce(&self, news: &DragNews) -> String;
    /// Whether the person moved to this element by keyboard. A click also gives it the keyboard, and
    /// the space bar after a click must not pick it up.
    fn reached_by_keyboard(&self, element: &web_sys::Element) -> bool;
}

/// Sets the help for every [`DragArea`] below this component.
pub fn provide_drag_help(help: Rc<dyn DragHelp>) {
    dioxus::prelude::use_context_provider(|| help);
}
