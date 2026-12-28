//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod card_questions;
#[allow(
    dead_code,
    clippy::unwrap_used,
    reason = "it is of the tests of the task window, and uses more of it"
)]
#[path = "../../dialogs/task-detail/window/tests/recorded/drawn.rs"]
mod drawn;
mod markup;
mod pieces;
mod plain;
