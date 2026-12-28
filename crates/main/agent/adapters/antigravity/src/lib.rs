//! The Antigravity and Qwen Code adapters, and the windows that open on their own.
//!
//! - [`antigravity::AntigravityAdapter`] is Google's Antigravity CLI, `agy`.
//! - [`qwen_code::QwenAdapter`] is Qwen Code, `qwen`.
//! - [`pop_out`] is the windows that open on their own. It lives on the thread that owns the windows.
//! - [`spawn`] is what the app hands both adapters. [`handoff::HandoffText`] is what they take from a later crate.
//!
//! An adapter's functions that are not `async` read and write files, so they block: call them in
//! `spawn_blocking`.

pub mod antigravity;
mod cli;
pub mod handoff;
mod js;
pub mod pop_out;
pub mod qwen_code;
pub mod spawn;
mod terminal_text;
