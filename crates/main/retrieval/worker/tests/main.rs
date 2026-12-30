//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod archive;
mod common;
mod conversation;
mod failures;
mod graph;
mod indexer;
mod methods;
mod parts;
mod process;
mod projection;
mod stops;
