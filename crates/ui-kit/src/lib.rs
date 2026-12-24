//! What every screen of the app is built from: the look, the icons, dragging, and the way to the core.
//!
//! How a screen crate uses it is in `.claude/rules/rust-screens.md`.

pub mod drag;
pub mod icon;
pub mod link;
pub mod pages;
mod styles;

pub use icon::{Icon, IconData};
pub use link::{Core, use_core};
pub use styles::Styles;
