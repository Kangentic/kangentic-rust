//! The crate against recordings of the original, and against the cases of the original's own tests.

#![expect(
    clippy::panic,
    clippy::unwrap_used,
    reason = "a test fails by panicking"
)]

mod app_windows;
mod cookies;
mod desk;
mod downloads;
mod drafts;
mod driving;
mod fake_panes;
mod fakes;
mod lane_life;
mod lanes;
mod leaves;
mod links;
mod moving;
mod opening;
mod pane_jars;
mod pane_pages;
mod passkeys;
mod registry;
mod reports;
mod sizes;
mod stores;
mod turns;

use kangentic_port_fixtures::Case;

fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
