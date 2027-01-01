//! What a preview of the app knows and serves, without the program that holds it together. That one is
//! `crates/app/src/tooling/preview.rs`, which starts the builder, the window and the core, and ends them.
//!
//! - [`front`] serves the page and tells it of an edit, and [`markup`] says which edits need no compiler.
//! - [`state`] knows whether the last save is on the screen, and [`parts`] which program of a preview runs a file.
//! - [`files`] are the files by which the programs of a preview find each other, and [`follow`] waits for its end.
//! - [`code`] takes the tests and comments out of a source, so that a change of them builds nothing.

pub mod code;
pub mod files;
pub mod follow;
pub mod front;
pub mod markup;
pub mod parts;
pub mod state;
