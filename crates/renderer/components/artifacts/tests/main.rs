//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod actions;
mod agent;
mod designer_sign;
mod first_steps;
mod logic;
mod markup;
mod shared;
mod small_answers;
