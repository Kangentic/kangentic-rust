//! The parts that belong to the app's own program, from the outside.
#![cfg(not(target_family = "wasm"))]
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod install;
mod page;
mod preload;
mod tools;
mod worker;
