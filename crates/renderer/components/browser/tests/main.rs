//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[expect(dead_code, reason = "another crate's, whose tests use all of it")]
#[path = "../../../utils/board/tests/recorded/fake_page.rs"]
mod fake_page;
#[path = "../../../hooks/tests/recorded/fakes.rs"]
mod fakes;
mod focus_guard;
mod logic;
mod markup;
mod plays;
mod scripts;
mod support;
