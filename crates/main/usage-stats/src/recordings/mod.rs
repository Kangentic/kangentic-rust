//! Compares each part with what the original returned, over `fixtures/*.json`.

mod usage_page;
mod usage_totals;

use kangentic_port_fixtures::Case;

fn load(fixture: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
}
