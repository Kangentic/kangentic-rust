//! The port beside recordings of the original.
#![expect(clippy::unwrap_used, reason = "a test fails by panicking")]

mod sidebar_drop;

use kangentic_port_fixtures::Case;

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
