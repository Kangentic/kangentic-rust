//! What each program of the app knows of itself, whichever it is: the window's, the core, the terminals or a worker.
//!
//! - [`place`]: where the app keeps its things, and which checkout a program was built in.
//! - [`identity`]: its names and its ID.
//! - [`shipped`]: the files an installed app has beside its program.
//! - [`failures`]: what a program writes down when it fails.
//! - `relauncher`: the start by the Electron app that this one has just replaced, on Linux.
//! - [`marks`]: when each step of a start was done.
//! - [`words`]: the words by which one program starts another.
//! - [`displays`]: a place on a display, as the window says it and as the original's logic takes it.
//! - [`ProgramError`]: why a program stops.

pub mod displays;
mod error;
pub mod failures;
pub mod identity;
pub mod marks;
pub mod place;
#[cfg(target_os = "linux")]
pub mod relauncher;
pub mod shipped;
pub mod words;

pub use error::ProgramError;
