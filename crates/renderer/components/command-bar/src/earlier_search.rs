//! What the search field finds in the names and the first prompts of ended conversations.
//!
//! A place in a text counts UTF-16 units, as those the main process sends for its own hits do.

use kangentic_shared_domain::command_terminal::command_terminal_history_name;
use kangentic_shared_domain::js;
use kangentic_shared_types::CommandTerminalHistoryEntry;
use kangentic_ui_stores_board::Shared;
use serde::Serialize;

/// A part of a text, from its first unit up to the one after its last.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchedRange {
    pub match_start: usize,
    pub match_end: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightedText {
    pub text: String,
    #[serde(flatten)]
    pub range: MatchedRange,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EarlierMatch {
    pub entry: Shared<CommandTerminalHistoryEntry>,
    /// Where the name the row shows has the word.
    pub name_match: Option<MatchedRange>,
    /// The part of the first prompt with the word, when the name does not have it.
    pub snippet: Option<HighlightedText>,
}

/// How much of a prompt stays in front of the word.
const SNIPPET_LEAD_CHARS: usize = 24;

fn query_words(query: &str) -> Vec<String> {
    let query = js::trim(query).to_lowercase();
    let words = query.split(js::is_space).filter(|word| !word.is_empty());
    words.map(str::to_owned).collect()
}

/// Where `text` has `word` first, in UTF-16 units.
fn range_of(text: &str, word: &str) -> Option<MatchedRange> {
    let match_start = js::length(&text[..text.find(word)?]);
    Some(MatchedRange {
        match_start,
        match_end: match_start + js::length(word),
    })
}

/// The range is the word's place in the prompt in lower case. The original uses it on the prompt as it was
/// typed, so a letter that is longer in lower case moves the mark. A kept bug.
fn prompt_snippet(prompt: &str, range: MatchedRange) -> HighlightedText {
    let start = range.match_start.saturating_sub(SNIPPET_LEAD_CHARS);
    if start == 0 {
        return HighlightedText {
            text: prompt.to_owned(),
            range,
        };
    }
    let rest: Vec<u16> = prompt.encode_utf16().skip(start).collect();
    HighlightedText {
        text: format!("…{}", String::from_utf16_lossy(&rest)),
        range: MatchedRange {
            match_start: range.match_start + 1 - start,
            match_end: range.match_end + 1 - start,
        },
    }
}

/// The rows whose name or first prompt has every word of the query, in the order of the list. All of them for an
/// empty query.
#[must_use]
pub fn match_earlier_entries(
    entries: &[Shared<CommandTerminalHistoryEntry>],
    query: &str,
) -> Vec<EarlierMatch> {
    let words = query_words(query);
    let match_entry = |entry: &Shared<CommandTerminalHistoryEntry>| {
        let mut found = EarlierMatch {
            entry: entry.clone(),
            name_match: None,
            snippet: None,
        };
        let Some(first_word) = words.first() else {
            return Some(found);
        };
        let prompt = entry.first_prompt.as_deref();
        let name =
            command_terminal_history_name(entry.label.as_deref(), prompt).unwrap_or_default();
        let prompt = prompt.unwrap_or_default();
        let (lower_name, lower_prompt) = (name.to_lowercase(), prompt.to_lowercase());
        let is_here = |word: &String| lower_name.contains(word) || lower_prompt.contains(word);
        if !words.iter().all(is_here) {
            return None;
        }
        found.name_match = words.iter().find_map(|word| range_of(&lower_name, word));
        if found.name_match.is_none() {
            let range = range_of(&lower_prompt, first_word)?;
            found.snippet = Some(prompt_snippet(prompt, range));
        }
        Some(found)
    };
    entries.iter().filter_map(match_entry).collect()
}
