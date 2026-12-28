//! The port against what the original did with the same input.
#![expect(
    clippy::expect_used,
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod hooks;
mod logic;
mod scene;
#[path = "../shared/mod.rs"]
mod shared;
mod windows;

use kangentic_port_fixtures::Case;

fn cases(fixture: &str) -> impl Iterator<Item = Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture).into_iter()
}
