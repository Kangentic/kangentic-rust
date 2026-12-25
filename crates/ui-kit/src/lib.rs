//! What every screen of the app is built from: the look, the icons, dragging, and the way to the core.
//!
//! How a screen crate uses it is in `.claude/rules/rust-screens.md`.

pub mod drag;
pub mod icon;
pub mod link;
mod live;
pub mod page_timers;
pub mod pages;
mod redraw;
mod styles;

pub use icon::{Icon, IconData};
pub use link::{Core, use_core};
pub use live::make_room_for_patches;
pub use redraw::redraw_everything;
pub use styles::Styles;
