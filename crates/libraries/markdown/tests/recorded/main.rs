//! Compares each ported helper with what the TypeScript original answered.

use std::panic::{AssertUnwindSafe, catch_unwind};

use kangentic_port_fixtures::Case;

mod broken;
mod markdown_document;
mod markdown_nodes;
mod markdown_paste_html;
mod strip_markdown;

/// Every case of a recording in this crate.
fn cases(name: &str) -> Vec<Case> {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), name)
}

/// Prints every case that differs, not just the first.
fn every_case(name: &str, compare: impl Fn(&Case)) {
    let cases = cases(name);
    let is_same = |case: &&Case| catch_unwind(AssertUnwindSafe(|| compare(case))).is_ok();
    let same = cases.iter().filter(is_same).count();
    assert_eq!(same, cases.len(), "cases of {name} that agree");
}
