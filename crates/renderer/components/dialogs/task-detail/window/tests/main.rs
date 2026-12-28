//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod board_host;
#[path = "recorded/main.rs"]
mod recorded;
mod shared;
