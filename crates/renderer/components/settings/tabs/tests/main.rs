//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod account_cards;
#[path = "behavior/main.rs"]
mod behavior;
#[path = "drawn/main.rs"]
mod drawn;
