//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[path = "app/main.rs"]
mod app;
mod engines;
mod network;
mod owners;
mod rules;
mod speech_text;
mod worker;
