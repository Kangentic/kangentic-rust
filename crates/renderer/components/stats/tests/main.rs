//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(clippy::expect_used, reason = "a test fails by panicking")]

#[path = "drawn/main.rs"]
mod drawn;
#[path = "recorded/main.rs"]
mod recorded;
