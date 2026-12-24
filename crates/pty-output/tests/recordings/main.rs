//! Compares the crate with what the original returned: `fixtures/record.ts`.

mod buffer;
mod darwin;
mod frame;
mod linux;
mod process_tag;
mod processes;
mod reaps;
mod windows;
mod wsl;

use kangentic_port_fixtures::Case;

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}
