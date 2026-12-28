//! The canvas under the cards of a workflow: it pans, zooms, moves cards and draws a new link.
//!
//! The original has `@xyflow/react` 13.1.0 (MIT, xyflow) for it. This is the part of that library the Workflows page
//! uses, with the options it gives, in the library's own markup and class names, which the app's styles are written
//! for. Left out is what the page switches off: a box to select with, more than one selected card, deleting,
//! snapping, and links made by two clicks.
//!
//! - [`geometry`] is the arithmetic, with no page.
//! - [`state`] has the cards, the place of the canvas and the link that is being drawn.
//! - `gestures` is what the mouse, the wheel, a finger and a frame do to them.
//! - [`view`] draws them.

pub mod geometry;
mod gestures;
pub mod state;
mod styles;
mod touches;
pub mod view;

pub use state::{Connection, Flow, FlowEdge, FlowEvents, FlowNode, Measured, NodeData};
pub use view::FlowCanvas;
