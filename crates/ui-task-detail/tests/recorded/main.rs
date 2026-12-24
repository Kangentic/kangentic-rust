//! Compares the crate with recordings of the original. `fixtures/record.ts` writes them.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

#[path = "../shared/mod.rs"]
mod shared;

mod opening;
mod small;
mod timeline;
