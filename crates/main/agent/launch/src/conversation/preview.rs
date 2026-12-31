//! One line of an agent's message, for a card.

use kangentic_shared_types::{AssistantMessageTrailEntry, TranscriptBlock, TranscriptEntry};

use crate::js::{self, Pattern};

pub const MESSAGE_PREVIEW_MAX_CHARS: usize = 200;

fn collapse_to_preview_text(text: &str) -> String {
    /// A line of rules, bullets and box drawing.
    static DECORATION_ONLY_LINE: Pattern = Pattern::new(
        r"^[\s\-=_*~#>|+:.\u00B7\u2012-\u2015\u2026\u2212\u22EF\u23AF\u23E4\u2500-\u257F\u2580-\u259F]+$",
    );
    static CODE_FENCE_LINE: Pattern = Pattern::new(r"^(?:`{3,}|~{3,})[\w-]*$");
    static LEADING_STRUCTURE_MARKERS: Pattern =
        Pattern::new(r"^(?:#{1,6}\s+|>\s*|[-*+]\s+|\d{1,3}[.)]\s+)+");
    static LINK: Pattern = Pattern::new(r"\[([^\]]*)\]\([^)]*\)");

    let mut kept: Vec<&str> = Vec::new();
    for line in text.split('\n').map(js::trim) {
        if line.is_empty() || CODE_FENCE_LINE.matches(line) || DECORATION_ONLY_LINE.matches(line) {
            continue;
        }
        let markers = LEADING_STRUCTURE_MARKERS.find(line);
        kept.push(&line[markers.map_or(0, |found| found.end())..]);
    }
    let joined = kept.join(" ");
    let named = LINK.replace_all(&joined, |_, found| {
        found
            .group(1)
            .map_or_else(String::new, |name| joined[name].to_owned())
    });
    let mut plain = named.replace("**", "").replace('`', "");
    plain.retain(|character| !is_unrenderable(character));
    js::trim(&js::join_spaces(&plain)).to_owned()
}

/// A character the card's font has no picture for, or a variation selector.
const fn is_unrenderable(character: char) -> bool {
    matches!(
        character,
        '\u{2300}'..='\u{23FF}' | '\u{E000}'..='\u{F8FF}' | '\u{FFFD}' | '\u{FE00}'..='\u{FE0F}'
    )
}

/// The agent's last `count` messages that hold any words, oldest first, each cut to `max_chars`.
#[must_use]
pub fn assistant_message_previews(
    entries: &[TranscriptEntry],
    count: usize,
    max_chars: usize,
) -> Vec<AssistantMessageTrailEntry> {
    let previews = entries.iter().rev().filter_map(|entry| {
        let TranscriptEntry::Assistant {
            uuid, ts, blocks, ..
        } = entry
        else {
            return None;
        };
        let texts: Vec<&str> = blocks
            .iter()
            .filter_map(|block| match block {
                TranscriptBlock::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        let collapsed = collapse_to_preview_text(&texts.join("\n"));
        (!collapsed.is_empty()).then(|| AssistantMessageTrailEntry {
            uuid: uuid.clone(),
            ts: *ts,
            text: js::first_units(&collapsed, max_chars),
        })
    });
    let mut found: Vec<_> = previews.take(count).collect();
    found.reverse();
    found
}

/// The agent's last message as one line, or `None` before it said anything.
#[must_use]
pub fn last_assistant_preview(entries: &[TranscriptEntry]) -> Option<String> {
    let previews = assistant_message_previews(entries, 1, MESSAGE_PREVIEW_MAX_CHARS);
    previews.into_iter().next().map(|preview| preview.text)
}
