//! All tests of this folder in one program: each program is linked by itself. A new file gets its line here.
#![expect(
    clippy::expect_used,
    clippy::panic,
    reason = "a test fails by panicking"
)]

mod boundaries;
mod chunk_load_error;
mod context_menu_placement;
mod data_table;
mod markdown;
mod markdown_editing;
mod markup;
#[expect(
    dead_code,
    clippy::unwrap_used,
    reason = "another crate's, whose tests use all of it"
)]
#[path = "../../../utils/text/tests/recorded/page.rs"]
mod page;
mod pieces;
mod tab_focus;

/// Every case of a recording in this crate.
fn cases(name: &str) -> Vec<kangentic_port_fixtures::Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}
