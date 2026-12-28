//! Compares each ported helper with what the TypeScript original answered.

#![expect(
    clippy::unwrap_used,
    reason = "a recording that reads wrong fails its test, in a fake as well"
)]

mod icons;
mod markdown_editing;
mod markdown_repo_link;
mod page;
mod samples;
mod screen_state;
mod screen_text;
mod terminal_links;
mod terminal_state;
mod terminal_text;
mod tooltip;

/// Every case of a recording in this crate.
fn cases(name: &str) -> Vec<kangentic_port_fixtures::Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
