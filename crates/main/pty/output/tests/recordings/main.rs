//! Compares the crate with what the original returned: `fixtures/record.ts`.

mod buffer;
mod darwin;
mod frame;
mod linux;
mod lost_style;
mod manager;
mod process_tag;
mod processes;
mod reaps;
mod transcript;
mod windows;
mod wsl;

use kangentic_port_fixtures::Case;

/// Runs `check` on every recorded case.
fn each_case(fixture: &str, check: impl Fn(&Case)) {
    kangentic_port_fixtures::load(env!("CARGO_MANIFEST_DIR"), fixture)
        .iter()
        .for_each(check);
}

/// A long text by its length and its ends, as `short` in the recorder has it.
fn short(text: &str) -> serde_json::Value {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() <= 200 {
        return text.into();
    }
    let start: String = characters[..60].iter().collect();
    let end: String = characters[characters.len() - 60..].iter().collect();
    serde_json::json!([text.encode_utf16().count(), start, end])
}
