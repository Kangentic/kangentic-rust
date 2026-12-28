//! What every screen of the app is built from: the look, the icons, dragging, and the way to the core.
//!
//! How a screen crate uses it is in `.claude/rules/rust-screens.md`.

pub use kangentic_drag as drag;
pub mod icon;
pub mod link;
mod live;
pub use kangentic_page::page_timers;
pub mod pages;
mod redraw;
mod styles;

pub use icon::{Icon, IconData};
pub use link::{Core, use_core};
pub use live::make_room_for_patches;
pub use redraw::redraw_everything;
pub use styles::Styles;

/// What an `inert` that is on holds. The original leaves it empty, and its tests ask for just that.
///
/// Dioxus writes an empty one into the page, but its writer of plain HTML, which only our tests use, takes every
/// value but `true` for off and leaves the attribute out.
pub const INERT: &str = if cfg!(target_arch = "wasm32") {
    ""
} else {
    "true"
};
