//! The Antigravity and Qwen Code adapters, and the windows that open on their own.
//!
//! - [`antigravity::AntigravityAdapter`] is Google's Antigravity CLI, `agy`.
//! - [`spawn`] is what the app hands both adapters. [`handoff::HandoffText`] is what they take from a later crate.
//!
//! An adapter's functions that are not `async` read and write files, so they block: call them in
//! `spawn_blocking`.

pub mod antigravity;
pub mod handoff;
mod js;
pub mod spawn;
