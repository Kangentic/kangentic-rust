//! The sessions that run, as each part of the app asks for them, and what types into them.
//!
//! The sessions themselves are in `kangentic-pty-sessions`. Here the one list and the one scheduler answer the traits that
//! the other parts have for them, and nothing is decided.

pub mod monitor;
pub mod sessions;
pub mod typing;
