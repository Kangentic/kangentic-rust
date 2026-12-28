//! The logic of the conversation view beside recordings of the original: `fixtures/record.ts`.

mod conversation_markup;
mod pager;
mod paging;
use crate::layout::pieces;
use crate::layout::play;
mod rows;
mod state;

use kangentic_port_fixtures::Case;
use kangentic_shared_types::TranscriptEntry;
use kangentic_ui_conversation::conversation::entry::Entry;
use kangentic_ui_stores_board::Shared;

/// Runs `check` on every case of a recording.
fn check(fixture: &str, check: impl Fn(&Case)) {
    for case in kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture) {
        check(&case);
    }
}

fn entries(case: &Case, argument: usize) -> Vec<Entry> {
    let entries: Vec<TranscriptEntry> = case.argument(argument);
    entries.into_iter().map(Shared::new).collect()
}
