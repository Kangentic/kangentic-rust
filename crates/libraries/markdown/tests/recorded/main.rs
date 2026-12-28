//! Compares each ported helper with what the TypeScript original answered.

mod markdown_document;
mod markdown_paste_html;
mod strip_markdown;

/// Every case of a recording in this crate.
fn cases(name: &str) -> Vec<kangentic_port_fixtures::Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
