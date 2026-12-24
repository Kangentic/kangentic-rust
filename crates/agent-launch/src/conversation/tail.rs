//! The last turns of a conversation as text, for the recap of one that can no longer be resumed.

use kangentic_shared_types::{TranscriptBlock, TranscriptEntry};

use crate::js;

const TURN_MAX_CHARS: usize = 1_200;

/// The newest turns that fit in `max_chars`, oldest first. A single turn longer than that keeps its end.
#[must_use]
pub fn format_conversation_tail(entries: &[TranscriptEntry], max_chars: usize) -> Option<String> {
    let mut turns: Vec<String> = Vec::new();
    let mut used = 0;
    for turn in entries.iter().rev().filter_map(turn_text) {
        let length = js::length(&turn);
        let cost = length + if turns.is_empty() { 0 } else { 2 };
        if used + cost > max_chars {
            if turns.is_empty() && max_chars > 3 {
                turns.push(format!("...{}", js::last_units(&turn, max_chars - 3)));
            }
            break;
        }
        turns.push(turn);
        used += cost;
    }
    turns.reverse();
    (!turns.is_empty()).then(|| turns.join("\n\n"))
}

fn turn_text(entry: &TranscriptEntry) -> Option<String> {
    let (speaker, text) = match entry {
        TranscriptEntry::User { text, .. } => ("User", text.clone()),
        TranscriptEntry::Assistant { blocks, .. } => {
            let lines: Vec<&str> = blocks
                .iter()
                .map(|block| match block {
                    TranscriptBlock::Text { text } => text.as_str(),
                    _ => "",
                })
                .collect();
            ("Agent", lines.join("\n"))
        }
        _ => return None,
    };
    let text = js::trim(&text);
    (!text.is_empty()).then(|| format!("{speaker}: {}", clip(text)))
}

fn clip(text: &str) -> String {
    if js::length(text) <= TURN_MAX_CHARS {
        text.to_owned()
    } else {
        format!("{}...", js::first_units(text, TURN_MAX_CHARS - 3))
    }
}
