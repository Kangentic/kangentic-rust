//! A canvas with cards and the lines between them: it pans, zooms, moves cards and draws a new link.
//!
//! It stands in for `@xyflow/react` 13.1.0 (MIT, xyflow). This is the part of that library the Workflows page uses,
//! with the options it gives, in the library's own markup and class names, which the app's styles are written for.
//! What a card and a line show comes from outside, as [`FlowParts`]. Left out is what the page switches off: a box
//! to select with, more than one selected card, deleting, snapping, and links made by two clicks.
//!
//! - [`geometry`] is the arithmetic, with no page.
//! - [`state`] has the cards, the place of the canvas and the link that is being drawn.
//! - `panning`, `dragging`, `linking` and `keys` work out what a pointer or a key does to them, with no page either.
//! - `gestures` hears the mouse, the wheel, the fingers, the keys and the frames in the page.
//! - [`view`] draws them.

#[cfg(test)]
mod broken;
mod dragging;
pub mod geometry;
mod gestures;
mod keys;
mod linking;
mod panning;
#[cfg(test)]
mod played;
mod pointers;
pub mod state;
mod styles;
mod touches;
pub mod view;

pub use state::{Connection, Flow, FlowEdge, FlowEvents, FlowNode, Measured, MeasuredCard};
pub use view::{ConnectionLineView, EdgeView, FlowCanvas, FlowParts, Handle, NodeView};
