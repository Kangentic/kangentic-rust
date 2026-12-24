//! Compares the port with what the original did.

use kangentic_port_fixtures::Case;

mod rows;
mod typing;

fn load(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
