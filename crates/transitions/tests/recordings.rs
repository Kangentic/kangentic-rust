//! Every recorded call of the originals, made again on the port.

#[path = "recordings/columns.rs"]
mod columns;
#[path = "recordings/starts.rs"]
mod starts;

use kangentic_port_fixtures::Case;

fn cases(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
