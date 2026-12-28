use std::collections::HashSet;
use std::sync::LazyLock;

use crate::js;

/// The names of the icon set, in the original's order: `icon-names.json`.
static ICON_NAMES: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    #[expect(
        clippy::expect_used,
        reason = "the file is part of the crate, and a test reads it"
    )]
    serde_json::from_str(include_str!("icon_names.json")).expect("a list of names")
});

static KNOWN: LazyLock<HashSet<&'static str>> =
    LazyLock::new(|| ICON_NAMES.iter().copied().collect());

pub const ICON_NAME_MAX_CHARS: usize = 64;

#[must_use]
pub fn is_known_icon_name(name: &str) -> bool {
    KNOWN.contains(name)
}

/// How many letters to add, drop or change to make one text of the other.
fn edit_distance(left: &[u16], right: &[u16]) -> i64 {
    let mut previous: Vec<i64> = (0..).take(right.len() + 1).collect();
    for (row, left_unit) in (1..).zip(left) {
        let mut current = Vec::with_capacity(previous.len());
        let mut before = row;
        current.push(before);
        for (index, right_unit) in right.iter().enumerate() {
            let substitution = previous[index] + i64::from(left_unit != right_unit);
            before = substitution.min(previous[index + 1] + 1).min(before + 1);
            current.push(before);
        }
        previous = current;
    }
    previous.last().copied().unwrap_or_default()
}

/// The `limit` names most like this one, for an agent that made one up.
#[must_use]
pub fn closest_icon_names(name: &str, limit: usize) -> Vec<&'static str> {
    let query = hyphenated(&js::trim(name).to_lowercase());
    let words: Vec<&str> = query
        .split('-')
        .filter(|word| js::length(word) > 1)
        .collect();
    let units: Vec<u16> = query.encode_utf16().collect();
    let mut scored: Vec<(i64, &'static str)> = ICON_NAMES
        .iter()
        .map(|candidate| {
            let candidate_units: Vec<u16> = candidate.encode_utf16().collect();
            let hits = words
                .iter()
                .filter(|word| candidate.contains(**word))
                .count();
            let contains = units.len() > 1 && candidate.contains(&query);
            let bonus =
                if contains { 100 } else { 0 } + (0..).step_by(10).nth(hits).unwrap_or_default();
            (edit_distance(&units, &candidate_units) - bonus, *candidate)
        })
        .collect();
    scored.sort_by_key(|(score, candidate)| (*score, candidate.len()));
    scored
        .into_iter()
        .take(limit)
        .map(|(_, candidate)| candidate)
        .collect()
}

/// `text.replace(/[\s_]+/g, '-')`
fn hyphenated(text: &str) -> String {
    let mut in_gap = false;
    let mut hyphenated = String::with_capacity(text.len());
    for character in text.chars() {
        let is_gap = js::is_space(character) || character == '_';
        if !is_gap {
            hyphenated.push(character);
        } else if !in_gap {
            hyphenated.push('-');
        }
        in_gap = is_gap;
    }
    hyphenated
}

#[cfg(test)]
mod tests {
    #[test]
    fn has_the_list_of_the_original() {
        let original = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../../src/main/board-prompts/icon-names.json"
        );
        let read = |text: &str| serde_json::from_str::<Vec<String>>(text).unwrap();
        assert_eq!(
            read(include_str!("icon_names.json")),
            read(&std::fs::read_to_string(original).unwrap())
        );
    }
}
