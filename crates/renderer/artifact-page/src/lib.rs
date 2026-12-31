//! The page that shows an artifact.
//!
//! - [`view_math`], [`mark_math`] and [`board_reuse`] are the viewer's arithmetic.
//! - [`viewer`] is the page itself. The binary of this crate runs it, built for WebAssembly.

mod js;

pub mod board_reuse;
pub mod loose;
pub mod mark_math;
pub mod view_math;
pub mod viewer;
