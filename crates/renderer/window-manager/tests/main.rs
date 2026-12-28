//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[path = "recorded/main.rs"]
mod recorded;
#[path = "task_window/main.rs"]
mod task_window;
