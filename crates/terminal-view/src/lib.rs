//! A terminal's content, and its drawing in the app's page, without xterm.js.
//!
//! The content follows xterm.js 6.1, the version 0.74.0 of the app runs, cell for cell. The parser follows xterm's
//! own. It splits the output into text and escape codes, and the grid does what xterm does with each.
//!
//! `alacritty_terminal` is not used because its published 0.26.0 does not build for a web page.

pub mod draw;
pub mod find;
pub mod input;
pub mod links;
pub mod model;
pub mod scroll;
pub mod select;
pub mod view;
#[cfg(feature = "page")]
pub mod web;
