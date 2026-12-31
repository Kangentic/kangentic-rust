//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod crypto;
mod lists_and_bytes;
mod messages;
mod package;
mod payloads;
mod shape;
mod support;
