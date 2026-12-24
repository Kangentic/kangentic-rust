//! Replays the recordings of the original in the same made-up app.
#![expect(clippy::unwrap_used, clippy::panic, reason = "a test fails by panicking")]

mod basics;
mod diagnostics;
mod memory;
mod registration;
mod steering;
mod tasks;
mod tools;
mod world;
