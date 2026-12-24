//! The page that shows an artifact, and what a window can ask the app for.
//!
//! - [`view_math`], [`mark_math`] and [`board_reuse`] are the viewer's arithmetic.
//! - [`board_script`] is the script the artifact server puts into every board.
//! - [`viewer`] is the page itself. The binary of this crate runs it, built for WebAssembly.
//! - [`bridge`] is what stands between a window and the app.

mod js;

pub mod board_reuse;
pub mod board_script;
pub mod bridge;
pub mod loose;
pub mod mark_math;
pub mod view_math;
pub mod viewer;
