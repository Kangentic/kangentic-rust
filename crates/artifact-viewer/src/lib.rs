//! The page that shows an artifact, and what a window can ask the app for.
//!
//! - [`view_math`], [`mark_math`] and [`board_reuse`] are the viewer's arithmetic.
//! - [`board_script`] is the script the artifact server puts into every board.

mod js;

pub mod board_reuse;
pub mod board_script;
pub mod mark_math;
pub mod view_math;
