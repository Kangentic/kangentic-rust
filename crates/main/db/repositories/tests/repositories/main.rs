//! Every method of every repository, against what the original answered and left in the tables.
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "a helper of a test fails it by panicking"
)]

mod board;
mod files;
mod global;
mod halfway;
mod harness;
mod runs;
mod session_rows;
mod sessions;
mod small;
mod tasks;
mod workflows;
