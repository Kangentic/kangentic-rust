//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod common;
mod embed_client;
mod embed_engine;
mod embed_worker;
mod failures;
mod records;
mod summaries;
mod sweeps;
mod vectors;
