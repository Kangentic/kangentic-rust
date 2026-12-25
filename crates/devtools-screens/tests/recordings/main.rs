//! The parts that belong to the app's own program, from the outside.
#![cfg(not(target_family = "wasm"))]
#![expect(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

#[path = "../../examples/pages/fake_app.rs"]
mod fake_app;
mod install;
mod page;
#[path = "../../../ui-stats-accounts/tests/drawn/pieces.rs"]
mod pieces;
mod preload;
mod screens;
mod tools;
mod worker;
